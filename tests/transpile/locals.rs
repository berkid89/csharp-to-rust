const WEIGHTED_SUM: &str = "\
pub fn weighted_sum(a: f32, b: f32, weight: f32) -> f32 {
    let weighted: f32 = a * weight;
    return weighted + b;
}
";

#[test]
fn transpiles_local_variable() {
    let source = include_str!("../../examples/weighted_sum.cs");
    let method = csharp_to_rust::transpile_method(source).unwrap();
    assert_eq!(method.rust_name, "weighted_sum");
    assert_eq!(method.attributes, vec!["GpuKernel".to_string()]);
    assert_eq!(method.parameters.len(), 3);
    assert!(
        method
            .parameters
            .iter()
            .all(|parameter| parameter.primitive_type == csharp_to_rust::PrimitiveType::F32)
    );
    assert_eq!(method.rust_source, WEIGHTED_SUM);
    super::assert_compiles("weighted_sum", &method.rust_source);
}

#[test]
fn transpiles_reassignment_uninitialized_locals_and_updates() {
    let set = super::transpile(
        "public class Box { public static int Set(int value) { value = value + 1; return value; } }",
    )
    .unwrap();
    assert_eq!(
        set,
        "pub fn set(mut value: i32) -> i32 {\n    value = i32::wrapping_add(value, 1);\n    return value;\n}\n"
    );
    super::assert_runs("set_value", &set, "assert_eq!(set(4), 5);");

    let make = super::transpile(
        "public class Box { public static int Make() { int count; count = 1; return count; } }",
    )
    .unwrap();
    assert_eq!(
        make,
        "pub fn make() -> i32 {\n    let count: i32;\n    count = 1;\n    return count;\n}\n"
    );

    let branches = super::transpile(
        r#"
        public class Box {
            public static int Pick(bool flag) {
                int count;
                if (flag) {
                    count = 2;
                } else {
                    count = 4;
                }
                return count;
            }
        }
        "#,
    )
    .unwrap();
    assert!(
        branches.contains("let count: i32;"),
        "a single assignment on each path does not need mut: {branches}"
    );
    super::assert_runs(
        "pick_count",
        &branches,
        "assert_eq!(pick(true), 2); assert_eq!(pick(false), 4);",
    );

    let early = super::transpile(
        r#"
        public class Box {
            public static int Early(bool flag) {
                int count;
                if (flag) {
                    count = 3;
                } else {
                    return 8;
                }
                return count;
            }
        }
        "#,
    )
    .unwrap();
    super::assert_runs(
        "early_assign",
        &early,
        "assert_eq!(early(true), 3); assert_eq!(early(false), 8);",
    );

    let take = super::transpile(
        r#"
        public class Box {
            public static int Take(bool flag) {
                int value;
                if (flag && (value = 7) > 0) {
                    return value;
                }
                return 0;
            }
        }
        "#,
    )
    .unwrap();
    let or_else = super::transpile(
        r#"
        public class Box {
            public static int OrElse(bool flag) {
                int value;
                if (flag || (value = 4) == 0) {
                    return 1;
                }
                return value;
            }
        }
        "#,
    )
    .unwrap();
    let not_and = super::transpile(
        r#"
        public class Box {
            public static int NotAnd(bool flag) {
                int value;
                if (!(flag && (value = 5) > 0)) {
                    return 0;
                }
                return value;
            }
        }
        "#,
    )
    .unwrap();
    let logic = format!("{take}{or_else}{not_and}");
    super::assert_runs(
        "assign_in_condition",
        &logic,
        r#"
        assert_eq!(take(true), 7);
        assert_eq!(take(false), 0);
        assert_eq!(or_else(true), 1);
        assert_eq!(or_else(false), 4);
        assert_eq!(not_and(true), 5);
        assert_eq!(not_and(false), 0);
        "#,
    );

    let updates = [
        "public static int Post(int value) { return value++ + value++; }",
        "public static int Pre(int value) { return ++value + ++value; }",
        "public static float Step(float value) { value++; return ++value; }",
        "public static double Down(double value) { value--; return value; }",
        "public static int Previous(int previous) { return previous++; }",
        "public static bool Wrap(int max, int min) { int high = max; high++; int low = min; low--; return high == min && low == max; }",
    ]
    .into_iter()
    .map(|method| {
        super::transpile(&format!("public class Box {{ {method} }}")).unwrap()
    })
    .collect::<String>();
    assert!(
        updates.contains("let previous_ = previous;"),
        "postfix of a variable named previous needs another temporary: {updates}"
    );
    super::assert_runs(
        "updates",
        &updates,
        r#"
        assert_eq!(post(1), 3);
        assert_eq!(pre(1), 5);
        assert_eq!(step(1.5), 3.5);
        assert_eq!(down(4.25), 3.25);
        assert_eq!(previous(9), 9);
        assert!(wrap(i32::MAX, i32::MIN));
        "#,
    );

    let chain = super::transpile(
        r#"
        public class Box {
            public static int Chain() {
                int x;
                int y;
                x = y = 4;
                return x + y;
            }
        }
        "#,
    )
    .unwrap();
    assert_eq!(
        chain,
        "\
pub fn chain() -> i32 {
    let x: i32;
    let y: i32;
    x = { y = 4; y };
    return i32::wrapping_add(x, y);
}
"
    );
    super::assert_runs("chain_assign", &chain, "assert_eq!(chain(), 8);");
}

