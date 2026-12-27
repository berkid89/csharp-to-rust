use csharp_to_rust::arrays::scoped;
const SOURCE: &str = include_str!("../../../examples/scratch.cs");
const ORACLE: &str = r#"using System;
class Oracle {
    static void Main() {
        int[] output={-1,-1};
        Console.WriteLine($"{Scratch.Run(output,2)} {output[0]} {output[1]}");
        Console.WriteLine($"{Scratch.Fresh(0)} {Scratch.Fresh(4)} {(Scratch.Flag()?1:0)} {BitConverter.SingleToInt32Bits(Scratch.Single())} {BitConverter.DoubleToInt64Bits(Scratch.Wide())}");
        foreach(int n in new[]{int.MinValue,-1,0,1})
        foreach(int i in new[]{-1,0,1})
        foreach(bool take in new[]{false,true})
        foreach(bool compound in new[]{false,true}) {
            int[] trace={0,0};
            string result;
            try { result=Scratch.Probe(trace,n,i,take,compound).ToString(); }
            catch(OverflowException) when(take && n<0){result="length";}
            catch(IndexOutOfRangeException) when(take && n>=0 && (i<0 || i>=n)){result="index";}
            Console.WriteLine($"{result} {trace[0]} {trace[1]}");
        }
    }
}"#;
const PROBES: &str = r#"
use std::cell::Cell;
let output=[Cell::new(-1),Cell::new(-1)];
println!("{} {} {}",run(&output,2),output[0].get(),output[1].get());
println!("{} {} {} {} {}",fresh(0),fresh(4),u8::from(flag()),single().to_bits(),wide().to_bits());
for n in [i32::MIN,-1,0,1] {
    for i in [-1,0,1] {
        for take in [false,true] {
            for compound in [false,true] {
                let trace=[Cell::new(0),Cell::new(0)];
                let action=||probe(&trace,n,i,take,compound);
                let result=if take && (n<0 || i<0 || i>=n) {
                    let err=std::panic::catch_unwind(std::panic::AssertUnwindSafe(action)).unwrap_err();
                    let msg=err.downcast_ref::<String>().unwrap();
                    if n<0 {
                        assert!(msg.starts_with("negative or unrepresentable array length:"),"{msg}");
                        "length".to_string()
                    } else {
                        if i<0 {assert!(msg.starts_with("negative or unrepresentable array index:"),"{msg}");}
                        else {assert_eq!(msg,&format!("index out of bounds: the len is {n} but the index is {i}"));}
                        "index".to_string()
                    }
                } else {action().to_string()};
                println!("{result} {} {}",trace[0].get(),trace[1].get());
            }
        }
    }
}
"#;

#[test]
#[ignore = "requires the .NET 10 SDK"]
fn scoped_matrix() {
    let dir = super::project("scoped");
    let expected = super::run_oracle(&dir, &format!("{ORACLE}\n{SOURCE}"));
    assert_eq!(expected.lines().count(), 50);
    let program = scoped::analyze_program(SOURCE).unwrap();
    let rust = format!("#![deny(warnings)]\n{}", scoped::emit_program(&program));
    for checks in [true, false] {
        let actual = crate::check_rust_with_overflow("scoped_matrix", &rust, Some(PROBES), checks);
        assert_eq!(
            actual.lines().collect::<Vec<_>>(),
            expected.lines().collect::<Vec<_>>(),
            "overflow checks = {checks}"
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}
