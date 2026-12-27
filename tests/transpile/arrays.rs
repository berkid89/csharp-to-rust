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
        "public static double F(int[] a)=>a[0];",
        "public static int F(float[] a)=>a[0];",
        "public static int F(int[] a,int i)=>a[i]+1;",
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
        "a[x++]++",
        "a[0]=1",
        "a[0]+=1",
        "a[a[0]]",
        "a[a.Length]",
        "a[F(a,x)]",
        "a[true]",
        "a[1.0]",
        "a[x,x]",
        "a[^1]",
        "a[0..1]",
        "a[a]",
        "a[i:x]",
        "a[ref x]",
        "(a)[x]",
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

pub(super) const READS: &[&str] = &[
    "class ReadInts { public static int ReadInt(int[] a,int i)=>a[i]; }",
    "class ReadSingles { public static float ReadSingle(float[] a,int i)=>a[i]; }",
    "class ReadDoubles { public static double ReadDouble(double[] a,int i)=>a[i]; }",
    "class ReadFlags { public static bool ReadFlag(bool[] a,int i)=>a[i]; }",
    "class Old { public static int Post(int[] a,int i)=>a[i++]; }",
    "class New { public static int Pre(int[] a,int i)=>a[++i]; }",
    "class Order { public static int Ordered(int[] a,int i) {return a[i++ + i];} }",
    "class Alias { public static int Pick(int[] a,int[] b,int i)=>b[i]; }",
];

#[test]
fn array_index_order_bounds_and_types() {
    let mut rust = String::from("#![deny(warnings)]\n");
    for source in READS {
        rust.push_str(&emit_array_method(&analyze_array_method(source).unwrap()));
    }
    let m = analyze_array_method(
        "class C { [Kernel] public static bool PickFlag(bool[] Index,int index)=>Index[index++]; }",
    )
    .unwrap();
    assert_eq!(m.attributes(), ["Kernel"]);
    assert_eq!(m.return_type(), PrimitiveType::Bool);
    assert!(!m.parameters()[0].is_mutable());
    assert!(m.parameters()[1].is_mutable());
    assert_eq!(m.parameters()[1].rust_name(), "index_2");
    let ArrayBody::Index {
        parameter: 0,
        index,
    } = m.body()
    else {
        panic!()
    };
    assert_eq!(index.ty(), PrimitiveType::I32);
    assert!(matches!(index.kind(),csharp_to_rust::ir::ExprKind::Update(_,name) if name=="index_2"));
    let generated = emit_array_method(&m);
    assert_eq!(generated.matches("wrapping_add").count(), 1);
    rust.push_str(&generated);
    for source in [
        "class C { public static int Offset(int[] a,int i)=>a[(i+=1)]; }",
        "class C { public static int Wrap(int[] a,int i)=>a[++i & 1]; }",
        "class C { public static int Negative(int[] a)=>a[-1]; }",
    ] {
        rust.push_str(&emit_array_method(&analyze_array_method(source).unwrap()));
    }
    let checks = r#"
        let a=[10,20,30,40];
        assert_eq!(offset(&a,0),20);
        assert_eq!(wrap(&a,i32::MAX),10);
        assert!(std::panic::catch_unwind(||negative(&a)).is_err());
        assert_eq!((read_int(&a,0),read_int(&a,3)),(10,40));
        assert_eq!(read_single(&[-0.0],0).to_bits(),(-0.0f32).to_bits());
        assert_eq!(read_double(&[3.25],0),3.25);
        assert!(read_flag(&[true],0));
        assert!(pick_flag(&[true,false],0));
        assert_eq!(pick(&a,&a,2),30);
        assert_eq!(pick(&[],&a,2),30);
        assert_eq!((post(&a,1),pre(&a,1),ordered(&a,1)),(20,30,40));
        for (slice,i,expected) in [
            (&a[..],i32::MIN,"negative or unrepresentable array index"),
            (&a[..],-1,"negative or unrepresentable array index"),
            (&a[..],4,"index out of bounds"),
            (&a[..],i32::MAX,"index out of bounds"),
            (&a[..0],0,"index out of bounds"),
        ] {
            let failure=std::panic::catch_unwind(||read_int(slice,i)).unwrap_err();
            let message=failure.downcast_ref::<String>().expect("expected bounds diagnostic");
            assert!(message.contains(expected),"{message}");
        }
    "#;
    for overflow in [true, false] {
        super::check_rust_with_overflow("array_index", &rust, Some(checks), overflow);
    }
}

