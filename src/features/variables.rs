use crate::Error;
use std::collections::HashSet;
use std::fmt::Write;

use tree_sitter::Node;

use crate::PrimitiveType;
use crate::check::{
    Checked, Flow, Scope, check_expression, concrete, location, node_text, only_significant_child,
    raw_children, significant_children, unknown_name, unsupported_expression,
};
use crate::emit::{emit_expr, indent};
use crate::features::operators::binary_type;
use crate::features::types::{coerce, map_type};
use crate::ir::{BinaryOp, Expr, ExprKind, Local, Statement, UpdateOp};

pub(crate) fn check_local<'src>(
    node: Node,
    source: &'src str,
    scope: &mut Scope<'src>,
    flow: &mut Flow<'src>,
    needs_mut: &mut HashSet<String>,
) -> Result<Statement, Error> {
    reject_local_keywords(node, source)?;
    for child in significant_children(node) {
        if child.kind() == "modifier" {
            return Err(Error::unsupported(
                child,
                format!(
                    "unsupported local modifier '{}' at {}",
                    node_text(child, source),
                    location(child)
                ),
            ));
        }
    }

    let declaration = significant_children(node)
        .into_iter()
        .find(|child| child.kind() == "variable_declaration")
        .ok_or_else(|| {
            format!(
                "local declaration is missing a variable at {}",
                location(node)
            )
        })?;
    if let Some(id) = scope.scratch_count
        && declaration
            .child_by_field_name("type")
            .is_some_and(|ty| concrete(ty).kind() == "array_type")
    {
        return crate::features::scratch::check(declaration, source, scope, flow, needs_mut, id);
    }
    check_declaration(declaration, source, scope, flow, needs_mut)
}

pub(crate) fn check_declaration<'src>(
    declaration: Node,
    source: &'src str,
    scope: &mut Scope<'src>,
    flow: &mut Flow<'src>,
    needs_mut: &mut HashSet<String>,
) -> Result<Statement, Error> {
    let type_node = declaration.child_by_field_name("type").ok_or_else(|| {
        format!(
            "local declaration is missing a type at {}",
            location(declaration)
        )
    })?;
    let declared = if concrete(type_node).kind() == "implicit_type" {
        // A class named var takes precedence over the contextual keyword.
        let class = std::iter::successors(Some(declaration), |n| n.parent())
            .find(|n| n.kind() == "class_declaration")
            .and_then(|n| n.child_by_field_name("name"));
        if class.is_some_and(|name| matches!(node_text(name, source), "var" | "@var")) {
            return Err(Error::unsupported(
                type_node,
                format!("unsupported type 'var' at {}", location(type_node)),
            ));
        }
        None
    } else {
        Some(map_type(type_node, source)?)
    };

    let declarators: Vec<Node> = raw_children(declaration)
        .into_iter()
        .filter(|child| child.kind() == "variable_declarator")
        .collect();
    if declarators.is_empty() {
        return Err(format!(
            "local declaration is missing a name at {}",
            location(declaration)
        )
        .into());
    }

    if declared.is_none() && declarators.len() != 1 {
        return Err(format!(
            "var requires exactly one declarator at {}",
            location(declaration)
        )
        .into());
    }
    let mut locals = Vec::with_capacity(declarators.len());
    for declarator in declarators {
        locals.push(check_declarator(
            declarator, source, scope, declared, flow, needs_mut,
        )?);
    }
    Ok(Statement::Let(locals))
}

