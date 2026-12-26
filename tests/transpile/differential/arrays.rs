//! Array-specific oracle. Only the individual invalid access is inside a failure probe.
use std::fmt::Write;

use csharp_to_rust::{analyze_array_method, emit_array_method};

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
        foreach(int[] sample in new int[][] {new int[0],new[]{7},new[]{-1,5,-8},new[]{int.MaxValue,1},new[]{int.MinValue,-1}})
            Console.WriteLine(DataSum.Sum(sample));
        int[] items={10,20,30,40,int.MinValue,int.MaxValue};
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
    csharp.push_str(crate::arrays::SUM);
    let sum = csharp_to_rust::arrays::v2::analyze_method(crate::arrays::SUM).unwrap();
    rust.push_str(&csharp_to_rust::arrays::v2::emit_method(&sum));
    let expected = super::run_oracle(&dir, &csharp);
    let lines: Vec<_> = expected.lines().collect();
    assert_eq!(
        lines
            .iter()
            .filter(|line| line.contains(" bounds "))
            .count(),
        48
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
