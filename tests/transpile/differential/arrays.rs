//! Array-specific oracle. Only the individual invalid access is inside a failure probe.
use std::fmt::Write;

use csharp_to_rust::{analyze_array_method, emit_array_method};

const COMPOSED: &[&str] = &[
    crate::arrays::WIDE_CHOICE,
    "class Gate { public static bool Enabled(bool[] a,int i,bool skip,bool take) => skip || (take && a[i]); }",
    "class Choice { public static double Choose(double[] a,double[] b,int i,bool first) => first ? a[i] : b[i]; }",
    "class SingleChoice { public static float ChooseSingle(float[] a,float[] b,int i,bool first) => first ? a[i] : b[i]; }",
    "class Selected { public static int SelectAt(int[] a,int i) => i == 0 ? a[0] : a[i]; }",
    "class OrderFlow { public static int Pair(int[] a,int i) => a[i++ + i] + a[i++] + i; }",
    r#"class LoopFlow {
        public static int Walk(int[] a) {
            int j=0; int total=0;
            while(j<a.Length) { total+=a[j++]; }
            int guard=0;
            for(int i=0;i<a.Length && guard<8;i++) {
                guard++;
                if(a[i]==0) continue;
                if(a[i]<0) break;
                if(a[i]==9) return total+100;
                total+=a[i];
            }
            return total+guard;
        }
    }"#,
];

const ORACLE: &str = r#"using System;
class Program {
    static void Probe<T>(string tag, T[] values, Func<T[],int,T> read,
        Func<T[],T[],int> count, Func<T[],T[],int,T> pick, Func<T,string> show) {
        T[] empty = Array.Empty<T>();
        foreach (T[] a in new[] { empty, new[] { values[0] }, values }) {
            Console.WriteLine($"{tag} {a.Length} lengths {count(a,a)} {count(values,a)}");
            for (int i=0; i<a.Length; i++) {
                Console.WriteLine($"{tag} {i} {show(read(a,i))} {show(pick(a,a,i))} {show(pick(empty,a,i))}");
            }
            foreach (int i in new[] { int.MinValue, -1, a.Length, int.MaxValue }) {
                try { read(a,i); }
                catch (IndexOutOfRangeException) {
                    Console.WriteLine($"{tag} {a.Length} bounds {i}");
                    continue;
                }
                throw new Exception($"Unexpected success for {tag} index {i}");
            }
        }
    }
    static void Main() {
        int[] pair={4,7};
        Console.WriteLine($"{Forward.Run(0,pair)} {Forward.Guarded(Array.Empty<int>())} {Forward.Guarded(pair)} {Forward.Reverse(new[]{2},new[]{5})} {Forward.Empty(Array.Empty<int>())}");
        foreach(double v in new[]{Forward.Relay(new[]{true},new[]{-0f},Array.Empty<double>()),Forward.Relay(new[]{false},Array.Empty<float>(),new[]{double.NaN}),Forward.Relay(new[]{false},Array.Empty<float>(),new[]{1.25})})
            Console.WriteLine(double.IsNaN(v)?"NaN":BitConverter.DoubleToUInt64Bits(v).ToString("X16"));
        foreach(var (i,j,late,division) in new[]{(-1,2,false,false),(2,-1,false,false),(-1,0,true,false),(0,1,false,true)}) {
            try { if(late) Forward.Later(pair,i,0); else Forward.Fault(pair,i,j,0); }
            catch(IndexOutOfRangeException) when(!division){Console.WriteLine("index");continue;}
            catch(DivideByZeroException) when(division){Console.WriteLine("division");continue;}
            throw new Exception("Expected forwarding fault");
        }
        foreach(int[] sample in new int[][] {new int[0],new[]{7},new[]{-1,5,-8},new[]{int.MaxValue,1},new[]{int.MinValue,-1}})
            Console.WriteLine(DataSum.Sum(sample));
        int[] items={10,20,30,40,int.MinValue,int.MaxValue};
        Probe("v2",items,Selected.SelectAt,Data.Count,Alias.Pick,x=>x.ToString(System.Globalization.CultureInfo.InvariantCulture));
        bool[] empty=Array.Empty<bool>();
        Console.WriteLine(Gate.Enabled(empty,-1,true,true) ? 1 : 0);
        Console.WriteLine(Gate.Enabled(empty,0,false,false) ? 1 : 0);
        foreach(bool flag in new[]{true,false})
            Console.WriteLine(Gate.Enabled(new[]{flag},0,false,true) ? 1 : 0);
        foreach(float x in new[]{-0f,1.25f,float.NegativeInfinity,float.NaN}) {
            double y=SingleChoice.ChooseSingle(new[]{x},Array.Empty<float>(),0,true);
            Console.WriteLine(double.IsNaN(y) ? "NaN" : BitConverter.DoubleToUInt64Bits(y).ToString("X16"));
            y=WideChoice.ChooseWide(new[]{x},Array.Empty<double>(),0,true);
            Console.WriteLine(double.IsNaN(y) ? "NaN" : BitConverter.DoubleToUInt64Bits(y).ToString("X16"));
        }
        foreach(double x in new[]{-0d,-1.25d,double.PositiveInfinity,double.NaN}) {
            double y=Choice.Choose(Array.Empty<double>(),new[]{x},0,false);
            Console.WriteLine(double.IsNaN(y) ? "NaN" : BitConverter.DoubleToUInt64Bits(y).ToString("X16"));
            y=WideChoice.ChooseWide(Array.Empty<float>(),new[]{x},0,false);
            Console.WriteLine(double.IsNaN(y) ? "NaN" : BitConverter.DoubleToUInt64Bits(y).ToString("X16"));
        }
        Console.WriteLine(OrderFlow.Pair(items,1));
        foreach(int[] a in new[]{Array.Empty<int>(),new[]{0,2,3},new[]{2,-1,9},new[]{0,9,2}})
            Console.WriteLine(LoopFlow.Walk(a));
        Probe("int",items,ReadInts.ReadInt,Data.Count,Alias.Pick,x=>x.ToString(System.Globalization.CultureInfo.InvariantCulture));
        Probe("bool",new[]{true,false},ReadFlags.ReadFlag,Flags.SizeFlags,FlagsAlias.PickFlags,x=>x ? "1" : "0");
        Probe("float",new[]{-0f,0f,-1.25f,float.NegativeInfinity,float.PositiveInfinity,float.NaN},
            ReadSingles.ReadSingle,Singles.SizeSingles,SinglesAlias.PickSingles,
            x=>float.IsNaN(x) ? "NaN" : BitConverter.SingleToUInt32Bits(x).ToString("X8"));
        Probe("double",new[]{-0d,0d,-1.25d,double.NegativeInfinity,double.PositiveInfinity,double.NaN},
            ReadDoubles.ReadDouble,Doubles.SizeDoubles,DoublesAlias.PickDoubles,
            x=>double.IsNaN(x) ? "NaN" : BitConverter.DoubleToUInt64Bits(x).ToString("X16"));
        // Unchecked int.MinValue + (int.MinValue + 1) wraps to index 1.
        Console.WriteLine(Order.Ordered(items,int.MinValue));
        foreach (int i in new[]{0,1,2})
            Console.WriteLine($"updates {i} {Old.Post(items,i)} {New.Pre(items,i)} {Order.Ordered(items,i)}");
    }
}
"#;

