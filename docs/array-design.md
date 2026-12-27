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

The D1-D3 composition path is available through `arrays::v2`. The original array API still checks direct returns only. See D5 for program forwarding.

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

Evaluate arguments once from left to right. Forward a shared reborrow for the duration of the call, allowing the same slice twice. Scalar actuals retain normal coercions, flow and failure order. In `F(a, i++, a, a[i])` the final read sees the updated index. If an earlier read fails, no later argument or callee executes. Validate callee entry lengths under the same contract. Reuse forward resolution and cycle rejection. No escaping borrows, array results, writes, allocation, identity, nulls, overloads, external calls or by-reference arguments. Forwarding is enabled only in the reviewed v2 program API.

### D5 review proposal

Approved at `8218d84`. D5a and D5b implement internal signatures and checked call slots. D5c exposes checked program analysis, borrowed views and emission. Add only `arrays::v2::analyze_program(&str) -> Result<Program, Error>` and `arrays::v2::emit_program(&Program) -> String` plus borrowed inspection views. Require one class, at least one array input somewhere in the class, and distinct public static methods returning supported scalars. Permit scalar-only helpers. Defer void and standalone calls in this first expression-only call subset. Keep the CLI, scalar program and both single-method array APIs unchanged.

#### Checked representation

* An opaque program owns class metadata and methods in source order. Expose a borrowed program method view with names, attributes, ordered `ArrayParameter` inputs, result, body and accessor bindings. Do not hand out a standalone emittable v2 method whose dependencies could be lost.
* Reuse the two-pass method collector and deterministic Rust name allocator. For the new path replace the scalar-only target signature internally with ordered `ParameterKind` entries. Collect all signatures before checking bodies. Resolve unqualified identifiers only, rejecting shadowing by a local, scalar or array parameter. Record caller-to-target edges by method ordinal even in lazy arms. Run the existing cycle check before returning any program. Distinguish local read helpers from method calls by checked origin.
* Keep the public scalar `ExprKind::Call` shape. In program bodies its expression vector holds only the checked scalar children in source order. Attach private clone-preserving metadata to the expression for the target method ordinal and one slot per formal. A scalar slot indexes that vector. A slice slot records the caller parameter ordinal and element type. No duplicated expression trees, fabricated scalar values or name-based lookup.
* Provide `v2::call(&Expr) -> Option<CallRef<'_>>` only for these marked nodes. Expose the target ordinal, result type and ordered non-exhaustive argument views `Scalar(&Expr)` or `Slice { caller_parameter, element }`. Enumerating the view gives the formal ordinal. All ordinals are zero-based across the full corresponding list. Consumers must use this view for full arity. Keep construction private and test cloning, especially copied loop updates. Legacy expression walkers see only scalar children. Use the ordered view to visit forwarded slices.

#### Binding and execution

Check arity first. Zip positional arguments with formals left to right. For a scalar, check once with incoming flow, apply existing widening and pass its outgoing flow to the next slot. For a slice, resolve a bare current array parameter with identical element type and leave flow unchanged. No element widening. Allow nested scalar-result calls outside indices. Preserve D3 restrictions inside indices.

```csharp
public class Example {
    public static int Run(int i, int[] a) => Mix(a, i++, a, a[i]);
    public static int Mix(int[] x, int old, int[] y, int next)
        => x[old] + y.Length + next;
}
```

For Run, target 1 has slots slice(1, int), scalar(0), slice(1, int), scalar(1). Emit the equivalent of the following Rust call at its original expression site, using allocated names and the existing checked reader.

```rust
self::mix(a, { let old = i; i = i32::wrapping_add(i, 1); old }, a, read(i))
```

Walk slots in order, using the existing scalar emitter and caller binding names. Passing a shared slice to a shared slice formal permits duplicate aliases without copying elements or requiring exclusive access. Each argument runs once. Do not hoist work across guards or into the callee. An argument fault prevents all subsequent evaluation and entry. After argument evaluation, each callee independently checks every slice length in formal order with checked i32 conversion, including unused and repeated slices. Retain checked signed indices and safe indexing. Rust panic and C# exception recovery differ.

