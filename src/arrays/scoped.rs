//! Non-escaping host scratch arrays with the [super::v3] Cell caller contract.
//! Each explicit local owns a fresh zero-filled buffer until its block ends.
//! Inspect [allocation] before interpreting expression statements. Use [read],
//! [mutation] and [call] for the origin of each array operand.

use super::v2;
pub use super::v3::{MethodRef, Operation, ParameterKind, ParameterRef};
use crate::{
    Error, PrimitiveType,
    ir::{self, Expr, ExprKind, Statement},
};

/// Checked class. Only complete programs can be emitted.
///
/// ```compile_fail
/// use csharp_to_rust::arrays::{scoped,v3};
/// fn bypass(p:v3::Program) { let _ = scoped::Program(p); }
/// ```
#[derive(Debug)]
pub struct Program(v2::Program);
impl Program {
    /// Original class identifier.
    pub fn class_name(&self) -> &str {
        self.0.class_name()
    }
    /// Methods in declaration order, sharing the v3 host parameter ABI.
    pub fn methods(&self) -> impl ExactSizeIterator<Item = MethodRef<'_>> {
        self.0.methods().map(MethodRef)
    }
}
/// Check a class allowing explicit `T[]` locals initialized by `new T[n]`.
/// Lengths are signed decimal int literals or assigned int variables.
pub fn analyze_program(source: &str) -> Result<Program, Error> {
    v2::check_with_locals(source, true, true).map(Program)
}
/// Emit host Rust using checked lengths and borrowed slices of cells.
/// Negative lengths, layout errors, failed reservations and invalid indices panic.
pub fn emit_program(program: &Program) -> String {
    v2::emit_cells(&program.0)
}

/// Identity of one declaration within its method, shared by all its loop iterations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalId(crate::features::scratch::LocalId);
/// Source of an array operand in the current method.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Origin {
    /// Zero-based ordinal among all method inputs.
    Parameter(usize),
    /// Lexically scoped owner.
    Local(LocalId),
}
fn origin(id: ir::Origin) -> Origin {
    match id {
        ir::Origin::Parameter(i) => Origin::Parameter(i),
        ir::Origin::Local(id) => Origin::Local(LocalId(id)),
    }
}

/// A declaration at its execution site.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct AllocationRef<'a> {
    /// Method-local declaration identity.
    pub id: LocalId,
    /// Generated binding name.
    pub rust_name: &'a str,
    /// Exact element type.
    pub element: PrimitiveType,
    /// Checked signed length expression.
    pub length: &'a Expr,
}
/// Identify a declaration carried by a lowered expression statement.
pub fn allocation(statement: &Statement) -> Option<AllocationRef<'_>> {
    let Statement::Expression(length) = statement else {
        return None;
    };
    let binding = length.allocation.as_ref()?;
    Some(AllocationRef {
        id: LocalId(binding.id),
        rust_name: &binding.rust_name,
        element: binding.element,
        length,
    })
}
/// Read origin and optional index. Length has no index. The expression type
/// is the scalar result before any surrounding conversion.
pub fn read(expr: &Expr) -> Option<(Origin, Option<&Expr>)> {
    if let Some(id) = expr.local_read {
        let index = match expr.kind() {
            ExprKind::Name(_) => None,
            ExprKind::Call { arguments, .. } => Some(&arguments[0]),
            _ => unreachable!(),
        };
        return Some((Origin::Local(LocalId(id)), index));
    }
    let (access, index) = v2::read(expr)?;
    let (v2::Access::Length(i) | v2::Access::Index(i)) = access;
    Some((Origin::Parameter(i), index))
}

/// A checked array write.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct MutationRef<'a> {
    /// Target binding.
    pub origin: Origin,
    /// Element and expression type.
    pub element: PrimitiveType,
    /// Store or update operation.
    pub operation: Operation,
    /// Signed index.
    pub index: &'a Expr,
    /// Checked right operand, absent for updates.
    pub rhs: Option<&'a Expr>,
}
/// Inspect an element write without interpreting generated identifiers.
pub fn mutation(expr: &Expr) -> Option<MutationRef<'_>> {
    let place = expr.store.as_ref()?;
    let ExprKind::Call { arguments, .. } = expr.kind() else {
        unreachable!()
    };
    Some(MutationRef {
        origin: origin(place.origin),
        element: place.element,
        operation: place.op.into(),
        index: &arguments[0],
        rhs: arguments.get(1),
    })
}

/// Checked actual in evaluation order.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub enum ArgumentRef<'a> {
    /// Converted scalar.
    Scalar(&'a Expr),
    /// Shared, nonescaping cell slice.
    Slice {
        /// Caller binding.
        origin: Origin,
        /// Exact element type.
        element: PrimitiveType,
    },
}
/// Same-class call, including forwarded locals.
#[derive(Debug, Clone, Copy)]
pub struct CallRef<'a> {
    info: &'a ir::ProgramCall,
    children: &'a [Expr],
    result: PrimitiveType,
}
impl<'a> CallRef<'a> {
    /// Zero-based method ordinal.
    pub fn target(&self) -> usize {
        self.info.target
    }
    /// Scalar return type.
    pub fn result_type(&self) -> PrimitiveType {
        self.result
    }
    /// All actuals, including duplicate aliases omitted from raw scalar children.
    pub fn arguments(&self) -> impl ExactSizeIterator<Item = ArgumentRef<'a>> {
        let children = self.children;
        self.info.slots.iter().map(move |slot| match slot {
            ir::ArgumentSlot::Scalar(i) => ArgumentRef::Scalar(&children[*i]),
            ir::ArgumentSlot::Slice {
                origin: id,
                element,
                ..
            } => ArgumentRef::Slice {
                origin: origin(*id),
                element: *element,
            },
        })
    }
}
/// Identify a resolved call, excluding reads and writes.
pub fn call(expr: &Expr) -> Option<CallRef<'_>> {
    let info = expr.program_call.as_deref()?;
    let ExprKind::Call { arguments, .. } = expr.kind() else {
        unreachable!()
    };
    Some(CallRef {
        info,
        children: arguments,
        result: expr.ty(),
    })
}
