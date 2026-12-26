#[test]
fn maps_primitive_parameter_and_return_types() {
    assert_eq!(
        super::transpile(
            r#"
            public class Box {
                public static int Id(int value) { return value + 1; }
            }
            "#
        )
        .unwrap(),
        "pub fn id(value: i32) -> i32 {\n    i32::wrapping_add(value, 1)\n}\n"
    );
    assert_eq!(
        super::transpile(
            r#"
            public class Box {
                public static float Scale(float value) { return value + 2.0f; }
            }
            "#
        )
        .unwrap(),
        "pub fn scale(value: f32) -> f32 {\n    value + 2.0f32\n}\n"
    );
    assert_eq!(
        super::transpile(
            r#"
            public class Box {
                public static double Half(double value) { return value / 2.0; }
            }
            "#
        )
        .unwrap(),
        "pub fn half(value: f64) -> f64 {\n    value / 2.0f64\n}\n"
    );
    assert_eq!(
        super::transpile(
            r#"
            public class Box {
                public static bool Yes(bool value) { return true; }
            }
            "#
        )
        .unwrap(),
        "pub fn yes(value: bool) -> bool {\n    true\n}\n"
    );
}

#[test]
fn widening_preserves_operator_precision_and_evaluation_order() {
    let mut rust = String::new();
    for method in [
        "float Single(int x) => x;",
        "double Wide(int x) { return x; }",
        "double Via(int x) { float y = x; return y; }",
        "double Store(int x) { double y; float z; y = z = x; return y; }",
        "double Ratio(int x) => x / 2;",
        "double Mixed(int x) => x / 2f + 0.25;",
        "double Order(int x) => x++ + 0.5 - x++;",
        "bool Equal(int x, float y) => x == y;",
        "bool Less(float x, double y) => x < y;",
        "float Rem(int x) => x % 2f;",
        "double Reverse(int x) => 3.0 - x;",
        "double Select(bool b, int x) => b ? x : 2;",
    ] {
        let source = format!("public class C {{ public static {method} }}");
        rust.push_str(&super::transpile(&source).unwrap_or_else(|e| panic!("{method}: {e}")));
    }
    super::assert_runs(
        "widening",
        &rust,
        r#"
        assert_eq!(single(16777217), 16777216.0);
        assert_eq!(single(16777219), 16777220.0);
        assert_eq!(wide(16777217), 16777217.0);
        assert_eq!(via(16777217), 16777216.0);
        assert_eq!(store(16777217), 16777216.0);
        assert_eq!(ratio(3), 1.0);
        assert_eq!(mixed(16777217), 8388608.25);
        assert_eq!(order(2), -0.5);
        assert!(equal(16777217, 16777216.0));
        assert!(less(16777216.0, 16777217.0));
        assert_eq!(rem(-7), -1.0);
        assert_eq!(reverse(5), -2.0);
        assert_eq!(select(true, i32::MIN), -2147483648.0);
    "#,
    );
}

#[test]
fn widening_does_not_allow_narrowing_or_other_conversions() {
    for method in [
        "int F(float x) => x;",
        "float F(double x) => x;",
        "int F() { int x = 1.0; return x; }",
        "float F() { float x; x = 1.0; return x; }",
        "bool F(int x) => x;",
        "double F(bool x) => x;",
        "bool F(bool x) => x == 1;",
        "double F(int x) => x & 1f;",
        "double F(int x) => x << 1.0;",
        "double F(bool b) => b ? 1 : 2.0;",
        "double F(double x) { x += 1; return x; }",
        "double F() => 2m;",
        "double F(int x) => checked(x + 1);",
        "double F(int x) => unchecked(x + 1);",
        "double F() => 2147483647 + 1;",
        "int F() => 1 / (16777217 == 16777216f ? 0 : 1);",
    ] {
        let source = format!("public class C {{ public static {method} }}");
        assert!(super::transpile(&source).is_err(), "{method}");
    }
}

#[test]
fn explicit_cast_matrix_is_numeric_identity_and_widening_only() {
    let mut rust = String::new();
    for from in ["int", "float", "double", "bool"] {
        for to in ["int", "float", "double", "bool"] {
            let source = format!(
                "public class C {{ public static {to} {from}_{to}({from} x) => ({to})x; }}"
            );
            let result = super::transpile(&source);
            match (from, to) {
                ("bool", _) | (_, "bool") => assert!(result.unwrap_err().contains("bool")),
                ("float" | "double", "int") | ("double", "float") => {
                    let err = result.unwrap_err();
                    assert!(
                        err.contains("narrowing") && err.contains("line 1, column"),
                        "{err}"
                    );
                }
                _ => rust.push_str(&result.unwrap_or_else(|e| panic!("{source}: {e}"))),
            }
        }
    }
    super::assert_runs(
        "cast_matrix",
        &rust,
        r#"
        assert_eq!(int_int(i32::MIN), i32::MIN);
        assert_eq!(int_float(16777217), 16777216.0);
        assert_eq!(int_double(i32::MAX), 2147483647.0);
        assert_eq!(float_float(-0.0).to_bits(), (-0f32).to_bits());
        assert_eq!(float_double(f32::MAX), f64::from(f32::MAX));
        assert_eq!(float_double(f32::NEG_INFINITY), f64::NEG_INFINITY);
        assert!(float_double(f32::NAN).is_nan());
        assert!(double_double(f64::NAN).is_nan());
    "#,
    );
}

#[test]
fn explicit_casts_preserve_rounding_grouping_and_side_effects() {
    let mut rust = String::new();
    for method in [
        "double Chain(int x) => (double)(float)x;",
        "double Before(int x) => (double)x / 2;",
        "double After(int x) => (double)(x / 2);",
        "double Order(int x) => (double)x++ - x;",
        "double Store() { int x; var y = (float)(x = 3); return (double)y + x; }",
    ] {
        let source = format!("public class C {{ public static {method} }}");
        rust.push_str(&super::transpile(&source).unwrap());
    }
    super::assert_runs(
        "cast_order",
        &rust,
        r#"
        assert_eq!(chain(16777217), 16777216.0);
        assert_eq!(before(3), 1.5);
        assert_eq!(after(3), 1.0);
        assert_eq!(order(4), -1.0);
        assert_eq!(store(), 6.0);
    "#,
    );
}

#[test]
fn explicit_casts_reject_narrowing_and_unsupported_contexts() {
    for expr in [
        "(int)1.5",
        "(int)2147483648.0",
        "(int)(0.0/0.0)",
        "(int)(1.0/0.0)",
        "(float)1e100",
        "(decimal)1",
        "(long)1",
        "(float)1m",
        "checked((double)1)",
        "unchecked((int)2.5)",
        "(double)(2147483647 + 1)",
        "1 / (int)0",
        "1 / ((float)16777217 == 16777216f ? 0 : 1)",
    ] {
        let source = format!("public class C {{ public static double F() => {expr}; }}");
        assert!(super::transpile(&source).is_err(), "{expr}");
    }
    for body in [
        "int x; return (double)x;",
        "(int)y++; return y;",
        "((int)y) = 2; return y;",
    ] {
        let source = format!("public class C {{ public static double F(int y) {{ {body} }} }}");
        assert!(super::transpile(&source).is_err(), "{body}");
    }
}
