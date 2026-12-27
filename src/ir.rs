//! Read-only intermediate representation of checked C# methods and programs.
//!
//! Use [`crate::analyze_method`] or [`crate::analyze_program`]. Callers
//! can inspect them and pass them to [`crate::emit_rust`], but cannot build or
//! modify a method that skipped semantic checking.
//!
//! Expression names and `let` bindings keep the resolved Rust names. Parameters
//! also keep the original C# names.
//!
//! This is an early public API and may change in future 0.x releases.
//! Downstream tools can walk the typed tree without generating Rust first.

use super::PrimitiveType;

/// One checked class. Only [`crate::analyze_program`] constructs programs.
///
/// ```compile_fail
/// use csharp_to_rust::ir::Program;
/// let unchecked = Program { class_name: String::new(), methods: vec![] };
/// ```
#[derive(Debug)]
pub struct Program {
    pub(crate) class_name: String,
    pub(crate) methods: Vec<Method>,
}

impl Program {
    /// The original C# class name.
    pub fn class_name(&self) -> &str {
        &self.class_name
    }

    /// Checked methods in declaration order, with unique Rust function names.
    pub fn methods(&self) -> &[Method] {
        &self.methods
    }
}

/// A validated C# method.
///
/// Produced by [`crate::analyze_method`] or [`crate::analyze_program`]. Fields are private so a caller
/// cannot assemble a method that bypassed checking and then emit it.
#[derive(Debug)]
pub struct Method {
    pub(crate) csharp_name: String,
    pub(crate) rust_name: String,
    pub(crate) parameters: Vec<Parameter>,
    pub(crate) return_type: PrimitiveType,
    pub(crate) attributes: Vec<String>,
    pub(crate) body: Vec<Statement>,
}

impl Method {
    /// The method name as written in C#.
    pub fn csharp_name(&self) -> &str {
        &self.csharp_name
    }

    /// The Rust function name chosen for this method.
    pub fn rust_name(&self) -> &str {
        &self.rust_name
    }

    /// Parameters in source order.
    pub fn parameters(&self) -> &[Parameter] {
        &self.parameters
    }

    /// The mapped return type.
    pub fn return_type(&self) -> PrimitiveType {
        self.return_type
    }

    /// Simple attribute names, in source order.
    ///
    /// These are labels only. They are not interpreted by this crate.
    pub fn attributes(&self) -> &[String] {
        &self.attributes
    }

    /// The type-checked method body, in source order.
    pub fn body(&self) -> &[Statement] {
        &self.body
    }
}

/// A parameter of a checked method.
///
/// `csharp_name` is the name written in C#. `rust_name` is the distinct name
/// used in generated Rust.
#[derive(Debug)]
pub struct Parameter {
    pub(crate) csharp_name: String,
    pub(crate) rust_name: String,
    pub(crate) primitive_type: PrimitiveType,
    pub(crate) mutable: bool,
}

impl Parameter {
    /// The parameter name as written in C#.
    pub fn csharp_name(&self) -> &str {
        &self.csharp_name
    }

    /// The Rust parameter name chosen for this parameter.
    pub fn rust_name(&self) -> &str {
        &self.rust_name
    }

    /// The mapped primitive type.
    pub fn primitive_type(&self) -> PrimitiveType {
        self.primitive_type
    }

    /// Whether the generated parameter is `mut`.
    ///
    /// A parameter is mutable when the method assigns to it, or increments or
    /// decrements it, after it already holds a value.
    pub fn is_mutable(&self) -> bool {
        self.mutable
    }
}

/// A local variable introduced by one declarator.
#[derive(Debug)]
pub struct Local {
    pub(crate) name: String,
    pub(crate) ty: PrimitiveType,
    pub(crate) mutable: bool,
    pub(crate) initializer: Option<Expr>,
}

impl Local {
    /// The Rust name of this local.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The explicit type or the type inferred from a `var` initializer.
    pub fn primitive_type(&self) -> PrimitiveType {
        self.ty
    }

    /// Whether the generated binding is `mut`.
    ///
    /// A local is mutable when an assignment can run after the binding already
    /// holds a value. A single initializing assignment does not require `mut`.
    pub fn is_mutable(&self) -> bool {
        self.mutable
    }

    /// The initializer, when the C# declaration has one.
    pub fn initializer(&self) -> Option<&Expr> {
        self.initializer.as_ref()
    }
}

