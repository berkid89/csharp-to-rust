use std::fmt::Write;

use tree_sitter::Node;

use crate::PrimitiveType;
use crate::check::{location, node_text};
use crate::ir::{Expr, ExprKind};

pub(crate) fn checked_integer_constant(value: Option<i32>, node: Node) -> Result<Expr, String> {
    value.map(Expr::integer).ok_or_else(|| {
        format!(
            "integer overflow in constant expression at {}",
            location(node)
        )
    })
}
pub(crate) fn check_integer(node: Node, source: &str, negative: bool) -> Result<Expr, String> {
    let text = node_text(node, source);
    let unsuffixed = text.trim_end_matches(['u', 'U', 'l', 'L']);
    if unsuffixed.len() != text.len() {
        return Err(format!(
            "unsupported integer suffix '{}' in '{text}' at {}",
            &text[unsuffixed.len()..],
            location(node)
        ));
    }

    let (radix, digits) =
        if let Some(digits) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
            (16, digits)
        } else if let Some(digits) = text.strip_prefix("0b").or_else(|| text.strip_prefix("0B")) {
            (2, digits)
        } else {
            (10, text)
        };
    let value = u32::from_str_radix(&digits.replace('_', ""), radix)
        .ok()
        .map(i64::from)
        .and_then(|value| i32::try_from(if negative { -value } else { value }).ok());
    value.map(Expr::integer).ok_or_else(|| {
        format!(
            "integer literal '{text}' is outside the supported int range at {}",
            location(node)
        )
    })
}

pub(crate) fn check_real(node: Node, source: &str) -> Result<Expr, String> {
    let text = node_text(node, source);
    let (number, ty) = match text.chars().last() {
        Some('f' | 'F') => (&text[..text.len() - 1], PrimitiveType::F32),
        Some('d' | 'D') => (&text[..text.len() - 1], PrimitiveType::F64),
        Some('m' | 'M') => {
            return Err(format!(
                "decimal literals are not supported at {}",
                location(node)
            ));
        }
        _ => (text, PrimitiveType::F64),
    };
    // Check at the declared precision. Underflow to zero is valid in C#.
    let digits = number.replace('_', "");
    let finite = match ty {
        PrimitiveType::F32 => digits.parse::<f32>().is_ok_and(f32::is_finite),
        PrimitiveType::F64 => digits.parse::<f64>().is_ok_and(f64::is_finite),
        _ => unreachable!("real literals are float or double"),
    };
    if !finite {
        return Err(format!(
            "invalid or out-of-range real literal '{text}' at {}",
            location(node)
        ));
    }
    Ok(Expr {
        kind: ExprKind::Real(number.to_owned()),
        ty,
    })
}

pub(crate) fn emit_integer(value: i32, out: &mut String) {
    write!(out, "{value}").unwrap();
}

pub(crate) fn emit_real(number: &str, ty: PrimitiveType, out: &mut String) {
    if number.starts_with('.') {
        out.push('0');
    }
    write!(out, "{number}{}", ty.rust()).unwrap();
}

pub(crate) fn emit_bool(value: bool, out: &mut String) {
    write!(out, "{value}").unwrap();
}

use super::{Feature, accept, invalid, reject, row};

pub(crate) const ROWS: &[Feature] = &[
    row(
        "numeric and bool literals",
        "`true`, `false`, and real literals such as `2.0f`. An unsuffixed real is `double`. Exponents and digit separators are supported. Overflow is rejected. Underflow to zero preserves the sign.",
        &[],
        &[
            accept(
                "public class Box { public static bool Check() { return 2.0f > 1.0f && true && false == false; } }",
            ),
            accept("public class Box { public static float Scale() { return .5f * 1e-3F; } }"),
            accept("public class Box { public static double Tiny() { return -1e-999; } }"),
            invalid("public class Box { public static float Huge() { return 1e39F; } }"),
            invalid("public class Box { public static double Huge() { return 1e309; } }"),
        ],
    ),
    row(
        "integer literals",
        "Decimal, hexadecimal, and binary literals, including digit separators. Direct negation can spell `int.MinValue` in any of these bases. Suffixes and values outside `int` are refused.",
        &[],
        &[
            accept(
                "public class Box { public static bool Check(int min, int max) { return 0x2A == 42 && 0b101010 == 42 && -2147483648 == min && 2147483647 == max; } }",
            ),
            accept("public class Box { public static int Min() { return -0x80000000; } }"),
            reject(
                "public class Box { public static bool Check() { return -(0x80000000) == 1; } }",
            ),
            reject("public class Box { public static bool Check() { return 1U == 1; } }"),
            reject("public class Box { public static bool Check() { return 2147483648 == 1; } }"),
        ],
    ),
];
