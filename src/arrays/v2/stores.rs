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
fn stores_are_private_typed_and_flow_checked() {
    let source = |body: &str| {
        format!("class C {{ public static int F(int[] a,float[] f,int i) {{ {body} return i; }} }}")
    };
    for (body, part, category) in [
        ("a[true]=1;", "true", ErrorCategory::Type),
        ("f[0]+=1;", "1", ErrorCategory::Type),
        ("a[0]=false;", "false", ErrorCategory::Type),
        ("i[0]=1;", "i", ErrorCategory::Unsupported),
        ("a[0]=1.5;", "1.5", ErrorCategory::Type),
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
        "a[0]+=1.0;",
        "a[a[0]++]=1;",
        "a=null;",
    ] {
        assert!(check_program(&source(body), true).is_err(), "{body}");
    }
    for op in ["++", "--", "+="] {
        let rhs = if op == "+=" { "true" } else { "" };
        let s = format!(
            "class C {{ public static bool F(bool[] a) {{ a[0]{op}{rhs}; return true; }} }}"
        );
        let err = check_program(&s, true).unwrap_err();
        assert_eq!(err.category(), ErrorCategory::Type);
        let span = err.span().unwrap();
        assert_eq!(&s[span.start.byte..span.end.byte], op);
    }
    for body in ["a[0]++;", "i=(a[0]=1);", "a[0]+=i;", "--a[0];"] {
        let s = source(body);
        assert!(check_program(&s, true).is_ok(), "{body}");
        assert!(analyze_method(&s).is_err());
        assert!(analyze_program(&s).is_err());
    }
    let s = source("a[0]=1;");
    assert!(check_program(&s, true).is_ok());
    assert!(analyze_method(&s).is_err());
    assert!(analyze_program(&s).is_err());
    assert!(crate::analyze_array_method(&s).is_err());
    assert!(crate::analyze_program(&s).is_err());
}

#[test]
fn mutation_results_and_timing() {
    let source = r#"class C {
 public static int Mix(int[] a,int[] b)=>a[0]+=(b[0]=5);
 public static int Set(int[] b)=>b[0]=5;
 public static int Alias(int[] a)=>a[0]+=Set(a);
 public static int Order(int[] a,int i)=>a[i++]=i;
 public static int Capture(int[] a,int i)=>a[i++]+=i;
 public static int Pair(int[] a)=>a[0]++ + ++a[0];
 public static int Down(int[] a)=>a[0]-- - --a[0];
 public static int Guard(int[] a,bool take)=>take ? a[0]++ : 42;
 public static bool Lazy(bool[] a,bool take)=>take && (a[0]=true);
 public static int Calc(int[] a,int n){a[0]*=n; a[0]-=n; a[0]/=n; return a[0]%=n;}
 public static int Fault(int[] a,int i,int[] b)=>a[i]+=Set(b);
 public static int Fail(int[] a,int[] b)=>a[0]/=(b[0]=0);
 public static int Modulo(int[] a,int n)=>a[0]%=n;
 public static int LoopTest(int[] a,int stop){
 int guard=0;
 for(int i=0;i<5 && guard<8;a[0]+=++i){
 guard++; if(i==0)continue; if(i==stop)break; if(i==3)return a[0];
 }
 return a[0];}
 public static float NarrowPrecision(float[] a,int n)=>a[0]=n;
 public static double Expand(double[] a,float n)=>a[0]=n;
 public static double FloatOps(double[] a,double x){a[0]++;return a[0]%=x;}
 public static float Old(float[] a)=>a[0]--;
 public static int Names(int[] cell,int old,int rhs,int value)=>cell[0]+=old+rhs+value;
}"#;
    let program = check_program(source, true).unwrap();
    let rust = String::from("#![deny(warnings)]\n")
        + &program
            .methods
            .iter()
            .map(|m| emit_body(m, true))
            .collect::<String>();
    let assertions = r#"
use std::cell::Cell;
use std::panic::{catch_unwind,AssertUnwindSafe};
let a=[Cell::new(3)];
let b=[Cell::new(9)];
assert_eq!(mix(&a,&a),8);assert_eq!(a[0].get(),8);
a[0].set(3);assert_eq!(mix(&a,&b),8);assert_eq!(b[0].get(),5);
a[0].set(3);assert_eq!(alias(&a),8);assert_eq!(a[0].get(),8);
assert_eq!(order(&a,0),1);assert_eq!(a[0].get(),1);
assert_eq!(capture(&a,0),2);
a[0].set(3);assert_eq!(pair(&a),8);assert_eq!(a[0].get(),5);
assert_eq!(down(&a),2);assert_eq!(a[0].get(),3);
assert_eq!(guard(&[],false),42);assert!(!lazy(&[],false));
a[0].set(i32::MAX);assert_eq!(guard(&a,true),i32::MAX);assert_eq!(a[0].get(),i32::MIN);
a[0].set(8);assert_eq!(calc(&a,3),1);
for i in [-1,1]{
 b[0].set(9);
 let err=catch_unwind(AssertUnwindSafe(||fault(&a,i,&b))).unwrap_err();
 let msg=err.downcast_ref::<String>().unwrap();
 assert!(msg.starts_with(if i<0{"negative or unrepresentable array index:"}else{"index out of bounds:"}));
 assert_eq!(b[0].get(),9);
}
a[0].set(8);
assert!(catch_unwind(AssertUnwindSafe(||fail(&a,&b))).is_err());
assert_eq!(a[0].get(),8);assert_eq!(b[0].get(),0);
a[0].set(i32::MIN);
assert!(catch_unwind(AssertUnwindSafe(||modulo(&a,-1))).is_err());
assert_eq!(a[0].get(),i32::MIN);
a[0].set(0);assert_eq!(loop_test(&a,2),3);
a[0].set(0);assert_eq!(loop_test(&a,9),6);
assert_eq!(names(&a,1,2,3),12);
let f=[Cell::new(0f32)];
assert_eq!(narrow_precision(&f,16777217),16777216.0);
f[0].set(-0.0);assert_eq!(old(&f).to_bits(),(-0f32).to_bits());assert_eq!(f[0].get(),-1.0);
let d=[Cell::new(0f64)];
assert_eq!(expand(&d,-0.0).to_bits(),(-0f64).to_bits());
assert!(float_ops(&d,0.0).is_nan());assert!(d[0].get().is_nan());
"#;
    for checks in [true, false] {
        crate::rustc::check_rust_with_overflow("cell_mutations", &rust, Some(assertions), checks);
    }
}