Reject wrong arity, named or optional arguments, ref/out/in, overloads, qualified or external calls, recursion, null/default, conditional slice selection, array locals, rebinding, mutation, allocation, escaping results, identity, covariance, jagged and multidimensional arrays. Keep non-null stable inputs for the entire call chain.

#### Acceptance probes

1. Compare Run(0, [4,7]) with Rust run(0, &[4,7]) for 13. Forward to a later method, reverse distinct inputs and verify a noncommutative result. Exercise all four element kinds, scalar widening, mangling collisions and a three-method chain. Assert the four slots above and reject forged IR.
2. Use a helper returning its last scalar argument. Pass an empty slice twice and a constant to verify length-only use. Guard Run on empty input with a conditional returning 42 and require no access on the skipped path.
3. For a helper whose body divides by a runtime zero, pass a negative read followed by an upper-bound read, then reverse them. Require the respective conversion or bounds panic in Rust. Roslyn must throw IndexOutOfRangeException in both cases. Replace the second read with runtime division by zero to distinguish first fault in C#. With valid arguments require the callee division fault. Compile before probing and isolate each failure. Check synthetic oversized lengths separately without forging a slice.
4. Reject int[] to double[], a scalar in a slice slot and vice versa, a shadowed target, self and mutual cycles, and every escape form. Check legacy rejection and unchanged scalar output. Run generated Rust with warnings denied in both overflow modes and compare with the offline oracle, including signed zero bits and NaN classification. Keep default tests SDK-independent.

## CS2RS-020E mutation design

Host model approved at `1f29667`. E3 exposes checked host programs through `arrays::v3`. See [the executable fixture](../examples/cells.cs). Keep the CLI, scalar APIs, direct reads and v2 programs unchanged. Add a separate opt-in `arrays::v3::analyze_program` and `emit_program` for single-threaded host execution. Start from D5's class, signature and call restrictions. Accept stable, non-null, zero-based one-dimensional arrays of int, float, double and bool with scalar results. No new array creation, resizing, null/default, identity or equality, rebinding, array locals, escaping results, ref/out/in, covariance, partial views, pointers or concurrent access. C# array identity matters for shared storage even though source identity tests remain excluded.

### Representation and caller contract

Use `&[core::cell::Cell<T>]` throughout a v3 call graph, including inputs only read by a particular helper. All four element types are Copy. Forward the same shared handle in D5 slot order, even twice. Read with get and commit with set. Retain only a shared handle, signed index and copied scalar values across RHS calls. No mutable element reference, dynamic borrow guard, unsafe code, per-call allocation or buffer copy. A whole-buffer RefCell borrow held through an aliasing RHS could panic on a legal write. Never cache element values across calls except when the source captures the old value. Immutable lengths may be cached. Check each formal length fits i32 at each entry, including repeated and unused inputs.

The caller supplies live Cell storage or borrows each distinct mutable buffer once using the safe adapter below. Reuse that exact view for every occurrence of the same C# object. Distinct objects must have disjoint storage. Partially overlapping views have no counterpart here and remain outside the caller contract. End the view's use before accessing the original buffer. No simultaneous ordinary references into that storage. A caller with only a shared plain slice cannot upgrade it. No synchronization or atomicity is implied. Cell is not Sync. This host ABI promises no GPU address-space mapping, kernel ABI, cross-thread visibility or device panic support.

An exclusive alternative could admit only one array root and prohibit duplicating it across live formals, or require caller-proven disjoint roots plus transitive call-site analysis. It would reject Run below even though the program is safe and deterministic. Do not infer uniqueness from different parameter names or translate arbitrary formals to mutable slices.

### Checked effects and ordering

Use a private checked place with caller parameter ordinal, exact element type and one checked scalar-only int index. Keep receivers bare. Reuse D5 signatures and cycle checks, scalar flow, lazy branches and loop lowering. Provide versioned borrowed operation views for store, compound and prefix/postfix with place, operation, optional checked RHS and scalar result. Keep mutation metadata separate from v2 read and program call identities. Use private helper bindings with typed metadata for integration into the scalar tree. Emit inline Rust blocks at the original evaluation point using fresh names. Never implement compound operations as an eager helper taking the RHS by value.