const PROBES: &str = r#"
let a=[4,7];
println!("{} {} {} {} {}",run(0,&a),guarded(&[]),guarded(&a),reverse(&[2],&[5]),empty(&[]));
for v in [relay(&[true],&[-0.0],&[]),relay(&[false],&[],&[f64::NAN]),relay(&[false],&[],&[1.25])]{
println!("{}",if v.is_nan(){"NaN".into()}else{format!("{:016X}",v.to_bits())});
}
for (i,j,late,expected) in [(-1,2,false,"negative"),(2,-1,false,"upper"),(-1,0,true,"negative"),(0,1,false,"division")]{
let payload=std::panic::catch_unwind(||if late{later(&a,i,0)}else{fault(&a,i,j,0)}).unwrap_err();
let msg=payload.downcast_ref::<String>().map(String::as_str).or_else(||payload.downcast_ref::<&str>().copied()).unwrap();
match expected {
"negative"=>assert!(msg.starts_with("negative or unrepresentable array index:"),"{msg}"),
"upper"=>assert_eq!(msg,"index out of bounds: the len is 2 but the index is 2"),
_=>assert_eq!(msg,"C# integer division by zero or overflow")
}
println!("{}",if expected=="division"{"division"}else{"index"});
}
fn probe<T: Copy>(tag:&str, values:&[T], read:fn(&[T],i32)->T,
    count:fn(&[T],&[T])->i32, pick:fn(&[T],&[T],i32)->T, show:fn(T)->String)
