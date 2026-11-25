use std::fmt::Write;

use super::PrimitiveType;
use super::ir::{BinaryOp, Expr, ExprKind, Method, Statement, UnaryOp, UpdateOp};

impl PrimitiveType {
    fn rust(self) -> &'static str {
        match self {
            Self::I32 => "i32",
            Self::F32 => "f32",
            Self::F64 => "f64",
            Self::Bool => "bool",
        }
    }
}

pub(super) fn emit(method: &Method) -> String {
    let mut out = format!("pub fn {}(", method.rust_name);
    for (index, parameter) in method.parameters.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        let binding = if parameter.mutable { "mut " } else { "" };
        write!(
            out,
            "{binding}{}: {}",
            parameter.rust_name,
            parameter.primitive_type.rust()
        )
        .unwrap();
    }
    writeln!(out, ") -> {} {{", method.return_type.rust()).unwrap();

    if let [Statement::Return(expr)] = method.body.as_slice() {
        indent(&mut out, 1);
        emit_expr(expr, &mut out);
        out.push('\n');
    } else {
        emit_statements(&method.body, &mut out, 1);
    }
    out.push_str("}\n");
    out
}

fn emit_statements(statements: &[Statement], out: &mut String, depth: usize) {
    for statement in statements {
        emit_statement(statement, out, depth);
    }
}

fn emit_statement(statement: &Statement, out: &mut String, depth: usize) {
    match statement {
        Statement::Return(expr) => {
            indent(out, depth);
            out.push_str("return ");
            emit_expr(expr, out);
            out.push_str(";\n");
        }
        Statement::Let(locals) => {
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
        Statement::Expression(expr) => {
            indent(out, depth);
            emit_expression_statement(expr, out);
            out.push('\n');
        }
        Statement::Block(_) => {
            indent(out, depth);
            emit_braced(statement, out, depth);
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

fn emit_if(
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

fn emit_braced(statement: &Statement, out: &mut String, depth: usize) {
    out.push_str("{\n");
    match statement {
        Statement::Block(statements) => emit_statements(statements, out, depth + 1),
        statement => emit_statement(statement, out, depth + 1),
    }
    indent(out, depth);
    out.push('}');
}

fn indent(out: &mut String, depth: usize) {
    for _ in 0..depth {
        out.push_str("    ");
    }
}

fn emit_expr(expr: &Expr, out: &mut String) {
    match &expr.kind {
        ExprKind::Name(name) => out.push_str(name),
        ExprKind::Integer(value) => write!(out, "{value}").unwrap(),
        ExprKind::Real(number) => {
            if number.starts_with('.') {
                out.push('0');
            }
            write!(out, "{number}{}", expr.ty.rust()).unwrap();
        }
        ExprKind::Bool(value) => write!(out, "{value}").unwrap(),
        ExprKind::Group(inner) => emit_group(inner, out),
        ExprKind::Unary(UnaryOp::Negate, operand) if expr.ty == PrimitiveType::I32 => {
            out.push_str("i32::wrapping_neg(");
            emit_argument(operand, out);
            out.push(')');
        }
        ExprKind::Unary(operator, operand) => {
            out.push(match operator {
                UnaryOp::Negate => '-',
                UnaryOp::Not => '!',
            });
            if matches!(operand.kind, ExprKind::Unary(..)) {
                emit_group(operand, out);
            } else {
                emit_expr(operand, out);
            }
        }
        ExprKind::Binary(operator, left, right) => {
            emit_binary(*operator, left, right, expr.ty, out)
        }
        ExprKind::Assign(target, value) => {
            out.push_str("{ ");
            emit_assignment(target, value, out);
            write!(out, "; {target} }}").unwrap();
        }
        ExprKind::Update(operator, target) => emit_update_value(*operator, target, expr.ty, out),
    }
}

fn emit_expression_statement(expr: &Expr, out: &mut String) {
    let core = effect(expr);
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

fn emit_assignment(target: &str, value: &Expr, out: &mut String) {
    write!(out, "{target} = ").unwrap();
    emit_expr(value, out);
}

fn emit_update_value(operator: UpdateOp, target: &str, ty: PrimitiveType, out: &mut String) {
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
                PrimitiveType::I32 | PrimitiveType::Bool => unreachable!("numeric update"),
            };
            write!(out, "{target} = {source} {op} {one}").unwrap();
        }
        PrimitiveType::Bool => unreachable!("bool has no increment"),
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

fn emit_binary(operator: BinaryOp, left: &Expr, right: &Expr, ty: PrimitiveType, out: &mut String) {
    use BinaryOp::*;

    let integer_method = match (ty, operator) {
        (PrimitiveType::I32, Add) => "wrapping_add",
        (PrimitiveType::I32, Subtract) => "wrapping_sub",
        (PrimitiveType::I32, Multiply) => "wrapping_mul",
        (PrimitiveType::I32, Divide) => "checked_div",
        _ => {
            emit_infix_operand(operator, left, out);
            write!(out, " {} ", operator.token()).unwrap();
            emit_infix_operand(operator, right, out);
            return;
        }
    };
    write!(out, "i32::{integer_method}(").unwrap();
    emit_argument(left, out);
    out.push_str(", ");
    emit_argument(right, out);
    out.push(')');
    if matches!(operator, Divide) {
        // C# runtime division can fail even when the divisor is a literal.
        out.push_str(".expect(\"C# integer division by zero or overflow\")");
    }
}

fn emit_argument(mut expr: &Expr, out: &mut String) {
    // The call delimits the argument, so its outer source parentheses are redundant.
    while let ExprKind::Group(inner) = &expr.kind {
        expr = inner;
    }
    emit_expr(expr, out);
}

fn emit_infix_operand(parent: BinaryOp, operand: &Expr, out: &mut String) {
    if parent.is_comparison()
        && matches!(operand.kind, ExprKind::Binary(child, ..) if child.is_comparison())
    {
        emit_group(operand, out);
    } else {
        emit_expr(operand, out);
    }
}

fn emit_group(expr: &Expr, out: &mut String) {
    out.push('(');
    emit_expr(expr, out);
    out.push(')');
}

impl UpdateOp {
    fn is_prefix(self) -> bool {
        matches!(self, Self::PreIncrement | Self::PreDecrement)
    }

    fn is_decrement(self) -> bool {
        matches!(self, Self::PreDecrement | Self::PostDecrement)
    }
}

impl BinaryOp {
    fn token(self) -> &'static str {
        match self {
            Self::Add => "+",
            Self::Subtract => "-",
            Self::Multiply => "*",
            Self::Divide => "/",
            Self::Less => "<",
            Self::LessEqual => "<=",
            Self::Greater => ">",
            Self::GreaterEqual => ">=",
            Self::Equal => "==",
            Self::NotEqual => "!=",
            Self::And => "&&",
            Self::Or => "||",
        }
    }

    fn is_comparison(self) -> bool {
        matches!(
            self,
            Self::Less
                | Self::LessEqual
                | Self::Greater
                | Self::GreaterEqual
                | Self::Equal
                | Self::NotEqual
        )
    }
}