#[test]
fn array_header_preserves_output_and_scalar_diagnostics() {
    use csharp_to_rust::{
        Parameter, TranspiledMethod, analyze_method, analyze_program, transpile, transpile_method,
    };
    let source = "class C { [Kernel] public static int At(int Data, int[] data) => data[Data]; }";
    let method = analyze_array_method(source).unwrap();
    assert_eq!(method.attributes(), ["Kernel"]);
    assert_eq!(method.parameters()[1].rust_name(), "data_2");
    assert_eq!(
        emit_array_method(&method),
        r#"pub fn at(data: i32, data_2: &[i32]) -> i32 {
    let _ = data;
    let _ = i32::try_from(data_2.len()).expect("array length exceeds Int32");
    let index: i32 = data;
    data_2[usize::try_from(index).expect("negative or unrepresentable array index")]
}
"#
    );
    let column = source.find("int[]").unwrap() + 1;
    for err in [
        analyze_method(source).unwrap_err(),
        analyze_program(source).unwrap_err(),
        transpile(source).unwrap_err(),
        transpile_method(source).unwrap_err(),
    ] {
        assert_eq!(
            err.message(),
            format!("arrays are not supported at line 1, column {column}")
        );
        assert_eq!(err.feature_id(), Some("array_type"));
    }
    let duplicate = "class C {public static int F(int[] a, string a)=>a.Length;}";
    assert_eq!(
        analyze_array_method(duplicate).unwrap_err().message(),
        format!(
            "duplicate parameter at line 1, column {}",
            duplicate.find("a)").unwrap() + 1
        )
    );
    let id = transpile_method("class C {public static int Id(int x)=>x;}").unwrap();
    assert_eq!(
        id,
        TranspiledMethod {
            csharp_name: "Id".into(),
            rust_name: "id".into(),
            parameters: vec![Parameter {
                name: "x".into(),
                primitive_type: PrimitiveType::I32
            }],
            return_type: PrimitiveType::I32,
            attributes: vec![],
            rust_source: "pub fn id(x: i32) -> i32 {\n    x\n}\n".into()
        }
    );
    for body in [
        "return a.Length + 1;",
        "int n=a.Length; return n;",
        "return a[a.Length-1];",
    ] {
        let input = format!("class C {{ public static int F(int[] a) {{ {body} }} }}");
        assert!(analyze_array_method(&input).is_err());
    }
}

