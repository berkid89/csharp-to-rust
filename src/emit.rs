use super::ir::{Expr, ExprKind, Method, Statement};
use crate::features::control_flow::{emit_braced, emit_conditional, emit_if};
use crate::features::literals::{emit_bool, emit_integer, emit_real};
use crate::features::method::write_signature;
use crate::features::operators::{emit_binary, emit_group, emit_unary};
use crate::features::variables::{
    emit_assign_value, emit_expression_statement, emit_let, emit_update_value,
};

pub(super) fn emit(method: &Method) -> String {
    let mut out = write_signature(method);
    if let [Statement::Return(expr)] = method.body.as_slice() {
        indent(&mut out, 1);
        emit_return_value(expr, &mut out);
        out.push('\n');
    } else {
        emit_statements(&method.body, &mut out, 1);
    }
    out.push_str("}\n");
    out
}

pub(crate) fn emit_statements(statements: &[Statement], out: &mut String, depth: usize) {
    for statement in statements {
        emit_statement(statement, out, depth);
    }
}

pub(crate) fn emit_statement(statement: &Statement, out: &mut String, depth: usize) {
    match statement {
        Statement::Break | Statement::Continue => {
            indent(out, depth);
            out.push_str(if matches!(statement, Statement::Break) {
                "break;\n"
            } else {
                "continue;\n"
            });
        }
        Statement::ReturnVoid => {
            indent(out, depth);
            out.push_str("return;\n");
        }
        Statement::Return(expr) => {
            indent(out, depth);
            out.push_str("return ");
            emit_return_value(expr, out);
            out.push_str(";\n");
        }
        Statement::Let(locals) => emit_let(locals, out, depth),
        Statement::Expression(expr) => {
            indent(out, depth);
            if let Some(binding) = &expr.allocation {
                crate::features::scratch::emit(binding, expr, out);
            } else {
                emit_expression_statement(expr, out);
            }
            out.push('\n');
        }
        Statement::Block(_) => {
            indent(out, depth);
            emit_braced(statement, out, depth);
            out.push('\n');
        }
        Statement::While { condition, body } => {
            indent(out, depth);
            out.push_str("while ");
            emit_expr(condition, out);
            out.push(' ');
            emit_braced(body, out, depth);
            out.push('\n');
        }
        Statement::If {
            condition,
            consequence,
            alternative,
        } => {
            indent(out, depth);
            emit_if(condition, consequence, alternative.as_deref(), out, depth);
            out.push('\n');
        }
    }
}

pub(crate) fn indent(out: &mut String, depth: usize) {
    for _ in 0..depth {
        out.push_str("    ");
    }
}

// A return, call argument or conditional arm already delimits its value. Nested casts still need grouping
// before comparisons such as (x as f32) < y.
pub(crate) fn emit_return_value(expr: &Expr, out: &mut String) {
    match &expr.kind {
        ExprKind::Cast(inner) if inner.ty == expr.ty => emit_return_value(inner, out),
        ExprKind::Widen(inner) | ExprKind::Cast(inner) => emit_cast(inner, expr, out),
        _ => emit_expr(expr, out),
    }
}

fn emit_cast(inner: &Expr, result: &Expr, out: &mut String) {
    match inner.kind {
        ExprKind::Name(_) | ExprKind::Group(_) | ExprKind::Cast(_) | ExprKind::Widen(_) => {
            emit_expr(inner, out)
        }
        _ => emit_group(inner, out),
    }
    out.push_str(" as ");
    out.push_str(result.ty.rust());
}

