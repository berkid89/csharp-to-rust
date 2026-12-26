#[test]
fn normalizes_integer_literals_and_preserves_int_min() {
    let generated = super::transpile(
        r#"
        public class Example {
            public static bool Check(int min, int max) {
                return 0X_2A == 42 && 0B10_1010 == 42
                    && -0x80000000 == min && -2147483648 == min
                    && -0X8000_0000 == min && -0B10000000_00000000_00000000_00000000 == min
                    && -2_147_483_648 == min && 2_147_483_647 == max
                    && 0x7fff_ffff == max && -0b1111111_11111111_11111111_11111111 == -max
                    && (-2147483648 / 2) * 2 == min
                    && (1 + 2) * 14 == 42;
            }
        }
        "#,
    )
    .unwrap();
    super::assert_runs(
        "integer_literals",
        &generated,
        "assert!(check(i32::MIN, i32::MAX));",
    );
}

#[test]
fn rejects_unsupported_integer_literals_and_constant_arithmetic() {
    for (expression, message) in [
        (
            "2147483648 == 2147483648",
            "outside the supported int range",
        ),
        ("0xFFFFFFFF == 1", "outside the supported int range"),
        ("-2147483649 == 1", "outside the supported int range"),
        ("-(2147483648) == 1", "outside the supported int range"),
        ("-0x80000001 == 1", "outside the supported int range"),
        ("-(0x80000000) == 1", "outside the supported int range"),
        (
            "-0b10000000_00000000_00000000_00000001 == 1",
            "outside the supported int range",
        ),
        (
            "18446744073709551616 == 1",
            "outside the supported int range",
        ),
        ("-2147483648L == 1", "unsupported integer suffix"),
        ("-0x80000000U == 1", "unsupported integer suffix"),
        ("1UL == 1", "unsupported integer suffix"),
        ("1UU == 1", "syntax error"),
        (
            "1 + (50000 * 50000) == 1",
            "overflow in constant expression",
        ),
        (
            "3 / (2 - 2) == 1",
            "division by zero in constant expression",
        ),
        ("1U == 1", "unsupported integer suffix"),
        ("2147483647 + 1 - 1 == 1", "overflow in constant expression"),
        ("-(-2147483648) == 1", "overflow in constant expression"),
        ("-2147483648 / -1 == 1", "overflow in constant expression"),
        ("1 / 0 == 1", "division by zero in constant expression"),
    ] {
        let source = format!(
            "public class Example {{ public static bool Check() {{ return {expression}; }} }}"
        );
        let error = super::transpile(&source).unwrap_err();
        assert!(
            error.contains(message) && error.contains("line 1, column"),
            "{expression}: {error}"
        );
    }
}
