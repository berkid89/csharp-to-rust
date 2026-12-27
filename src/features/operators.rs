use crate::Error;
use std::collections::HashSet;
use std::fmt::Write;

use tree_sitter::Node;

use crate::PrimitiveType;
use crate::check::{
    Checked, Flow, Scope, check_expression, join, location, node_text, only_significant_child,
};
use crate::emit::emit_expr;
use crate::features::literals::{check_integer, checked_integer_constant};
use crate::features::types::coerce;
use crate::features::variables::check_update;
use crate::ir::{BinaryOp, Expr, ExprKind, UnaryOp};

pub(crate) fn check_binary<'src>(
    node: Node,
    source: &'src str,
    scope: &Scope<'src>,
    flow: Flow<'src>,
    needs_mut: &mut HashSet<String>,
) -> Result<Checked<'src>, Error> {
    use BinaryOp::*;

    let token = node
        .child_by_field_name("operator")
        .map(|operator| node_text(operator, source))
        .ok_or_else(|| {
            format!(
                "binary expression is missing an operator at {}",
                location(node)
            )
        })?;
    let operator = match token {
        "+" => Add,
        "-" => Subtract,
        "*" => Multiply,
        "/" => Divide,
        "%" => Remainder,
        "&" => BitAnd,
        "|" => BitOr,
        "^" => BitXor,
        "<<" => ShiftLeft,
        ">>" => ShiftRight,
        "<" => Less,
        "<=" => LessEqual,
        ">" => Greater,
        ">=" => GreaterEqual,
        "==" => Equal,
        "!=" => NotEqual,
        "&&" => And,
        "||" => Or,
        _ => {
            return Err(Error::unsupported(
                node,
                format!("unsupported operator '{token}' at {}", location(node)),
            ));
        }
    };
    let left_node = node.child_by_field_name("left").ok_or_else(|| {
        format!(
            "binary expression is missing its left operand at {}",
            location(node)
        )
    })?;
    let right_node = node.child_by_field_name("right").ok_or_else(|| {
        format!(
            "binary expression is missing its right operand at {}",
            location(node)
        )
    })?;
    let mut left = check_expression(left_node, source, scope, flow, needs_mut)?;
    // `&&` evaluates the right operand only when the left is true, and `||`
    // only when the left is false. Other operators evaluate both.
    let right_flow = match operator {
        And => left.when_true.clone(),
        Or => left.when_false.clone(),
        _ => left.after(),
    };
    let mut right = check_expression(right_node, source, scope, right_flow, needs_mut)?;
    // Promote only these operands, never the operations that produced them.
    if left.expr.ty != right.expr.ty
        && left.expr.ty.is_numeric()
        && right.expr.ty.is_numeric()
        && (operator.is_comparison()
            || matches!(operator, Add | Subtract | Multiply | Divide | Remainder))
    {
        let common = if left.expr.ty == PrimitiveType::F64 || right.expr.ty == PrimitiveType::F64 {
            PrimitiveType::F64
        } else {
            PrimitiveType::F32
        };
        left.expr = coerce(left.expr, common, left_node)?;
        right.expr = coerce(right.expr, common, right_node)?;
    }
    let ty = binary_type(operator, token, left.expr.ty, right.expr.ty, node)?;

    let (when_true, when_false) = match operator {
        And => (
            right.when_true.clone(),
            join(&left.when_false, &right.when_false),
        ),
        Or => (
            join(&left.when_true, &right.when_true),
            right.when_false.clone(),
        ),
        _ => {
            let after = right.after();
            (after.clone(), after)
        }
    };

    if ty == PrimitiveType::I32
        && let (Some(left_value), Some(right_value)) =
            (left.expr.constant_integer(), right.expr.constant_integer())
    {
        let value = match operator {
            Add => left_value.checked_add(right_value),
            Subtract => left_value.checked_sub(right_value),
            Multiply => left_value.checked_mul(right_value),
            Divide | Remainder if right_value == 0 => {
                return Err(format!(
                    "division by zero in constant expression at {}",
                    location(node)
                )
                .into());
            }
            Divide => left_value.checked_div(right_value),
            // Roslyn folds int.MinValue % -1 to zero even though runtime rem throws.
            Remainder => Some(left_value.wrapping_rem(right_value)),
            BitAnd => Some(left_value & right_value),
            BitOr => Some(left_value | right_value),
            BitXor => Some(left_value ^ right_value),
            // Wrapping shifts use the low five bits even for negative counts.
            ShiftLeft => Some(left_value.wrapping_shl(right_value as u32)),
            ShiftRight => Some(left_value.wrapping_shr(right_value as u32)),
            _ => unreachable!("unexpected integer operator"),
        };
        let expr = checked_integer_constant(value, node)?;
        return Ok(Checked {
            expr,
            when_true,
            when_false,
        });
    }

    Ok(Checked {
        expr: Expr::new(
            ty,
            ExprKind::Binary(operator, Box::new(left.expr), Box::new(right.expr)),
        ),
        when_true,
        when_false,
    })
}