pub(crate) fn emit_expr(expr: &Expr, out: &mut String) {
    if expr.local_read.is_some() {
        match &expr.kind {
            ExprKind::Name(name) => out.push_str(&format!(
                r#"i32::try_from({name}.len()).expect("array length exceeds Int32")"#
            )),
            ExprKind::Call {
                function,
                arguments,
            } => {
                out.push_str(function);
                out.push_str("[usize::try_from(");
                emit_return_value(&arguments[0], out);
                out.push_str(r#").expect("negative or unrepresentable array index")].get()"#);
            }
            _ => unreachable!(),
        }
        return;
    }
    match &expr.kind {
        ExprKind::Call {
            function,
            arguments,
        } => {
            if let Some(place) = &expr.store {
                emit_store(place, function, arguments, out);
                return;
            }
            // Module qualification prevents shadowing by snake_case bindings.
            if !matches!(expr.access, Some(crate::ir::Access::Index(_))) {
                out.push_str("self::");
            }
            out.push_str(function);
            out.push('(');
            if let Some(call) = &expr.program_call {
                for (i, slot) in call.slots.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    match slot {
                        crate::ir::ArgumentSlot::Scalar(index) => {
                            emit_return_value(&arguments[*index], out)
                        }
                        crate::ir::ArgumentSlot::Slice { rust_name, .. } => out.push_str(rust_name),
                    }
                }
            } else {
                for (i, arg) in arguments.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    emit_expr(arg, out);
                }
            }
            out.push(')');
        }
        ExprKind::Name(name) => out.push_str(name),
        ExprKind::Integer(value) => emit_integer(*value, out),
        ExprKind::Real(number) => emit_real(number, expr.ty, out),
        ExprKind::Bool(value) => emit_bool(*value, out),
        ExprKind::Group(inner) => emit_group(inner, out),
        ExprKind::Cast(inner) if inner.ty == expr.ty => emit_group(inner, out),
        ExprKind::Widen(inner) | ExprKind::Cast(inner) => {
            out.push('(');
            emit_cast(inner, expr, out);
            out.push(')');
        }
        ExprKind::Unary(operator, operand) => emit_unary(*operator, operand, expr.ty, out),
        ExprKind::Binary(operator, left, right) => {
            emit_binary(*operator, left, right, expr.ty, out)
        }
        ExprKind::Conditional {
            condition,
            consequence,
            alternative,
        } => emit_conditional(condition, consequence, alternative, out),
        ExprKind::Assign(target, value) => emit_assign_value(target, value, out),
        ExprKind::Update(operator, target) => emit_update_value(*operator, target, expr.ty, out),
    }
}

fn emit_store(place: &crate::ir::ElementPlace, array: &str, args: &[Expr], out: &mut String) {
    use crate::ir::{BinaryOp, StoreOp, UpdateOp};
    use std::fmt::Write;
    let dest = match place.origin {
        crate::ir::Origin::Parameter(i) => format!("destination_{i}"),
        crate::ir::Origin::Local(_) => "destination".into(),
    };
    let bounds = r#"usize::try_from(index).expect("negative or unrepresentable array index")"#;
    // Tuple initializers keep generated bindings out of all source expressions.
    if matches!(place.op, StoreOp::Assign) {
        write!(out, "{{ let ({dest}, index, value) = ({array}, ").unwrap();
        emit_return_value(&args[0], out);
        out.push_str(", ");
        emit_return_value(&args[1], out);
        write!(out, "); {dest}[{bounds}].set(value); value }}").unwrap();
        return;
    }
    // Resolve the cell and copy its value before running an aliasing RHS.
    write!(
        out,
        "{{ let ((cell, old), rhs) = ({{ let ({dest}, index) = ({array}, "
    )
    .unwrap();
    emit_return_value(&args[0], out);
    write!(
        out,
        "); let cell = &{dest}[{bounds}]; (cell, cell.get()) }}, "
    )
    .unwrap();
    let (op, post) = match place.op {
        StoreOp::Compound(op) => {
            emit_return_value(&args[1], out);
            (op, false)
        }
        StoreOp::Update(update) => {
            write!(out, "1{}", place.element.rust()).unwrap();
            let op = match update {
                UpdateOp::PreIncrement | UpdateOp::PostIncrement => BinaryOp::Add,
                _ => BinaryOp::Subtract,
            };
            (
                op,
                matches!(update, UpdateOp::PostIncrement | UpdateOp::PostDecrement),
            )
        }
        StoreOp::Assign => unreachable!(),
    };
    out.push_str("); let value = ");
    let local = |name: &str| Expr::new(place.element, ExprKind::Name(name.into()));
    emit_binary(op, &local("old"), &local("rhs"), place.element, out);
    out.push_str(if post {
        "; cell.set(value); old }"
    } else {
        "; cell.set(value); value }"
    });
}
