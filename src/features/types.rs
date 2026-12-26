use crate::Error;
use tree_sitter::Node;

use crate::PrimitiveType;
use crate::ir::{Expr, ExprKind};

impl PrimitiveType {
    pub(crate) fn rust(self) -> &'static str {
        match self {
            Self::I32 => "i32",
            Self::F32 => "f32",
            Self::F64 => "f64",
            Self::Bool => "bool",
            Self::Unit => "()",
        }
    }
}
use crate::check::{concrete, location, node_text};

pub(crate) fn expect_type(
    actual: PrimitiveType,
    expected: PrimitiveType,
    node: Node,
) -> Result<(), Error> {
    if actual == expected {
        Ok(())
    } else {
        Err(Error::type_error(
            node,
            format!(
                "cannot use {} where {} is required at {}",
                actual.csharp(),
                expected.csharp(),
                location(node)
            ),
        ))
    }
}

fn can_widen(from: PrimitiveType, to: PrimitiveType) -> bool {
    use PrimitiveType::*;
    matches!((from, to), (I32, F32 | F64) | (F32, F64))
}

pub(crate) fn numeric_cast(expr: Expr, target: PrimitiveType, node: Node) -> Result<Expr, Error> {
    if !expr.ty.is_numeric() || !target.is_numeric() {
        return Err(Error::type_error(
            node,
            format!(
                "casts involving bool are not supported at {}",
                location(node)
            ),
        ));
    }
    if expr.ty != target && !can_widen(expr.ty, target) {
        return Err(Error::type_error(
            node,
            format!(
                "narrowing cast from {} to {} is not supported at {}",
                expr.ty.csharp(),
                target.csharp(),
                location(node)
            ),
        ));
    }
    Ok(Expr {
        ty: target,
        kind: ExprKind::Cast(Box::new(expr)),
    })
}

/// Keep widening explicit in the IR so every intermediate rounds at its own type.
pub(crate) fn coerce(expr: Expr, target: PrimitiveType, node: Node) -> Result<Expr, Error> {
    if can_widen(expr.ty, target) {
        return Ok(Expr {
            ty: target,
            kind: ExprKind::Widen(Box::new(expr)),
        });
    }
    expect_type(expr.ty, target, node)?;
    Ok(expr)
}

pub(crate) fn map_type(node: Node, source: &str) -> Result<PrimitiveType, Error> {
    let node = concrete(node);
    match node.kind() {
        "predefined_type" => match node_text(node, source) {
            "int" => Ok(PrimitiveType::I32),
            "float" => Ok(PrimitiveType::F32),
            "double" => Ok(PrimitiveType::F64),
            "bool" => Ok(PrimitiveType::Bool),
            "void" => Err(Error::type_error(
                node,
                format!(
                    "void is only valid as a method return type at {}",
                    location(node)
                ),
            )),
            other => Err(Error::unsupported(
                node,
                format!(
                    "unsupported type '{other}' at {}; expected int, float, double, or bool",
                    location(node)
                ),
            )),
        },
        "array_type" => Err(Error::unsupported(
            node,
            format!("arrays are not supported at {}", location(node)),
        )),
        _ => Err(Error::unsupported(
            node,
            format!(
                "unsupported type '{}' at {}; expected int, float, double, or bool",
                node_text(node, source).trim(),
                location(node)
            ),
        )),
    }
}

use super::{Feature, accept, invalid, reject, row};

pub(crate) const ROWS: &[Feature] = &[
    row(
        "primitive types",
        "`int`, `float`, `double`, and `bool`.",
        &[],
        &[
            accept("public class Box { public static int Id(int value) { return value + 1; } }"),
            accept(
                "public class Box { public static float Scale(float value) { return value + 2.0f; } }",
            ),
            accept(
                "public class Box { public static double Half(double value) { return value / 2.0; } }",
            ),
            accept("public class Box { public static bool Yes(bool value) { return true; } }"),
            invalid("public class Box { public static int Id(bool value) { return value; } }"),
        ],
    ),
    row(
        "void methods",
        "Void methods return Rust unit. Blocks allow fallthrough and bare return, including early exits. Expression bodies require a supported assignment, increment, decrement or program call. Void parameters, locals and value returns are invalid.",
        &[],
        &[
            accept("public class Box { public static void Run() { return; } }"),
            accept(
                "public class Box { public static void Count(int n) { while(n>0) { if(n==2) return; n--; } } }",
            ),
            accept("public class Box { public static void Step(int n) => n++; }"),
            invalid("public class Box { public static void Run() { return 1; } }"),
            invalid("public class Box { public static int Run() { return; } }"),
            invalid("public class Box { public static void Run(void n) {} }"),
            invalid("public class Box { public static void Run() { void x; } }"),
        ],
    ),
    row(
        "implicit numeric conversions",
        "`int` widens to `float` or `double`, and `float` widens to `double`, in returns, explicit local initializers, simple assignment, arithmetic and comparisons. Converting to `float` can round integers beyond 2^24. Narrowing, boolean conversions, decimal, checked and unchecked contexts, mixed compound assignments and mixed conditional arms are unsupported.",
        &[],
        &[
            accept("public class Box { public static float Id(int value) { return value; } }"),
            accept(
                "public class Box { public static double Via(int x) { float y = x; double z; z = y; return z; } }",
            ),
            accept("public class Box { public static double Half(int x) { return x / 2.0; } }"),
            accept(
                "public class Box { public static bool Equal(int x, float y) { return x == y; } }",
            ),
            reject(
                "public class Box { public static double Mixed(bool b) { return b ? 1 : 2.0; } }",
            ),
            invalid("public class Box { public static float Narrow(double x) { return x; } }"),
        ],
    ),
    row(
        "arrays",
        "Program and scalar APIs refuse arrays. See the separate opt-in array length example below.",
        &[],
        &[reject(
            "public class Box { public static int First(int[] value) { return 1; } }",
        )],
    ),
    row(
        "interfaces",
        "An interface declaration is refused.",
        &[],
        &[reject("public interface IBox { int Id(); }")],
    ),
    row(
        "generics",
        "A generic class is refused.",
        &[],
        &[reject(
            "public class Box<T> { public static int Id(int value) { return value; } }",
        )],
    ),
    row(
        "strings",
        "The `string` type is refused.",
        &[],
        &[reject(
            "public class Box { public static string Name(string value) { return value; } }",
        )],
    ),
    row(
        "collections",
        "A constructed collection type such as `List<int>` is refused.",
        &[],
        &[reject(
            "public class Box { public static int First(System.Collections.Generic.List<int> value) { return 1; } }",
        )],
    ),
];
