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
    let mut h = header(tree.root_node(), source)?;
    if !h
        .parameters
        .iter()
        .any(|p| matches!(p.kind(), ParameterKind::ReadOnlyArray(_)))
    {
        return Err("expected a read-only array parameter".to_string().into());
    }
    h.scope.composition.set(true);
    let (body, writes) = check_method_body(h.body, source, &mut h.scope, h.result)?;
    for p in &mut h.parameters {
        p.mutable = writes.contains(&p.rust_name);
    }
    Ok(Method {
        csharp_name: h.csharp_name.into(),
        rust_name: h.rust_name,
        attributes: h.attributes,
        parameters: h.parameters,
        result: h.result,
        body,
        accessors: h.scope.accessors.into_inner(),
    })
}
/// Emit a Rust function taking shared slices. Invalid lengths and indices panic.
pub fn emit_method(m: &Method) -> String {
    let mut out = emit_header(&m.rust_name, &m.parameters, m.result, None, &m.accessors);
    crate::emit::emit_statements(&m.body, &mut out, 1);
    out.push_str("}\n");
    out
}
