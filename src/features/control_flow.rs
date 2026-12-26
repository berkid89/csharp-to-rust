use crate::Error;
use std::collections::HashSet;

use tree_sitter::Node;

use crate::PrimitiveType;
use crate::check::{
    Checked, Flow, Scope, check_effect, check_expression, check_statement, concrete, join, location,
};
use crate::emit::{emit_expr, emit_statement, emit_statements, indent};
use crate::features::types::expect_type;
use crate::features::variables::check_declaration;
use crate::ir::{Expr, ExprKind, Statement};

pub(crate) fn check_conditional<'src>(
    node: Node,
    source: &'src str,
    scope: &Scope<'src>,
    flow: Flow<'src>,
    needs_mut: &mut HashSet<String>,
) -> Result<Checked<'src>, Error> {
    let field = |name: &str| {
        node.child_by_field_name(name).ok_or_else(|| {
            format!(
                "conditional expression is missing {name} at {}",
                location(node)
            )
        })
    };
    let test = field("condition")?;
    let condition = check_expression(test, source, scope, flow, needs_mut)?;
    expect_type(condition.expr.ty, PrimitiveType::Bool, test)?;
    let yes = check_expression(
        field("consequence")?,
        source,
        scope,
        condition.when_true,
        needs_mut,
    )?;
    let no = check_expression(
        field("alternative")?,
        source,
        scope,
        condition.when_false,
        needs_mut,
    )?;
    if yes.expr.ty != no.expr.ty {
        return Err(Error::type_error(
            node,
            format!(
                "conditional arms must have the same type, got {} and {} at {}",
                yes.expr.ty.csharp(),
                no.expr.ty.csharp(),
                location(node)
            ),
        ));
    }
    // Rust joins both arms of an if expression before testing its result.
    // Keep branch-specific reads inside the arms, then require assignment on all paths.
    let after = join(&yes.after(), &no.after());
    Ok(Checked::value(
        Expr::new(
            yes.expr.ty,
            ExprKind::Conditional {
                condition: Box::new(condition.expr),
                consequence: Box::new(yes.expr),
                alternative: Box::new(no.expr),
            },
        ),
        after,
    ))
}

pub(crate) fn emit_conditional(
    condition: &Expr,
    consequence: &Expr,
    alternative: &Expr,
    out: &mut String,
) {
    out.push_str("if ");
    emit_expr(condition, out);
    out.push_str(" { ");
    crate::emit::emit_return_value(consequence, out);
    out.push_str(" } else { ");
    crate::emit::emit_return_value(alternative, out);
    out.push_str(" }");
}

pub(crate) fn check_if<'src>(
    node: Node,
    source: &'src str,
    scope: &mut Scope<'src>,
    return_type: PrimitiveType,
    flow: &mut Flow<'src>,
    needs_mut: &mut HashSet<String>,
) -> Result<Statement, Error> {
    let condition = node
        .child_by_field_name("condition")
        .ok_or_else(|| format!("if statement is missing a condition at {}", location(node)))?;
    let checked = check_expression(condition, source, scope, flow.clone(), needs_mut)?;
    expect_type(checked.expr.ty, PrimitiveType::Bool, condition)?;

    let consequence = node
        .child_by_field_name("consequence")
        .ok_or_else(|| format!("if statement is missing a body at {}", location(node)))?;
    let mut when_true = checked.when_true;
    let consequence = check_branch(
        consequence,
        source,
        scope,
        return_type,
        &mut when_true,
        needs_mut,
    )?;
    let alternative = node.child_by_field_name("alternative");
    let mut when_false = checked.when_false;
    let alternative = alternative
        .map(|node| check_branch(node, source, scope, return_type, &mut when_false, needs_mut))
        .transpose()?;
    *flow = join(&when_true, &when_false);
    Ok(Statement::If {
        condition: checked.expr,
        consequence: Box::new(consequence),
        alternative: alternative.map(Box::new),
    })
}

