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
