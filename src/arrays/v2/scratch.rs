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
        "{int[] a=new int[1];} n=a.Length;",
    ] {
        assert!(scoped(&source(decl)).is_err(), "{decl}");
    }
}

#[test]
fn scoped_reads_writes_and_calls() {
    use crate::ir::{ArgumentSlot, ExprKind, Origin};
    let source = r#"class Scratch {
    public static int Run(int[] a) {
        int[] A = new int[1];
        A[0] = 3;
        return Mix(A, A) + A[0] + a[0];
    }
    public static int Mix(int[] x, int[] y) => x[0] += (y[0] = 5);
    public static int Fresh(int n) {
        int sum=0;
        for(int i=0;i<n;i++){
            int[] tmp=new int[1];
            sum+=++tmp[0];
            if(i==1)continue;
            tmp[0]=99;
        }
        return sum;
    }
    public static int Guard(bool take,int n){
        if(take){int[] data=new int[n];return data.Length==0 ? 42 : data[0];}
        return 7;
    }
    public static int At(int n,int i){int[] a=new int[n];return a[i];}
    public static int Store(int n,int i,int[] mark){int[] a=new int[n];return a[i]=(mark[0]=5);}
    public static int Sequence(int i){int[] a=new int[2];a[i++]=i;return a[0]+a[i]+i;}
    public static double Types(){
        bool[] flags=new bool[1]; float[] values=new float[1]; double[] sums=new double[1];
        flags[0]=true; values[0]=1.25f; sums[0]+=values[0]+0.0;
        return flags[0] ? sums[0] : -1.0;
    }
}"#;
    let p = scoped(source).unwrap();
    let [
        Statement::Expression(length),
        Statement::Expression(store),
        Statement::Return(result),
    ] = p.methods[0].body.as_slice()
    else {
        panic!()
    };
    let id = length.allocation.as_ref().unwrap().id;
    assert_eq!(store.store.as_ref().unwrap().origin, Origin::Local(id));
    let ExprKind::Binary(_, left, parameter) = result.kind() else {
        panic!()
    };
    assert_eq!(parameter.access, Some(Access::Index(0)));
    let ExprKind::Binary(_, call, local) = left.kind() else {
        panic!()
    };
    assert_eq!(local.local_read, Some(id));
    let slots = &call.program_call.as_ref().unwrap().slots;
    assert_eq!(slots.len(), 2);
    assert!(
        slots
            .iter()
            .all(|slot| matches!(slot,ArgumentSlot::Slice{origin:Origin::Local(i),..} if *i==id))
    );
    let rust = format!("#![deny(warnings)]\n{}", emit_cells(&p));
    let assertions = r#"
use std::cell::Cell;
let a=[Cell::new(2)];
assert_eq!(run(&a),18);
assert_eq!(a[0].get(),2);
assert_eq!(fresh(0),0);
assert_eq!(fresh(4),4);
assert_eq!(guard(false,-1),7);
assert_eq!(guard(true,0),42);
assert_eq!(guard(true,1),0);
assert_eq!(sequence(0),2);
assert_eq!(types(),1.25);
for i in [-1,0]{
    let err=std::panic::catch_unwind(||at(0,i)).unwrap_err();
    let msg=err.downcast_ref::<String>().unwrap();
    if i<0{assert!(msg.starts_with("negative or unrepresentable array index:"));}
    else{assert_eq!(msg,"index out of bounds: the len is 0 but the index is 0");}
}
let err=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||store(0,0,&a))).unwrap_err();
assert_eq!(err.downcast_ref::<String>().unwrap(),"index out of bounds: the len is 0 but the index is 0");
assert_eq!(a[0].get(),5);
"#;
    for checks in [true, false] {
        crate::rustc::check_rust_with_overflow("scratch_access", &rust, Some(assertions), checks);
    }
    assert!(crate::arrays::v3::analyze_program(source).is_err());
}

#[test]
fn rejects_escaping_and_invalid_borrows() {
    for body in [
        "return a;",
        "int[] b=a;return 0;",
        "return F(a);",
        "return G(ref a);",
        "return G(new int[1]);",
        "return a[a[0]];",
        "return G(a[0]);",
        "a=null;return 0;",
    ] {
        let s = format!(
            "class C {{public static int M(){{int[] a=new int[1];{body}}} public static int F(float[] x)=>0;public static int G(int[] x)=>0;}}"
        );
        assert!(scoped(&s).is_err(), "{body}");
    }
    for s in [
        "class C {public static int[] F(){int[] a=new int[1];return a;}}",
        "class C {public static int F(){{int[] a=new int[1];} return G(a);}public static int G(int[] a)=>0;}",
    ] {
        assert!(scoped(s).is_err());
    }
}