pub(crate) fn check_for<'src>(
    node: Node,
    source: &'src str,
    scope: &mut Scope<'src>,
    return_type: PrimitiveType,
    flow: &mut Flow<'src>,
    needs_mut: &mut HashSet<String>,
) -> Result<Statement, Error> {
    let single = |field: &str| {
        let mut cursor = node.walk();
        let mut parts = node
            .children_by_field_name(field, &mut cursor)
            .filter(|n| n.is_named());
        match (parts.next(), parts.next()) {
            (Some(part), None) => Ok(concrete(part)),
            _ => Err(Error::unsupported(
                node,
                format!("for requires exactly one {field} at {}", location(node)),
            )),
        }
    };
    let init = single("initializer")?;
    let update = single("update")?;
    if !matches!(
        update.kind(),
        "assignment_expression" | "prefix_unary_expression" | "postfix_unary_expression"
    ) {
        return Err(Error::unsupported(
            update,
            format!("unsupported for update at {}", location(update)),
        ));
    }

    scope.in_block(flow, |scope, flow| {
        let mut initializer = match init.kind() {
            "variable_declaration" => check_declaration(init, source, scope, flow, needs_mut)?,
            "assignment_expression" => check_effect(init, source, scope, flow, needs_mut)?,
            _ => {
                return Err(Error::unsupported(
                    init,
                    format!("unsupported for initializer at {}", location(init)),
                ));
            }
        };
        if let Statement::Let(locals) = &initializer
            && (locals.len() != 1 || locals[0].initializer.is_none())
        {
            return Err(Error::unsupported(
                init,
                format!("for requires one initialized local at {}", location(init)),
            ));
        }
        let loop_stmt = check_loop(
            node,
            Some(update),
            source,
            scope,
            return_type,
            flow,
            needs_mut,
        )?;
        if let Statement::Let(locals) = &mut initializer {
            let local = &mut locals[0];
            local.mutable = needs_mut.remove(&local.name);
        }
        Ok(Statement::Block(vec![initializer, loop_stmt]))
    })
}

pub(crate) fn check_loop<'src>(
    node: Node,
    update: Option<Node>,
    source: &'src str,
    scope: &mut Scope<'src>,
    return_type: PrimitiveType,
    flow: &mut Flow<'src>,
    needs_mut: &mut HashSet<String>,
) -> Result<Statement, Error> {
    let condition = node
        .child_by_field_name("condition")
        .ok_or_else(|| format!("loop is missing its condition at {}", location(node)))?;
    let body = node
        .child_by_field_name("body")
        .ok_or_else(|| format!("loop is missing its body at {}", location(node)))?;
    let checked = check_expression(condition, source, scope, flow.clone(), needs_mut)?;
    expect_type(checked.expr.ty, PrimitiveType::Bool, condition)?;

    // The first test cannot rely on writes from any previous iteration.
    let mut repeat = checked.when_true;
    scope.loops.push(Default::default());
    let mut body = if concrete(body).kind() == "empty_statement" {
        Statement::Block(Vec::new())
    } else {
        check_branch(body, source, scope, return_type, &mut repeat, needs_mut)?
    };
    let jumps = scope.loops.pop().expect("active loop");
    let falls_through = repeat.reachable;
    if let Some(paths) = &jumps.continues {
        repeat = join(&repeat, paths);
    }
    if let Some(update) = update {
        // Check once outside the body scope, on every path reaching the update.
        let mut step_mut = HashSet::new();
        let step = check_effect(update, source, scope, &mut repeat, &mut step_mut)?;
        if repeat.reachable {
            needs_mut.extend(step_mut);
        }
        if jumps.continues.is_some() {
            let Statement::Expression(expr) = &step else {
                unreachable!("checked effect")
            };
            insert_continue_updates(&mut body, expr);
        }
        if falls_through {
            body = Statement::Block(vec![body, step]);
        }
    }
    let mut exit = checked.when_false;
    if let Some(paths) = jumps.breaks {
        exit = join(&exit, &paths);
    }
    // A write reaching the next test may repeat, but never proves initialization
    // on the zero-iteration path. Block locals have already left scope.
    if repeat.reachable {
        for &name in repeat.assigned.iter().chain(&repeat.maybe) {
            if !flow.assigned.contains(name) && !flow.maybe.contains(name) {
                let binding = scope
                    .lookup(name)
                    .expect("loop exit retains only outer bindings");
                needs_mut.insert(binding.rust_name.clone());
                if !exit.assigned.contains(name) {
                    exit.maybe.insert(name);
                }
            }
        }
    }
    *flow = exit;
    Ok(Statement::While {
        condition: checked.expr,
        body: Box::new(body),
    })
}

// A lowered for uses a while. Only continues targeting this loop need its step.
fn insert_continue_updates(stmt: &mut Statement, update: &Expr) {
    match stmt {
        Statement::Continue => {
            *stmt = Statement::Block(vec![
                Statement::Expression(update.clone()),
                Statement::Continue,
            ])
        }
        Statement::Block(items) => {
            for item in items {
                insert_continue_updates(item, update);
            }
        }
        Statement::If {
            consequence,
            alternative,
            ..
        } => {
            insert_continue_updates(consequence, update);
            if let Some(other) = alternative {
                insert_continue_updates(other, update);
            }
        }
        Statement::While { .. }
        | Statement::Break
        | Statement::ReturnVoid
        | Statement::Return(_)
        | Statement::Expression(_)
        | Statement::Let(_) => {}
    }
}

pub(crate) fn check_branch<'src>(
    node: Node,
    source: &'src str,
    scope: &mut Scope<'src>,
    return_type: PrimitiveType,
    flow: &mut Flow<'src>,
    needs_mut: &mut HashSet<String>,
) -> Result<Statement, Error> {
    let node = concrete(node);
    if node.kind() == "local_declaration_statement" {
        return Err(format!(
            "a branch local declaration requires a block at {}",
            location(node)
        )
        .into());
    }
    check_statement(node, source, scope, return_type, flow, needs_mut)
}

