use std::fmt::Write;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn build(dir: &Path, source: &str) -> Output {
    fs::write(dir.join("Program.cs"), source).unwrap();
    Command::new("dotnet")
        .current_dir(dir)
        .env("DOTNET_CLI_TELEMETRY_OPTOUT", "1")
        .env("DOTNET_CLI_WORKLOAD_UPDATE_NOTIFY_DISABLE", "true")
        .args([
            "build",
            "--nologo",
            "--verbosity",
            "quiet",
            "--no-incremental",
            "--configfile",
            "NuGet.Config",
        ])
        .output()
        .expect("install the .NET 10 SDK and put dotnet on PATH")
}

fn log(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
#[ignore = "requires the .NET 10 SDK"]
fn compare_with_roslyn() {
    let dir = std::env::temp_dir().join(format!("cs2rs-differential-{}", std::process::id()));
    fs::create_dir(&dir).expect("create fresh differential test directory");
    fs::write(
        dir.join("NuGet.Config"),
        "<configuration><packageSources><clear/></packageSources></configuration>",
    )
    .unwrap();
    fs::write(
        dir.join("Oracle.csproj"),
        r#"<Project Sdk="Microsoft.NET.Sdk">
        <PropertyGroup>
            <OutputType>Exe</OutputType>
            <TargetFramework>net10.0</TargetFramework>
            <UseAppHost>false</UseAppHost>
            <NuGetAudit>false</NuGetAudit>
            <CheckForOverflowUnderflow>false</CheckForOverflowUnderflow>
        </PropertyGroup>
    </Project>"#,
    )
    .unwrap();

    let mut csharp = String::from(
        r#"using System;
class Program {
    static string Show(int x) => x.ToString(System.Globalization.CultureInfo.InvariantCulture);
    static string Show(float x) => float.IsNaN(x) ? "NaN" : BitConverter.SingleToUInt32Bits(x).ToString("X8");
    static string Show(double x) => double.IsNaN(x) ? "NaN" : BitConverter.DoubleToUInt64Bits(x).ToString("X16");
    static void Main() {
"#,
    );
    let mut classes = String::new();
    let mut rust = String::new();
    let mut main = String::new();
    // Method names and argument lists use syntax shared by both languages.
    for (name, ty, parameters, body, inputs) in [
        (
            "steps",
            "void",
            "int n",
            "int x=n++; if(x==0) { for(int i=0;i<n;i++){ if(i==0) return; } } x+=1/x; while(n>1){ n--; if(n==x) return; }",
            &["0", "1", "3"][..],
        ),
        (
            "inc",
            "int",
            "int x",
            "return x + 1;",
            &["2147483647", "-1"][..],
        ),
        (
            "left",
            "int",
            "int x, int n",
            "return x << n;",
            &["1, -1", "2147483647, 33", "7, -2147483648"],
        ),
        (
            "right",
            "int",
            "int x, int n",
            "return x >> n;",
            &["-5, 33", "-2147483648, 32", "-2147483648, 2147483647"],
        ),
        (
            "bits",
            "int",
            "int a, int b",
            "return ~a & b ^ a | 1;",
            &["6, 10", "-1, 5", "0, -2147483648"],
        ),
        (
            "shiftorder",
            "int",
            "int x",
            "return x++ << ++x;",
            &["3", "-3"],
        ),
        ("bitorder", "int", "int x", "return x++ & ++x;", &["3", "7"]),
        ("shiftconstant", "int", "", "return (1 << -1) >> 33;", &[""]),
        ("bitconstant", "int", "", "return ~(6 & 3) ^ 4 | 1;", &[""]),
        (
            "capture",
            "int",
            "int x",
            "int y = x += (x = 5); return y * 10 + x;",
            &["2", "-10"],
        ),
        (
            "chain",
            "int",
            "int x",
            "int y = 3; x += y *= 2; return x * 10 + y;",
            &["4", "2147483647"],
        ),
        (
            "post",
            "int",
            "int x",
            "return x -= x++;",
            &["4", "-2147483648"],
        ),
        ("wrapadd", "int", "int x", "return x += 1;", &["2147483647"]),
        (
            "compounddiv",
            "int",
            "int x, int y",
            "return x /= y;",
            &["-7, 3", "7, -3"],
        ),
        (
            "compoundrem",
            "int",
            "int x, int y",
            "return x %= y;",
            &["-7, 3", "7, -3"],
        ),
        (
            "scale",
            "float",
            "float x, float a, float b",
            "return x *= a + b;",
            &["2.0, 3.0, 4.0"],
        ),
        (
            "wideassign",
            "double",
            "double x",
            "x -= (x = 2.0); return x %= 3.0;",
            &["-2.5", "8.5"],
        ),
        (
            "floatdiv",
            "float",
            "float x, float y",
            "return x /= y;",
            &["1.0, 0.0", "0.0, 0.0", "-0.0, 2.0"],
        ),
        (
            "nested",
            "int",
            "int x",
            "return x < 0 ? -1 : x == 0 ? 0 : 1;",
            &["-2", "0", "3"],
        ),
        (
            "selected",
            "int",
            "bool b, int x",
            "int y = b ? x++ : --x; return y * 10 + x;",
            &["true, 3", "false, 3"],
        ),
        (
            "assigned",
            "int",
            "bool b",
            "int x; int y = b ? (x = 1) : (x = 2); return x + y;",
            &["true", "false"],
        ),
        (
            "guarded",
            "int",
            "bool b",
            "int x; return b && (x = 2) > 0 ? x : 0;",
            &["true", "false"],
        ),
        (
            "skip",
            "int",
            "int x",
            "return x == 0 ? 0 : 12 / x;",
            &["0", "3"],
        ),
        (
            "choose",
            "double",
            "bool b",
            "return b ? -0.0 : 0.5;",
            &["true", "false"],
        ),
        (
            "inferint",
            "int",
            "int x",
            "var old = x++; old += x; return old * 10 + x;",
            &["3", "2147483647"],
        ),
        (
            "infersingle",
            "float",
            "float x",
            "var y = x * .5f; y += 1f; return y;",
            &["6.0", "-3.0"],
        ),
        (
            "inferwide",
            "double",
            "bool b",
            "var y = b ? -0.0 : 2d; return y;",
            &["true", "false"],
        ),
        (
            "inferflag",
            "int",
            "int x",
            "var flag = x > 0; flag = !flag; return flag ? 1 : 0;",
            &["2", "0"],
        ),
        (
            "widen",
            "float",
            "int x",
            "return x;",
            &[
                "16777215",
                "16777216",
                "16777217",
                "16777219",
                "-16777217",
                "2147483647",
                "-2147483648",
            ],
        ),
        (
            "exact",
            "double",
            "int x",
            "return x;",
            &["16777217", "2147483647"],
        ),
        (
            "via",
            "double",
            "int x",
            "float y = x; return y;",
            &["16777217", "-16777217"],
        ),
        (
            "widenstore",
            "double",
            "int x",
            "double y; float z; y = z = x; return y;",
            &["16777217"],
        ),
        (
            "mixed",
            "double",
            "int x",
            "return x / 2f + 0.25;",
            &["16777217", "3"],
        ),
        (
            "mixedorder",
            "double",
            "int x",
            "return x++ + 0.5 - x++;",
            &["2", "2147483647"],
        ),
        (
            "mixedcmp",
            "int",
            "int x, float y",
            "return x == y ? 1 : 0;",
            &["16777217, 16777216.0", "16777219, 16777216.0"],
        ),
        (
            "widercmp",
            "int",
            "float x, double y",
            "return x < y ? 1 : 0;",
            &["16777216.0, 16777217.0"],
        ),
        (
            "mixedrem",
            "float",
            "int x",
            "return x % 2f;",
            &["-7", "16777217"],
        ),
        (
            "castint",
            "int",
            "int x",
            "return (int)x;",
            &["-2147483648", "2147483647"],
        ),
        (
            "castsingle",
            "float",
            "int x",
            "return (float)x;",
            &["16777217", "-16777219", "2147483647"],
        ),
        (
            "castwide",
            "double",
            "int x",
            "return (double)x;",
            &["16777217", "-2147483648"],
        ),
        (
            "castchain",
            "double",
            "int x",
            "return (double)(float)x;",
            &["16777217", "-16777219"],
        ),
        (
            "castorder",
            "double",
            "int x",
            "return (double)x++ - x;",
            &["2", "2147483647"],
        ),
        (
            "castreal",
            "double",
            "float x, float y",
            "return (double)(float)(x / y);",
            &["1.0, 3.0", "-0.0, 1.0", "1.0, 0.0", "0.0, 0.0"],
        ),
        (
            "castidentity",
            "double",
            "double x",
            "return (double)x;",
            &["-0.0", "1.0"],
        ),
        (
            "loopsum",
            "int",
            "int n",
            "int sum = 0; while (n > 0) { sum += n; n--; } return sum;",
            &["0", "-1", "5"],
        ),
        (
            "looptest",
            "int",
            "int n",
            "int i = 0; while (i++ < n); return i;",
            &["0", "3"],
        ),
        (
            "looplast",
            "int",
            "int n",
            "int x; while ((x = n--) > 0) { } return x;",
            &["-2", "3"],
        ),
        (
            "loopguard",
            "int",
            "int n",
            "int x; int s = 0; while (n > 0 && (x = n--) > 0) s += x; return s;",
            &["0", "4"],
        ),
        (
            "loopexit",
            "int",
            "int n",
            "int x; while (n-- > 0 || (x = n) > 0) { } return x;",
            &["0", "3"],
        ),
        (
            "loopnested",
            "int",
            "int n",
            "int s = 0; while (n > 0) { var k = n--; while (k > 0) { k--; s++; } } return s;",
            &["0", "4"],
        ),
        (
            "forsum",
            "int",
            "int n",
            "int s=0; for (int i=0; i<n; i++) s+=i; return s;",
            &["0", "-1", "5"],
        ),
        (
            "fordynamic",
            "int",
            "int n",
            "int s=0; for (var i=0; i<n; ++i) { s+=i; n--; } return s;",
            &["0", "5"],
        ),
        (
            "fornested",
            "int",
            "int n",
            "int s=0; for (int i=0; i<n; i++) for (int j=0; j<i; j++) s++; return s;",
            &["0", "5"],
        ),
        (
            "fororder",
            "int",
            "int n",
            "int i; int s=0; for (i=n++; i < n++ + 2; i+=2) { s=s*10+i; } return s*100+i*10+n;",
            &["1", "2"],
        ),
        (
            "jump0",
            "int",
            "",
            "int guard=0; int sum=0; for(int i=0; i<5 && guard<8; i+=1){guard+=1; if(i==1)continue; sum+=i;} return sum*10+guard;",
            &[""],
        ),
        (
            "jump1",
            "int",
            "",
            "int i=0; for(i=0;i<5;i+=1){if(i==2)break;} return i;",
            &[""],
        ),
        (
            "jump2",
            "int",
            "",
            "int sum=0; for(int i=0;i<3;i+=1){int j=0; while(j<3){j+=1;if(j==1)continue;if(j==3)break;sum+=1;}sum+=10;}return sum;",
            &[""],
        ),
        ("dec", "int", "int x", "return x - 1;", &["-2147483648"]),
        (
            "mul",
            "int",
            "int x",
            "return x * 2;",
            &["2147483647", "-2147483648"],
        ),
        (
            "divide",
            "int",
            "int x, int y",
            "return x / y;",
            &["-7, 3", "7, -3", "-2147483648, 2"],
        ),
        (
            "effects",
            "int",
            "bool flag",
            "int x = 0; if (flag && x++ == 0) { x = x + 2; } if (flag || ++x > 0) { x = x + 4; } return x;",
            &["true", "false"],
        ),
        (
            "order",
            "int",
            "int x",
            "return x++ * 10 + ++x;",
            &["3", "-2"],
        ),
        (
            "branch",
            "int",
            "int x",
            "int y; if (x < 0) { y = -x; } else { y = x + 1; } return y;",
            &["-8", "0"],
        ),
        (
            "rem",
            "int",
            "int x, int y",
            "return x % y;",
            &["-7, 3", "7, -3", "-2147483648, 3"],
        ),
        ("folded", "int", "", "return -2147483648 % -1;", &[""]),
        (
            "remf",
            "float",
            "float x, float y",
            "return x % y;",
            &["-5.5, 2.0", "5.5, -2.0", "-4.0, 2.0", "1.0, 0.0"],
        ),
        (
            "remd",
            "double",
            "double x, double y",
            "return x % y;",
            &["-5.5, 2.0", "5.5, -2.0", "-4.0, 2.0", "1.0, 0.0"],
        ),
        (
            "infinite",
            "double",
            "double x, double y",
            "return (x / y) % 2.0;",
            &["1.0, 0.0"],
        ),
        (
            "finite",
            "float",
            "float x, float y",
            "return x % (x / y);",
            &["3.0, 0.0"],
        ),
        (
            "single",
            "float",
            "float x, float y",
            "return x / y;",
            &[
                "1.0, 3.0",
                "-0.0, 1.0",
                "0.0, 1.0",
                "1.0, 0.0",
                "-1.0, 0.0",
                "0.0, 0.0",
            ],
        ),
        (
            "wide",
            "double",
            "double x, double y",
            "return x / y;",
            &[
                "1.0, 3.0",
                "-0.0, 1.0",
                "0.0, 1.0",
                "1.0, 0.0",
                "-1.0, 0.0",
                "0.0, 0.0",
            ],
        ),
    ] {
        let source = format!(
            "public class C{name} {{ public static {ty} {name}({parameters}) {{ {body} }} }}"
        );
        rust.push_str(&super::transpile(&source).unwrap_or_else(|e| panic!("{source}: {e}")));
        writeln!(classes, "{source}").unwrap();
        for args in inputs {
            let call = format!("{name}({args})");
            if ty == "void" {
                // Compare normal completion. A missed early return would divide by zero.
                writeln!(
                    csharp,
                    r#"C{name}.{call}; Console.WriteLine("{call} completed");"#
                )
                .unwrap();
                writeln!(main, r#"let _: () = {call}; println!("{call} completed");"#).unwrap();
                continue;
            }
            let cs_args = args
                .split(", ")
                .zip(parameters.split(", "))
                .map(|(arg, param)| {
                    if param.starts_with("float ") {
                        format!("(float)({arg})")
                    } else {
                        arg.to_string()
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            writeln!(
                csharp,
                r#"Console.WriteLine("{call} = " + Show(C{name}.{name}({cs_args})));"#
            )
            .unwrap();
            writeln!(main, "let v = {call};").unwrap();
            let value = match ty {
                "float" => {
                    r#"if v.is_nan() { "NaN".to_string() } else { format!("{:08X}", v.to_bits()) }"#
                }
                "double" => {
                    r#"if v.is_nan() { "NaN".to_string() } else { format!("{:016X}", v.to_bits()) }"#
                }
                _ => "v",
            };
            writeln!(main, r#"println!("{call} = {{}}", {value});"#).unwrap();
        }
    }
    rust.push_str("mod array_reads {\n");
    for source in super::arrays::READS {
        classes.push_str(source);
        let method = csharp_to_rust::analyze_array_method(source).unwrap();
        rust.push_str(&csharp_to_rust::emit_array_method(&method));
    }
    csharp.push_str(
        r#"
        int[] items={10,20,30,40};
        Console.WriteLine(Show(Old.Post(items,1)));
        Console.WriteLine(Show(New.Pre(items,1)));
        Console.WriteLine(Show(Order.Ordered(items,1)));
        Console.WriteLine(Show(Alias.Pick(items,items,3)));
        Console.WriteLine(Show(ReadSingles.ReadSingle(new float[]{-0.0f},0)));
        Console.WriteLine(Show(ReadDoubles.ReadDouble(new double[]{3.25},0)));
        Console.WriteLine(ReadFlags.ReadFlag(new bool[]{true},0) ? 1 : 0);
        foreach(int index in new int[]{int.MinValue,-1,4,int.MaxValue,0}) {
            try {
                ReadInts.ReadInt(index==0 ? new int[0] : items,index);
                throw new Exception("expected bounds failure");
            } catch(IndexOutOfRangeException) { Console.WriteLine("bounds"); }
        }
    "#,
    );
    main.push_str(r#"
        let items=[10,20,30,40];
        println!("{}",array_reads::post(&items,1));
        println!("{}",array_reads::pre(&items,1));
        println!("{}",array_reads::ordered(&items,1));
        println!("{}",array_reads::pick(&items,&items,3));
        println!("{:08X}",array_reads::read_single(&[-0.0],0).to_bits());
        println!("{:016X}",array_reads::read_double(&[3.25],0).to_bits());
        println!("{}",i32::from(array_reads::read_flag(&[true],0)));
        for index in [i32::MIN,-1,4,i32::MAX,0] {
            let input=if index==0 {&items[..0]} else {&items[..]};
            let failure=std::panic::catch_unwind(|| array_reads::read_int(input,index)).unwrap_err();
            let message=failure.downcast_ref::<String>().unwrap();
            assert!(message.contains(if index<0 {"negative or unrepresentable array index"} else {"index out of bounds"}));
            println!("bounds");
        }
    "#);
    rust.push_str("}\n");
    let count = super::arrays::COUNT;
    classes.push_str(count);
    let array = csharp_to_rust::analyze_array_method(count).unwrap();
    rust.push_str(&csharp_to_rust::emit_array_method(&array));
    csharp.push_str("int[] shared = {1,2,3}; Console.WriteLine(Show(Data.Count(shared, shared))); Console.WriteLine(Show(Data.Count(shared, new int[0])));");
    main.push_str(r#"let shared=[1,2,3]; println!("{}",count(&shared,&shared)); println!("{}",count(&shared,&[]));"#);
    let calls = super::methods::CALLS;
    classes.push_str(calls);
    let program = csharp_to_rust::analyze_program(calls).unwrap();
    rust.push_str(&csharp_to_rust::emit_program(&program));
    csharp.push_str("Console.WriteLine(Show(Calls.After(2))); Console.WriteLine(Show(Calls.Invoke(-1))); Console.WriteLine(Show(Calls.CallWide(16777217)));");
    main.push_str(r#"println!("{}",after(2)); println!("{}",invoke(-1)); println!("{:016X}",call_wide(16777217).to_bits());"#);
    csharp.push_str("} }\n");
    csharp.push_str(&classes);
    let output = build(&dir, &csharp);
    assert!(output.status.success(), "C# build failed: {}", log(&output));
    let oracle = Command::new("dotnet")
        .current_dir(&dir)
        .arg("bin/Debug/net10.0/Oracle.dll")
        .output()
        .unwrap();
    assert!(
        oracle.status.success(),
        "C# execution failed: {}",
        log(&oracle)
    );
    let expected = String::from_utf8(oracle.stdout).unwrap();
    let actual = super::check_rust("differential", &rust, Some(&main));
    assert_eq!(
        actual.lines().collect::<Vec<_>>(),
        expected.lines().collect::<Vec<_>>(),
        "Rust vs C#"
    );

    let mut invalid = String::from("class Program { static void Main() {} }\n");
    let examples = [
        ("CS0103", "for (int i=0; i<1; i++) { } return i;"),
        ("CS0029", "while (1) { return 1; } return 0;"),
        ("CS0221", "return (int)2147483648.0;"),
        ("CS0030", "return (int)true;"),
        ("CS0266", "double x = 1.5; return x;"),
        ("CS0818", "var x; return 0;"),
        ("CS0819", "var x = 1, y = 2; return 0;"),
        ("CS0815", "var x = null; return 0;"),
        ("CS0126", "return;"),
        ("CS0127", "return 1;"),
        ("CS0139", "break; continue; return 0;"),
        ("CS0165", "{ int x = 1; } { int x; return x; }"),
        ("CS0220", "return 2147483647 + 1;"),
        ("CS0020", "return 5 / (2 - 2);"),
    ];
    for (code, body) in examples {
        let result = if code == "CS0127" { "void" } else { "int" };
        let source = format!("public class {code} {{ public static {result} F() {{ {body} }} }}");
        assert!(
            super::transpile(&source).is_err(),
            "unexpected acceptance: {source}"
        );
        writeln!(invalid, "#line 1 \"{code}.cs\"\n{source}").unwrap();
    }
    let rejected = build(&dir, &invalid);
    let diagnostics = log(&rejected);
    assert!(!rejected.status.success(), "Roslyn accepted {invalid}");
    for (code, body) in examples {
        assert!(
            diagnostics
                .lines()
                .any(|line| line.contains(&format!("{code}.cs(1,"))
                    && line.contains(&format!(" {code}:"))),
            "missing {code} for {body}: {diagnostics}"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}
