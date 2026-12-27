//! Transpile a small subset of C# into equivalent Rust.
//!
//! Add this crate from another project:
//!
//! ```bash
//! cargo add csharp-to-rust
//! ```
//!
//! Then call [`transpile`]:
//!
//! ```
//! use csharp_to_rust::transpile;
//!
//! fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let csharp = r#"
//!         public static class Calculator {
//!             public static int Add(int a, int b) {
//!                 return a + b;
//!             }
//!         }
//!     "#;
//!
//!     let rust = transpile(csharp)?;
//!     println!("{rust}");
//! #    assert_eq!(
//! #        rust,
//! #        "pub fn add(a: i32, b: i32) -> i32 {\n    i32::wrapping_add(a, b)\n}\n"
//! #    );
//!     Ok(())
//! }
//! ```
//!
//! That prints one `pub fn`. The class is a C# wrapper and is not emitted.
//! [`transpile_method`] also returns the method signature and attribute names.
//!
//! [`analyze_method`] returns the same checked method as a read-only [`ir::Method`]
//! without generating Rust. [`emit_rust`] turns that method back into source.
//! The [`ir`] module is an early API and may change in future 0.x releases.
//!
//! The public API is [`transpile`], [`transpile_method`], [`analyze_method`],
//! [`emit_rust`], [`Error`], [`TranspiledMethod`], [`Parameter`], [`PrimitiveType`],
//! and the types in [`ir`].

#![deny(missing_docs)]

#[cfg(test)]
#[path = "../tests/transpile/rustc.rs"]
mod rustc;

mod check;
mod emit;
#[doc(hidden)]
pub mod features;
pub mod ir;
/// Versioned read-only array APIs.
pub mod arrays {
    pub mod scoped;
    pub mod v2;
    pub mod v3;
}

/// Machine-readable diagnostic category, independent of the display wording.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ErrorCategory {
    /// The C# parser found an error or a missing token.
    Syntax,
    /// A construct outside the supported subset.
    Unsupported,
    /// Incompatible types or an invalid use of a type.
    Type,
    /// A diagnostic that has no more specific classification yet.
    Other,
}

/// A position in the original UTF-8 source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourcePosition {
    /// Zero-based absolute byte offset.
    pub byte: usize,
    /// One-based line number.
    pub line: usize,
    /// One-based UTF-8 byte column, with no tab expansion.
    pub column: usize,
}

/// Half-open source range. Missing tokens have identical endpoints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceSpan {
    /// Inclusive start.
    pub start: SourcePosition,
    /// Exclusive end.
    pub end: SourcePosition,
}

/// Why transpilation failed.
///
/// Display this value to show the syntax error or unsupported construct.
/// The wording is for people and can change between releases.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    message: String,
    category: ErrorCategory,
    span: Option<SourceSpan>,
    feature: Option<&'static str>,
}

impl Error {
    /// Classification for programmatic handling.
    pub fn category(&self) -> ErrorCategory {
        self.category
    }

    /// Range in the original input, when available.
    pub fn span(&self) -> Option<SourceSpan> {
        self.span
    }

    /// C# grammar node kind for an unsupported construct, when known.
    pub fn feature_id(&self) -> Option<&'static str> {
        self.feature
    }

    fn at(node: tree_sitter::Node, category: ErrorCategory, message: String) -> Self {
        let position = |byte, point: tree_sitter::Point| SourcePosition {
            byte,
            line: point.row + 1,
            column: point.column + 1,
        };
        Self {
            message,
            category,
            span: Some(SourceSpan {
                start: position(node.start_byte(), node.start_position()),
                end: position(node.end_byte(), node.end_position()),
            }),
            feature: (category == ErrorCategory::Unsupported).then(|| node.kind()),
        }
    }

    fn unsupported(node: tree_sitter::Node, message: String) -> Self {
        Self::at(node, ErrorCategory::Unsupported, message)
    }

    fn type_error(node: tree_sitter::Node, message: String) -> Self {
        Self::at(node, ErrorCategory::Type, message)
    }

    /// The diagnostic text.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl From<String> for Error {
    fn from(message: String) -> Self {
        Self {
            message,
            category: ErrorCategory::Other,
            span: None,
            feature: None,
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

/// A C# primitive type mapped to Rust.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrimitiveType {
    /// C# `int`, emitted as `i32`.
    I32,
    /// C# `float`, emitted as `f32`.
    F32,
    /// C# `double`, emitted as `f64`.
    F64,
    /// C# `bool`, emitted as `bool`.
    Bool,
    /// C# void, emitted as Rust unit. Only valid as a method result.
    Unit,
}

/// A parameter of the generated Rust function.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parameter {
    /// The Rust parameter name.
    pub name: String,
    /// The mapped primitive type.
    pub primitive_type: PrimitiveType,
}

/// One transpiled C# method.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranspiledMethod {
    /// The method name as written in C#.
    pub csharp_name: String,
    /// The generated Rust function name.
    pub rust_name: String,
    /// Parameters in source order, using their Rust names and types.
    pub parameters: Vec<Parameter>,
    /// The mapped return type.
    pub return_type: PrimitiveType,
    /// Simple attribute names, in source order. These are labels only.
    pub attributes: Vec<String>,
    /// The generated Rust function, including a trailing newline.
    pub rust_source: String,
}

