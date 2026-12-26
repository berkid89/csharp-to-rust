# CS2RS-020 | Read-only array parameters

Reviewed against `865bd11`. CS2RS-020A implements only checked parameters and direct `.Length` returns through the opt-in API. CS2RS-020B adds direct signed element reads. CS2RS-020C verifies the read-only subset in the [offline Roslyn matrix](../tests/transpile/differential/arrays.rs). Later proposals remain unimplemented.

## First useful boundary

Start with one public static method in one class. Accept one or more ordinary by-value `T[]` parameters alongside scalar parameters. Map `int`, `float`, `double`, `bool` to `i32`, `f32`, `f64`, `bool`. Require a zero-based, single-dimensional vector of scalar elements. The caller supplies non-null arrays with stable contents for the whole invocation. Empty arrays are valid. This is a caller precondition even for unannotated C# arrays.

Borrow each array as `&[T]` for the duration of the call. Two parameters may refer to the same array. Repeated reads then see the same elements, and no allowed operation observes identity. Elements are copied on read. No allocation, cloning, pointer comparison or exclusive borrow is necessary.

For the initial release accept an expression body or a block with just one value return. The returned expression is a direct parameter read `a.Length` or `a[i]` with the exact corresponding scalar return type. Require a bare parameter receiver and one checked C# `int` index. Reuse supported scalar index expressions, including parameter updates. No method calls or nested array operations inside the index yet. This deliberately small grammar keeps the existing scalar expression tree intact. Composition with scalar statements and loops is a separate milestone.

## Example and failure behavior

Proposed input and emitted Rust (Rust 2024, module scope)

```csharp
public class Data {
    public static int At(int[] values, int i) => values[i];
}
```

```rust
pub fn at(values: &[i32], i: i32) -> i32 {
    let _ = i32::try_from(values.len()).expect("array length exceeds Int32");
    values[usize::try_from(i).expect("array index outside range")]
}
```

- Check each incoming slice length in declaration order at entry. A Rust slice longer than `i32::MAX` is outside the contract and fails even when unused. For `public static int Count(double[] a) => a.Length;` emit `pub fn count(a: &[f64]) -> i32 { i32::try_from(a.len()).expect("array length exceeds Int32") }`. Reuse a checked length when available. Avoid truncating casts and reserve collision-free temporary names.
- Evaluate the receiver first, then the index exactly once, then check bounds and copy the element. A bare receiver has no side effects. Preserve the checked scalar index tree and its flow, including old versus new values for `i++` and `++i`. Convert the signed result with `usize::try_from`. Negative or unrepresentable values fail before indexing. Safe Rust indexing checks the upper bound, including equality with length, in debug and release. Never clamp, wrap or use unchecked access.
- On valid inputs compare values. Out of bounds, C# throws `IndexOutOfRangeException` and Rust panics (possibly aborting). Only failure at the access is promised. Exception type, recovery, messages and unwinding are outside the contract. Do not claim null behavior or substitute an empty slice for null. Future composition must retain left-to-right evaluation and keep reads inside selected branches and short-circuit operands.

## Additive API and checked representation

Propose `analyze_array_method(&str) -> Result<ir::ArrayMethod, Error>` and `emit_array_method(&ir::ArrayMethod) -> String`. For example, `let checked = analyze_array_method(source)?;` then `let rust = emit_array_method(&checked);`. Keep the CLI and existing method/program entry points scalar-only with their current diagnostics. Reuse class selection, modifiers, attributes, parameter name resolution, scalar checking and expression emission. Recognize array syntax only in the new parameter path. Keep `features/types.rs::map_type` scalar-only.

- Expose read-only method and parameter accessors for original and resolved names, attributes, ordered parameters, scalar mutability and return type. A new non-exhaustive `ParameterKind` distinguishes `Scalar(PrimitiveType)` and `ReadOnlyArray(PrimitiveType)`. Exclude `Unit` in both through private checked construction. Resolve names across both kinds together. Reserve array names during scalar lookup so an array cannot enter arithmetic or be assigned as a scalar.
- A private checked body exposes a non-exhaustive borrowed view with `Length { parameter }` and `Index { parameter, index: Expr }`. The parameter is a stable ordinal into the method signature. The checker validates its kind, index type and result type. Only the checker creates emit-ready methods. Return `Error` with source spans for invalid types and unsupported nodes.
- At this revision `ir::Parameter::primitive_type()` and public `Parameter.primitive_type` in `TranspiledMethod` promise a scalar type. Replacing these with a general type or an option breaks callers. Adding fields to public metadata breaks struct literals. Extending `PrimitiveType` or `ExprKind` breaks exhaustive matches. Changing `ir::Method::parameters()`, `Program::methods()`, `Expr::ty()` or `Local::primitive_type()` to carry arrays would spread that change. Never report a slice as its element type. The separate entry point avoids those changes. Before general expression composition, review a versioned wider IR versus a coordinated breaking release.