1. Resolve the receiver once and evaluate the signed index once, including side effects. Index evaluation faults stop everything. Feed its outgoing assignment state to the RHS. At each required bounds check, use checked usize conversion followed by safe indexing. No wrapping, clamping or speculative checks.
2. Simple assignment evaluates and converts the RHS **before** checking the destination, even for negative indices. Save it in a temporary before calling set because Rust evaluates a method receiver first. On success return the stored value. An RHS fault wins over a bad destination. Simple stores accept exact types and the existing implicit scalar widening conversions.
3. Compound assignment checks bounds and copies the old element **before** the RHS. A bad index skips the RHS. Evaluate the RHS once, then compute from the saved old value even if another alias overwrote the cell. Commit once on success and yield the new value. Use existing matching numeric arithmetic including wrapping int operations, division and remainder failure rules. No implicit narrowing or bool arithmetic.
4. Prefix and postfix updates check and read once, compute plus or minus one, then store once. Prefix yields the new value and postfix the old. Use typed floating one or wrapping int arithmetic. A failed check preserves index effects. Discard results for statements. Never roll back earlier writes on failure. Propagate flow only on normal completion, without assuming a skipped arm or zero-trip loop wrote anything.
5. For calls, each argument finishes before the next starts. An earlier fault prevents later arguments and callee entry. Guarded operations stay lazy. Rust panics model termination only. Do not promise C# exception recovery or rollback.

### Reproducible probes

Run the C# block as Program.cs in a .NET 10 console project with `dotnet run -c Release`. Main is an external harness. Run the hand-written host equivalent with `rustc --edition=2024 -D warnings main.rs` and execute the binary. Both blocks can also run independently of v3.

```csharp
using System;
class Probe {
    public static int Run(int[] a) => Mix(a, a);
    public static int Mix(int[] a, int[] b) => a[0] += (b[0] = 5);
    static void Main() {
        int[] x = { 3 };
        Console.WriteLine($"{Run(x)} {x[0]}");
        foreach (int i in new[] { -1, 1 }) {
            x[0] = 3;
            try { x[i] = (x[0] = 5); }
            catch (IndexOutOfRangeException) { Console.WriteLine($"simple {x[0]}"); }
            x[0] = 3;
            try { x[i] += (x[0] = 5); }
            catch (IndexOutOfRangeException) { Console.WriteLine($"compound {x[0]}"); }
            int j = i;
            try { x[j++]++; }
            catch (IndexOutOfRangeException) { Console.WriteLine($"update {j} {x[0]}"); }
        }
    }
}
```

```rust
use std::cell::Cell;
fn mix(a: &[Cell<i32>], b: &[Cell<i32>]) -> i32 {
    let old = a[0].get();
    let rhs = { b[0].set(5); 5 };
    let value = old.wrapping_add(rhs);
    a[0].set(value);
    value
}
fn main() {
    let mut data = [3];
    let x = Cell::from_mut(&mut data[..]).as_slice_of_cells();
    println!("{} {}", mix(x, x), x[0].get());
    assert_eq!(data, [8]);
}
```

Observed locally with SDK 10.0.403 and rustc. Both printed `8 8`. For each bad index Roslyn printed `simple 5` then `compound 3`. The update lines were `update 0 3` and `update 2 3`. A distinct-buffer control starting at 3 and 9 must end at 8 and 5. Add a second helper that writes through one alias and returns a read through the other. Compare duplicate and distinct actuals across a forward call and a nested call.

### Review and acceptance gates

* E1 after model approval. Validate private places and exact-type simple stores. Test host adaptation, all four kinds, repeated aliases, empty inputs and name collisions. Reject writes in v2. Report unsupported shapes at the receiver or target and type errors at the index or RHS with existing UTF-8 ranges. Diagnose bool arithmetic at the operator. Keep public entry points closed.
* E2 after E1. Add assignment values, nested same-class effects, compound operations and both updates. For x=[3,7] and i=0, `x[i++] = i` yields 1 and leaves [1,7]. From a fresh [3], `x[0]++ + ++x[0]` yields 8 and leaves [5]. Check wrapping extrema, signed zero and NaN classification, short-circuit guards, skipped updates and prior writes retained after failure.
* E3 after E2 and API review. Gate public exposure on the offline Roslyn matrix and warning-denied generated Rust in both overflow modes. Compare returns and final buffers. Probe bad targets with runtime division by zero on the RHS. Expect division first for simple assignment and bounds first for compound. Check exact C# exception classes and specific Rust panic categories separately. Use isolated unwind-enabled tests with a narrowly scoped AssertUnwindSafe around Cell-only probes to inspect prior writes. Reject unrelated panics or compile failures. Keep default tests SDK-independent and rerun legacy CLI and API checks. Allocation and escaping require separate review.

