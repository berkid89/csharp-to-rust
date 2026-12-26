use std::collections::HashSet;

use tree_sitter::Node;

use crate::PrimitiveType;
use crate::check::{
    Checked, Flow, Scope, check_expression, check_statement, concrete, join, location,
};
use crate::emit::{emit_expr, emit_statement, emit_statements, indent};
use crate::features::types::expect_type;
use crate::ir::{Expr, ExprKind, Statement};

pub(crate) fn check_conditional<'src>(
    node: Node,
    source: &'src str,
    scope: &Scope<'src>,
    flow: Flow<'src>,
    needs_mut: &mut HashSet<String>,
) -> Result<Checked<'src>, String> {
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
        return Err(format!(
            "conditional arms must have the same type, got {} and {} at {}",
            yes.expr.ty.csharp(),
            no.expr.ty.csharp(),
            location(node)
        ));
    }
    // Rust joins both arms of an if expression before testing its result.
    // Keep branch-specific reads inside the arms, then require assignment on all paths.
    let after = join(&yes.after(), &no.after());
    Ok(Checked::value(
        Expr {
            ty: yes.expr.ty,
            kind: ExprKind::Conditional {
                condition: Box::new(condition.expr),
                consequence: Box::new(yes.expr),
                alternative: Box::new(no.expr),
            },
        },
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
    emit_expr(consequence, out);
    out.push_str(" } else { ");
    emit_expr(alternative, out);
    out.push_str(" }");
}

pub(crate) fn check_if<'src>(
    node: Node,
    source: &'src str,
    scope: &mut Scope<'src>,
    return_type: PrimitiveType,
    flow: &mut Flow<'src>,
    needs_mut: &mut HashSet<String>,
) -> Result<Statement, String> {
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

pub(crate) fn check_while<'src>(
    node: Node,
    source: &'src str,
    scope: &mut Scope<'src>,
    return_type: PrimitiveType,
    flow: &mut Flow<'src>,
    needs_mut: &mut HashSet<String>,
) -> Result<Statement, String> {
    let condition = node
        .child_by_field_name("condition")
        .ok_or_else(|| format!("while is missing its condition at {}", location(node)))?;
    let body = node
        .child_by_field_name("body")
        .ok_or_else(|| format!("while is missing its body at {}", location(node)))?;
    let checked = check_expression(condition, source, scope, flow.clone(), needs_mut)?;
    expect_type(checked.expr.ty, PrimitiveType::Bool, condition)?;

    // The first test cannot rely on writes from any previous iteration.
    let mut repeat = checked.when_true;
    let body = if concrete(body).kind() == "empty_statement" {
        Statement::Block(Vec::new())
    } else {
        check_branch(body, source, scope, return_type, &mut repeat, needs_mut)?
    };
    // Without break, normal exit always passes through the false condition.
    // A write reaching the next test may repeat, but never proves initialization
    // on the zero-iteration path. Block locals have already left scope.
    let mut exit = checked.when_false;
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

pub(crate) fn check_branch<'src>(
    node: Node,
    source: &'src str,
    scope: &mut Scope<'src>,
    return_type: PrimitiveType,
    flow: &mut Flow<'src>,
    needs_mut: &mut HashSet<String>,
) -> Result<Statement, String> {
    let node = concrete(node);
    if node.kind() == "local_declaration_statement" {
        return Err(format!(
            "a branch local declaration requires a block at {}",
            location(node)
        ));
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
        "A `bool` condition runs before each iteration, including the final false test. An empty statement body is allowed. The body can run zero times, so body-only writes and returns cannot establish definite assignment or a guaranteed return. Constant conditions are treated conservatively. `break` and `continue` are refused.",
        &[],
        &[
            accept(
                "public class Box { public static int Sum(int n) { int sum = 0; while (n > 0) { sum += n; n--; } return sum; } }",
            ),
            accept(
                "public class Box { public static int Last(int n) { int x; while ((x = n--) > 0) { } return x; } }",
            ),
            reject(
                "public class Box { public static int Stop(int n) { while (n > 0) { break; } return n; } }",
            ),
            reject(
                "public class Box { public static int Skip(int n) { while (n > 0) { n--; continue; } return n; } }",
            ),
            invalid(
                "public class Box { public static int Bad(int n) { while (n) n--; return n; } }",
            ),
        ],
    ),
    row(
        "other loops",
        "`for`, `foreach`, and `do` are refused.",
        &["for_statement", "foreach_statement", "do_statement"],
        &[
            reject(
                "public class Box { public static int Sum(int value) { for (int i = 0; i < value; i++) { return i; } return 0; } }",
            ),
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
