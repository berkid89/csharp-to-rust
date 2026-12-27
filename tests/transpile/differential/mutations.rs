use csharp_to_rust::arrays::v3;
const SOURCE: &str = include_str!("../../../examples/cells.cs");
const ORACLE: &str = r#"using System;
class Oracle {
    static string F(float x) => float.IsNaN(x) ? "NaN" : BitConverter.SingleToUInt32Bits(x).ToString("X8");
    static string D(double x) => double.IsNaN(x) ? "NaN" : BitConverter.DoubleToUInt64Bits(x).ToString("X16");
    static void Main() {
        foreach (bool same in new[]{false,true}) {
            int[] a={3}, b=same?a:new[]{9};
            Console.WriteLine($"{Cells.Mix(a,b)} {a[0]} {b[0]}");
            Console.WriteLine($"{Cells.Observe(a,b)} {a[0]} {b[0]}");
        }
        int[] x={3};
        Console.WriteLine($"{Cells.Run(x)} {x[0]}");
        x[0]=int.MaxValue;
        Console.WriteLine($"{Cells.Pair(x)} {x[0]}");
        Console.WriteLine($"{Cells.Down(x)} {x[0]}");
        Console.WriteLine($"{Cells.Order(x,0)} {x[0]}");
        foreach(int stop in new[]{2,9}) Console.WriteLine($"{Cells.Steps(x,stop)} {x[0]}");
        Console.WriteLine(Cells.Guard(Array.Empty<int>(),false));
        bool[] flags={false};
        foreach(bool take in new[]{false,true}) Console.WriteLine($"{(Cells.Flag(flags,take)?1:0)} {(flags[0]?1:0)}");
        foreach(float n in new[]{-0f,1.25f,float.PositiveInfinity,float.NaN}) {
            float[] f={n}; double[] d={3};
            Console.WriteLine($"{F(Cells.Single(f))} {F(f[0])} {D(Cells.Wide(d,n))} {D(d[0])}");
            Console.WriteLine($"{D(Cells.Rem(d,2))} {D(d[0])}");
        }
        foreach(int i in new[]{-1,1,0}) foreach(int z in new[]{0,1}) foreach(int op in new[]{0,1,2}) {
            int[] a={3},b={9};
            string result;
            try {
                int r=op==0?Cells.Simple(a,i,b,z):op==1?Cells.Compound(a,i,b,z):Cells.Update(a,i,b);
                result=r.ToString();
            } catch(IndexOutOfRangeException) { result="bounds"; }
              catch(DivideByZeroException) { result="zero"; }
            Console.WriteLine($"{result} {a[0]} {b[0]}");
        }
        foreach(int z in new[]{0,-1}) foreach(bool rem in new[]{false,true}) {
            int[] a={int.MinValue};
            try { if(rem) Cells.Modulo(a,z); else Cells.Divide(a,z); }
            catch(DivideByZeroException) when(z==0) {Console.WriteLine($"zero {a[0]}");continue;}
            catch(OverflowException) when(z==-1) {Console.WriteLine($"overflow {a[0]}");continue;}
            throw new Exception("expected arithmetic failure");
        }
    }
}"#;
const PROBES: &str = r#"use std::cell::Cell;
use std::panic::{catch_unwind,AssertUnwindSafe};
fn f(x:f32)->String{if x.is_nan(){"NaN".into()}else{format!("{:08X}",x.to_bits())}}
fn d(x:f64)->String{if x.is_nan(){"NaN".into()}else{format!("{:016X}",x.to_bits())}}
fn fault(action:impl FnOnce()->i32,expected:&str){
    // Only test-owned scalar cells survive unwind. Inspect their committed writes.
    let err=catch_unwind(AssertUnwindSafe(action)).unwrap_err();
    let msg=err.downcast_ref::<String>().map(String::as_str).or_else(||err.downcast_ref::<&str>().copied()).unwrap();
    if expected=="negative" {assert!(msg.starts_with("negative or unrepresentable array index:"),"{msg}");}
    else {assert_eq!(msg,expected);}
}
for same in [false,true] {
    let a=[Cell::new(3)]; let other=[Cell::new(9)];
    let b=if same{&a}else{&other};
    println!("{} {} {}",mix(&a,b),a[0].get(),b[0].get());
    println!("{} {} {}",observe(&a,b),a[0].get(),b[0].get());
}
let x=[Cell::new(3)];
println!("{} {}",run(&x),x[0].get());
x[0].set(i32::MAX);
println!("{} {}",pair(&x),x[0].get());
println!("{} {}",down(&x),x[0].get());
println!("{} {}",order(&x,0),x[0].get());
for stop in [2,9]{println!("{} {}",steps(&x,stop),x[0].get());}
println!("{}",guard(&[],false));
let flags=[Cell::new(false)];
for take in [false,true]{println!("{} {}",u8::from(flag(&flags,take)),u8::from(flags[0].get()));}
for n in [-0f32,1.25,f32::INFINITY,f32::NAN]{
    let a=[Cell::new(n)];let b=[Cell::new(3.0)];
    println!("{} {} {} {}",f(single(&a)),f(a[0].get()),d(wide(&b,n)),d(b[0].get()));
    println!("{} {}",d(rem(&b,2.0)),d(b[0].get()));
}
let div="C# integer division by zero or overflow";
for i in [-1,1,0]{for z in [0,1]{for op in [0,1,2]{
    let a=[Cell::new(3)];let b=[Cell::new(9)];
    let action=||match op{0=>simple(&a,i,&b,z),1=>compound(&a,i,&b,z),_=>update(&a,i,&b)};
    let result=if z==0 && (op==0 || (op==1 && i==0)){
        fault(action,div);"zero".to_string()
    }else if i!=0{
        fault(action,if i<0{"negative"}else{"index out of bounds: the len is 1 but the index is 1"});"bounds".to_string()
    }else{action().to_string()};
    println!("{result} {} {}",a[0].get(),b[0].get());
}}}
for z in [0,-1]{for is_rem in [false,true]{
    let a=[Cell::new(i32::MIN)];
    if is_rem{fault(||modulo(&a,z),"C# integer remainder by zero or overflow");}
    else{fault(||divide(&a,z),div);}
    println!("{} {}",if z==0{"zero"}else{"overflow"},a[0].get());
}}"#;

#[test]
#[ignore = "requires the .NET 10 SDK"]
fn mutation_matrix() {
    let dir = super::project("cells");
    let expected = super::run_oracle(&dir, &format!("{ORACLE}\n{SOURCE}"));
    let program = v3::analyze_program(SOURCE).unwrap();
    let rust = format!("#![deny(warnings)]\n{}", v3::emit_program(&program));
    for checks in [true, false] {
        let actual =
            crate::check_rust_with_overflow("mutation_matrix", &rust, Some(PROBES), checks);
        assert_eq!(
            actual.lines().collect::<Vec<_>>(),
            expected.lines().collect::<Vec<_>>(),
            "overflow checks = {checks}"
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}