pub(crate) fn check_declarator<'src>(
    node: Node,
    source: &'src str,
    scope: &mut Scope<'src>,
    declared: Option<PrimitiveType>,
    flow: &mut Flow<'src>,
    needs_mut: &mut HashSet<String>,
) -> Result<Local, Error> {
    for child in raw_children(node) {
        match child.kind() {
            "tuple_pattern" => {
                return Err(Error::unsupported(
                    child,
                    format!("tuple locals are not supported at {}", location(child)),
                ));
            }
            "bracketed_argument_list" => {
                return Err(Error::unsupported(
                    child,
                    format!("arrays are not supported at {}", location(child)),
                ));
            }
            _ => {}
        }
    }

    let name_node = node
        .child_by_field_name("name")
        .ok_or_else(|| format!("local declaration is missing a name at {}", location(node)))?;
    let csharp_name = node_text(name_node, source);
    let initializer_node = raw_children(node)
        .into_iter()
        .find(|child| child.id() != name_node.id());
    let (ty, initializer) = if let Some(initializer_node) = initializer_node {
        let checked = check_expression(initializer_node, source, scope, flow.clone(), needs_mut)?;
        *flow = checked.after();
        let ty = declared.unwrap_or(checked.expr.ty);
        (ty, Some(coerce(checked.expr, ty, initializer_node)?))
    } else {
        let ty =
            declared.ok_or_else(|| format!("var requires an initializer at {}", location(node)))?;
        (ty, None)
    };
    // The initializer cannot see this local. Declaring it afterward keeps
    // `int value = value` out of scope instead of emitting a Rust binding
    // that reads itself.
    let name = scope.declare(csharp_name, ty, "local", name_node)?;
    if initializer.is_some() {
        flow.maybe.remove(csharp_name);
        flow.assigned.insert(csharp_name);
    }
    Ok(Local {
        name,
        ty,
        mutable: false,
        initializer,
    })
}

pub(crate) fn reject_local_keywords(node: Node, source: &str) -> Result<(), Error> {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.is_named() || child.is_extra() {
            continue;
        }
        let text = node_text(child, source);
        if text == "await" || text == "using" {
            return Err(Error::unsupported(
                child,
                format!(
                    "unsupported local declaration '{text}' at {}",
                    location(child)
                ),
            ));
        }
    }
    Ok(())
}
pub(crate) fn check_update<'src>(
    node: Node,
    source: &'src str,
    scope: &Scope<'src>,
    mut flow: Flow<'src>,
    needs_mut: &mut HashSet<String>,
    prefix: bool,
    increment: bool,
) -> Result<Checked<'src>, Error> {
    let operand = only_significant_child(node)?;
    let operator = match (prefix, increment) {
        (true, true) => UpdateOp::PreIncrement,
        (true, false) => UpdateOp::PreDecrement,
        (false, true) => UpdateOp::PostIncrement,
        (false, false) => UpdateOp::PostDecrement,
    };
    if scope.cell_arrays && scope.composition.get() && operand.kind() == "element_access_expression"
    {
        let token = node
            .children(&mut node.walk())
            .find(|n| matches!(n.kind(), "++" | "--"))
            .unwrap_or(node);
        return crate::features::arrays::check_store(
            (operand, token, crate::ir::StoreOp::Update(operator), None),
            source,
            scope,
            flow,
            needs_mut,
        );
    }
    let (csharp_name, target) = variable_name(operand, source, "increment or decrement")?;
    let binding = scope
        .lookup(csharp_name)
        .ok_or_else(|| unknown_name(csharp_name, target))?;
    if !binding.ty.is_numeric() {
        let token = match (prefix, increment) {
            (true, true) => "++",
            (true, false) => "--",
            (false, true) => "++",
            (false, false) => "--",
        };
        return Err(Error::type_error(
            node,
            format!(
                "cannot apply '{token}' to {} at {}",
                binding.ty.csharp(),
                location(node)
            ),
        ));
    }
    require_assigned(&flow, binding.csharp_name, target)?;
    let rust_name = binding.rust_name.clone();
    let ty = binding.ty;
    write_binding(&mut flow, csharp_name, &rust_name, needs_mut);
    Ok(Checked::value(
        Expr::new(ty, ExprKind::Update(operator, rust_name)),
        flow,
    ))
}