/// A type-checked statement.
#[derive(Debug)]
pub enum Statement {
    /// Exit the nearest loop.
    Break,
    /// Retest the nearest loop. Any required update precedes this jump.
    Continue,
    /// `return` with a type-checked expression.
    Return(Expr),
    /// A bare return from a void method.
    ReturnVoid,
    /// Local declarations. Each name is the resolved Rust name.
    Let(Vec<Local>),
    /// An assignment, update or call evaluated for its side effects.
    Expression(Expr),
    /// A nested block.
    Block(Vec<Statement>),
    /// A precondition loop. The body may execute zero times.
    While {
        /// Boolean expression evaluated before every iteration.
        condition: Expr,
        /// Statement executed when the condition is true.
        body: Box<Statement>,
    },
    /// `if`, with an optional `else`.
    If {
        /// The condition. Its type is `bool`.
        condition: Expr,
        /// The branch taken when the condition is true.
        consequence: Box<Statement>,
        /// The branch taken when the condition is false.
        alternative: Option<Box<Statement>>,
    },
}

impl Statement {
    pub(crate) fn always_returns(&self) -> bool {
        match self {
            Self::Return(_) | Self::ReturnVoid => true,
            Self::Block(statements) => statements.iter().any(Self::always_returns),
            Self::If {
                consequence,
                alternative,
                ..
            } => {
                consequence.always_returns()
                    && alternative.as_deref().is_some_and(Self::always_returns)
            }
            Self::Break
            | Self::Continue
            | Self::Let(_)
            | Self::Expression(_)
            | Self::While { .. } => false,
        }
    }
}