## Rejections and later work

Reject even otherwise valid C# outside this contract. Cover nullable arrays, `null`, `default`, null tests, `a == b`, `ReferenceEquals`, reference elements and covariance, `new int[n]`, initializers, local aliases, reassignment, array returns, `ref`/`out`/`in`/`params`, jagged and rectangular arrays, ranges, from-end indices, `LongLength`, non-int indices, `a[i]++`, writes and compound writes. Reject calls taking arrays, including same-class forwarding, until signatures, borrow duration and evaluation rules are specified.

Design mutation independently. For example, `a[0] = 1; return b[0];` observes aliasing if both arguments are the same array. Separate mutable slices cannot represent arbitrary such calls. Copying into vectors loses shared updates. Before permitting writes, specify reference identity, nulls, rebinding and shared storage or prove a narrower non-aliasing contract. Allocation and escaping results need ownership, lifetime, initialization and failure rules. Treat each rank and jagged shape separately.

## Verification coverage

1. Compile a downstream scalar fixture unchanged, including exhaustive matches and metadata literals. Add compile-fail tests for forged checked methods. Inspect name collisions, parameter ordinals, element/result types, attributes and exact error spans. Keep legacy array rejections.
2. Compile and run emitted Rust with overflow checks on and off. Test empty and singleton arrays, both endpoints, repeated aliases, all four element types, `i++`, `++i` and `a[i++ + i]` on distinct elements. Unit-test the length conversion at `i32::MAX` and one greater where representable using synthetic lengths without large allocations.
3. Extend the opt-in offline Roslyn harness with identical deterministic arrays and signed indices. Compare integer and boolean values, float bits including signed zero and infinities, and NaN classification. For empty access, `int.MinValue`, -1, length and `int.MaxValue`, run isolated probes. Verify the specific exception on the C# side and a bounds/conversion panic on the Rust side independently. Fail on build errors or unrelated crashes. Keep .NET optional for default tests.

## CS2RS-020D composition proposal

The D1-D3 composition path is available through `arrays::v2`. The original array API still checks direct returns only. Forwarding remains deferred.

### First end-to-end example

```csharp
public class Data {
    public static int Sum(int[] a) {
        int total = 0;
        for (int i = 0; i < a.Length; i++) total += a[i];
        return total;
    }
}
```

Illustrative Rust after lowering the existing classic loop

```rust
pub fn sum(a: &[i32]) -> i32 {
    let length = i32::try_from(a.len()).expect("array length exceeds Int32");
    let read = |i: i32| a[usize::try_from(i).expect("negative or unrepresentable array index")];
    let mut total = 0i32;
    {
        let mut i = 0i32;
        while i < length {
            total = i32::wrapping_add(total, read(i));
            i = i32::wrapping_add(i, 1);
        }
    }
    total
}
```

The closure captures only a shared slice. Its signed argument is evaluated once by the caller. Creating the closure performs no element access. Validate every slice length once in parameter order as in 020A, even for unused inputs. Length is immutable and may be cached. Keep each element access at its original evaluation point. Initially require a bare array parameter, one scalar-only int index and a scalar result. Permit ordinary scalar conversions after the read, for example an int element widened in a double sum. Keep the direct-return API's exact type restriction.

### Checked representation and compatibility

Recommend an additive `arrays::v2::analyze_method` and `arrays::v2::emit_method` for one method. Return an opaque checked method with the existing ordered `ArrayParameter` metadata, names, attributes and scalar return type. Expose read-only statements plus a versioned, non-exhaustive accessor description. Keep current `ArrayMethod`, `ArrayBody`, CLI, scalar and program entry points unchanged. A new entry point prevents a previously rejected compound body from reaching a direct-return consumer.