pub(super) const SUM: &str = include_str!("../../examples/array_sum.cs");
#[test]
fn composed_array_methods() {
    use csharp_to_rust::{arrays::v2, ir::Statement};
    let sum = v2::analyze_method(SUM).unwrap();
    assert_eq!(sum.csharp_name(), "Sum");
    assert_eq!(sum.rust_name(), "sum");
    assert_eq!(sum.return_type(), PrimitiveType::I32);
    assert_eq!(sum.accessors().len(), 2);
    assert!(analyze_array_method(SUM).is_err());
    assert!(csharp_to_rust::analyze_method(SUM).is_err());
    assert!(csharp_to_rust::analyze_program(SUM).is_err());
    let at =
        v2::analyze_method("class C {public static float At(int i,float[] a)=>a[i];}").unwrap();
    let [Statement::Return(expr)] = at.body() else {
        panic!()
    };
    let (operation, Some(index)) = v2::read(expr).unwrap() else {
        panic!()
    };
    assert_eq!(operation, v2::Access::Index(1));
    assert_eq!(index.ty(), PrimitiveType::I32);
    assert_eq!(expr.ty(), PrimitiveType::F32);
    assert_eq!(at.accessors()[0].access(), operation);
    assert_eq!(at.accessors()[0].result_type(), expr.ty());
    assert!(v2::read(index).is_none());
    let guard = v2::analyze_method(
        "class C { public static int Guard(int[] a,int i)=>i>=0 && i<a.Length ? a[i] : 0; }",
    )
    .unwrap();
    let rust = format!(
        "#![deny(warnings)]\n{}{}",
        v2::emit_method(&sum),
        v2::emit_method(&guard)
    );
    for checks in [true, false] {
        super::check_rust_with_overflow(
            "composed_sum",
            &rust,
            Some(
                r#"
assert_eq!(sum(&[]),0);
assert_eq!(sum(&[7]),7);
assert_eq!(sum(&[-1,5,-8]),-4);
assert_eq!(sum(&[i32::MAX,1]),i32::MIN);
assert_eq!(sum(&[i32::MIN,-1]),i32::MAX);
assert_eq!(guard(&[],0),0);
assert_eq!(guard(&[9],i32::MIN),0);
assert_eq!(guard(&[9],i32::MAX),0);
assert_eq!(guard(&[9],0),9);
"#,
            ),
            checks,
        );
    }
}
#[test]
fn composition_rejects_invalid_flow_and_array_uses() {
    for body in [
        "int x;if(a.Length>0)x=a[0];return x;",
        "if(a.Length>0)return a[0];",
        "a[0]=1;return 1;",
        "a=null;return 1;",
        "a=new int[2];return a.Length;",
        "return a==a?1:2;",
        "return F(a);",
        "return a[a.Length];",
        "int a=0;return a;",
        "return a;",
    ] {
        let source = format!("class C {{ public static int F(int[] a) {{ {body} }} }}");
        assert!(
            csharp_to_rust::arrays::v2::analyze_method(&source).is_err(),
            "{body}"
        );
    }
}

pub(super) const WIDE_CHOICE: &str = "class WideChoice { public static double ChooseWide(float[] a,double[] b,int i,bool first) => first ? (double)a[i] : b[i]; }";

#[test]
fn ternary_widening_cast_is_warning_free() {
    use csharp_to_rust::arrays::v2;
    let method = v2::analyze_method(WIDE_CHOICE).unwrap();
    let rust = format!("#![deny(warnings)]\n{}", v2::emit_method(&method));
    super::check_rust_with_overflow(
        "wide_choice",
        &rust,
        Some(
            r#"
assert_eq!(choose_wide(&[-0.0],&[],0,true).to_bits(),(-0.0f64).to_bits());
assert_eq!(choose_wide(&[],&[1.25],0,false),1.25);
"#,
        ),
        true,
    );
}

pub(super) const FORWARD: &str = include_str!("../../examples/forward.cs");
#[test]
fn checked_forwarding() {
    use csharp_to_rust::{
        arrays::v2::{self, ArgumentRef},
        ir::Statement,
    };
    let p = v2::analyze_program(FORWARD).unwrap();
    assert_eq!(p.class_name(), "Forward");
    let run = p.methods().nth(2).unwrap();
    assert_eq!(run.csharp_name(), "Run");
    let [Statement::Return(expr)] = run.body() else {
        panic!()
    };
    let call = v2::call(expr).unwrap();
    assert_eq!(call.target(), 3);
    assert_eq!(call.result_type(), PrimitiveType::I32);
    let args = call.arguments().collect::<Vec<_>>();
    assert!(matches!(
        args.as_slice(),
        [
            ArgumentRef::Slice {
                caller_parameter: 1,
                element: PrimitiveType::I32
            },
            ArgumentRef::Scalar(_),
            ArgumentRef::Slice {
                caller_parameter: 1,
                element: PrimitiveType::I32
            },
            ArgumentRef::Scalar(_)
        ]
    ));
    assert!(csharp_to_rust::analyze_program(FORWARD).is_err());
    assert!(v2::analyze_method(FORWARD).is_err());
    let rust = format!("#![deny(warnings)]\n{}", v2::emit_program(&p));
    assert_eq!(
        rust.matches("array length exceeds Int32").count(),
        p.methods()
            .flat_map(|m| m.parameters())
            .filter(|p| matches!(p.kind(), ParameterKind::ReadOnlyArray(_)))
            .count()
    );
    for checks in [true, false] {
        super::check_rust_with_overflow(
            "forward",
            &rust,
            Some(
                "assert_eq!(collision(&[2],&[5]),6);assert_eq!(run(0,&[4,7]),13);assert_eq!(guarded(&[]),42);assert_eq!(reverse(&[2],&[5]),3);assert_eq!(empty(&[]),7);",
            ),
            checks,
        );
    }
}