/// Transpile C# source into Rust source.
///
/// On success, the string is a single `pub fn` followed by a newline.
///
/// # Errors
///
/// Returns [`Error`] when the source is invalid or outside the supported subset.
///
/// # Examples
///
/// ```
/// use csharp_to_rust::transpile;
///
/// let csharp = "public class Box { public static int Id(int value) { return value; } }";
/// let rust = transpile(csharp)?;
/// assert!(rust.contains("pub fn id(value: i32)"));
/// # Ok::<(), csharp_to_rust::Error>(())
/// ```
pub fn transpile(source: &str) -> Result<String, Error> {
    transpile_method(source).map(|method| method.rust_source)
}

/// Analyze C# source into a typed, read-only method.
///
/// Parsing, name resolution, and type checking are the same work [`transpile`]
/// performs. The returned [`ir::Method`] can be inspected or passed to
/// [`emit_rust`]. This is an early public API and may change in future 0.x
/// releases.
///
/// # Errors
///
/// Returns [`Error`] when the source is invalid or outside the supported subset.
///
/// # Examples
///
/// ```
/// use csharp_to_rust::{analyze_method, ir::Statement};
///
/// let source = r#"
///     public static class Calculator {
///         [GpuKernel]
///         public static float Add(float a, float b) {
///             return a + b;
///         }
///     }
/// "#;
///
/// let method = analyze_method(source)?;
/// assert_eq!(method.csharp_name(), "Add");
/// assert_eq!(method.rust_name(), "add");
/// assert_eq!(method.attributes(), &["GpuKernel".to_string()]);
/// assert_eq!(method.parameters()[0].csharp_name(), "a");
/// assert_eq!(method.parameters()[0].rust_name(), "a");
/// assert!(matches!(&method.body()[0], Statement::Return(_)));
/// # Ok::<(), csharp_to_rust::Error>(())
/// ```
pub fn analyze_method(source: &str) -> Result<ir::Method, Error> {
    check::check(source)
}

/// Generate Rust source from a method returned by [`analyze_method`].
///
/// The result matches [`transpile`] for the same C# source, including the
/// trailing newline. Emission does not parse that source again.
///
/// # Examples
///
/// ```
/// use csharp_to_rust::{analyze_method, emit_rust};
///
/// let source = "public class Box { public static int Id(int value) { return value; } }";
/// let method = analyze_method(source)?;
/// let rust = emit_rust(&method);
/// assert!(rust.contains("pub fn id(value: i32)"));
/// # Ok::<(), csharp_to_rust::Error>(())
/// ```
pub fn emit_rust(method: &ir::Method) -> String {
    emit::emit(method)
}

/// Transpile C# source and return the signature, attribute names, and Rust source.
///
/// # Errors
///
/// Returns [`Error`] in the same cases as [`transpile`].
///
/// # Examples
///
/// ```
/// use csharp_to_rust::transpile_method;
///
/// let csharp = "public class Box { public static int Id(int value) { return value; } }";
/// let method = transpile_method(csharp)?;
/// assert_eq!(method.csharp_name, "Id");
/// assert_eq!(method.rust_name, "id");
/// assert!(method.rust_source.starts_with("pub fn id(value: i32)"));
/// # Ok::<(), csharp_to_rust::Error>(())
/// ```
pub fn transpile_method(source: &str) -> Result<TranspiledMethod, Error> {
    let method = analyze_method(source)?;
    let rust_source = emit_rust(&method);
    Ok(TranspiledMethod {
        csharp_name: method.csharp_name,
        rust_name: method.rust_name,
        parameters: method
            .parameters
            .into_iter()
            .map(|parameter| Parameter {
                name: parameter.rust_name,
                primitive_type: parameter.primitive_type,
            })
            .collect(),
        return_type: method.return_type,
        attributes: method.attributes,
        rust_source,
    })
}

/// Check one class containing one or more distinct public static methods.
/// Unqualified same-class calls are supported. Overloads and recursion are refused. See [`analyze_method`] for single-method input.
///
/// ```
/// use csharp_to_rust::{analyze_program, emit_program};
/// let program = analyze_program("class C { public static int A() => 1; public static void B() {} }")?;
/// assert_eq!(program.class_name(), "C");
/// assert_eq!(program.methods().len(), 2);
/// assert!(emit_program(&program).contains("pub fn b()"));
/// # Ok::<(), csharp_to_rust::Error>(())
/// ```
pub fn analyze_program(source: &str) -> Result<ir::Program, Error> {
    check::check_program(source)
}

/// Emit free functions in source order. Name collisions are resolved during analysis.
pub fn emit_program(program: &ir::Program) -> String {
    let mut rust = String::new();
    for method in program.methods() {
        if !rust.is_empty() {
            rust.push('\n');
        }
        rust.push_str(&emit_rust(method));
    }
    rust
}

/// Check a direct Length or element return on a non-null, read-only scalar array.
/// Existing scalar entry points continue to reject arrays.
///
/// ```
/// use csharp_to_rust::{analyze_array_method,emit_array_method};
/// let method=analyze_array_method("class C { public static int Count(int[] a) => a.Length; }")?;
/// assert!(emit_array_method(&method).starts_with("pub fn count(a: &[i32]) -> i32"));
/// # Ok::<(), csharp_to_rust::Error>(())
/// ```
pub fn analyze_array_method(source: &str) -> Result<ir::ArrayMethod, Error> {
    features::arrays::check(source)
}

/// Emit a Rust function borrowing each array as a slice. The generated function
/// panics if a slice length exceeds the range of a C# int or an index is out of bounds.
pub fn emit_array_method(method: &ir::ArrayMethod) -> String {
    features::arrays::emit(method)
}