## CS2RS-020F allocation and escape proposal

Scoped design approved at `e8585f4`. F3 exposes scoped declarations through [arrays::scoped](../README.md#allocate-local-scratch-arrays). Escaping ownership still requires review. Keep the CLI, scalar APIs and v2/v3 unchanged. Recommend two independently gated host contracts. The first enables scratch buffers inside scalar-returning methods. The second changes the caller ABI and needs separate review even if the first ships.

### Scoped ownership

Start with one explicit declarator per statement, `T[] a = new T[n];`, matching int, bool, float or double. Accept an exact int scalar length. Initially restrict it to a signed decimal literal or assigned int variable. Effectful lengths remain deferred pending complete constant analysis. Do not treat an unknown constant expression as a runtime value. Keep array initializers, inferred types, multiple declarators, aliases, reassignment and returns out of this stage. Permit scalar-only method signatures when a body allocates. Use the opt-in checked program API `arrays::scoped`.

Represent the owner as a private fixed-use `Vec<Cell<T>>` in its lexical block. Never expose resizing. Reserve exactly once with `try_reserve_exact` and populate with `resize_with(len, Cell::default)`. The observable initial values are integer zero, false and positive floating zero. Each execution creates fresh storage, including each loop iteration. Borrow the initialized owner as a shared Cell slice for reads, writes and later nonescaping calls. Drop on scope exit, including return, break and continue. No borrow may outlive the owner. A callee receives the same view twice for duplicate actuals. A borrowed parameter can never become an owned result by copying.

Reuse parsing, scalar flow, loop lowering and E3 effects. Add a versioned private statement representation for allocation and a typed binding ID distinguishing parameter ordinal from local declaration ID. V3 accessors and call slots currently identify parameters only. Keep those public views intact. Expose ordered allocation, length expression, element type, read/write target and argument origin through new borrowed views. Reserve names before checking the initializer, reject self-use and shadowing, track scope exit and make the local available only after successful initialization. Emit local lengths and readers at the declaration site, never in the parameter prelude. Reject unsupported shapes at their syntax and wrong types or known negative sizes at the dimension with UTF-8 spans.

### Evaluation and limits

Evaluate the length once at its original control-flow point. Preserve side effects and faults before checking the resulting i32. Reject negative constants at analysis (Roslyn CS0248). For dynamic negatives, fail checked conversion before reservation, later arguments or callee entry. Use a distinct negative-length panic corresponding to OverflowException. Zero succeeds and indexing still faults. Check representable byte layout separately from sign and report capacity or reservation failure distinctly. Do not wrap, clamp or silently return empty storage. CLR array limits, allocator aborts and catchable out-of-memory recovery cannot be matched portably. Restrict equivalence to representable sizes with available memory. Test layout failures synthetically without exhausting memory.

If initializer lists are later reviewed, allocate and default-fill first, then evaluate and store converted items once in lexical order. An item fault preserves earlier external effects and skips subsequent items and publication. Keep this syntax disabled now.

### Escaping ownership requires a new ABI

For later `arrays::owned`, use an opaque fixed-size handle backed by `Rc<[Cell<T>]>` for **all** array inputs, locals and results across the call graph. Construct fresh storage only at allocation. Safe Vec-to-Rc conversion can move elements into another allocation at construction. Account for peak memory and infallible allocation limits. Never convert a borrowed v3 slice implicitly. Use Rc::clone on reference assignment, by-value argument capture and returning an existing alias. Move only a proven last use. Never clone the backing array, use copy-on-write or return a reference to a local. The last strong handle releases storage. Scalar elements cannot form reference cycles.

Start with exact-type initialized aliases and direct fresh or parameter returns. Use typed scalar/array signatures and an array expression category independent of scalar Expr. Check all return paths, preserve forward resolution and reject recursion. Later allow rebinding after evaluating the complete RHS successfully. Rebinding a parameter changes only the callee binding. Earlier aliases keep the old object. Capture arguments left to right before a later argument can rebind a variable. Capture the receiver handle before index evaluation and retain it through RHS effects. Preserve E3 simple versus compound bounds timing. Resolve Length and readers against the current handle, never a stale cached binding. Keep one handle per distinct caller object. Identity, if ever approved, needs allocation identity such as Rc::ptr_eq, including empty arrays. Content equality and element pointers cannot establish it.

Both models require a single host thread and a host allocator. No GPU, concurrent mutation, null/default references, ref/out/in, covariance, resizing, jagged or multidimensional arrays, identity operators, fields, closures or unmanaged interop. No unsafe lifetime extension.

### Reproduced probes and review gates

Run the first block in a .NET 10 console project with `dotnet run -c Release` and the second with `rustc --edition=2024 -D warnings main.rs` then execute it. These are standalone probes beyond the current transpiler subset. The Rust probe isolates conversion failure with Option so the harness can inspect effects.

```csharp
using System;
class Probe {
    static int[] First(int[] x, int n) => x;
    static int[] Make(int n) => new int[n];
    static void Main() {
        int i = -1;
        try { First(Make(i++), i++); }
        catch (OverflowException) { Console.WriteLine($"negative {i}"); }
        Console.WriteLine($"{Make(0).Length} {Make(1)[0]} {((new bool[1])[0] ? 1 : 0)} {BitConverter.SingleToInt32Bits((new float[1])[0])} {BitConverter.DoubleToInt64Bits((new double[1])[0])}");
        int[] a = Make(1), old = a;
        int[] r = First(a, (a = Make(1))[0] = 9);
        r[0] = 7;
        Console.WriteLine($"{old[0]} {a[0]}");
    }
}
```

```rust
use std::{cell::Cell, rc::Rc};
type A = Rc<[Cell<i32>]>;
fn first(x: A, _: i32) -> A { x }
fn make(n: i32) -> Result<A, std::num::TryFromIntError> {
    Ok(vec![Cell::new(0); usize::try_from(n)?].into())
}
fn main() {
    let mut i = -1;
    let mut next = || { let old = i; i += 1; old };
    let result = (|| Some(first(make(next()).ok()?, next())))();
    assert!(result.is_none());
    println!("negative {i}");
    println!("{} {} {} {} {}", make(0).unwrap().len(), make(1).unwrap()[0].get(),
        u8::from(Cell::<bool>::default().get()), Cell::<f32>::default().get().to_bits(),
        Cell::<f64>::default().get().to_bits());
    let mut a = make(1).unwrap();
    let old = Rc::clone(&a);
    let r = first(Rc::clone(&a), { a = make(1).unwrap(); a[0].set(9); 9 });
    r[0].set(7);
    assert!(Rc::ptr_eq(&old, &r) && !Rc::ptr_eq(&a, &r));
    println!("{} {}", old[0].get(), a[0].get());
}
```

SDK 10.0.403 and rustc 1.99.1 both printed `negative 0`, `0 0 0 0 0`, then `7 9`. The first increment survived and the second was skipped. The returned handle still wrote the first buffer. Separately compiling `new int[-1]` produced CS0248.

* F1 requires approval of scoped ownership. Test lengths -1, int.MinValue, zero and one, all default bit patterns, duplicate names, self-use, sibling scopes and scalar-only entry signatures. Keep private.
* F2 adds reads, E3 writes and borrowed forwarding. Test fresh zeroes each iteration, skipped branches, zero-length bounds, same-buffer helper writes and forbidden escape. Admit effectful sizes only with constant analysis and single-evaluation tests.
* F3 requires scoped API review and offline Roslyn comparisons of final buffers, failures and side effects. Require warning-denied Rust in both overflow modes, SDK-independent defaults and legacy rejection.
* F4 requires independent ownership review. Test fresh results surviving callee exit, duplicate versus distinct returns, same contents in distinct buffers and a three-call alias chain. F5 gates rebinding and public owned exposure on the order probe above, receiver capture across RHS rebinding, failed RHS preserving the old binding and all F3 compatibility checks.