pub(crate) fn check_assignment<'src>(
    node: Node,
    source: &'src str,
    scope: &Scope<'src>,
    flow: Flow<'src>,
    needs_mut: &mut HashSet<String>,
) -> Result<Checked<'src>, Error> {
    let operator = node
        .child_by_field_name("operator")
        .ok_or_else(|| format!("assignment is missing an operator at {}", location(node)))?;
    let token = node_text(operator, source);
    let compound = match token {
        "=" => None,
        "+=" => Some(BinaryOp::Add),
        "-=" => Some(BinaryOp::Subtract),
        "*=" => Some(BinaryOp::Multiply),
        "/=" => Some(BinaryOp::Divide),
        "%=" => Some(BinaryOp::Remainder),
        _ => {
            return Err(Error::unsupported(
                operator,
                format!(
                    "unsupported assignment operator '{token}' at {}",
                    location(operator)
                ),
            ));
        }
    };
    let left = node
        .child_by_field_name("left")
        .ok_or_else(|| format!("assignment is missing its target at {}", location(node)))?;
    let right = node
        .child_by_field_name("right")
        .ok_or_else(|| format!("assignment is missing its value at {}", location(node)))?;
    if scope.cell_arrays && scope.composition.get() && left.kind() == "element_access_expression" {
        let op = compound.map_or(crate::ir::StoreOp::Assign, crate::ir::StoreOp::Compound);
        return crate::features::arrays::check_store(
            (left, operator, op, Some(right)),
            source,
            scope,
            flow,
            needs_mut,
        );
    }
    let (csharp_name, target) = variable_name(left, source, "assignment")?;
    let binding = scope
        .lookup(csharp_name)
        .ok_or_else(|| unknown_name(csharp_name, target))?;
    let rust_name = binding.rust_name.clone();
    let ty = binding.ty;
    if compound.is_some() {
        // A write inside the RHS cannot initialize the value being read here.
        require_assigned(&flow, csharp_name, target)?;
    }
    let value = check_expression(right, source, scope, flow, needs_mut)?;
    let mut after = value.after();
    let stored = if let Some(op) = compound {
        binary_type(op, token, ty, value.expr.ty, operator)?;
        // A resolved name has no address side effects. Binary evaluation copies
        // its old value before the RHS can write it, then Assign stores the result.
        let old = Expr::new(ty, ExprKind::Name(rust_name.clone()));
        let rhs = if matches!(value.expr.kind, ExprKind::Binary(..)) {
            // Preserve RHS precedence and floating-point association.
            Expr::new(ty, ExprKind::Group(Box::new(value.expr)))
        } else {
            value.expr
        };
        Expr::new(ty, ExprKind::Binary(op, Box::new(old), Box::new(rhs)))
    } else {
        coerce(value.expr, ty, right)?
    };
    write_binding(&mut after, csharp_name, &rust_name, needs_mut);
    // The stored value is a single result. Path-sensitive reads inside the
    // right-hand side stay inside that expression; the assignment itself does
    // not keep separate true and false states. Emitting `{ target = value; target }`
    // would hide those states from Rust's initializer check.
    Ok(Checked::value(
        Expr::new(ty, ExprKind::Assign(rust_name, Box::new(stored))),
        after,
    ))
}
pub(crate) fn is_side_effect(expr: &Expr) -> bool {
    if expr.store.is_some() {
        return true;
    }
    match &expr.kind {
        ExprKind::Assign(..) | ExprKind::Update(..) => true,
        ExprKind::Group(inner) => is_side_effect(inner),
        _ => false,
    }
}

pub(crate) fn variable_name<'tree, 'src>(
    node: Node<'tree>,
    source: &'src str,
    role: &str,
) -> Result<(&'src str, Node<'tree>), Error> {
    let mut node = concrete(node);
    while node.kind() == "parenthesized_expression" {
        node = concrete(only_significant_child(node)?);
    }
    if node.kind() == "identifier" {
        return Ok((node_text(node, source), node));
    }
    if matches!(
        node.kind(),
        "invocation_expression"
            | "member_access_expression"
            | "element_access_expression"
            | "cast_expression"
            | "conditional_expression"
    ) {
        return Err(unsupported_expression(node.kind(), node));
    }
    Err(format!("{role} requires a parameter or local at {}", location(node)).into())
}