where T: std::panic::RefUnwindSafe {
    for a in [&values[..0], &values[..1], values] {
        println!("{tag} {} lengths {} {}",a.len(),count(a,a),count(values,a));
        let len=i32::try_from(a.len()).unwrap();
        for i in 0..len {
            println!("{tag} {i} {} {} {}",show(read(a,i)),show(pick(a,a,i)),show(pick(&[],a,i)));
        }
        for i in [i32::MIN,-1,len,i32::MAX] {
            let Err(payload)=std::panic::catch_unwind(||read(a,i)) else {
                panic!("unexpected success for {tag} index {i}");
            };
            let message=payload.downcast_ref::<String>().expect("unexpected panic payload");
            if i<0 {
                assert!(message.starts_with("negative or unrepresentable array index:"),"{message}");
            } else {
                assert_eq!(message,&format!("index out of bounds: the len is {len} but the index is {i}"));
            }
            println!("{tag} {len} bounds {i}");
        }
    }
}
for sample in [&[][..], &[7], &[-1,5,-8], &[i32::MAX,1], &[i32::MIN,-1]] {println!("{}",sum(sample));}
let items=[10,20,30,40,i32::MIN,i32::MAX];
probe("v2",&items,select_at,count,pick,|x|x.to_string());
println!("{}",u8::from(enabled(&[],-1,true,true)));
println!("{}",u8::from(enabled(&[],0,false,false)));
for flag in [true,false] {println!("{}",u8::from(enabled(&[flag],0,false,true)));}
let bits=|y:f64| if y.is_nan() {"NaN".to_owned()} else {format!("{:016X}",y.to_bits())};
for x in [-0.0,1.25,f32::NEG_INFINITY,f32::NAN] {println!("{}",bits(f64::from(choose_single(&[x],&[],0,true)))); println!("{}",bits(choose_wide(&[x],&[],0,true)));}
for x in [-0.0,-1.25,f64::INFINITY,f64::NAN] {println!("{}",bits(choose(&[],&[x],0,false))); println!("{}",bits(choose_wide(&[],&[x],0,false)));}
println!("{}",pair(&items,1));
for a in [&[][..],&[0,2,3],&[2,-1,9],&[0,9,2]] {println!("{}",walk(a));}
probe("int",&items,read_int,count,pick,|x|x.to_string());
probe("bool",&[true,false],read_flag,size_flags,pick_flags,|x|u8::from(x).to_string());
probe("float",&[-0.0,0.0,-1.25,f32::NEG_INFINITY,f32::INFINITY,f32::NAN],
    read_single,size_singles,pick_singles,
    |x|if x.is_nan() {"NaN".into()} else {format!("{:08X}",x.to_bits())});
probe("double",&[-0.0,0.0,-1.25,f64::NEG_INFINITY,f64::INFINITY,f64::NAN],
    read_double,size_doubles,pick_doubles,
    |x|if x.is_nan() {"NaN".into()} else {format!("{:016X}",x.to_bits())});
println!("{}",ordered(&items,i32::MIN));
for i in [0,1,2] {
    println!("updates {i} {} {} {}",post(&items,i),pre(&items,i),ordered(&items,i));
}
"#;

#[test]
#[ignore = "requires the .NET 10 SDK"]
fn array_boundaries() {
    let dir = super::project("arrays");
    let mut csharp = String::from(ORACLE);
    let mut rust = String::from("#![deny(warnings)]\n");
    let mut add = |source: &str| {
        writeln!(csharp, "{source}").unwrap();
        let method = analyze_array_method(source).unwrap();
        rust.push_str(&emit_array_method(&method));
    };
    for source in crate::arrays::READS {
        add(source);
    }
    add(crate::arrays::COUNT);
    for (ty, name) in [
        ("bool", "Flags"),
        ("float", "Singles"),
        ("double", "Doubles"),
    ] {
        add(&format!(
            "class {name} {{ public static int Size{name}({ty}[] a,{ty}[] b)=>b.Length; }}"
        ));
        add(&format!(
            "class {name}Alias {{ public static {ty} Pick{name}({ty}[] a,{ty}[] b,int i)=>b[i]; }}"
        ));
    }
    for source in std::iter::once(crate::arrays::SUM).chain(COMPOSED.iter().copied()) {
        writeln!(csharp, "{source}").unwrap();
        let method = csharp_to_rust::arrays::v2::analyze_method(source).unwrap();
        rust.push_str(&csharp_to_rust::arrays::v2::emit_method(&method));
    }
    csharp.push_str(crate::arrays::FORWARD);
    let program = csharp_to_rust::arrays::v2::analyze_program(crate::arrays::FORWARD).unwrap();
    rust.push_str(&csharp_to_rust::arrays::v2::emit_program(&program));
    let expected = super::run_oracle(&dir, &csharp);
    let lines: Vec<_> = expected.lines().collect();
    assert_eq!(
        lines
            .iter()
            .filter(|line| line.contains(" bounds "))
            .count(),
        60
    );
    for checks in [true, false] {
        let actual = crate::check_rust_with_overflow("array_matrix", &rust, Some(PROBES), checks);
        assert_eq!(
            actual.lines().collect::<Vec<_>>(),
            lines,
            "array overflow checks = {checks}"
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}