#[test]
fn host_program_views_and_execution() {
    use csharp_to_rust::{
        arrays::{v2, v3},
        ir::{BinaryOp, Statement, UpdateOp},
    };
    let source = include_str!("../../examples/cells.cs");
    assert!(v2::analyze_program(source).is_err());
    assert!(csharp_to_rust::analyze_program(source).is_err());
    let program = v3::analyze_program(source).unwrap();
    assert_eq!(program.class_name(), "Cells");
    let mut methods = program.methods();
    let run = methods.next().unwrap();
    assert_eq!(
        run.parameters().next().unwrap().kind(),
        v3::ParameterKind::Cells(PrimitiveType::I32)
    );
    let [Statement::Return(expr)] = run.body() else {
        panic!()
    };
    let call = v3::call(expr).unwrap();
    assert_eq!(call.target(), 1);
    assert_eq!(call.arguments().len(), 2);
    for arg in call.arguments() {
        assert!(matches!(
            arg,
            v3::ArgumentRef::Slice {
                caller_parameter: 0,
                element: PrimitiveType::I32
            }
        ));
    }
    let mix = methods.next().unwrap();
    let [Statement::Return(expr)] = mix.body() else {
        panic!()
    };
    let cloned = expr.clone();
    let op = v3::mutation(&cloned).unwrap();
    assert!(v3::call(expr).is_none() && v3::read(expr).is_none());
    assert_eq!(op.operation, v3::Operation::Compound(BinaryOp::Add));
    assert_eq!(op.parameter, 0);
    assert_eq!(op.index.ty(), PrimitiveType::I32);
    assert_eq!(op.element, PrimitiveType::I32);
    let mut rhs = op.rhs.unwrap();
    while let csharp_to_rust::ir::ExprKind::Group(inner) = rhs.kind() {
        rhs = inner;
    }
    let nested = v3::mutation(rhs).unwrap();
    assert_eq!(nested.parameter, 1);
    assert_eq!(nested.operation, v3::Operation::Assign);
    let single = methods.find(|m| m.csharp_name() == "Single").unwrap();
    let [Statement::Return(expr)] = single.body() else {
        panic!()
    };
    let op = v3::mutation(expr).unwrap();
    assert_eq!(op.operation, v3::Operation::Update(UpdateOp::PostIncrement));
    assert!(op.rhs.is_none());
    let rust = format!("#![deny(warnings)]\n{}", v3::emit_program(&program));
    for checks in [true, false] {
        super::check_rust_with_overflow(
            "host_program",
            &rust,
            Some(
                r#"
let mut data=[3];
let x=std::cell::Cell::from_mut(&mut data[..]).as_slice_of_cells();
assert_eq!(run(x),8);
assert_eq!(data,[8]);
"#,
            ),
            checks,
        );
    }
}

#[test]
fn host_program_rejects_unsupported_mutations() {
    use csharp_to_rust::{ErrorCategory, arrays::v3};
    for (statement, part) in [
        ("f[0]+=1;", "1"),
        ("a[0]*=1.5;", "1.5"),
        ("a[true]=1;", "true"),
        ("b[0]++;", "++"),
    ] {
        let source = format!(
            "class C {{ public static int F(float[] f,int[] a,bool[] b) {{ {statement} return 0; }} }}"
        );
        let err = v3::analyze_program(&source).unwrap_err();
        assert_eq!(err.category(), ErrorCategory::Type);
        let span = err.span().unwrap();
        assert_eq!(&source[span.start.byte..span.end.byte], part);
    }
    for body in [
        "a=null;",
        "a=new int[2];",
        "a=b;",
        "a[a[0]]=1;",
        "a[0]=a==b?1:2;",
        "a[0]=F(a,b);",
    ] {
        let source =
            format!("class C {{ public static int F(int[] a,int[] b) {{ {body} return 0; }} }}");
        assert!(v3::analyze_program(&source).is_err(), "{body}");
    }
}