pub(crate) fn write_binding<'src>(
    flow: &mut Flow<'src>,
    csharp_name: &'src str,
    rust_name: &str,
    needs_mut: &mut HashSet<String>,
) {
    if flow.reachable && (flow.assigned.contains(csharp_name) || flow.maybe.contains(csharp_name)) {
        needs_mut.insert(rust_name.to_string());
    }
    flow.maybe.remove(csharp_name);
    flow.assigned.insert(csharp_name);
}

pub(crate) fn require_assigned(flow: &Flow<'_>, name: &str, node: Node) -> Result<(), Error> {
    if !flow.reachable || flow.assigned.contains(name) {
        return Ok(());
    }
    if flow.maybe.contains(name) {
        Err(format!(
            "local '{name}' is not assigned on every path before it is read at {}",
            location(node)
        )
        .into())
    } else {
        Err(format!(
            "local '{name}' is read before it is assigned at {}",
            location(node)
        )
        .into())
    }
}
pub(crate) fn emit_let(locals: &[Local], out: &mut String, depth: usize) {
    for local in locals {
        indent(out, depth);
        let binding = if local.mutable { "let mut" } else { "let" };
        write!(out, "{binding} {}: {}", local.name, local.ty.rust()).unwrap();
        if let Some(initializer) = &local.initializer {
            out.push_str(" = ");
            emit_expr(initializer, out);
        }
        out.push_str(";\n");
    }
}

pub(crate) fn emit_expression_statement(expr: &Expr, out: &mut String) {
    let core = effect(expr);
    if core.store.is_some() {
        out.push_str("let _ = ");
        emit_expr(core, out);
        out.push(';');
        return;
    }
    match &core.kind {
        ExprKind::Assign(target, value) => {
            emit_assignment(target, value, out);
            out.push(';');
        }
        ExprKind::Update(operator, target) => {
            emit_update_statement(*operator, target, core.ty, out);
            out.push(';');
        }
        _ => {
            emit_expr(expr, out);
            out.push(';');
        }
    }
}

pub(crate) fn emit_assign_value(target: &str, value: &Expr, out: &mut String) {
    out.push_str("{ ");
    emit_assignment(target, value, out);
    write!(out, "; {target} }}").unwrap();
}

fn emit_assignment(target: &str, value: &Expr, out: &mut String) {
    write!(out, "{target} = ").unwrap();
    emit_expr(value, out);
}

pub(crate) fn emit_update_value(
    operator: UpdateOp,
    target: &str,
    ty: PrimitiveType,
    out: &mut String,
) {
    if operator.is_prefix() {
        out.push_str("{ ");
        emit_adjust(target, target, ty, operator.is_decrement(), out);
        write!(out, "; {target} }}").unwrap();
        return;
    }

    let previous = previous_binding(target);
    write!(out, "{{ let {previous} = {target}; ").unwrap();
    emit_adjust(target, &previous, ty, operator.is_decrement(), out);
    write!(out, "; {previous} }}").unwrap();
}

fn emit_update_statement(operator: UpdateOp, target: &str, ty: PrimitiveType, out: &mut String) {
    emit_adjust(target, target, ty, operator.is_decrement(), out);
}

fn emit_adjust(target: &str, source: &str, ty: PrimitiveType, decrement: bool, out: &mut String) {
    match ty {
        PrimitiveType::I32 => {
            let method = if decrement {
                "wrapping_sub"
            } else {
                "wrapping_add"
            };
            write!(out, "{target} = i32::{method}({source}, 1)").unwrap();
        }
        PrimitiveType::F32 | PrimitiveType::F64 => {
            let op = if decrement { "-" } else { "+" };
            let one = match ty {
                PrimitiveType::F32 => "1.0f32",
                PrimitiveType::F64 => "1.0f64",
                PrimitiveType::I32 | PrimitiveType::Bool | PrimitiveType::Unit => {
                    unreachable!("numeric update")
                }
            };
            write!(out, "{target} = {source} {op} {one}").unwrap();
        }
        PrimitiveType::Bool | PrimitiveType::Unit => unreachable!("non-numeric increment"),
    }
}