pub(crate) use crate::arrays::v2::{Access, Accessor};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Origin {
    Parameter(usize),
    Local(crate::features::scratch::LocalId),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ArgumentSlot {
    Scalar(usize),
    Slice {
        rust_name: String,
        origin: Origin,
        element: PrimitiveType,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProgramCall {
    pub(crate) target: usize,
    pub(crate) slots: Vec<ArgumentSlot>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum StoreOp {
    Assign,
    Compound(BinaryOp),
    Update(UpdateOp),
}

// Children hold the checked index followed by the RHS for assignments.

#[derive(Debug, Clone)]
pub(crate) struct ElementPlace {
    pub(crate) op: StoreOp,
    pub(crate) origin: Origin,
    pub(crate) element: PrimitiveType,
}

/// A type-checked expression and the type it was checked as.
#[derive(Debug, Clone)]
pub struct Expr {
    pub(crate) local_read: Option<crate::features::scratch::LocalId>,
    pub(crate) allocation: Option<Box<crate::features::scratch::Binding>>,
    pub(crate) store: Option<ElementPlace>,
    pub(crate) access: Option<Access>,
    pub(crate) program_call: Option<Box<ProgramCall>>,
    pub(crate) kind: ExprKind,
    pub(crate) ty: PrimitiveType,
}

impl Expr {
    /// The expression's structure.
    pub fn kind(&self) -> &ExprKind {
        &self.kind
    }

    /// The type this expression was checked as.
    pub fn ty(&self) -> PrimitiveType {
        self.ty
    }

    pub(crate) fn new(ty: PrimitiveType, kind: ExprKind) -> Self {
        Self {
            ty,
            kind,
            local_read: None,
            allocation: None,
            store: None,
            access: None,
            program_call: None,
        }
    }

    pub(crate) fn integer(value: i32) -> Self {
        Self::new(PrimitiveType::I32, ExprKind::Integer(value))
    }

    // A conditional is constant only if the condition and both arms are constant.
    fn constant_choice<T>(&self, evaluate: impl Fn(&Expr) -> Option<T>) -> Option<T> {
        let ExprKind::Conditional {
            condition,
            consequence,
            alternative,
        } = &self.kind
        else {
            return None;
        };
        let test = condition.constant_bool()?;
        let yes = evaluate(consequence)?;
        let no = evaluate(alternative)?;
        Some(if test { yes } else { no })
    }

    // A floating comparison can select an integer constant, for example
    // 1 / (1f < 2f ? 0 : 1). Evaluate each operand at its declared precision.
    fn constant_number(&self) -> Option<f64> {
        match self.ty {
            PrimitiveType::I32 => self.constant_integer().map(f64::from),
            PrimitiveType::F32 => self.constant_real::<f32>(|n| n as f32).map(f64::from),
            PrimitiveType::F64 => self.constant_real::<f64>(|n| n),
            PrimitiveType::Bool | PrimitiveType::Unit => None,
        }
    }

    fn constant_real<T>(&self, convert: fn(f64) -> T) -> Option<T>
    where
        T: std::str::FromStr
            + std::ops::Neg<Output = T>
            + std::ops::Add<Output = T>
            + std::ops::Sub<Output = T>
            + std::ops::Mul<Output = T>
            + std::ops::Div<Output = T>
            + std::ops::Rem<Output = T>,
    {
        use BinaryOp::*;
        match &self.kind {
            ExprKind::Real(text) => text.replace('_', "").parse().ok(),
            // Every i32 and f32 is exactly representable as f64.
            ExprKind::Widen(inner) | ExprKind::Cast(inner) => {
                Some(convert(inner.constant_number()?))
            }
            ExprKind::Group(inner) => inner.constant_real(convert),
            ExprKind::Unary(UnaryOp::Negate, inner) => Some(-inner.constant_real::<T>(convert)?),
            ExprKind::Conditional { .. } => {
                self.constant_choice(|expr| expr.constant_real(convert))
            }
            ExprKind::Binary(op, left, right) => {
                let a = left.constant_real::<T>(convert)?;
                let b = right.constant_real::<T>(convert)?;
                Some(match op {
                    Add => a + b,
                    Subtract => a - b,
                    Multiply => a * b,
                    Divide => a / b,
                    Remainder => a % b,
                    _ => return None,
                })
            }
            _ => None,
        }
    }

    fn constant_bool(&self) -> Option<bool> {
        use BinaryOp::*;
        match &self.kind {
            ExprKind::Bool(value) => Some(*value),
            ExprKind::Group(inner) => inner.constant_bool(),
            ExprKind::Unary(UnaryOp::Not, operand) => Some(!operand.constant_bool()?),
            ExprKind::Conditional { .. } => self.constant_choice(Self::constant_bool),
            ExprKind::Binary(op, left, right) if left.ty == PrimitiveType::Bool => {
                let a = left.constant_bool()?;
                let b = right.constant_bool()?;
                Some(match op {
                    And => a && b,
                    Or => a || b,
                    Equal => a == b,
                    NotEqual => a != b,
                    _ => return None,
                })
            }
            ExprKind::Binary(op, left, right) => {
                let a = left.constant_number()?;
                let b = right.constant_number()?;
                Some(match op {
                    Equal => a == b,
                    NotEqual => a != b,
                    Less => a < b,
                    LessEqual => a <= b,
                    Greater => a > b,
                    GreaterEqual => a >= b,
                    _ => return None,
                })
            }
            _ => None,
        }
    }

    pub(crate) fn constant_integer(&self) -> Option<i32> {
        match &self.kind {
            ExprKind::Integer(value) => Some(*value),
            ExprKind::Group(inner) | ExprKind::Cast(inner) if self.ty == PrimitiveType::I32 => {
                inner.constant_integer()
            }
            ExprKind::Conditional { .. } => self.constant_choice(Self::constant_integer),
            _ => None,
        }
    }
}

/// The structure of a type-checked expression.
///
/// Names stored here are resolved Rust names, not the original C# spellings.
#[derive(Debug, Clone)]
pub enum ExprKind {
    /// An unqualified call resolved within the checked program.
    Call {
        /// Unique Rust function name in this program.
        function: String,
        /// Checked, converted arguments in evaluation order.
        arguments: Vec<Expr>,
    },
    /// A parameter or local.
    Name(String),
    /// An `int` literal.
    Integer(i32),
    /// The numeric text of a `float` or `double` literal, without its suffix.
    Real(String),
    /// `true` or `false`.
    Bool(bool),
    /// Source parentheses or grouping that preserves a compound assignment RHS.
    Group(Box<Expr>),
    /// Implicit numeric widening. The enclosing expression gives the destination
    /// type and the operand retains its original checked type.
    Widen(Box<Expr>),
    /// An explicit numeric identity or widening cast. The enclosing expression
    /// gives the destination type. The operand retains its original type.
    Cast(Box<Expr>),
    /// A unary operator and its operand.
    Unary(UnaryOp, Box<Expr>),
    /// A binary operator and its operands, in source order.
    Binary(BinaryOp, Box<Expr>, Box<Expr>),
    /// A C# conditional expression. Exactly one arm runs.
    Conditional {
        /// Boolean selector evaluated once.
        condition: Box<Expr>,
        /// Result when the selector is true.
        consequence: Box<Expr>,
        /// Result when the selector is false.
        alternative: Box<Expr>,
    },
    /// Assignment to a resolved Rust name. Arithmetic compound assignments
    /// store a binary expression whose left operand reads that name.
    Assign(String, Box<Expr>),
    /// Prefix or postfix increment or decrement of a parameter or local.
    Update(UpdateOp, String),
}

/// Prefix or postfix `++` or `--`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateOp {
    /// `++x`. The value is the updated variable.
    PreIncrement,
    /// `--x`. The value is the updated variable.
    PreDecrement,
    /// `x++`. The value is the variable from before the update.
    PostIncrement,
    /// `x--`. The value is the variable from before the update.
    PostDecrement,
}

/// A checked unary operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    /// Arithmetic negation.
    Negate,
    /// Boolean negation.
    Not,
    /// Integer ones' complement (`~`).
    BitNot,
}

/// A checked binary operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    /// `+`.
    Add,
    /// `-`.
    Subtract,
    /// `*`.
    Multiply,
    /// `/`.
    Divide,
    /// `%` (truncating remainder).
    Remainder,
    /// Integer `&`.
    BitAnd,
    /// Integer `|`.
    BitOr,
    /// Integer `^`.
    BitXor,
    /// Left shift using the low five count bits.
    ShiftLeft,
    /// Arithmetic right shift using the low five count bits.
    ShiftRight,
    /// `<`.
    Less,
    /// `<=`.
    LessEqual,
    /// `>`.
    Greater,
    /// `>=`.
    GreaterEqual,
    /// `==`.
    Equal,
    /// `!=`.
    NotEqual,
    /// `&&`.
    And,
    /// `||`.
    Or,
}

/// A checked parameter type for the opt-in array API. Unit is excluded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ParameterKind {
    /// An ordinary scalar value.
    Scalar(PrimitiveType),
    /// A shared slice of scalar elements.
    ReadOnlyArray(PrimitiveType),
}