#[test]
fn rejects_unassigned_reads_and_unsupported_updates() {
    for (body, message) in [
        (
            "int count; return count;",
            "local 'count' is read before it is assigned",
        ),
        (
            "int count; if (flag) { count = 1; } return count;",
            "local 'count' is not assigned on every path",
        ),
        (
            "int count; if (true) { count = 1; } return count;",
            "local 'count' is not assigned on every path",
        ),
        (
            "int count; count++; return count;",
            "local 'count' is read before it is assigned",
        ),
        (
            "int count; count += 1; return count;",
            "local 'count' is read before it is assigned",
        ),
        (
            "bool ready = true; ++ready; return value;",
            "cannot apply '++' to bool",
        ),
        (
            "value = 1.5f; return value;",
            "cannot use float where int is required",
        ),
        ("value.Length = 1; return value;", "member access"),
        (
            "1++; return 1;",
            "increment or decrement requires a parameter or local",
        ),
    ] {
        let source = format!(
            "public class Box {{ public static int Check(int value, bool flag) {{ {body} }} }}"
        );
        let error = super::transpile(&source).unwrap_err();
        assert!(error.contains(message), "{body}: {error}");
    }
}

#[test]
fn sibling_locals_do_not_inherit_assignment() {
    let error = super::transpile(
        "public class C { public static int F() { { int x = 1; } { int x; return x; } } }",
    )
    .unwrap_err();
    assert!(
        error.contains("local 'x' is read before it is assigned"),
        "{error}"
    );
}

#[test]
fn nested_writes_preserve_outer_bindings_and_isolate_siblings() {
    let rust = super::transpile(
        r#"
        public class C {
            public static int F(bool flag, int n) {
                int sum = 0;
                { int x = 1; x = 2; sum = x; n = n + 1; }
                { int x; if (flag) { x = 3; } else { x = 4; } sum = sum + x; }
                return sum + n;
            }
        }
    "#,
    )
    .unwrap();
    assert_eq!(rust.matches("let mut x:").count(), 1, "{rust}");
    assert!(rust.contains("let x: i32;"), "{rust}");
    super::assert_runs(
        "nested_writes",
        &rust,
        "assert_eq!(f(true, 0), 6); assert_eq!(f(false, 0), 7);",
    );
}

#[test]
fn partial_assignment_does_not_make_a_sibling_mutable() {
    let rust = super::transpile(
        "public class C { public static int F(bool flag) { { int x; if (flag) { x = 1; } } { int x; x = 2; return x; } } }",
    ).unwrap();
    assert!(!rust.contains("let mut x:"), "{rust}");
}

