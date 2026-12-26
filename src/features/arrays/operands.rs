use super::*;
use crate::ir::Statement;

fn checked(method: &str) -> Result<(Vec<Statement>, Vec<Accessor>, String), Error> {
    let source = format!("class C {{ public static {method} }}");
    let tree = crate::check::parse(&source)?;
    let Header {
        body,
        mut scope,
        mut parameters,
        rust_name,
        result,
        ..
    } = header(tree.root_node(), &source)?;
    scope.composition.set(true);
    let mut writes = HashSet::new();
    let statements = if body.kind() == "block" {
        let mut flow = Flow::with_parameters(&scope);
        crate::check::check_statements(body, &source, &mut scope, result, &mut flow, &mut writes)?
    } else {
        crate::features::method::check_expression_body(body, &source, &scope, &mut writes, result)?
    };
    for p in &mut parameters {
        p.mutable = writes.contains(&p.rust_name);
    }
    let accessors = scope.accessors.into_inner();
    let mut out = emit_header(&rust_name, &parameters, result, None, &accessors);
    crate::emit::emit_statements(&statements, &mut out, 1);
    out.push_str("}\n");
    Ok((statements, accessors, out))
}

#[test]
fn cloned_reads_keep_typed_origin_and_widening() {
    let (body, helpers, code) = checked("double ReadAt(int i, int[] a) => a[i++];").unwrap();
    assert_eq!(helpers.len(), 1);
    assert_eq!(helpers[0].access, Access::Index(1));
    assert_eq!(helpers[0].result, PrimitiveType::I32);
    let [Statement::Return(expr)] = body.as_slice() else {
        panic!()
    };
    let copy = expr.clone();
    assert_eq!(copy.ty(), PrimitiveType::F64);
    assert_eq!(copy.access, None);
    let ExprKind::Widen(inner) = copy.kind() else {
        panic!()
    };
    assert_eq!(inner.access, Some(Access::Index(1)));
    let ExprKind::Call { arguments, .. } = inner.kind() else {
        panic!()
    };
    assert_eq!(arguments.len(), 1);
    assert_eq!(arguments[0].ty(), PrimitiveType::I32);
    assert!(matches!(arguments[0].kind(),ExprKind::Update(_,name) if name=="i"));
    assert!(code.contains("mut i: i32"));
    assert_eq!(code.matches("wrapping_add").count(), 1);
    let (body, _, _) = checked("int Size(int[] a)=>a.Length;").unwrap();
    let Statement::Return(expr) = &body[0] else {
        panic!()
    };
    assert_eq!(expr.clone().access, Some(Access::Length(0)));
}

#[test]
fn operands_reuse_scalar_flow_and_stay_lazy() {
    let (_,helpers,pair)=checked("int Pair(int[] index,int i,int Read,int Length) => index.Length + index[i++] + index[i] + Read + Length;").unwrap();
    assert_eq!(helpers.len(), 2);
    assert_eq!(helpers[0].name, "length_2");
    assert_eq!(helpers[1].name, "read_2");
    let mut rust = format!("#![deny(warnings)]\n{pair}");
    for method in [
        "bool Safe(int[] a,int i) => i >= 0 && i < a.Length && a[i] > 0;",
        "bool Either(bool[] a) => a.Length == 0 || a[0];",
        "double Select(bool take,int[] a,int i) => take ? a[i] : 0;",
        "int Both(int[] a,int[] b) {int read=1; int x=a[read]; int Length=b.Length; return x+b[0]+Length;}",
        "int Distinct(int[] a,int[] b){int first=a[0]; int Read=1; return first+b[Read];}",
        "int Assign(int[] a){int i; return a[i=1]+i;}",
        "int CloneStep(int[] a){int i; int guard=0; for(i=0;i<3 && guard<5;i+=a[0]) {guard++; if(i==1) continue;} return i*10+guard;}",
    ] {
        rust.push_str(&checked(method).unwrap().2);
    }
    let assertions = r#"
        assert_eq!(pair(&[10,20,40],0,1,2),36);
        assert!(!safe(&[],0));
        assert!(!safe(&[2],-1));
        assert!(safe(&[2],0));
        assert!(either(&[]));
        assert_eq!(select(false,&[],i32::MIN),0.0);
        assert_eq!(select(true,&[7],0),7.0);
        assert_eq!(both(&[2,5],&[8]),14);
        assert_eq!(distinct(&[10],&[3,5]),15);
        assert_eq!(assign(&[0,8]),9);
        assert_eq!(clone_step(&[1]),33);
    "#;
    for overflow in [true, false] {
        crate::rustc::check_rust_with_overflow(
            "internal_array_reads",
            &rust,
            Some(assertions),
            overflow,
        );
    }
}

#[test]
fn composition_rejects_unsupported_reads_and_writes() {
    for body in [
        "return a;",
        "return a[a[0]];",
        "return a[a.Length];",
        "return a[true];",
        "return a[1.0f];",
        "return a[Other()];",
        "return Other(a);",
        "return a[0]++;",
        "a[0]=2; return 0;",
        "a.Length=1; return 0;",
        "a[0]; return 1;",
        "return a[i,j];",
        "int i; return a[i];",
        "int i; bool b=flag && a[i=0]>0; return i;",
    ] {
        let method = format!("int F(int[] a, bool flag) {{ {body} }}");
        assert!(checked(&method).is_err(), "{method}");
    }
}
