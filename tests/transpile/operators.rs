#[test]
fn transpiles_add_example() {
    let source = include_str!("../../examples/add.cs");
    let generated = super::transpile(source).unwrap();
    assert_eq!(generated, super::ADD);
    super::assert_compiles("add", &generated);
}

#[test]
fn preserves_parentheses_around_addition() {
    let source = r#"
        public class Math
        {
            public static float Compute(float a, float b, float c)
            {
                return (a + b) * c;
            }
        }
    "#;
    let expected = "pub fn compute(a: f32, b: f32, c: f32) -> f32 {\n    (a + b) * c\n}\n";
    assert_eq!(super::transpile(source).unwrap(), expected);
}

#[test]
fn groups_comparisons_on_either_side_of_equality() {
    let generated = super::transpile(
        r#"
        public class Example {
            public static bool Check(int a, int b, bool flag) {
                return a < b == flag && flag != a >= b;
            }
        }
        "#,
    )
    .unwrap();
    super::assert_runs(
        "comparison_grouping",
        &generated,
        "assert!(check(1, 2, true)); assert!(check(2, 1, false)); assert!(!check(1, 2, false));",
    );
}

#[test]
fn wraps_runtime_int_arithmetic_with_rust_overflow_checks_on() {
    let generated = super::transpile(
        r#"
        public class Example {
            public static bool Wrap(int max, int min) {
                int sum = max + 1;
                int difference = min - 1;
                int product = max * 2;
                int negation = -min;
                return sum == min && difference == max && product == -2 && negation == min;
            }
        }
        "#,
    )
    .unwrap();
    super::assert_runs(
        "wrapping_arithmetic",
        &generated,
        "assert!(wrap(i32::MAX, i32::MIN));",
    );
}

#[test]
fn preserves_runtime_int_division_and_its_failure_cases() {
    let divide = super::transpile(
        "public class Example { public static int Divide(int x, int y) { return x / y; } }",
    )
    .unwrap();
    let divide_by_zero = super::transpile(
        "public class Example { public static int DivideByZero(int x) { return x / (2 - 2); } }",
    )
    .unwrap();
    super::assert_runs(
        "integer_division",
        &(divide + &divide_by_zero),
        r#"
        assert_eq!(divide(-7, 3), -2);
        assert!(std::panic::catch_unwind(|| divide(i32::MIN, -1)).is_err());
        assert!(std::panic::catch_unwind(|| divide_by_zero(1)).is_err());
        "#,
    );
}

#[test]
fn integer_remainder_distinguishes_folded_and_runtime_overflow() {
    let mut generated = String::new();
    for method in [
        "int Rem(int x, int y) { return x % y; }",
        "int Folded() { return -2147483648 % -1; }",
        "int Nested() { return (-7 % 3) * 10 + 7 % -3; }",
        "int Zero(int x) { return x % (2 - 2); }",
        "int Order(int x) { return x++ % ++x; }",
    ] {
        let source = format!("public class C {{ public static {method} }}");
        generated.push_str(&super::transpile(&source).unwrap());
    }
    let assertions = r#"
        assert_eq!(rem(-7, 3), -1);
        assert_eq!(rem(7, -3), 1);
        assert_eq!(rem(i32::MIN, 3), -2);
        assert_eq!(folded(), 0);
        assert_eq!(nested(), -9);
        assert_eq!(order(3), 3);
        assert!(std::panic::catch_unwind(|| rem(i32::MIN, -1)).is_err());
        assert!(std::panic::catch_unwind(|| rem(1, 0)).is_err());
        assert!(std::panic::catch_unwind(|| zero(1)).is_err());
    "#;
    for checks in [true, false] {
        super::check_rust_with_overflow("int_remainder", &generated, Some(assertions), checks);
    }
}

#[test]
fn floating_remainder_preserves_sign_and_special_values() {
    let single = super::transpile(
        "public class C { public static float Single(float x, float y) { return x % y; } }",
    )
    .unwrap();
    let wide = super::transpile(
        "public class C { public static double Wide(double x, double y) { return x % y; } }",
    )
    .unwrap();
    super::assert_runs(
        "real_remainder",
        &(single + &wide),
        r#"
        assert_eq!(single(-5.5, 2.0), -1.5);
        assert_eq!(wide(5.5, -2.0), 1.5);
        assert_eq!(wide(-4.0, 2.0).to_bits(), (-0.0f64).to_bits());
        assert!(single(1.0, 0.0).is_nan());
        assert!(wide(f64::INFINITY, 2.0).is_nan());
        assert_eq!(single(3.0, f32::INFINITY), 3.0);
    "#,
    );
}

#[test]
fn rejects_invalid_remainder_operands() {
    for (expr, reason) in [
        ("3 % (1 - 1)", "division by zero"),
        ("true % false", "cannot apply '%'"),
        ("1 % 2f", "cannot use float where int is required"),
        ("1f % 2.0", "cannot use double where int is required"),
    ] {
        let source = format!("public class C {{ public static int F() {{ return {expr}; }} }}");
        let error = super::transpile(&source).unwrap_err();
        assert!(error.contains(reason), "{expr}: {error}");
    }
}

#[test]
fn int_bits_mask_counts_and_evaluate_once_in_order() {
    let mut rust = String::new();
    for method in [
        "int Left(int x, int n) => x << n;",
        "int Right(int x, int n) => x >> n;",
        "int Mix(int a, int b) => ~a & b ^ a | 1;",
        "int Order(int x) => x++ << ++x;",
        "int Effects(int x) => x++ & ++x;",
        "int Mask(int x, int n) => x << (n | 1);",
        "int Constant() => (1 << -1) >> 33;",
        "int Literal(int x) => x >> -1;",
    ] {
        let source = format!("public class C {{ public static {method} }}");
        rust.push_str(&super::transpile(&source).unwrap());
    }
    let assertions = r#"
        assert_eq!(left(1, -1), i32::MIN);
        assert_eq!(left(i32::MAX, 33), -2);
        assert_eq!(left(7, i32::MIN), 7);
        assert_eq!(right(-5, 33), -3);
        assert_eq!(right(i32::MIN, 32), i32::MIN);
        assert_eq!(right(i32::MIN, i32::MAX), -1);
        assert_eq!(literal(-5), -1);
        assert_eq!(mix(6, 10), 15);
        assert_eq!(order(3), 96);
        assert_eq!(effects(3), 1);
        assert_eq!(mask(2, 32), 4);
        assert_eq!(constant(), -1073741824);
    "#;
    for checks in [true, false] {
        super::check_rust_with_overflow("int_bits", &rust, Some(assertions), checks);
    }
}

#[test]
fn rejects_unsupported_bitwise_types_and_unsigned_shift() {
    for (ty, expr, reason) in [
        ("bool", "true & false", "cannot apply"),
        ("bool", "true | false", "cannot apply"),
        ("bool", "true ^ false", "cannot apply"),
        ("bool", "~true", "cannot apply"),
        ("float", "1f & 2f", "cannot apply"),
        ("double", "~2.0", "cannot apply"),
        ("int", "1 << true", "cannot apply"),
        ("int", "1 >> 2.0", "cannot apply"),
        ("int", "-1 >>> 1", "unsupported operator"),
        ("int", "1U << 1", "unsupported integer suffix"),
        ("int", "(1 << 31) - 1", "overflow in constant expression"),
    ] {
        let source = format!("public class C {{ public static {ty} F() => {expr}; }}");
        let err = super::transpile(&source).unwrap_err();
        assert!(err.contains(reason), "{expr}: {err}");
    }
}
