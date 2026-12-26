use csharp_to_rust::{
    PrimitiveType, analyze_array_method, emit_array_method,
    ir::{ArrayBody, ParameterKind},
};

pub(super) const COUNT: &str =
    "public class Data { public static int Count(int[] a, int[] b) => b.Length; }";

#[test]
fn array_lengths_check_every_parameter() {
    let source = "public class C { [Kernel] public static int ReadSize(bool[] Data, int data, double[] Data_2, float[] values, int[] other) { return Data_2.Length; } }";
    let m = analyze_array_method(source).unwrap();
    assert_eq!(m.csharp_name(), "ReadSize");
    assert_eq!(m.rust_name(), "read_size");
    assert_eq!(m.attributes(), ["Kernel"]);
    assert_eq!(m.return_type(), PrimitiveType::I32);
    assert!(matches!(m.body(), ArrayBody::Length { parameter: 2 }));
    use ParameterKind::{ReadOnlyArray, Scalar};
    use PrimitiveType::*;
    let params = m.parameters();
    assert_eq!(
        params.iter().map(|p| p.kind()).collect::<Vec<_>>(),
        [
            ReadOnlyArray(Bool),
            Scalar(I32),
            ReadOnlyArray(F64),
            ReadOnlyArray(F32),
            ReadOnlyArray(I32)
        ]
    );
    assert_eq!(params[2].csharp_name(), "Data_2");
    assert_eq!(
        params.iter().map(|p| p.rust_name()).collect::<Vec<_>>(),
        ["data", "data_2", "data_2_2", "values", "other"]
    );
    assert!(params.iter().all(|p| !p.is_mutable()));
    let mut rust = String::from("#![deny(warnings)]\n");
    rust.push_str(&emit_array_method(&m));
    for (name, ty) in [
        ("Flags", "bool"),
        ("Singles", "float"),
        ("Doubles", "double"),
        ("Ints", "int"),
    ] {
        let input = format!("class C {{ public static int {name}({ty}[ ] xs) => xs.Length; }}");
        rust.push_str(&emit_array_method(&analyze_array_method(&input).unwrap()));
    }
    let count = emit_array_method(&analyze_array_method(COUNT).unwrap());
    rust.push_str(&count);
    // Feed the emitted conversion synthetic lengths, including an unused oversized input.
    rust.push_str("pub struct Fake(usize); impl Fake { fn len(&self)->usize {self.0} }\n");
    rust.push_str(
        &count
            .replace("fn count(", "fn probe(")
            .replace("&[i32]", "&Fake"),
    );
    super::assert_runs(
        "array_lengths",
        &rust,
        r#"
        assert_eq!(read_size(&[true],2,&[1.0,2.0],&[],&[]),2);
        assert_eq!((flags(&[]),singles(&[1.0]),doubles(&[3.0]),ints(&[])),(0,1,1,0));
        let a=[1,2,3];
        assert_eq!(count(&a,&a),3);
        assert_eq!(count(&a,&[]),0);
        let max=i32::MAX as usize;
        assert_eq!(probe(&Fake(0),&Fake(max)),i32::MAX);
        assert!(std::panic::catch_unwind(||probe(&Fake(max+1),&Fake(0))).is_err());
        assert!(std::panic::catch_unwind(||probe(&Fake(0),&Fake(max+1))).is_err());
    "#,
    );
}

#[test]
fn array_lengths_reject_other_shapes() {
    for decl in [
        "void[] a",
        "int[][] a",
        "int[,] a",
        "int[2] a",
        "int[]? a",
        "int?[] a",
        "string[] a",
        "int a",
        "ref int[] a",
        "in int[] a",
        "out int[] a",
        "params int[] a",
        "int[] a = null",
        "int[] a = default",
        "int[] a, int a",
        "int[] a, int x = 0",
        "int[] a, void x",
    ] {
        let source = format!("class C {{ public static int F({decl}) => a.Length; }}");
        assert!(analyze_array_method(&source).is_err(), "{decl}");
    }
    for method in [
        "public static int[] F(int[] a)=>a;",
        "public static double F(int[] a)=>a.Length;",
        "public int F(int[] a)=>a.Length;",
        "public static int F<T>(int[] a)=>a.Length;",
        "public static int F(int[] a){a[0]=1;return a.Length;}",
        "public static int F(int[] a){a=null;return a.Length;}",
        "public static int F(int[] a)=>a.Length; public static int G()=>0;",
        "public static int F(int[] a){throw a.Length;}",
    ] {
        let source = format!("class C {{ {method} }}");
        assert!(analyze_array_method(&source).is_err(), "{method}");
    }
    for expr in [
        "a[0]",
        "a->Length",
        "a.LongLength",
        "a.Length+1",
        "(a).Length",
        "a.Length()",
        "b.Length",
        "x.Length",
        "null",
        "default",
        "new int[1].Length",
        "F(a)",
        "a?.Length",
        "a.Length<int>",
    ] {
        let source = format!("class C {{ public static int F(int[] a, int x) => {expr}; }}");
        assert!(analyze_array_method(&source).is_err(), "{expr}");
    }
}

#[test]
fn array_lengths_are_opt_in() {
    use csharp_to_rust::*;
    assert!(analyze_program(COUNT).is_err());
    assert!(analyze_method(COUNT).is_err());
    assert!(transpile_method(COUNT).is_err());
    assert!(
        transpile(COUNT)
            .unwrap_err()
            .message()
            .contains("arrays are not supported")
    );
    let p = Parameter {
        name: "x".to_owned(),
        primitive_type: PrimitiveType::I32,
    };
    let ty: PrimitiveType = analyze_method("class C {public static int F(int x)=>x;}")
        .unwrap()
        .parameters()[0]
        .primitive_type();
    assert_eq!(p.primitive_type, ty);
    match ty {
        PrimitiveType::I32
        | PrimitiveType::F32
        | PrimitiveType::F64
        | PrimitiveType::Bool
        | PrimitiveType::Unit => {}
    }
}
