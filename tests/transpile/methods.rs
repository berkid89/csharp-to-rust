#[test]
fn library_example_uses_question_mark() -> Result<(), Box<dyn std::error::Error>> {
    let csharp = r#"
        public static class Calculator {
            public static int Add(int a, int b) {
                return a + b;
            }
        }
    "#;

    let rust = csharp_to_rust::transpile(csharp)?;
    assert_eq!(
        rust,
        "pub fn add(a: i32, b: i32) -> i32 {\n    i32::wrapping_add(a, b)\n}\n"
    );
    Ok(())
}

#[test]
fn transpiles_expression_bodied_method() {
    let source = r#"
        public class Math
        {
            [GpuKernel]
            public static int Add(int a, int b) => a + b;
        }
    "#;
    assert_eq!(
        super::transpile(source).unwrap(),
        "pub fn add(a: i32, b: i32) -> i32 {\n    i32::wrapping_add(a, b)\n}\n"
    );

    let mismatch = super::transpile(
        r#"
        public class Box {
            public static int Id(float value) => value;
        }
        "#,
    )
    .unwrap_err();
    assert!(
        mismatch.contains("cannot use float where int is required"),
        "expected a type error, got {mismatch}"
    );
}

#[test]
fn rejects_invalid_syntax() {
    let error = super::transpile(
        r#"
        public class Box {
            public static int Broken(int value) { return value + ; }
        }
        "#,
    )
    .unwrap_err();
    assert!(
        error.contains("syntax error"),
        "expected a syntax error, got {error}"
    );
}

#[test]
fn rejects_unsupported_type_and_multiple_methods() {
    let type_error = super::transpile(
        r#"
        public class Box {
            public static string Name(string value) { return value; }
        }
        "#,
    )
    .unwrap_err();
    assert!(
        type_error.contains("unsupported type 'string'"),
        "expected a type error, got {type_error}"
    );

    let count_error = super::transpile(
        r#"
        public class Box {
            public static int A(int value) { return value; }
            public static int B(int value) { return value; }
        }
        "#,
    )
    .unwrap_err();
    assert!(
        count_error.contains("expected exactly one method, found 2"),
        "expected a multiple-method error, got {count_error}"
    );
}

#[test]
fn rejects_unsupported_constructs() {
    let call = super::transpile(
        r#"
        public class Box {
            public static int Call(int value) { return Abs(value); }
        }
        "#,
    )
    .unwrap_err();
    assert!(
        call.contains("method calls"),
        "expected a method-call error, got {call}"
    );

    let array = super::transpile(
        r#"
        public class Box {
            public static int First(int[] value) { return 1; }
        }
        "#,
    )
    .unwrap_err();
    assert!(
        array.contains("arrays"),
        "expected an array error, got {array}"
    );

    let arguments = super::transpile(
        r#"
        public class Box {
            [GpuKernel(1)]
            public static int Id(int value) { return value; }
        }
        "#,
    )
    .unwrap_err();
    assert!(
        arguments.contains("attribute arguments"),
        "expected an attribute error, got {arguments}"
    );
}

#[test]
fn program_resolves_names_and_preserves_metadata() {
    use csharp_to_rust::{PrimitiveType, analyze_program, emit_program};
    let source = r#"public static class MathOps {
        [Kernel] public static int GetID(int InputValue) { InputValue++; return InputValue; }
        public static double GetId_2(double x) => x;
        public static bool GetId(bool flag) => !flag;
        public static void get_id(int n) { while(n>0) n--; }
        public static float Scale(float x) => x*2f;
    }"#;
    let checked = analyze_program(source).unwrap();
    assert_eq!(checked.class_name(), "MathOps");
    let methods = checked.methods();
    assert_eq!(
        methods
            .iter()
            .map(|m| (m.csharp_name(), m.rust_name()))
            .collect::<Vec<_>>(),
        [
            ("GetID", "get_id"),
            ("GetId_2", "get_id_2"),
            ("GetId", "get_id_3"),
            ("get_id", "get_id_4"),
            ("Scale", "scale")
        ]
    );
    assert_eq!(methods[0].attributes(), ["Kernel"]);
    assert_eq!(methods[0].parameters()[0].csharp_name(), "InputValue");
    assert_eq!(methods[0].parameters()[0].rust_name(), "input_value");
    assert!(methods[0].parameters()[0].is_mutable());
    assert_eq!(methods[3].return_type(), PrimitiveType::Unit);
    let rust = emit_program(&checked);
    assert_eq!(rust, emit_program(&analyze_program(source).unwrap()));
    assert_eq!(
        rust,
        methods
            .iter()
            .map(csharp_to_rust::emit_rust)
            .collect::<Vec<_>>()
            .join("\n")
    );
    super::assert_runs(
        "program",
        &rust,
        r#"
        assert_eq!(get_id(4),5);
        assert_eq!(get_id_2(1.5),1.5);
        assert!(get_id_3(false));
        let _: () = get_id_4(3);
        assert_eq!(scale(2.0),4.0);
    "#,
    );
}

#[test]
fn program_rejects_unsupported_members_signatures_and_calls() {
    use csharp_to_rust::analyze_program;
    for member in [
        "public static int A(int x) => x;",
        "public static int A() => 2;",
        "public static int C() => 2;",
        "public static int B() => A();",
        "public static int B() => C.A();",
        "public static int B() => true;",
        "public static int B(int x,int x) => x;",
        "public static int B(string x) => 0;",
        "public static string B() => null;",
        "public static int B<T>() => 2;",
        "public static static int B() => 2;",
        "private static void B() {}",
        "public void B() {}",
        "public static int X;",
        "public int X { get; set; }",
        "class Nested {}",
    ] {
        let source = format!("class C {{ public static int A() => 1; {member} }}");
        assert!(analyze_program(&source).is_err(), "{member}");
    }
    for source in [
        "class Empty {}",
        "class C {public static void A(){}} class D {public static void B(){}}",
        "namespace N {class C {public static void A(){}}}",
    ] {
        assert!(analyze_program(source).is_err(), "{source}");
    }
}

#[test]
fn program_api_keeps_single_method_contract() {
    use csharp_to_rust::{
        analyze_method, analyze_program, emit_program, transpile, transpile_method,
    };
    let one = "class C {public static int A() => 1;}";
    assert_eq!(
        emit_program(&analyze_program(one).unwrap()),
        transpile(one).unwrap()
    );
    let two = "class C {public static int A() => 1; public static int B() => 2;}";
    assert_eq!(analyze_program(two).unwrap().methods().len(), 2);
    for err in [
        analyze_method(two).unwrap_err(),
        transpile(two).unwrap_err(),
        transpile_method(two).unwrap_err(),
    ] {
        assert_eq!(err.message(), "expected exactly one method, found 2");
    }
}