#[test]
fn scoped_bindings_and_arguments() {
    use csharp_to_rust::{
        arrays::{
            scoped::{self, ArgumentRef, Origin},
            v3,
        },
        ir::Statement,
    };
    let source = include_str!("../../examples/scratch.cs");
    assert!(v3::analyze_program(source).is_err());
    let program = scoped::analyze_program(source).unwrap();
    assert_eq!(program.class_name(), "Scratch");
    let run = program.methods().next().unwrap();
    let [decl, Statement::Expression(store), Statement::Return(call)] = run.body() else {
        panic!()
    };
    let alloc = scoped::allocation(decl).unwrap();
    assert_eq!(alloc.element, PrimitiveType::I32);
    assert_eq!(alloc.length.ty(), PrimitiveType::I32);
    let local = Origin::Local(alloc.id);
    let write = scoped::mutation(store).unwrap();
    assert_eq!(write.origin, Origin::Parameter(0));
    assert_eq!(scoped::read(write.rhs.unwrap()).unwrap().0, local);
    let callee = scoped::call(call).unwrap();
    assert_eq!(callee.target(), 1);
    let origins: Vec<_> = callee
        .arguments()
        .map(|a| match a {
            ArgumentRef::Slice { origin, .. } => origin,
            _ => panic!(),
        })
        .collect();
    assert_eq!(origins, [local, local, Origin::Parameter(0)]);
    let fresh = program
        .methods()
        .find(|m| m.csharp_name() == "Probe")
        .unwrap();
    assert_eq!(fresh.parameters().len(), 5);
    let rust = format!("#![deny(warnings)]\n{}", scoped::emit_program(&program));
    for checks in [true, false] {
        super::check_rust_with_overflow(
            "scoped_public",
            &rust,
            Some(
                r#"
let mut output=[0,0];
let view=std::cell::Cell::from_mut(&mut output[..]).as_slice_of_cells();
assert_eq!(run(view,2),5);
assert_eq!(output,[2,5]);
assert_eq!(fresh(4),4);
"#,
            ),
            checks,
        );
    }
}
#[test]
fn scoped_local_ids_survive_cloning_and_reject_escape() {
    use csharp_to_rust::{arrays::scoped, ir::Statement};
    let p=scoped::analyze_program("class C { public static int F(){ {int[] a=new int[1];a[0]++;} {int[] a=new int[1];return a[0];} } }").unwrap();
    let m = p.methods().next().unwrap();
    let [Statement::Block(first), Statement::Block(second)] = m.body() else {
        panic!()
    };
    let x = scoped::allocation(&first[0]).unwrap().id;
    let y = scoped::allocation(&second[0]).unwrap().id;
    assert_ne!(x, y);
    let Statement::Expression(update) = &first[1] else {
        panic!()
    };
    assert_eq!(
        scoped::mutation(&update.clone()).unwrap().origin,
        scoped::Origin::Local(x)
    );
    let Statement::Return(read) = &second[1] else {
        panic!()
    };
    assert_eq!(scoped::read(read).unwrap().0, scoped::Origin::Local(y));
    for body in [
        "int[] a=new int[-1];return 0;",
        "int[] a=new int[n++];return 0;",
        "int[] a=new int[n];return a;",
        "{int[] a=new int[1];}return a.Length;",
        "int[] a=new int[1];int[] b=a;return b[0];",
    ] {
        let s = format!("class C {{public static int F(int n){{{body}}}}}");
        assert!(scoped::analyze_program(&s).is_err(), "{body}");
    }
}