#[test]
fn compound_assignments_capture_the_left_value_and_return_the_store() {
    let mut rust = String::new();
    for method in [
        "int Capture(int x) { int y = x += (x = 5); return y * 10 + x; }",
        "int Chain(int x) { int y = 3; x += y *= 2; return x * 10 + y; }",
        "int Post(int x) { return x -= x++; }",
        "int Wrap(int x) { x += 1; return x; }",
        "int Mul(int x) { return x *= 2; }",
        "int Div(int x, int y) { return x /= y; }",
        "int Rem(int x, int y) { x %= y; return x; }",
        "float Scale(float x, float a, float b) { return x *= a + b; }",
        "double Wide(double x) { x -= (x = 2.0); return x %= 3.0; }",
    ] {
        let source = format!("public class C {{ public static {method} }}");
        rust.push_str(&super::transpile(&source).unwrap());
    }
    let assertions = r#"
        assert_eq!(capture(2), 77);
        assert_eq!(chain(4), 106);
        assert_eq!(post(4), 0);
        assert_eq!(wrap(i32::MAX), i32::MIN);
        assert_eq!(mul(i32::MAX), -2);
        assert_eq!(div(-7, 3), -2);
        assert_eq!(rem(-7, 3), -1);
        for op in [div, rem] {
            assert!(std::panic::catch_unwind(|| op(1, 0)).is_err());
            assert!(std::panic::catch_unwind(|| op(i32::MIN, -1)).is_err());
        }
        assert_eq!(scale(2.0, 3.0, 4.0), 14.0);
        assert_eq!(wide(-2.5), -1.5);
    "#;
    for checks in [true, false] {
        super::check_rust_with_overflow("compound", &rust, Some(assertions), checks);
    }
}

#[test]
fn rejects_invalid_compound_assignments() {
    for (statement, reason) in [
        ("int y; y += (y = 1);", "read before it is assigned"),
        (
            "int y; if (flag) { y = 1; } y *= 2;",
            "not assigned on every path",
        ),
        ("missing += 2;", "unknown name"),
        ("x.Length += 1;", "member access"),
        ("flag += true;", "cannot apply"),
        ("x += 1.5f;", "implicit numeric conversions"),
        ("float y = 1f; y /= 2.0;", "implicit numeric conversions"),
        ("x &= 1;", "unsupported assignment"),
    ] {
        let source = format!(
            "public class C {{ public static int F(int x, bool flag) {{ {statement} return x; }} }}"
        );
        let error = super::transpile(&source).unwrap_err();
        assert!(error.contains(reason), "{statement}: {error}");
    }
}

#[test]
fn inferred_locals_preserve_types_scope_and_initializer_effects() {
    let mut rust = String::new();
    for method in [
        "int Capture(int x) { var old = x++; old += x; return old * 10 + x; }",
        "float Scale(float x) { var y = x * .5f; y += 1f; return y; }",
        "double Wide(bool b) { var y = b ? -0.0 : 2d; return y; }",
        "bool Toggle(int x) { var flag = x > 0; flag = !flag; return flag; }",
        "int Scoped() { int n; { var x = (n = 2); x++; n += x; } { var x = n; return x; } }",
    ] {
        let source = format!("public class C {{ public static {method} }}");
        rust.push_str(&super::transpile(&source).unwrap_or_else(|e| panic!("{method}: {e}")));
    }
    assert!(
        rust.contains("let mut x: i32") && rust.contains("let x: i32"),
        "{rust}"
    );
    super::assert_runs(
        "inferred",
        &rust,
        r#"
        assert_eq!(capture(3), 74);
        assert_eq!(scale(6.0), 4.0);
        assert_eq!(wide(true).to_bits(), (-0.0f64).to_bits());
        assert_eq!(wide(false), 2.0);
        assert!(!toggle(2) && toggle(0));
        assert_eq!(scoped(), 5);
    "#,
    );
}

#[test]
fn rejects_invalid_inferred_locals() {
    for (body, reason) in [
        ("var x;", "initializer"),
        ("var x = 1, y = 2;", "one declarator"),
        ("var x = null;", "null"),
        ("var x = 1m;", "decimal"),
        ("var x = new int[2];", "array"),
        ("var x = ;", "syntax error"),
        ("var x = x;", "unknown name"),
        ("int y; var x = y;", "read before it is assigned"),
        ("var x = 1; x = 2.0;", "cannot use double"),
        ("{ var x = 1; } var y = x;", "unknown name"),
        ("@var x = 1;", "unsupported type"),
    ] {
        let source = format!("public class C {{ public static int F() {{ {body} return 0; }} }}");
        let err = super::transpile(&source).unwrap_err();
        assert!(err.contains(reason), "{body}: {err}");
    }
    for class in ["var", "@var"] {
        let source =
            format!("public class {class} {{ public static int F() {{ var x = 1; return x; }} }}");
        assert!(super::transpile(&source).is_err(), "{source}");
    }
}
