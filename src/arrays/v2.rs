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

/// Checked class with at least one read-only slice input.
///
/// ```compile_fail
/// use csharp_to_rust::arrays::v2::Program;
/// fn forge(p:&mut Program){p.methods.clear();}
/// ```
#[derive(Debug)]
pub struct Program {
    class_name: String,
    methods: Vec<Method>,
}
impl Program {
    /// Source class identifier.
    pub fn class_name(&self) -> &str {
        &self.class_name
    }
    /// Methods in declaration order. Only the complete program can be emitted.
    pub fn methods(&self) -> impl ExactSizeIterator<Item = MethodRef<'_>> {
        self.methods.iter().map(MethodRef)
    }
}
/// A method borrowed from its defining program.
#[derive(Debug, Clone, Copy)]
pub struct MethodRef<'a>(&'a Method);

impl<'a> MethodRef<'a> {
    /// Original method identifier.
    pub fn csharp_name(&self) -> &'a str {
        &self.0.csharp_name
    }
    /// Generated function identifier.
    pub fn rust_name(&self) -> &'a str {
        &self.0.rust_name
    }
    /// Source attributes in order.
    pub fn attributes(&self) -> &'a [String] {
        &self.0.attributes
    }
    /// All inputs in source order.
    pub fn parameters(&self) -> &'a [ArrayParameter] {
        &self.0.parameters
    }
    /// Checked scalar result.
    pub fn return_type(&self) -> PrimitiveType {
        self.0.result
    }
    /// Statements after lowering reads to local names and calls. See [read].
    pub fn body(&self) -> &'a [Statement] {
        &self.0.body
    }
    /// Local bindings used by the body.
    pub fn accessors(&self) -> &'a [Accessor] {
        &self.0.accessors
    }
}
/// One checked actual in formal order.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub enum ArgumentRef<'a> {
    /// Checked scalar after coercion.
    Scalar(&'a Expr),
    /// Shared input of the caller.
    Slice {
        /// Zero-based position among all caller inputs.
        caller_parameter: usize,
        /// Exact element type.
        element: PrimitiveType,
    },
}
/// A same-class call. Legacy expression walkers visit only the scalar children.
#[derive(Debug, Clone, Copy)]
pub struct CallRef<'a> {
    info: &'a crate::ir::ProgramCall,
    children: &'a [Expr],
    result: PrimitiveType,
}
impl<'a> CallRef<'a> {
    /// Zero-based declaration ordinal.
    pub fn target(&self) -> usize {
        self.info.target
    }
    /// Scalar result before any surrounding conversion.
    pub fn result_type(&self) -> PrimitiveType {
        self.result
    }
    /// All arguments in evaluation order, including repeated slices.
    pub fn arguments(&self) -> impl ExactSizeIterator<Item = ArgumentRef<'a>> {
        let children = self.children;
        self.info.slots.iter().map(move |slot| match slot {
            crate::ir::ArgumentSlot::Scalar(i) => ArgumentRef::Scalar(&children[*i]),
            crate::ir::ArgumentSlot::Slice {
                origin: crate::ir::Origin::Parameter(caller_parameter),
                element,
                ..
            } => ArgumentRef::Slice {
                caller_parameter: *caller_parameter,
                element: *element,
            },
            crate::ir::ArgumentSlot::Slice { .. } => unreachable!("local slot excluded by call"),
        })
    }
}
/// Identify a program call by checked metadata, excluding local array readers.
pub fn call(expr: &Expr) -> Option<CallRef<'_>> {
    let info = expr.program_call.as_deref()?;
    if info.slots.iter().any(|slot| {
        matches!(
            slot,
            crate::ir::ArgumentSlot::Slice {
                origin: crate::ir::Origin::Local(_),
                ..
            }
        )
    }) {
        return None;
    }
    let ExprKind::Call { arguments, .. } = expr.kind() else {
        unreachable!()
    };
    Some(CallRef {
        info,
        children: arguments,
        result: expr.ty(),
    })
}
/// Emit all functions in declaration order with shared slice parameters.
pub fn emit_program(program: &Program) -> String {
    program
        .methods
        .iter()
        .map(emit_method)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Check one class of scalar-returning public static methods with positional
/// same-class calls and at least one array input. Cycles are rejected.
pub fn analyze_program(source: &str) -> Result<Program, Error> {
    check_program(source, false)
}

pub(super) fn check_program(source: &str, cells: bool) -> Result<Program, Error> {
    check_with_locals(source, cells, false)
}

pub(super) fn check_with_locals(source: &str, cells: bool, scoped: bool) -> Result<Program, Error> {
    let tree = crate::check::parse(source)?;
    let class = crate::features::method::single_class(tree.root_node())?;
    let headers = if scoped {
        crate::features::arrays::collect_headers(class, source, true)?
    } else {
        crate::features::arrays::program_headers(class, source)?
    };
    let mut methods = Vec::with_capacity(headers.len());
    let mut edges = Vec::with_capacity(headers.len());
    for mut h in headers {
        h.scope.cell_arrays = cells;
        h.scope.scratch_count = scoped.then_some(0);
        let (method, targets) = check_body(h, source)?;
        methods.push(method);
        edges.push(targets);
    }
    crate::features::calls::reject_cycles(&edges, class)?;
    let name = class
        .child_by_field_name("name")
        .ok_or_else(|| "missing class name".to_string())?;
    Ok(Program {
        class_name: crate::check::node_text(name, source).into(),
        methods,
    })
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
    emit_body(m, false)
}
pub(super) fn emit_cells(program: &Program) -> String {
    program
        .methods
        .iter()
        .map(|m| emit_body(m, true))
        .collect::<Vec<_>>()
        .join("\n")
}

fn emit_body(m: &Method, cells: bool) -> String {
    let mut out = emit_header(
        &m.rust_name,
        &m.parameters,
        m.result,
        None,
        &m.accessors,
        cells,
    );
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
        let methods = analyze_program(source).unwrap().methods;
        assert!(methods[0].parameters[0].is_mutable());
        let [Statement::Return(expr)] = methods[0].body() else {
            panic!()
        };
        let copy = expr.clone();
        let slice = Slice {
            rust_name: "a".into(),
            origin: crate::ir::Origin::Parameter(1),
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
        analyze_program(&source("return F(x=1,a,G(x));")).unwrap();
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
            assert!(analyze_program(&source(body)).is_err(), "{body}");
        }
        assert!(analyze_program("class C {public static int A(int[] a)=>true?1:B(a);public static int B(int[] a)=>A(a);}").is_err());
    }
}

#[cfg(test)]
mod stores;

#[cfg(test)]
mod scratch;