pub(crate) fn binary_type(
    operator: BinaryOp,
    token: &str,
    left: PrimitiveType,
    right: PrimitiveType,
    node: Node,
) -> Result<PrimitiveType, Error> {
    use BinaryOp::*;

    if left != right {
        return Err(Error::type_error(
            node,
            format!(
                "cannot apply '{token}' to {} and {} at {}; implicit numeric conversions are not supported for this operator",
                left.csharp(),
                right.csharp(),
                location(node)
            ),
        ));
    }

    match operator {
        Add | Subtract | Multiply | Divide | Remainder if left.is_numeric() => Ok(left),
        BitAnd | BitOr | BitXor | ShiftLeft | ShiftRight if left == PrimitiveType::I32 => Ok(left),
        Less | LessEqual | Greater | GreaterEqual if left.is_numeric() => Ok(PrimitiveType::Bool),
        Equal | NotEqual => Ok(PrimitiveType::Bool),
        And | Or if left == PrimitiveType::Bool => Ok(PrimitiveType::Bool),
        _ => Err(Error::type_error(
            node,
            format!(
                "cannot apply '{token}' to {} at {}",
                left.csharp(),
                location(node)
            ),
        )),
    }
}

pub(crate) fn check_prefix<'src>(
    node: Node,
    source: &'src str,
    scope: &Scope<'src>,
    flow: Flow<'src>,
    needs_mut: &mut HashSet<String>,
) -> Result<Checked<'src>, Error> {
    let token = prefix_operator(node, source)?;
    match token {
        "++" => check_update(node, source, scope, flow, needs_mut, true, true),
        "--" => check_update(node, source, scope, flow, needs_mut, true, false),
        "-" | "!" | "~" => check_prefix_operator(node, source, scope, flow, needs_mut, token),
        _ => Err(Error::unsupported(
            node,
            format!("unsupported unary operator '{token}' at {}", location(node)),
        )),
    }
}