/// A block-local name that is not the variable being updated.
fn previous_binding(target: &str) -> String {
    let mut name = String::from("previous");
    while name == target {
        name.push('_');
    }
    name
}

fn effect(expr: &Expr) -> &Expr {
    let mut current = expr;
    while let ExprKind::Group(inner) = &current.kind {
        current = inner;
    }
    current
}

impl UpdateOp {
    fn is_prefix(self) -> bool {
        matches!(self, Self::PreIncrement | Self::PreDecrement)
    }

    fn is_decrement(self) -> bool {
        matches!(self, Self::PreDecrement | Self::PostDecrement)
    }
}

use super::{Feature, accept, invalid, reject, row};

pub(crate) const ROWS: &[Feature] = &[
    row(
        "locals",
        "Explicit primitive locals may omit the initializer. `var` requires one initialized declarator and infers `int`, `float`, `double`, or `bool` from its checked expression. A class named `var` prevents inference.",
        &[],
        &[
            accept(
                "public class Box { public static float Sum(float a, float weight) { float weighted = a * weight; return weighted; } }",
            ),
            accept(
                "public class Box { public static int Next(int x) { var old = x++; old += x; return old; } }",
            ),
            accept(
                "public class Box { public static double Choose(double x) { var positive = x > 0.0; var y = positive ? x : -x; return y; } }",
            ),
            accept(
                "public class Box { public static float Half(float x) { var y = x * .5f; return y; } }",
            ),
            invalid("public class Box { public static int Missing() { var x; return 0; } }"),
            invalid(
                "public class Box { public static int Many() { var x = 1, y = 2; return x; } }",
            ),
            invalid("public class Box { public static int Empty() { var x = null; return 0; } }"),
        ],
    ),
    row(
        "definite assignment",
        "A read is allowed only when every reachable path assigns the variable first. Sibling blocks track same-named locals independently. Checks follow branches, returns, and short-circuit operators; constant conditions and repeated-condition correlations do not prove assignment.",
        &[],
        &[
            accept(
                "public class Box { public static int Pick(bool flag) { int count; if (flag) { count = 2; } else { count = 4; } return count; } }",
            ),
            reject(
                "public class Box { public static int Pick() { int count; if (true) { count = 2; } return count; } }",
            ),
            invalid(
                "public class C { public static int F() { { int x = 1; } { int x; return x; } } }",
            ),
            invalid("public class Box { public static int Read() { int count; return count; } }"),
        ],
    ),
    row(
        "assignment",
        "Plain `=` targets a parameter or local. Arithmetic `+=`, `-=`, `*=`, `/=`, and `%=` require an assigned target and matching `int`, `float`, or `double` operands. They read the target before the right operand, use the corresponding binary arithmetic rules, and yield the stored value. Only plain assignment accepts implicit widening. Other compound operators are unsupported.",
        &[],
        &[
            accept(
                "public class Box { public static int Set(int value) { value = value + 1; return value; } }",
            ),
            accept(
                "public class Box { public static int Set(int value) { value += 1; return value; } }",
            ),
            accept(
                "public class Box { public static int Capture(int x) { return x += (x = 5); } }",
            ),
            accept(
                "public class Box { public static float Scale(float x, float y) { return x *= y + 1f; } }",
            ),
            reject("public class Box { public static float Mixed(float x) { return x += 1; } }"),
            invalid("public class Box { public static int Read() { int x; return x += 1; } }"),
        ],
    ),
    row(
        "increment and decrement",
        "Prefix and postfix `++` and `--` on a parameter or local.",
        &[],
        &[
            accept("public class Box { public static int Post(int value) { return value++; } }"),
            accept("public class Box { public static int Pre(int value) { return --value; } }"),
        ],
    ),
];
