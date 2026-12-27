//! Checked read-only array operations in scalar method bodies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Read operation with zero-based receiver ordinal among all parameters.
#[non_exhaustive]
pub enum Access {
    /// Cached array length.
    Length(usize),
    /// Read a scalar element.
    Index(usize),
}

/// A checked binding in the array method prelude.
#[derive(Debug)]
pub struct Accessor {
    pub(crate) access: Access,
    pub(crate) name: String,
    pub(crate) result: PrimitiveType,
}

use crate::{
    Error, PrimitiveType,
    features::{
        arrays::{emit_header, header},
        method::check_method_body,
    },
    ir::{ArrayParameter, Expr, ExprKind, ParameterKind, Statement},
};

/// A checked method. Only analysis can populate the body and matching prelude.
///
/// ```compile_fail
/// use csharp_to_rust::arrays::v2::Method;
/// fn forge(method: &mut Method) { method.body.clear(); }
/// ```
#[derive(Debug)]
pub struct Method {
    csharp_name: String,
    rust_name: String,
    attributes: Vec<String>,
    parameters: Vec<ArrayParameter>,
    result: PrimitiveType,
    body: Vec<Statement>,
    accessors: Vec<Accessor>,
}
impl Method {
    /// Original method identifier.
    pub fn csharp_name(&self) -> &str {
        &self.csharp_name
    }
    /// Generated function identifier.
    pub fn rust_name(&self) -> &str {
        &self.rust_name
    }
    /// Source attributes in order.
    pub fn attributes(&self) -> &[String] {
        &self.attributes
    }
    /// All inputs in source order.
    pub fn parameters(&self) -> &[ArrayParameter] {
        &self.parameters
    }
    /// Checked scalar result.
    pub fn return_type(&self) -> PrimitiveType {
        self.result
    }
    /// Statements after lowering reads to local names and calls. See [read].
    pub fn body(&self) -> &[Statement] {
        &self.body
    }
    /// Local bindings used by the body.
    pub fn accessors(&self) -> &[Accessor] {
        &self.accessors
    }
}
impl Accessor {
    /// Operation including zero-based position among all parameters.
    pub fn access(&self) -> Access {
        self.access
    }
    /// Generated local binding.
    pub fn rust_name(&self) -> &str {
        &self.name
    }
    /// Scalar produced before any surrounding conversions.
    pub fn result_type(&self) -> PrimitiveType {
        self.result
    }
}
/// Identify a read by checked origin. The index expression is present only for
/// element reads. The expression's own type is the exact scalar read type.
pub fn read(expr: &Expr) -> Option<(Access, Option<&Expr>)> {
    let access = expr.access?;
    let index = match access {
        Access::Length(_) => None,
        Access::Index(_) => {
            let ExprKind::Call { arguments, .. } = expr.kind() else {
                unreachable!()
            };
            Some(&arguments[0])
        }
    };
    Some((access, index))
}
/// Check one public static scalar method with at least one non-null array input.
pub fn analyze_method(source: &str) -> Result<Method, Error> {
    let tree = crate::check::parse(source)?;
    let h = header(tree.root_node(), source)?;
    if !h
        .parameters
        .iter()
        .any(|p| matches!(p.kind(), ParameterKind::ReadOnlyArray(_)))
    {
        return Err("expected a read-only array parameter".to_string().into());
    }
    Ok(check_body(h, source)?.0)
}

// Private until emission can interleave checked slices and scalar children.
#[cfg_attr(not(test), allow(dead_code))]
fn check_program(source: &str) -> Result<Vec<Method>, Error> {
    let tree = crate::check::parse(source)?;
    let class = crate::features::method::single_class(tree.root_node())?;
    let headers = crate::features::arrays::program_headers(class, source)?;
    let mut methods = Vec::with_capacity(headers.len());
    let mut edges = Vec::with_capacity(headers.len());
    for h in headers {
        let (method, targets) = check_body(h, source)?;
        methods.push(method);
        edges.push(targets);
    }
    crate::features::calls::reject_cycles(&edges, class)?;
    Ok(methods)
}