pub(crate) fn check_prefix_operator<'src>(
    node: Node,
    source: &'src str,
    scope: &Scope<'src>,
    flow: Flow<'src>,
    needs_mut: &mut HashSet<String>,
    token: &str,
) -> Result<Checked<'src>, Error> {
    let operator = match token {
        "-" => UnaryOp::Negate,
        "!" => UnaryOp::Not,
        "~" => UnaryOp::BitNot,
        _ => unreachable!("unexpected prefix operator"),
    };
    let operand = only_significant_child(node)?;
    // An immediately negated literal can spell int.MinValue without using a wider type.
    if matches!(operator, UnaryOp::Negate) && operand.kind() == "integer_literal" {
        return Ok(Checked::value(check_integer(operand, source, true)?, flow));
    }

    let operand = check_expression(operand, source, scope, flow, needs_mut)?;
    match operator {
        UnaryOp::Negate if operand.expr.ty.is_numeric() => {
            if let Some(value) = operand.expr.constant_integer() {
                let expr = checked_integer_constant(value.checked_neg(), node)?;
                return Ok(Checked {
                    expr,
                    when_true: operand.when_true,
                    when_false: operand.when_false,
                });
            }
        }
        UnaryOp::BitNot if operand.expr.ty == PrimitiveType::I32 => {
            if let Some(value) = operand.expr.constant_integer() {
                return Ok(Checked::value(Expr::integer(!value), operand.after()));
            }
        }
        UnaryOp::Not if operand.expr.ty == PrimitiveType::Bool => {
            return Ok(Checked {
                expr: Expr::new(
                    operand.expr.ty,
                    ExprKind::Unary(operator, Box::new(operand.expr)),
                ),
                when_true: operand.when_false,
                when_false: operand.when_true,
            });
        }
        _ => {
            return Err(Error::type_error(
                node,
                format!(
                    "cannot apply '{token}' to {} at {}",
                    operand.expr.ty.csharp(),
                    location(node)
                ),
            ));
        }
    }
    let after = operand.after();
    Ok(Checked::value(
        Expr::new(
            operand.expr.ty,
            ExprKind::Unary(operator, Box::new(operand.expr)),
        ),
        after,
    ))
}

pub(crate) fn check_postfix<'src>(
    node: Node,
    source: &'src str,
    scope: &Scope<'src>,
    flow: Flow<'src>,
    needs_mut: &mut HashSet<String>,
) -> Result<Checked<'src>, Error> {
    let token = prefix_operator(node, source)?;
    match token {
        "++" => check_update(node, source, scope, flow, needs_mut, false, true),
        "--" => check_update(node, source, scope, flow, needs_mut, false, false),
        "!" => Err(Error::unsupported(
            node,
            format!(
                "null-forgiving expressions are not supported at {}",
                location(node)
            ),
        )),
        _ => Err(Error::unsupported(
            node,
            format!("unsupported unary operator '{token}' at {}", location(node)),
        )),
    }
}
pub(crate) fn prefix_operator<'a>(node: Node<'a>, source: &'a str) -> Result<&'a str, Error> {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.is_named() || child.is_extra() {
            continue;
        }
        let text = node_text(child, source);
        if !text.is_empty() {
            return Ok(text);
        }
    }
    Err(format!(
        "unary expression is missing an operator at {}",
        location(node)
    )
    .into())
}

pub(crate) fn emit_unary(operator: UnaryOp, operand: &Expr, ty: PrimitiveType, out: &mut String) {
    if operator == UnaryOp::Negate && ty == PrimitiveType::I32 {
        out.push_str("i32::wrapping_neg(");
        emit_argument(operand, out);
        out.push(')');
        return;
    }
    out.push(match operator {
        UnaryOp::Negate => '-',
        UnaryOp::Not | UnaryOp::BitNot => '!',
    });
    if matches!(operand.kind, ExprKind::Unary(..)) {
        emit_group(operand, out);
    } else {
        emit_expr(operand, out);
    }
}