/// A parameter in an array method signature.
#[derive(Debug)]
pub struct ArrayParameter {
    pub(crate) csharp_name: String,
    pub(crate) rust_name: String,
    pub(crate) kind: ParameterKind,
    pub(crate) mutable: bool,
}
impl ArrayParameter {
    /// Original parameter spelling.
    pub fn csharp_name(&self) -> &str {
        &self.csharp_name
    }
    /// Unique emitted binding.
    pub fn rust_name(&self) -> &str {
        &self.rust_name
    }
    /// Checked scalar or slice type.
    pub fn kind(&self) -> ParameterKind {
        self.kind
    }
    /// Whether the body writes this parameter.
    pub fn is_mutable(&self) -> bool {
        self.mutable
    }
}

/// The checked operation returned by an array method.
#[derive(Debug)]
#[non_exhaustive]
pub enum ArrayBody {
    /// Read one scalar element after evaluating a signed index once.
    Index {
        /// Zero-based ordinal of the array parameter.
        parameter: usize,
        /// Checked C# int expression.
        index: Expr,
    },
    /// Read the length as an int.
    Length {
        /// Zero-based ordinal in the original parameter list.
        parameter: usize,
    },
}

/// A checked method accepting non-null, read-only array inputs.
///
/// ```compile_fail
/// use csharp_to_rust::ir::{ArrayBody, ArrayMethod};
/// let invalid = ArrayMethod { csharp_name:String::new(), rust_name:String::new(),
///     parameters:vec![], attributes:vec![], result:csharp_to_rust::PrimitiveType::I32, body:ArrayBody::Length{parameter:9} };
/// ```
#[derive(Debug)]
pub struct ArrayMethod {
    pub(crate) csharp_name: String,
    pub(crate) rust_name: String,
    pub(crate) attributes: Vec<String>,
    pub(crate) parameters: Vec<ArrayParameter>,
    pub(crate) body: ArrayBody,
    pub(crate) result: PrimitiveType,
}
impl ArrayMethod {
    /// Original method name.
    pub fn csharp_name(&self) -> &str {
        &self.csharp_name
    }
    /// Emitted function name.
    pub fn rust_name(&self) -> &str {
        &self.rust_name
    }
    /// Simple attribute names in source order.
    pub fn attributes(&self) -> &[String] {
        &self.attributes
    }
    /// Parameters in source order.
    pub fn parameters(&self) -> &[ArrayParameter] {
        &self.parameters
    }
    /// Int for length, or the exact element type for indexing.
    pub fn return_type(&self) -> PrimitiveType {
        self.result
    }
    /// Checked direct return.
    pub fn body(&self) -> &ArrayBody {
        &self.body
    }
}