fn check_body<'src>(
    mut h: crate::features::arrays::Header<'_, 'src>,
    source: &'src str,
) -> Result<(Method, std::collections::HashSet<usize>), Error> {
    h.scope.composition.set(true);
    let (body, writes) = check_method_body(h.body, source, &mut h.scope, h.result)?;
    for p in &mut h.parameters {
        p.mutable = writes.contains(&p.rust_name);
    }
    Ok((
        Method {
            csharp_name: h.csharp_name.into(),
            rust_name: h.rust_name,
            attributes: h.attributes,
            parameters: h.parameters,
            result: h.result,
            body,
            accessors: h.scope.accessors.into_inner(),
        },
        h.scope.calls.targets.into_inner(),
    ))
}
/// Emit a Rust function taking shared slices. Invalid lengths and indices panic.
pub fn emit_method(m: &Method) -> String {
    let mut out = emit_header(&m.rust_name, &m.parameters, m.result, None, &m.accessors);
    crate::emit::emit_statements(&m.body, &mut out, 1);
    out.push_str("}\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{
        ArgumentSlot::{Scalar, Slice},
        ProgramCall,
    };

    #[test]
    fn cloned_call_keeps_alias_slots_and_scalar_children() {
        let source = "class C {
 public static double Run(int i,int[] a)=>Mix(a,i++,a,a[i]);
 public static double Mix(int[] x,double old,int[] y,int next)=>old+next;
}";
        let methods = check_program(source).unwrap();
        assert!(methods[0].parameters[0].is_mutable());
        let [Statement::Return(expr)] = methods[0].body() else {
            panic!()
        };
        let copy = expr.clone();
        let slice = Slice {
            caller_parameter: 1,
            element: PrimitiveType::I32,
        };
        assert_eq!(
            copy.program_call.as_deref(),
            Some(&ProgramCall {
                target: 1,
                slots: vec![slice.clone(), Scalar(0), slice, Scalar(1)]
            })
        );
        let ExprKind::Call { arguments, .. } = copy.kind() else {
            panic!()
        };
        assert_eq!(arguments.len(), 2);
        assert!(matches!(arguments[0].kind(), ExprKind::Widen(_)));
        assert_eq!(arguments[0].ty(), PrimitiveType::F64);
        assert_eq!(arguments[1].access, Some(Access::Index(1)));
        assert!(arguments[1].program_call.is_none());
        assert!(crate::analyze_program(source).is_err());
        assert!(analyze_method(source).is_err());
    }

    #[test]
    fn scalar_flow_crosses_slice_slots() {
        let source = |body: &str| {
            format!(
                "class C {{
public static int Run(int[] a,float[] b) {{ int x; {body} }}
public static int F(int first,int[] data,int last)=>first+last;
public static int G(int i)=>i;
}}"
            )
        };
        check_program(&source("return F(x=1,a,G(x));")).unwrap();
        for body in [
            "return F(x,a,x=1);",
            "return F(1,b,2);",
            "return F(1,2,3);",
            "return F(a,a,2);",
            "return F(1,(a),2);",
            "return F(1,null,2);",
            "return F(1,true?a:a,2);",
            "return F(1,new int[1],2);",
            "return F(1,ref a,2);",
            "return F(1,data:a,last:2);",
            "return F(1,a);",
            "return C.F(1,a,2);",
            "return a[G(0)];",
            "F(1,a,2); return 0;",
            "return Run(a,b);",
            "return a;",
            "return F(1.5,a,2);",
        ] {
            assert!(check_program(&source(body)).is_err(), "{body}");
        }
        assert!(check_program("class C {public static int A(int[] a)=>true?1:B(a);public static int B(int[] a)=>A(a);}").is_err());
    }
}