pub(crate) fn emit_if(
    condition: &Expr,
    consequence: &Statement,
    alternative: Option<&Statement>,
    out: &mut String,
    depth: usize,
) {
    out.push_str("if ");
    emit_expr(condition, out);
    out.push(' ');
    emit_braced(consequence, out, depth);

    if let Some(alternative) = alternative {
        out.push_str(" else ");
        match alternative {
            Statement::If {
                condition,
                consequence,
                alternative,
            } => {
                emit_if(condition, consequence, alternative.as_deref(), out, depth);
            }
            branch => emit_braced(branch, out, depth),
        }
    }
}

pub(crate) fn emit_braced(statement: &Statement, out: &mut String, depth: usize) {
    out.push_str("{\n");
    match statement {
        Statement::Block(statements) => emit_statements(statements, out, depth + 1),
        statement => emit_statement(statement, out, depth + 1),
    }
    indent(out, depth);
    out.push('}');
}

use super::{Feature, accept, invalid, reject, row};

pub(crate) const ROWS: &[Feature] = &[
    row(
        "if / else / blocks",
        "Includes nested blocks and a return inside a branch.",
        &[],
        &[accept(
            "public class Box { public static int Sign(int value) { if (value < 0) { return -1; } else { return value; } } }",
        )],
    ),
    row(
        "while loops",
        "A `bool` condition runs before each iteration, including the final false test. An empty statement body is allowed. The body can run zero times, so body-only writes and returns cannot establish definite assignment or a guaranteed return. Constant conditions are treated conservatively.",
        &[],
        &[
            accept(
                "public class Box { public static int Sum(int n) { int sum = 0; while (n > 0) { sum += n; n--; } return sum; } }",
            ),
            accept(
                "public class Box { public static int Last(int n) { int x; while ((x = n--) > 0) { } return x; } }",
            ),
            accept(
                "public class Box { public static int Stop(int n) { while (n > 0) { break; } return n; } }",
            ),
            accept(
                "public class Box { public static int Skip(int n) { while (n > 0) { n--; continue; } return n; } }",
            ),
            invalid(
                "public class Box { public static int Bad(int n) { while (n) n--; return n; } }",
            ),
        ],
    ),
    row(
        "classic for loops",
        "Requires one initialized scalar local (including `var`) or assignment, a `bool` condition and one assignment or increment/decrement update. The initializer is scoped to the loop. The condition runs before every iteration and the update follows the body. Missing clauses, comma lists,",
        &[],
        &[
            accept(
                "public class Box { public static int Sum(int n) { int s = 0; for (int i = 0; i < n; i++) s += i; return s; } }",
            ),
            accept(
                "public class Box { public static int Count(int n) { int i; for (i = 0; i < n; i += 2) { n--; } return i; } }",
            ),
            reject(
                "public class Box { public static int Skip(int n) { for (; n > 0; n--) { } return n; } }",
            ),
            reject(
                "public class Box { public static int Many(int n) { for (int i=0; i<n; i++, n--) { } return n; } }",
            ),
            invalid(
                "public class Box { public static int Leak(int n) { for (int i=0; i<n; i++) { } return i; } }",
            ),
        ],
    ),
    row(
        "break and continue",
        "Transfers target the nearest while or classic for. Continue runs the for update exactly once before retesting. Break and return bypass the update. Assignment must hold on all paths reaching a read.",
        &[],
        &[
            accept(
                "public class Box { public static int F(int n) { for (int i=0; i<n; i++) { if (i==0) continue; break; } return n; } }",
            ),
            invalid("public class Box { public static int F() { break; return 0; } }"),
            invalid("public class Box { public static int F() { continue; return 0; } }"),
        ],
    ),
    row(
        "other loops",
        "`foreach` and `do` are refused.",
        &["foreach_statement", "do_statement"],
        &[
            reject(
                "public class Box { public static int Sum(int value) { foreach (int i in new int[] { value }) { return i; } return 0; } }",
            ),
            reject(
                "public class Box { public static int Sum(int value) { do { return value; } while (value > 0); } }",
            ),
        ],
    ),
    row(
        "switch statements",
        "A `switch` statement is refused.",
        &["switch_statement"],
        &[reject(
            "public class Box { public static int Id(int value) { switch (value) { default: return 1; } } }",
        )],
    ),
    row(
        "local functions",
        "A function declared inside a method is refused.",
        &["local_function_statement"],
        &[reject(
            "public class Box { public static int Id(int value) { int Nested(int x) { return x; } return Nested(value); } }",
        )],
    ),
    row(
        "exception handling",
        "`try` and `catch` are refused.",
        &[],
        &[reject(
            "public class Box { public static int Id(int value) { try { return value; } catch { return 0; } } }",
        )],
    ),
];
