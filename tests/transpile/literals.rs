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

#[test]
fn real_literals_match_roslyn_bits() {
    // Roslyn (.NET SDK 10.0.403), using BitConverter on each constant.
    let mut generated = String::new();
    let mut assertions = String::new();
    for (i, (ty, literal, bits)) in [
        ("float", ".5f", 0x3f00_0000_u64),
        ("float", "1e-3F", 0x3a83_126f),
        ("float", "1_2.3_4e0_1f", 0x42f6_cccd),
        ("float", "42F", 0x4228_0000),
        ("double", "42D", 0x4045_0000_0000_0000),
        ("float", "1e-99f", 0),
        ("double", "1e-999", 0),
        ("float", "-0f", 0x8000_0000),
        ("double", "-0.0D", 0x8000_0000_0000_0000),
        ("double", "-1e-999", 0x8000_0000_0000_0000),
        ("float", "1e-45f", 1),
        ("double", "5e-324", 1),
        ("float", "3.4028235e38f", 0x7f7f_ffff),
        ("double", "1.7976931348623157e308", 0x7fef_ffff_ffff_ffff),
    ]
    .into_iter()
    .enumerate()
    {
        let source =
            format!("public class C {{ public static {ty} Test{i}() {{ return {literal}; }} }}");
        generated.push_str(&super::transpile(&source).unwrap());
        assertions.push_str(&format!(
            "assert_eq!(test{i}().to_bits(), {bits}, \"{literal}\");\n"
        ));
    }
    super::assert_runs("real_literals", &generated, &assertions);
}

#[test]
fn rejects_real_overflow_and_decimal_suffixes() {
    for (ty, literal, message) in [
        ("float", "1e39F", "out-of-range real literal"),
        ("double", "1e309", "out-of-range real literal"),
        ("double", "1m", "decimal literals are not supported"),
        ("double", "1.5M", "decimal literals are not supported"),
    ] {
        let source = format!("public class C {{ public static {ty} F() {{ return {literal}; }} }}");
        let error = super::transpile(&source).unwrap_err();
        assert!(
            error.contains(message) && error.contains("line 1, column"),
            "{literal}: {error}"
        );
    }
}