pub(crate) fn emit_binary(
    operator: BinaryOp,
    left: &Expr,
    right: &Expr,
    ty: PrimitiveType,
    out: &mut String,
) {
    use BinaryOp::*;

    let integer_method = match (ty, operator) {
        (PrimitiveType::I32, Add) => "wrapping_add",
        (PrimitiveType::I32, Subtract) => "wrapping_sub",
        (PrimitiveType::I32, Multiply) => "wrapping_mul",
        (PrimitiveType::I32, Divide) => "checked_div",
        (PrimitiveType::I32, Remainder) => "checked_rem",
        (PrimitiveType::I32, ShiftLeft) => "wrapping_shl",
        (PrimitiveType::I32, ShiftRight) => "wrapping_shr",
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
    if matches!(operator, ShiftLeft | ShiftRight) {
        // Convert the count once, after evaluating the left operand.
        out.push_str("i32::cast_unsigned(");
        emit_argument(right, out);
        out.push(')');
    } else {
        emit_argument(right, out);
    }
    out.push(')');
    if matches!(operator, Remainder) {
        out.push_str(".expect(\"C# integer remainder by zero or overflow\")");
    } else if matches!(operator, Divide) {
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
    // An update emits a block, which Rust can parse as a statement before & or |.
    if (matches!(
        parent,
        BinaryOp::BitAnd | BinaryOp::BitOr | BinaryOp::BitXor
    ) && (operand.store.is_some() || matches!(operand.kind, ExprKind::Update(..))))
        || (parent.is_comparison()
            && matches!(operand.kind, ExprKind::Binary(child, ..) if child.is_comparison()))
    {
        emit_group(operand, out);
    } else {
        emit_expr(operand, out);
    }
}

pub(crate) fn emit_group(expr: &Expr, out: &mut String) {
    out.push('(');
    emit_expr(expr, out);
    out.push(')');
}

impl BinaryOp {
    fn token(self) -> &'static str {
        match self {
            Self::Add => "+",
            Self::Subtract => "-",
            Self::Multiply => "*",
            Self::Divide => "/",
            Self::Remainder => "%",
            Self::BitAnd => "&",
            Self::BitOr => "|",
            Self::BitXor => "^",
            Self::ShiftLeft => "<<",
            Self::ShiftRight => ">>",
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

use super::{Feature, accept, invalid, reject, row};

pub(crate) const ROWS: &[Feature] = &[
    row(
        "parentheses",
        "Parentheses in the C# source are kept in the Rust.",
        &[],
        &[accept(
            "public class Box { public static float Compute(float a, float b, float c) { return (a + b) * c; } }",
        )],
    ),
    row(
        "arithmetic and comparison operators",
        "`+`, `-`, `*`, `/`, `<`, `<=`, `>`, `>=`, `==`, and `!=` promote numeric operands to the wider type before each operation. Equality also supports two booleans. Runtime `int` arithmetic wraps; integer constant arithmetic is checked. Integer division by zero or overflow panics in Rust.",
        &[],
        &[accept(
            "public class Box { public static bool Check(int a, int b) { return a + 1 > b - 1 && a * 1 >= b / 1 && a < b && a <= b && a == b && a != b; } }",
        )],
    ),
    row(
        "integer bitwise operators and shifts",
        "`&`, `|`, `^`, `~`, `<<` and `>>` support only `int` operands. Shift counts use the low five bits, including negative counts. Left shift discards high bits and right shift extends the sign. Boolean `&`, `|`, `^`, unsigned types and `>>>` are unsupported.",
        &[],
        &[
            accept(
                "public class Box { public static int Mix(int a, int b) { return ~a & b ^ a | 1; } }",
            ),
            accept(
                "public class Box { public static int Shift(int x, int n) { return (x << n) >> -1; } }",
            ),
            reject(
                "public class Box { public static bool Both(bool a, bool b) { return a & b; } }",
            ),
            reject("public class Box { public static int Logical(int x) { return x >>> 1; } }"),
        ],
    ),
    row(
        "remainder",
        "`%` promotes numeric operands to the wider type. A nonzero result takes the dividend's sign. Constant integer remainder rejects zero divisors and folds `-2147483648 % -1` to zero. At runtime both integer cases panic in Rust instead of throwing catchable C# exceptions. Floating remainder preserves signed zero, yields NaN for a zero divisor or infinite dividend, and returns a finite dividend unchanged for an infinite divisor.",
        &[],
        &[
            accept("public class Box { public static int Rem(int x, int y) { return x % y; } }"),
            accept("public class Box { public static float Rem(float x) { return x % 2f; } }"),
            accept("public class Box { public static double Rem(double x) { return x % 2.0; } }"),
            accept("public class Box { public static float Rem(int x) { return x % 2f; } }"),
            invalid("public class Box { public static int Rem() { return 1 % 0; } }"),
        ],
    ),
    row(
        "boolean && and ||",
        "The right operand of `&&` and `||` is checked only on the path that evaluates it.",
        &[],
        &[accept(
            "public class Box { public static bool Check(bool a, bool b) { return a && b || a || b; } }",
        )],
    ),
    row(
        "unary ! and -",
        "Boolean negation and arithmetic negation.",
        &[],
        &[accept(
            "public class Box { public static int Check(int value, bool flag) { if (!flag) { return -value; } return value; } }",
        )],
    ),
    row(
        "method calls",
        "The program API resolves unqualified calls to public static methods in the same class. Positional arguments evaluate left to right with implicit widening. Forward references and nested calls are allowed. Void calls require statement context or a void expression body. Qualified, instance, external, recursive and overloaded calls are refused.",
        &[],
        &[
            accept(
                "public class Box { public static int Twice(int n) => Next(Next(n)); public static int Next(int n) => n+1; }",
            ),
            accept(
                "public class Box { public static void Run() { Step(); } public static void Step() {} }",
            ),
            reject("public class Box { public static int Loop() => Loop(); }"),
            reject(
                "public class Box { public static int Call(int value) { return System.Math.Abs(value); } }",
            ),
        ],
    ),
    row(
        "member access",
        "Reading or writing a member through `.` is refused.",
        &["member_access_expression"],
        &[reject(
            "public class Box { public static int Max() { return int.MaxValue; } }",
        )],
    ),
    row(
        "indexing",
        "Scalar and program APIs refuse indexing. See the separate opt-in array reads below.",
        &["element_access_expression"],
        &[reject(
            "public class Box { public static int First(int value) { return (new int[] { value })[0]; } }",
        )],
    ),
    row(
        "casts",
        "Explicit numeric casts allow `int` to `int`, `float`, or `double`, `float` to `float` or `double`, and `double` to `double`. Widening to `float` can round. Floating identity and widening preserve signed zero, infinity and NaN classification. All narrowing is refused, even for constants, so no saturating conversion is emitted for overflow, NaN or infinity. Casts involving `bool`, other types and checked or unchecked contexts are unsupported.",
        &[],
        &[
            accept("public class Box { public static int Id(int x) { return (int)x; } }"),
            accept(
                "public class Box { public static double Chain(int x) { return (double)(float)x; } }",
            ),
            reject("public class Box { public static int Narrow(float x) { return (int)x; } }"),
            reject("public class Box { public static int Narrow(double x) { return (int)x; } }"),
            reject(
                "public class Box { public static float Narrow(double x) { return (float)x; } }",
            ),
            invalid("public class Box { public static int Bad() { return (int)true; } }"),
        ],
    ),
    row(
        "conditional expressions",
        "`?:` requires a `bool` condition and two arms of the same supported primitive type. Only the selected arm runs. The checker tracks the true and false paths into each arm. Afterward, a local must be assigned on every path. A constant condition or a later test of the boolean result cannot prove assignment.",
        &[],
        &[
            accept("public class Box { public static int Id(bool flag) { return flag ? 1 : 0; } }"),
            accept(
                "public class Box { public static int Pick(bool b) { int x; return b && (x = 2) > 0 ? x : 0; } }",
            ),
            reject(
                "public class Box { public static double Mixed(bool b) { return b ? 1 : 2.0; } }",
            ),
            reject(
                "public class Box { public static int Flow(bool a, bool b) { int x; if (a ? b && (x=1)>0 : b && (x=2)>0) return x; return 0; } }",
            ),
            invalid("public class Box { public static int Bad() { return 1 ? 2 : 3; } }"),
        ],
    ),
    row(
        "lambdas",
        "A lambda expression is refused.",
        &[],
        &[reject(
            "public class Box { public static int Id(int value) { return ((System.Func<int, int>)(x => x))(value); } }",
        )],
    ),
    row(
        "LINQ",
        "A query expression is refused.",
        &[],
        &[reject(
            "using System.Linq; public class Box { public static System.Collections.Generic.IEnumerable<int> Id(int[] values) { return from int x in values select x; } }",
        )],
    ),
];
