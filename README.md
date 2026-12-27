# csharp-to-rust

Translate a small subset of C# into equivalent Rust.

csharp-to-rust is a library other Rust programs can call, and a `cs2rs` command-line tool. The library can translate one class of public static methods. The CLI translates a single method.

## Build status

[![CI](https://github.com/berkid89/csharp-to-rust/actions/workflows/ci.yml/badge.svg)](https://github.com/berkid89/csharp-to-rust/actions/workflows/ci.yml)

## Use the library

From another crate:

```bash
cargo add csharp-to-rust
```

```rust
use csharp_to_rust::transpile;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let csharp = r#"
        public static class Calculator {
            public static int Add(int a, int b) {
                return a + b;
            }
        }
    "#;

    let rust = transpile(csharp)?;
    println!("{rust}");

    Ok(())
}
```

That prints:

```rust
pub fn add(a: i32, b: i32) -> i32 {
    i32::wrapping_add(a, b)
}
```

`transpile` returns `Result<String, csharp_to_rust::Error>`. `Error` implements `std::error::Error`, so `?` works with `Box<dyn std::error::Error>`. `transpile_method` returns the same Rust source together with the C# name, the Rust name, the parameters, the return type, and simple attribute names.

To inspect the checked method before generating Rust, see [Using the typed IR API](#using-the-typed-ir-api).

The same program is [`examples/transpile.rs`](examples/transpile.rs):

```bash
cargo run --example transpile
```

## Translate several methods

```rust
use csharp_to_rust::{analyze_program, emit_program};

fn main() -> Result<(), csharp_to_rust::Error> {
    let program = analyze_program("class C {
        public static int Next(int x) => x + 1;
        public static bool Positive(int x) => Next(x) > 1;
    }")?;
    assert_eq!(program.class_name(), "C");
    assert_eq!(program.methods()[1].rust_name(), "positive");
    print!("{}", emit_program(&program));
    Ok(())
}
```

`analyze_program` checks all signatures before checking bodies. The read-only `ir::Program` retains method metadata and declaration order. `emit_program` writes free functions in that order. Distinct C# names are case-sensitive. When two normalize to the same Rust name, the first keeps it and later methods take the first unused suffix starting at `_2`. For example, `GetID`, `GetId_2` and `GetId` become `get_id`, `get_id_2` and `get_id_3`.

Use one class containing only public static methods with supported scalar parameters and scalar or void results. Use unqualified calls like `Next(x)` with positional arguments. Arguments evaluate left to right with the same implicit widening as assignments. Forward references and nested calls work. Calls may stand alone or form a void expression body. Only scalar results may supply values. The existing restricted `for` header still requires an assignment or update for its iterator.

The program checker rejects recursion (including cycles), overloads, named or by-reference arguments, qualified calls such as `C.Next(x)`, instance and external calls, namespaces and other members. Exhaustive matches on `ExprKind` must handle `Call { function, arguments }`. The function name is the resolved Rust name. Emit the whole program at Rust module scope so `self::` calls reach their targets even when local Rust names collide.

The single-method APIs have no call resolution. The CLI, `analyze_method`, `transpile` and `transpile_method` still require exactly one method.

## Read an array length or element

Use `analyze_array_method` and `emit_array_method` for a single public static method such as `public static int Count(double[] a) => a.Length;`. A block containing only `return a.Length;` works too. The receiver must be a bare parameter. Return exactly `int` for length or exactly the element type for a direct read such as `public static float At(float[] a, int i) => a[i];`. See the [generated examples](docs/features.md#opt-in-array-reads).

Pass non-null, stable, zero-based vectors of `int`, `float`, `double` or `bool` as shared Rust slices. Empty and aliased slices are allowed. Each length is checked in parameter order, even for unused inputs. A length above `i32::MAX` causes a Rust panic. The typed method exposes ordered `ParameterKind::Scalar` and `ParameterKind::ReadOnlyArray` inputs. `ArrayBody::Length` identifies the parameter by zero-based position.

`ArrayBody::Index` carries the receiver ordinal and a checked scalar `int` expression. The index runs once, left to right, including scalar parameter updates such as `a[i++ + i]`. A negative index fails checked conversion to `usize`. Safe slice indexing rejects indices at or above the length. These failures panic in Rust. C# throws `IndexOutOfRangeException`. The API guarantees neither equivalent recovery nor matching exception messages.

The CLI and scalar and program APIs still reject arrays. Nested array operations, calls, ranges, from-end indexing, nullable or default inputs, writes, allocation, forwarding and array results remain outside this API.

### Compose reads with scalar control flow

Use the versioned API for one scalar-returning method with at least one array parameter. The [summation example](docs/features.md#composed-array-reads) uses a classic loop and wrapping integer addition.

```rust
use csharp_to_rust::arrays::v2;
let source = include_str!("examples/array_sum.cs");
let checked = v2::analyze_method(source).unwrap();
let rust = v2::emit_method(&checked);
```

Inspect `checked.accessors()` for generated bindings. When walking `checked.body()`, use `v2::read(expr)` for the operation, zero-based parameter position and optional checked index. Use `expr.ty()` for the read type. Scalar conversions can surround the read. Guards evaluate lazily. The same slice contract and bounds failures apply. Array operations inside indices and method calls remain unsupported.

### Forward read-only arrays within a class

Use the [forwarding example](examples/forward.cs) with the opt-in program API.

```rust
use csharp_to_rust::arrays::v2;
let program = v2::analyze_program(include_str!("examples/forward.cs")).unwrap();
let rust = v2::emit_program(&program);
```

Use one class of distinct public static scalar-returning methods with at least one array input across the class. Scalar helpers and forward references are allowed. Call methods by unqualified name in expressions. Pass bare array parameters of the exact element type, including the same slice twice. Scalar arguments run once from left to right. Each callee checks every incoming length. Calls inside indices, recursion, standalone calls, writes to arrays and array results are unsupported.

Inspect `program.methods()` in source order. For a checked call use `v2::call(expr)` and its `arguments()` iterator for full positional order. Legacy expression walkers see only scalar children. Target and caller parameter positions are zero-based. Local readers remain identifiable through `v2::read`.

### Mutate arrays on a single host thread

Use `arrays::v3` for [checked element writes](examples/cells.cs) in the v2 program subset.

```rust
use csharp_to_rust::arrays::v3;
let program = v3::analyze_program(include_str!("examples/cells.cs")).unwrap();
let rust = v3::emit_program(&program);
```

Every array formal takes a shared slice of cells, including inputs only read by a helper. For the emitted example, adapt caller-owned storage once per distinct array.

```rust
let mut data = [3];
let x = std::cell::Cell::from_mut(&mut data[..]).as_slice_of_cells();
assert_eq!(mix(x, x), 8);
assert_eq!(data, [8]);
```

Reuse the same view for aliases and disjoint buffers for distinct arrays. Keep storage stable and non-null throughout the call chain. No partial overlaps, concurrent access or GPU ABI. Simple stores evaluate the RHS before checking destination bounds. Numeric compounds check and capture the old value first. Rust panics preserve earlier writes but do not implement C# exception recovery. Simple stores allow scalar widening. Compounds require matching numeric types. Rebinding, identity, allocation and array results remain unsupported.

Inspect `v3::mutation(expr)` for the operation, zero-based parameter ordinal, element type, index and optional RHS. Use `v3::call` for ordered calls and `v3::read` for reads. The raw expression tree uses call nodes for these lowerings. The CLI and earlier APIs still reject element writes.

### Allocate local scratch arrays

Use `arrays::scoped` for one class with scalar results, including methods with only scalar parameters. The [scratch example](examples/scratch.cs) allocates a fresh local and passes it twice to a helper.

```rust
use csharp_to_rust::arrays::scoped;
let p = scoped::analyze_program(include_str!("examples/scratch.cs")).unwrap();
let rust = scoped::emit_program(&p);
```

Declare one explicit `T[] a = new T[n];` per statement. Use matching scalar element types and a signed decimal int literal or assigned int variable. Each execution starts with fresh zeros or false, even inside loops. Negative constants fail analysis. Dynamic negatives panic before allocation. Zero length is valid, but indexing an empty array panics. Layout and reservation errors panic. Available host memory and allocator limits apply.

The v3 single-threaded Cell caller contract still applies. Locals can be read, written and borrowed by same-class helpers within their block. No initializer lists, effectful sizes, rebinding, escaping results, GPU support or CLI changes.

Use `scoped::allocation(statement)` to identify a declaration and inspect its length. Use `scoped::read`, `mutation` and `call` on expressions. These views distinguish `Origin::Local(id)` from `Origin::Parameter(i)`. IDs identify declarations within one method, independent of generated names and loop iterations.

## Structured diagnostics

Use `Error::category()` to distinguish `ErrorCategory::Syntax`, `Unsupported`, `Type` and `Other`. The enum is non-exhaustive. Parser failures, unsupported syntax nodes and type mismatches carry structured data. Some checks, including definite assignment and literal validation, still report `Other` without a span. `Error::feature_id()` identifies an unsupported C# grammar node when available, for example `invocation_expression`. The identifier describes the node kind and may cover several operators.

`Error::span()` returns an optional half-open range in the original source. Use `&source[span.start.byte..span.end.byte]` with zero-based UTF-8 byte offsets. Lines and columns start at one. Columns count UTF-8 bytes, so an accented letter like U+00E9 occupies two columns and a tab occupies one. Missing tokens have an empty range at the insertion point.

`Error::message()` and `Display` retain the human-readable diagnostic. The CLI prints it to stderr and exits with status 1 on failure.

## Using the typed IR API

`analyze_method` type-checks one supported method and returns it as a read-only value. `emit_rust` turns that value into the same Rust source `transpile` would return. Callers can read the method name, both the original C# parameter names and the Rust parameter names, attribute names, the statement tree, the expression tree, and the checked type of each expression.

The IR is owned data produced by the semantic checker. Library users can inspect it, but they cannot build or change a method that skipped checking. It is an early public API and may change in future `0.x` releases.

Downstream code that matches operators exhaustively must handle `UnaryOp::BitNot` and the `BinaryOp` variants `BitAnd`, `BitOr`, `BitXor`, `ShiftLeft`, and `ShiftRight`. These operate on signed 32-bit integers. The boolean operators `Not`, `And`, and `Or` keep their existing meanings.

Exhaustive matches on `ExprKind` must handle `Conditional`. Evaluate its boolean `condition` once, then evaluate only `consequence` or `alternative`. Both arms have the same primitive type.

Exhaustive matches on `ExprKind` must also handle `Widen(operand)`. The operand keeps its original type. The enclosing expression gives the destination type. Apply that conversion before the next operation to preserve rounding. For example, converting `16777217` through `float` to `double` yields `16777216`, while direct conversion to `double` preserves the integer exactly.

Exhaustive matches also need `ExprKind::Cast(operand)` for explicit numeric identity and widening casts. The destination is the type of the enclosing expression. All narrowing casts are refused, including conversions from floating point to integers.

For C# `void`, both `Method::return_type()` and `transpile_method` metadata use `PrimitiveType::Unit` (Rust `()`). A statement calling a void method also has this result type. It cannot be used as a scalar. Exhaustive matches must handle this variant and `Statement::ReturnVoid` for bare returns. Fallthrough needs no synthetic statement. Scalar return signatures and `Statement::Return(Expr)` are unchanged.

Exhaustive statement matches must handle `Statement::While { condition, body }`. Evaluate the boolean condition before each iteration. The body may run zero times. Handle `Statement::Break` and `Statement::Continue` as jumps to the nearest loop exit and condition respectively. A lowered `for` includes the checked update immediately before each matching `continue` and on normal fallthrough. Break and return bypass it.

Classic `for` loops lower to a scoped `Statement::Block` containing the initializer and a `Statement::While`. Each iteration executes the original body in its own scope before the update. The condition is reevaluated even when the body changes its bound.

Downstream tools can walk the tree without generating Rust first. Attribute names are labels only. This crate records them and does not interpret them.

```rust
use csharp_to_rust::ir::{ExprKind, Statement};
use csharp_to_rust::{analyze_method, emit_rust};

fn main() -> Result<(), csharp_to_rust::Error> {
    let source = r#"
        public static class Calculator {
            [GpuKernel]
            public static float Add(float a, float b) {
                return a + b;
            }
        }
    "#;

    let method = analyze_method(source)?;
    assert_eq!(method.csharp_name(), "Add");
    assert_eq!(method.rust_name(), "add");
    assert!(matches!(&method.body()[0], Statement::Return(_)));
    if let Statement::Return(expr) = &method.body()[0] {
        assert!(matches!(expr.kind(), ExprKind::Binary(..)));
    }

    let rust = emit_rust(&method);
    assert!(rust.contains("pub fn add(a: f32, b: f32) -> f32"));
    Ok(())
}
```

The runnable sample is [`examples/ir.rs`](examples/ir.rs):

```bash
cargo run --example ir
```

## Command line

Install Rustup and Cargo by following the instructions at [rust-lang.org/tools/install](https://www.rust-lang.org/tools/install).

```bash
git clone https://github.com/berkid89/csharp-to-rust.git
cd csharp-to-rust
cargo run --bin cs2rs -- examples/add.cs
cargo test
```

`cargo install csharp-to-rust` installs the `cs2rs` binary. From this checkout, `cargo install --path .` does the same.

`examples/add.cs` prints:

```rust
pub fn add(a: f32, b: f32) -> f32 {
    a + b
}
```

`examples/relu.cs` is a method marked `[GpuKernel]`:

```csharp
[GpuKernel]
public static float Relu(float value)
{
    if (value < 0.0f)
    {
        return 0.0f;
    }

    return value;
}
```

```bash
cargo run --bin cs2rs -- examples/relu.cs
```

The attribute is not copied into the Rust function, and it does not execute anything. It is only a name a caller can read from `transpile_method`. Producing a GPU kernel, allocating GPU memory, and launching the function are outside this transpiler.

Redirect stdout to save the Rust function:

```bash
cargo run --bin cs2rs -- examples/add.cs > add.rs
```

## Currently supported

See the generated [feature-support reference](docs/features.md) for the tracked inventory, its limitations, and C# examples with their generated Rust.

One class with one or more distinct `public static` methods via the program API. The class is only a C# wrapper and is not emitted. Anything outside that reference produces an error.

## Development status and roadmap

csharp-to-rust is early. A construct outside [Currently supported](#currently-supported) fails with an error instead of emitting Rust that only looks equivalent.

The long-term goal is a general-purpose C# to Rust transpiler: one that can take larger programs and produce Rust that keeps their behavior, on its own or inside another tool. New syntax is added one subset at a time, and only after it is checked and tested.

The generated [feature-support reference](docs/features.md) lists which features are translated, partly translated, or refused. Its source is the inventory in [`src/features/`](src/features/). `cargo test --test features` checks every sample's expected result. Invalid examples are negative checks and do not lower a feature's support status; the status summarizes valid examples within the documented scope, rather than proving complete C# conformance.

Contributions and feedback are welcome. [Development](#development) describes how to build, test, and submit a change.

## Development

```text
src/lib.rs                 public library API (`csharp_to_rust`)
src/features/              feature checks, Rust emission, and inventory rows
docs/features.md           generated feature-support reference
src/ir.rs                  typed, read-only method IR
src/check.rs               C# parsing, name resolution, and validation
src/emit.rs                Rust generation from the typed IR
src/main.rs                command-line tool (`cs2rs`)
tests/features.rs          checks each inventory sample
tests/transpile/main.rs    behavior tests grouped by feature
tests/ir.rs                typed IR tests
examples/transpile.rs      library usage sample
examples/ir.rs             typed IR sample
examples/feature_docs.rs    generates or checks the feature-support reference
examples/add.cs            arithmetic sample
examples/relu.cs           conditional sample
examples/weighted_sum.cs   local-variable sample
```

Before submitting a change:

```bash
cargo fmt
cargo run --example feature_docs
cargo run --example feature_docs -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo test --doc
```

Put translation logic in the library and add tests under `tests/transpile/` for the behavior you add. Update the relevant inventory row under `src/features/`, including its scope, limitations, and examples. Use `accept` for supported feature usage, `reject` for valid usage outside the subset, and `invalid` for invalid usage that must fail. Regenerate `docs/features.md` with `cargo run --example feature_docs` and commit it with the inventory change. CI runs the generator with `--check` and fails if the reference is missing or stale. Keep `cs2rs` a thin wrapper around the library.

### Optional C# differential tests

With Cargo dependencies already cached, put `rustc` and the .NET 10 SDK
(including its runtime and targeting pack) on PATH and run:

```sh
cargo test --locked --offline --test transpile differential -- --ignored
```

The default tests skip this suite and require no .NET installation. The suite
builds a temporary C# project with NuGet package sources cleared and runs the
same fixed inputs through Roslyn-compiled C# and transpiled Rust. It checks
integer wrapping, safe division, short-circuit effects, update order, branches,
and locals. Invalid examples must fail translation and produce the expected
Roslyn diagnostic. The suite makes no equivalence claim between Rust panics
and catchable C# exceptions.

For both floating-point widths, all NaNs compare equal regardless of payload
or sign. Every other result must match bit for bit, including the signs of
infinity and zero.

The separate array test runs generated Rust with overflow checks enabled and disabled.
For each of the four scalar types it compares lengths, element reads and shared
inputs on empty, singleton and longer arrays. It also checks prefix and postfix
updates, including a wrapping `i++ + i`. Each invalid access (minimum signed
index, -1, length or maximum signed index) must throw `IndexOutOfRangeException`
in C# and trigger the expected conversion or bounds panic in Rust. Compilation
errors and unrelated failures fail the test. To run just this matrix, use
`cargo test --locked --offline --test transpile differential::arrays -- --ignored`.

The v3 mutation matrix compares return values, final buffers, duplicate aliases and fault order in both overflow modes. Run it alone with
`cargo test --locked --offline --test transpile differential::mutations -- --ignored`.

The scoped fixture checks fresh storage, aliases, final external buffers and length versus bounds failures. Run it with
`cargo test --locked --offline --test transpile differential::scoped -- --ignored`.

### Publish

Releases go through [`.github/workflows/publish.yml`](.github/workflows/publish.yml). That workflow is separate from CI. It runs when a `v*` tag is pushed, or when you start **Publish to crates.io** from the Actions tab. A tag run checks that the tag matches `version` in `Cargo.toml`. Both paths run the tests, then publish with [trusted publishing](https://crates.io/docs/trusted-publishing).

On the crate's Settings → Trusted Publishing page, GitHub uses:

| Field | Value |
| --- | --- |
| Repository owner | `berkid89` |
| Repository name | `csharp-to-rust` |
| Workflow filename | `publish.yml` |
| Environment | leave empty |

Bump the version and commit it. Then either push a matching tag:

```bash
git tag v0.2.0
git push origin v0.2.0
```

or open the Actions tab, choose **Publish to crates.io**, and run it on the branch that contains that version. The manual form lists branches, so the workflow file has to be on the default branch before it appears there.

A published version number cannot be reused. Yank it if it must be hidden.

## License

Licensed under the Apache License, Version 2.0. See [LICENSE](LICENSE).
