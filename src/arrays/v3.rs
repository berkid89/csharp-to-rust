//! Single-threaded host programs with stable, non-null arrays.
//!
//! Supply one shared `&[core::cell::Cell<T>]` per distinct buffer. Reuse the
//! same view for aliases. Distinct buffers must be disjoint. Do not resize,
//! concurrently access or share partially overlapping views. No GPU ABI.
//! Bounds and integer arithmetic failures panic. Earlier writes persist.

use super::v2;
pub use super::v2::{Access, Accessor, ArgumentRef, CallRef, call, read};
use crate::{
    Error, PrimitiveType,
    ir::{self, Expr, ExprKind, Statement, StoreOp},
};

/// Checked program. Its methods cannot be emitted independently.
///
/// ```compile_fail
/// use csharp_to_rust::arrays::v3::Program;
/// fn forge(p:&mut Program){p.0.methods.clear();}
/// ```
#[derive(Debug)]
pub struct Program(v2::Program);
impl Program {
    /// Original class name.
    pub fn class_name(&self) -> &str {
        self.0.class_name()
    }
    /// Borrowed methods in declaration order.
    pub fn methods(&self) -> impl ExactSizeIterator<Item = MethodRef<'_>> {
        self.0.methods().map(MethodRef)
    }
}

/// One method in a checked host program.
#[derive(Debug, Clone, Copy)]
pub struct MethodRef<'a>(pub(super) v2::MethodRef<'a>);
impl<'a> MethodRef<'a> {
    /// Original identifier.
    pub fn csharp_name(&self) -> &'a str {
        self.0.csharp_name()
    }
    /// Generated function identifier.
    pub fn rust_name(&self) -> &'a str {
        self.0.rust_name()
    }
    /// Source attributes in order.
    pub fn attributes(&self) -> &'a [String] {
        self.0.attributes()
    }
    /// Inputs in source order, including scalar and cell parameters.
    pub fn parameters(&self) -> impl ExactSizeIterator<Item = ParameterRef<'a>> {
        self.0.parameters().iter().map(ParameterRef)
    }
    /// Checked scalar result.
    pub fn return_type(&self) -> PrimitiveType {
        self.0.return_type()
    }
    /// Inspect lowered expressions with [mutation], [read] and [call].
    /// Raw call children alone omit forwarded slices.
    pub fn body(&self) -> &'a [Statement] {
        self.0.body()
    }
    /// Length and element reader bindings.
    pub fn accessors(&self) -> &'a [Accessor] {
        self.0.accessors()
    }
}

/// Host input representation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ParameterKind {
    /// By-value scalar.
    Scalar(PrimitiveType),
    /// Shared slice of cells, even for a read-only helper.
    Cells(PrimitiveType),
}
/// A checked method input.
#[derive(Debug, Clone, Copy)]
pub struct ParameterRef<'a>(&'a ir::ArrayParameter);
impl<'a> ParameterRef<'a> {
    /// Original parameter identifier.
    pub fn csharp_name(&self) -> &'a str {
        self.0.csharp_name()
    }
    /// Generated binding.
    pub fn rust_name(&self) -> &'a str {
        self.0.rust_name()
    }
    /// Whether the scalar binding needs Rust mutability. Cell writes never rebind a slice.
    pub fn is_mutable(&self) -> bool {
        self.0.is_mutable()
    }
    /// Checked input representation.
    pub fn kind(&self) -> ParameterKind {
        match self.0.kind() {
            ir::ParameterKind::Scalar(t) => ParameterKind::Scalar(t),
            ir::ParameterKind::ReadOnlyArray(t) => ParameterKind::Cells(t),
        }
    }
}

/// Checked operation on an element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Operation {
    /// Store after evaluating the converted right operand.
    Assign,
    /// Capture the old value before evaluating the right operand.
    Compound(ir::BinaryOp),
    /// Prefix or postfix increment or decrement.
    Update(ir::UpdateOp),
}
/// Borrowed operands. The index is evaluated exactly once.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct MutationRef<'a> {
    /// Zero-based position among all parameters.
    pub parameter: usize,
    /// Element and expression result type.
    pub element: PrimitiveType,
    /// Checked operation.
    pub operation: Operation,
    /// Signed scalar index.
    pub index: &'a Expr,
    /// Converted value for assignment, matching operand for compound, absent for update.
    pub rhs: Option<&'a Expr>,
}
/// Identify a mutation by checked metadata, including on cloned expressions.
pub fn mutation(expr: &Expr) -> Option<MutationRef<'_>> {
    let place = expr.store.as_ref()?;
    let ExprKind::Call { arguments, .. } = expr.kind() else {
        unreachable!()
    };
    let ir::Origin::Parameter(parameter) = place.origin else {
        return None;
    };
    Some(MutationRef {
        parameter,
        element: place.element,
        operation: place.op.into(),
        index: &arguments[0],
        rhs: arguments.get(1),
    })
}

/// Check a class using the v2 program subset plus element assignments,
/// matching numeric arithmetic compounds and prefix/postfix updates.
pub fn analyze_program(source: &str) -> Result<Program, Error> {
    v2::check_program(source, true).map(Program)
}
/// Emit the complete program using shared cell slices and checked lengths.
pub fn emit_program(program: &Program) -> String {
    v2::emit_cells(&program.0)
}

impl From<StoreOp> for Operation {
    fn from(op: StoreOp) -> Self {
        match op {
            StoreOp::Assign => Self::Assign,
            StoreOp::Compound(op) => Self::Compound(op),
            StoreOp::Update(op) => Self::Update(op),
        }
    }
}