Reuse the scalar tree by lowering to **real local bindings** in this opt-in method. Each referenced length has an immutable i32 binding. Each indexed parameter has a typed local reader with signature `(i32) -> element`. The checked method owns a private prelude recording generated binding names, parameter ordinals, operation and type. Provide a borrowed `accessors()` view and a typed lookup for consumers walking the body. The lowered scalar nodes are ordinary resolved `Name` and `Call` with a real declaration in that prelude. An array itself never appears as a scalar. Expose the ordinal and checked index to a visitor without requiring it to parse generated names.

One narrow internal change suffices for emission. Give `Expr` private optional accessor metadata (operation and parameter ordinal), set only by checked accessor constructors. Centralize existing scalar construction with the field absent. Clone it with the node, including updates copied to `continue` sites. Emit a marked reader call through its local binding. Existing program calls retain `self::` qualification. Never infer dispatch from a name prefix, substitute generated source text, or expose a constructor for unchecked methods. Keep generated names unique against parameters, locals and emitter temporaries. Reserve them in the method name allocator before checking locals, using the same suffix rules as `unique_name`. Use only required reader closures and consume unused checked lengths without warnings.

This avoids a generic rewrite across statements, constant folding, flow and operators. Adding `Index` or `Length` to public `ExprKind` would break exhaustive matches. Replacing `PrimitiveType` fields would break metadata literals. Neither is necessary. The tradeoff for review is a lowered, accessor-aware body for new consumers. A source-shaped array expression tree would instead need a separate versioned view. Keep private node size and clone cost under review. No stable memory layout is assumed.

### Checker integration

1. Extract the validated header from `features/arrays.rs::check`. Share `check::parse`, class and method selection, modifiers, attributes, parameter order and name validation. Factor the receiver and argument shape checks from `check_return`. Keep its existing single-return restrictions at the original entry point.
2. D1 replaces `Scope::from_bindings` with `Scope::register_parameter` and read-only receiver lookup by original C# name. Reserve both C# names and resolved Rust names across nested scopes. Reject redeclaration and scalar use of a bare array. Only scalar bindings enter `Flow::with_parameters`. No array parameter is a writable binding. Preserve the existing `variable_name` rejection of element and member targets.
3. In `check_expression`, enable just two extra cases when this lookup is present. Length yields `Checked::value` with unchanged flow. For indexing, check the index once with the incoming flow and shared `needs_mut`, disabling further array access and calls inside the index. Require exact `I32`. Return the element type with the index's `after()` flow on both outcomes, even for bool elements. Reads are never constant-folded or accepted as statement effects. Report errors on the original nodes.
4. Share the body driver from `features/method.rs::check_body`, including `check_statements`, expression bodies, return checks and mutability. Use the current binary, conditional, assignment and loop checkers. No separate parser, operator rules, flow joins or loop lowering. Reuse `emit_statements` and `emit_expr` after the prelude. The standard scalar path has no accessor context.
5. Preserve lazy execution of `i >= 0 && i < a.Length && a[i] > 0`, `a.Length == 0 || a[0] > 0` and `take ? a[i++] : 0`. Never move a read or increment before its guard. Test `a[i++] + a[i]`, zero iterations, branch-only assignment, early return, and an update containing a read on both fallthrough and `continue`. Break and return bypass the update. Negative conversion and upper bounds retain the 020B behavior, including failure only on evaluated paths.

### Later gate for same-class forwarding

Require separate review of a versioned program API and argument representation. Generalize only its internal signature table to ordered scalar or read-only slice formals. A slice actual must be a bare current array parameter of exactly the same element type. Represent it as a checked caller parameter ordinal alongside scalar expression arguments. Do not squeeze a slice into `ExprKind::Call.arguments: Vec<Expr>`. Before implementation, approve a versioned call view and an emitter that interleaves arguments by source position.

Evaluate arguments once from left to right. Forward a shared reborrow for the duration of the call, allowing the same slice twice. Scalar actuals retain normal coercions, flow and failure order. In `F(a, i++, a, a[i])` the final read sees the updated index. If an earlier read fails, no later argument or callee executes. Validate callee entry lengths under the same contract. Reuse forward resolution and cycle rejection. No escaping borrows, array results, writes, allocation, identity, nulls, overloads, external calls or by-reference arguments. Keep forwarding disabled until these rules and their tests are approved.
