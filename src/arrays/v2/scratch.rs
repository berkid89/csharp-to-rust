use super::*;
use crate::ErrorCategory;

fn scoped(source: &str) -> Result<Program, Error> {
    check_with_locals(source, true, true)
}

#[test]
fn scratch_allocates() {
    let source = "class C {public static int F(int n){
        int[] a=new int[n];
        bool[] b=new bool[n];
        float[] c=new float[n];
        double[] d=new double[n];
        return n;
    }}";
    let p = scoped(source).unwrap();
    let method = &p.methods[0];
    let mut rust = String::from("#![deny(warnings)]\n");
    rust.push_str(&emit_cells(&p));
    // Inspect the actual emitted declarations before their owners leave scope.
    // Local element reads are intentionally unavailable in the C# path in F1.
    rust.push_str("fn inspect(n:i32){\n");
    crate::emit::emit_statements(&method.body[..4], &mut rust, 1);
    rust.push_str(
        r#"
    assert_eq!([a.len(),b.len(),c.len(),d.len()],[n as usize;4]);
    for i in 0..a.len(){
        assert_eq!(a[i].get(),0);
        assert!(!b[i].get());
        assert_eq!(c[i].get().to_bits(),0u32);
        assert_eq!(d[i].get().to_bits(),0u64);
    }
}
"#,
    );
    let checks = r#"
    for n in [0,1,4]{ assert_eq!(f(n),n);inspect(n); }
    for n in [-1,i32::MIN] {
        let err=std::panic::catch_unwind(||f(n)).unwrap_err();
        assert!(err.downcast_ref::<String>().unwrap().starts_with("negative or unrepresentable array length:"));
    }
    assert!(std::alloc::Layout::array::<std::cell::Cell<f64>>(usize::MAX).is_err());
    assert!(Vec::<std::cell::Cell<f64>>::new().try_reserve_exact(usize::MAX).is_err());
    "#;
    for overflow in [true, false] {
        crate::rustc::check_rust_with_overflow("scoped_alloc", &rust, Some(checks), overflow);
    }
    assert!(analyze_program(source).is_err());
    assert!(crate::arrays::v3::analyze_program(source).is_err());
    assert!(crate::analyze_program(source).is_err());
    assert!(crate::analyze_method(source).is_err());
}

#[test]
fn lexical_owners_are_distinct() {
    let source = "class C {public static int F(int count_0,int[] data){
        int size=count_0;
        int[] Data=new int[size];
        {int[] buffer=new int[0];}
        {int[] buffer=new int[+1];}
        {int buffer=2;size=buffer;}
        return size;
    }}";
    let p = scoped(source).unwrap();
    let binding = |s: &Statement| match s {
        Statement::Expression(e) => e.allocation.as_deref().unwrap().clone(),
        _ => panic!(),
    };
    let body = &p.methods[0].body;
    assert_eq!(binding(&body[1]).rust_name, "data_2");
    let Statement::Block(first) = &body[2] else {
        panic!()
    };
    let Statement::Block(second) = &body[3] else {
        panic!()
    };
    assert_ne!(binding(&first[0]).id, binding(&second[0]).id);
    let rust = format!("#![deny(warnings)]\n{}", emit_cells(&p));
    crate::rustc::check_rust_with_overflow(
        "scoped_names",
        &rust,
        Some("assert_eq!(f(1,&[]),2);"),
        true,
    );
    assert!(analyze_program(source).is_err());
    assert!(crate::arrays::v3::analyze_program(source).is_err());
}

#[test]
fn rejects_invalid_allocations() {
    let source = |body: &str| {
        format!("class C {{public static int F(int n,bool flag){{{body} return n;}}}}")
    };
    for size in [
        "-1",
        "-2147483648",
        "2147483648",
        "flag",
        "a",
        "n++",
        "n+1",
        "1u",
        "1.0",
        "0xff",
        "++1",
        "-n",
    ] {
        let s = source(&format!("int[] a=new int[{size}];"));
        let err = scoped(&s).unwrap_err();
        let span = err.span().unwrap();
        assert_eq!(&s[span.start.byte..span.end.byte], size);
        if size.starts_with('-') && size != "-n" {
            assert_eq!(err.category(), ErrorCategory::Type);
        }
    }
    for decl in [
        "int n2; int[] a=new int[n2];",
        "int n2; if(flag)n2=1; int[] a=new int[n2];",
        "int[] a=new bool[n];",
        "int[] a;",
        "int[] a=null;",
        "var a=new int[n];",
        "int[] a=new int[n], b=new int[n];",
        "int[] a=new int[1]{3};",
        "int[] a=new int[n,n];",
        "int[][] a=new int[n][];",
        "int[,] a=new int[n,n];",
        "int[] n=new int[1];",
        "int[] a=new int[1];int a=0;",
        "int a=0;{int[] a=new int[1];}",
        "{int[] a=new int[1];}int a=0;",
        "int[] a=new int[0];int[] a=new int[0];",
        "int[] a=new int[0];a=new int[n];",
        "int[] a=new int[1];n=a[0];",
        "{int[] a=new int[1];} n=a.Length;",
    ] {
        assert!(scoped(&source(decl)).is_err(), "{decl}");
    }
}
