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
