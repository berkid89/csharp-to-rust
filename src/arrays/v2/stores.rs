use super::*;
use crate::ErrorCategory;

const SOURCE: &str = r#"class Stores {
public static int Run(int[] a) => Put(a,a);
public static int Put(int[] destination_0,int[] b) {
    int index=0;
    int value;
    destination_0[index++]=(value=index);
    return b[0]+value;
}
public static int Mark(int[] b) { b[0]=5; return 7; }
public static int Store(int[] a,int i,int[] b) { a[i]=Mark(b); return a[i]; }
public static int Divide(int[] a,int i,int z) { a[i]=1/z; return 0; }
public static bool Flag(bool[] a,bool v) { a[0]=v; return a[0]; }
public static float Single(float[] a,float v) { a[0]=v; return a[0]; }
public static double Wide(double[] a,double v) { a[0]=v; return a[0]; }
}"#;

#[test]
fn cell_stores_sequence_and_alias() {
    let program = check_program(SOURCE, true).unwrap();
    assert!(analyze_program(SOURCE).is_err());
    let rust = String::from("#![deny(warnings)]\n")
        + &program
            .methods
            .iter()
            .map(|m| emit_body(m, true))
            .collect::<String>();
    let assertions = r#"
use std::cell::Cell;
use std::panic::{catch_unwind,AssertUnwindSafe};
let mut data=[3];
let a=Cell::from_mut(&mut data[..]).as_slice_of_cells();
assert_eq!(run(a),2);
assert_eq!(data,[1]);
let a=[Cell::new(3)];
let b=[Cell::new(9)];
assert_eq!(put(&a,&b),10);
assert_eq!(a[0].get(),1);
assert_eq!(store(&a,0,&a),7);
assert_eq!(a[0].get(),7);
for i in [-1,1] {
 b[0].set(3);
 let err=catch_unwind(AssertUnwindSafe(||store(&a,i,&b))).unwrap_err();
 let msg=err.downcast_ref::<String>().unwrap();
 if i<0 {assert!(msg.starts_with("negative or unrepresentable array index:"));} else {assert_eq!(msg,"index out of bounds: the len is 1 but the index is 1");}
 assert_eq!(b[0].get(),5);
 assert_eq!(a[0].get(),7);
 let err=catch_unwind(AssertUnwindSafe(||divide(&a,i,0))).unwrap_err();
 assert_eq!(err.downcast_ref::<String>().map(String::as_str).or_else(||err.downcast_ref::<&str>().copied()),Some("C# integer division by zero or overflow"));
}
assert!(flag(&[Cell::new(false)],true));
b[0].set(0);
assert!(catch_unwind(AssertUnwindSafe(||store(&[],0,&b))).is_err());
assert_eq!(b[0].get(),5);
assert_eq!(single(&[Cell::new(1.0)],-0.0).to_bits(),(-0.0f32).to_bits());
assert!(wide(&[Cell::new(0.0)],f64::NAN).is_nan());
"#;
    for checks in [true, false] {
        crate::rustc::check_rust_with_overflow("cell_store", &rust, Some(assertions), checks);
    }
}

#[test]
fn stores_are_private_exact_and_flow_checked() {
    let source = |body: &str| {
        format!("class C {{ public static int F(int[] a,float[] f,int i) {{ {body} return i; }} }}")
    };
    for (body, part, category) in [
        ("a[true]=1;", "true", ErrorCategory::Type),
        ("f[0]=1;", "1", ErrorCategory::Type),
        ("a[0]=false;", "false", ErrorCategory::Type),
        ("i[0]=1;", "i", ErrorCategory::Unsupported),
        ("a[0]+=1;", "+=", ErrorCategory::Unsupported),
    ] {
        let s = source(body);
        let err = check_program(&s, true).unwrap_err();
        assert_eq!(err.category(), category);
        let span = err.span().unwrap();
        assert_eq!(&s[span.start.byte..span.end.byte], part);
    }
    for body in [
        "int x; a[x]=0;",
        "int x; a[0]=x;",
        "int x; if(i>0)a[0]=(x=1); i=x;",
        "a[a[0]]=1;",
        "a[0]++;",
        "i=(a[0]=1);",
        "a=null;",
    ] {
        assert!(check_program(&source(body), true).is_err(), "{body}");
    }
    let s = source("a[0]=1;");
    assert!(check_program(&s, true).is_ok());
    assert!(analyze_method(&s).is_err());
    assert!(analyze_program(&s).is_err());
    assert!(crate::analyze_array_method(&s).is_err());
    assert!(crate::analyze_program(&s).is_err());
}
