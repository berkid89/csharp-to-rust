# csharp-to-rust (cs2rs) — development backlog

**Baseline:** `main` at [`b5d036f`](https://github.com/berkid89/csharp-to-rust/commit/b5d036f3f3ebf94fe4f375882f85aacd58cd8a90), 2026-12-08; crate v0.1.2. Reviewed 2026-12-26.

**Goal:** grow a general-purpose, conservative C# → Rust transpiler and its checked IR incrementally. Keep it usable by downstream tools such as GPUSharp, but keep CUDA/GPU-specific behavior out of this crate.

## Current state

- One class containing one public static method; scalar `int`, `float`, `double`, `bool`; expression-bodied and block-bodied methods; locals, plain assignments, updates, branches, arithmetic/comparisons and short-circuit boolean operators.
- Library and CLI already exist, plus a public read-only typed IR (`analyze_method`, `emit_rust`) and generated feature inventory (12 supported, 4 partial, 27 unsupported rows). These counts are not language coverage.
- Existing tests compile/run selected emitted Rust via `rustc`; feature inventory checks accepted/rejected examples. CI targets Linux and Windows on pushes and pull requests to main. Packaging and the Rust 1.88.0 minimum check run on Linux.
- Repository has no visible open issues or PRs at review time. The review was against public `main`, not unsaved local changes. Rust was not installed on the review computer, so suspected bugs below need reproduction before implementation; no tests were run for this planning pass.

## How to use this backlog with Codex

- `[ ]` = pending, `[x]` = done. Pick the highest-priority pending task with the lowest ID whose dependencies are complete. **Ready** means none; **Depends** becomes ready after its listed prerequisites verify. Do not pick design-first/P3 items without review; only one task per run. `S` = small localized change; `M` = moderate multi-module change; `L` = split into separate tickets before coding. These are complexity labels, not quota estimates.
- P0 = correctness/test guardrails; P1 = next usable scalar release; P2 = larger programs; P3 = directional research (not queued for automatic implementation).
- Confirm the checkout, current branch and existing changes; inspect `AGENTS.md` if present. Recheck the baseline/feature inventory; if work is already implemented, verify it before updating status. Keep unrelated code unchanged; do not edit generated docs by hand.
- Work in a dedicated branch/worktree, add a focused regression test first where possible, and keep PRs small. Never push main, publish, tag or change package credentials automatically. Keep runtime behavior, source language evaluation order and existing public APIs intact unless explicitly approved.
- Mark an item done only after its acceptance criteria and test gates pass; record tests, commit/branch reference and any remaining limitations beneath the item. If a prospective bug is not reproducible, document the evidence rather than making speculative changes. Stop after one ticket; an external controller may check the actual 5-hour and weekly quota before starting the next. Use a reserve and fail closed on unknown limits; do not assume task count maps to quota.

### Definition of done (all implementation tickets)

1. Add accepted, invalid and/or unsupported tests as applicable in `tests/transpile/` and IR tests for new public nodes. Verify accepted output compiles and, for behavioral features, runs with expected results; test relevant negative cases. Do not silently translate unsupported C# into plausible but incorrect Rust.
2. Update relevant feature rows and examples in `src/features/`; regenerate `docs/features.md` using the project's generator. Keep the public IR read-only/checked and the CLI thin.
3. Run and report these gates (no release/publish):

```sh
cargo fmt --check
cargo run --locked --example feature_docs -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
cargo test --locked --doc
```

Run `cargo fmt` and `cargo run --locked --example feature_docs` before checking if needed. If toolchains/dependencies are missing, record the blocker; do not mark done without verification.

## Milestone A — correctness before expansion

- [x] **CS2RS-001 · P0 · S · Done — Fix scope leakage in definite assignment**
  - Evidence: `src/check.rs` tracks assignment by C# name; `Scope::in_block` exits without removing flow entries; `check_declarator` does not clear assignment on an uninitialized sibling binding. Confirmed and fixed false acceptance: `public class C { public static int F() { { int x = 1; } { int x; return x; } } }`.
  - Acceptance: first reproduce and add a negative test. If confirmed, the method must return an error (not emit uncompilable Rust). Valid sibling bindings, nested references to outer variables and assignment on both branches must still compile/run. Prevent mutability facts leaking between distinct resolved bindings; introduce stable binding identity only if needed for the fix. Add regressions for same-name sibling declarations and branch scopes.
- [x] **CS2RS-002 · P0 · S · Done — Exercise integer constant edge cases**
  - Inspect `src/features/literals.rs`, `operators.rs` and `tests/transpile/literals.rs`. Establish Roslyn/C# behavior for decimal `int.MinValue` spelling versus hexadecimal/binary literals and invalid suffix/range cases. Verified with Roslyn (.NET SDK 10.0.403) that direct negation in all three bases yields `int.MinValue`. Both `-(0x80000000)` and `-0x80000000U` yield `long` and are refused. Explicitly reject any source that requires a type outside the supported subset; also test nested constant overflow and division by zero.
  - Acceptance: accepted constants agree with C# and emitted Rust compiles; invalid/unsupported forms yield errors. Preserve runtime wrapping and existing integer division behavior.
- [x] **CS2RS-003 · P0 · S · Done — Validate floating literal edge cases**
  - `check_real` now validates finite range at the declared precision. Generated Rust matched Roslyn on 14 bit-pattern checks. Test `.5f`, `1e-3F`, digit separators, suffixed integer-looking floats, exponent overflow/underflow and negative zero. Check the C# reference compiler when available; reject valid forms outside the subset rather than inventing values.
  - Acceptance: emitted Rust compiles and finite values/signs match C#; out-of-range or Rust-inexpressible inputs are either correctly normalized or explicitly refused. Keep `m/M` decimal refusal.
- [x] **CS2RS-004 · P0 · M · Done — Add .NET/Rust differential conformance tests**
  - Extend, don't replace, the existing Rust compile/run helpers in `tests/transpile/main.rs`. Add a small opt-in test suite or script using a local .NET SDK and `rustc`, with deterministic fixture methods and no network at runtime.
  - Acceptance: compare results for integer wrap boundaries, safe integer division, bool short-circuit side effects, prefix/postfix order, float/f64 values (explicit NaN/Inf/signed-zero policy) and if/local behavior. Compare invalid examples against C# compilation when applicable. Return meaningful failures; document invocation and tool requirements. Default Rust-only tests must still work without .NET. Do not equate Rust panics with full catchable C# exception semantics.
- [x] **CS2RS-005 · P0 · S · Done — Run CI before merge and on Windows**
  - Added read-only push and PR checks for main, separate Linux and Windows CLI artifacts, and a locked Rust 1.88.0 library and CLI check. Publishing remains independent.
  - Verified locally on Windows MSVC with stable Rust 1.99.1 and the minimum check on 1.88.0. YAML and matrix settings were checked locally. Hosted Linux and Windows runs, PR event handling and artifact uploads remain unverified because this branch has not been pushed.
  - Acceptance: CI YAML and commands validate; Rust tests and CLI smoke pass on both hosts, feature-doc check runs, and no PR workflow can publish or request release credentials. Document any OS/toolchain limits.

## Milestone B — practical scalar methods (next release candidate)

- [x] **CS2RS-006 · P1 · S · Done — Add remainder `%` for existing numeric types**
  - Verified on `codex/cs2rs-001` with the standard gates, Roslyn differential suite and integer runtime tests with overflow checks on and off. Same-type numeric operands only. Integer runtime failures panic. Downstream exhaustive matches on `BinaryOp` need a `Remainder` arm.
  - Extend operator checking, typed IR, emission and inventory. Test negative operands, zero divisor, integer MIN/-1 semantics and constant-folded cases against C#; use explicit Rust operation/lowering as needed, not a blind token substitution. Float `%` only if semantics are verified.
  - Acceptance: supported examples test behavior with overflow checks on and off where relevant; invalid bool/mixed-type operands rejected.
- [x] **CS2RS-007 · P1 · M · Done — Add bitwise operators and shifts for int**
  - Verified on `codex/cs2rs-001` with all standard gates, Roslyn comparisons, overflow checks on and off, and a Rust 1.88 CLI output smoke test. Boolean bitwise operations, unsigned types and `>>>` remain unsupported. See README for exhaustive IR match changes.
  - Support `&`, `|`, `^`, `~`, `<<`, `>>`, with boolean non-short-circuit operators in a separate follow-up if necessary. C# masks shift counts; preserve arithmetic right shift and evaluation order. Explicitly decide whether `>>>` stays unsupported.
  - Acceptance: negative/large shift counts, sign bits, side-effect order, constants and type errors tested. Inventory states exact supported operators; no unsigned expansion in this ticket.
- [x] **CS2RS-008 · P1 · M · Done (dependencies: 001, 006) — Add compound assignment for supported arithmetic**
  - Verified on `codex/cs2rs-001` with the standard gates, CLI, Roslyn differential suite and both Rust overflow-check modes. Lowered to existing assignment and binary IR nodes. Only matching numeric locals and parameters are supported.
  - Add `+=`, `-=`, `*=`, `/=`, `%=` for existing matching scalar types targeting resolved parameters/locals only. Preserve C# value result, one target evaluation, left-to-right RHS side effects and mutability; reject narrowing or mixed-type forms until conversions are implemented.
  - Acceptance: compile/run statement and expression usages, nested RHS assignment and wrap/division cases; refuse unassigned/invalid targets and nonmatching types. Add typed IR coverage.
- [x] **CS2RS-009 · P1 · M · Done (dependency: 001) — Add same-type conditional expressions `?:`**
  - Verified on `codex/cs2rs-001` with standard gates, CLI and Roslyn differential tests. The checker tracks condition-specific assignment into each arm and joins paths afterward. It conservatively refuses reads that depend on correlating the boolean result with arm-specific writes. Exhaustive IR matches need `ExprKind::Conditional`.
  - Type-check bool condition and matching primitive arms; emit Rust `if` expression; carry separate true/false assignment states through checked flow and evaluate only the selected arm.
  - Acceptance: nested ternaries, short-circuit side effects, branch assignments and invalid condition/type mismatches tested; mixed-type arms remain rejected.
- [x] **CS2RS-010 · P1 · S · Done — Add inferred `var` locals**
  - Verified on `codex/cs2rs-001` with the standard gates, generated Rust execution, typed IR, CLI and Roslyn comparisons. Inference requires a single initialized scalar. A class named `var` shadows the contextual keyword.
  - Support `var` with exactly one initializer of an existing supported type, using checked expression type. Reject missing initializer, multiple declarators, null/unsupported inference and malformed syntax.
  - Acceptance: all four supported scalar types, mutation and invalid shapes tested; existing explicit local rules unchanged.
- [x] **CS2RS-011 · P1 · M · Done — Support safe implicit numeric widening**
  - Verified on `codex/cs2rs-001` with 61 standard tests, 5 doctests, the Roslyn suite, CLI output execution and formatting, lint and generated docs checks. Exhaustive matches need `ExprKind::Widen`. Compound assignments and conditional arms still require matching types.
  - Implement typed conversion IR/coercion at return, local initialization, assignment and mixed numeric binary operators for `int → float/double` and `float → double`. Keep narrowing, bool conversions, `decimal` and checked/unchecked contexts explicitly out of scope.
  - Acceptance: operator promotion and assignment examples agree with C#; rounding around `2^24`, mixed comparisons and rejected narrowing tested. Validate existing typed IR consumers; document new conversion node.
- [x] **CS2RS-012 · P1 · M · Done (dependency: 011) — Support conservative explicit numeric casts**
  - Verified on `codex/cs2rs-001` with the 16-pair matrix, 65 standard tests, 5 doctests, Roslyn comparisons, CLI output compiled with warnings denied, formatting, lint and generated docs. Only numeric identity and widening are supported. All narrowing, boolean casts and checked/unchecked contexts are refused. Exhaustive IR matches need `ExprKind::Cast`.
  - Initially support conversions with unambiguous semantics (identity and verified widening, plus selected narrowing only where C# semantics are specified and faithfully represented). Design/reject overflow, NaN, infinity, checked/unchecked behavior explicitly; do not substitute Rust saturation for C# semantics by default.
  - Acceptance: exact per-conversion supported/unsupported matrix, boundary tests and IR representation; if uncertain narrowing remains refused with useful diagnostics.
- [x] **CS2RS-013 · P1 · M · Done (dependency: 001) — Add `while` loops (no break/continue initially)**
  - Verified on `codex/cs2rs-001` with 68 standard tests, 5 doctests, Roslyn comparisons, CLI output execution, formatting, lint and generated docs. Exhaustive statement matches need `Statement::While`. Body-only writes and returns cannot prove initialization or return after the loop. Other loop forms, `break` and `continue` remain unsupported.
  - Implement typed IR and emission for precondition loop with conservative flow. Validate condition type, zero iterations, assignments through loop body and repeated mutability. Reject non-provable initialization/return paths and unsupported control transfers.
  - Acceptance: counter/sum loops and condition side effects run; reading a local only assigned in the loop remains rejected unless safe; invalid condition/loop forms rejected. Do not mark all loop forms supported.
- [x] **CS2RS-014 · P1 · M · Done (dependencies: 013, 008) — Add classic `for` loops**
  - Verified on `codex/cs2rs-001` with 71 standard tests, 5 doctests, Roslyn comparisons, CLI output compiled with warnings denied, formatting, lint and generated docs. Requires one initialized scalar local or assignment, a boolean condition and one assignment or increment/decrement update. Lowered to scoped block and while IR. No omitted clauses, comma lists, loop transfers, `foreach` or `do`.
  - Scope initializer correctly, lower to a loop preserving initializer, condition, body, increment order. Support a narrow documented `for` shape first; no `foreach`, `do`, `break` or `continue` in this ticket.
  - Acceptance: zero/many iterations, scope leakage, counter updates, nested loops and unsupported forms tested. Do not rely on Rust ranges where C# bounds can change during execution.
- [x] **CS2RS-015 · P1 · M · Depends: 013, 014 — Add `break` and `continue`**
  - Track exits by loop target and merge flow conservatively; `for` continue must execute increment before checking the next condition. Preserve nested loop semantics and valid return paths.
  - Acceptance: nested loops, early break, skipped iteration, zero iterations and invalid out-of-loop statements tested; reject unclear definite-assignment cases. Add `do/while` later as separate ticket.

## Milestone C — larger programs / public API design

- [x] **CS2RS-016 · P2 · M · Depends: 001 — Support `void` return methods**
  - Decide compatible public return-type representation: unit as a return type, not a valid scalar parameter/local. Support bare `return;` and fallthrough; refuse value returns. Keep old typed API behavior for existing scalar methods; document and isolate any unavoidable 0.x breaking API change before implementation.
  - Acceptance: early return/fallthrough and side effects compile/run; invalid return values and void locals/parameters rejected. Test IR/metadata and downstream API compatibility.
- [x] **CS2RS-017 · P2 · M · Ready — Structured diagnostics with source ranges**
  - Add additive diagnostic data to `Error` (category, optional source span, feature identifier) without parsing existing human messages or breaking `Display`/`message`. Start with syntax errors, unsupported nodes and type errors; clearly document byte versus character columns.
  - Acceptance: stable categories and spans, CLI user-facing errors and nonzero status; legacy display API still works. Add tests for multiline and UTF-8 inputs; no full parser rewrite.
- [x] **CS2RS-018 · P2 · M · Depends: 016 — Analyze multiple static methods**
  - Introduce an additive checked class/program IR and `analyze_program`/`emit_program` style API, preserving single-method entry points. First accept multiple distinct public static scalar methods without calls, collect signatures and deterministic Rust names; reject overloads and unsupported class members initially.
  - Acceptance: two+ emitted functions compile, source order/name collision behavior documented, metadata preserved, invalid signatures and existing single-method contract tested.
- [x] **CS2RS-019 · P2 · M · Depends: 018, 011 — Support same-class static method calls**
  - Resolve calls from the signature table, check arity and argument types; preserve evaluation order, permit only explicitly supported calls. Reject overloads, external calls, instance calls, and recursion unless intentionally designed and tested.
  - Acceptance: calls before/after declaration, name collision handling, nested calls and wrong signatures compile/run or reject correctly. Defer `System.Math` mapping to follow-on issue.
- [x] **CS2RS-020 | P2 | Design complete - Arrays, indexing and `.Length`**
  - [Design for review](docs/array-design.md) on `codex/cs2rs-001` against `865bd11`. Reviewed public IR and metadata contracts, checked parameter handling and current array refusals. Documentation only. No syntax enabled.
  - **Review outcome:** Approved the opt-in API, single-return grammar and non-null borrowed input contract for 020A and subsequently approved direct reads in 020B and their differential tests in 020C. Later slices await separate authorization.

### Array slices

- [x] **CS2RS-020A | P2 | M | Done after 020 review - Checked parameters and Length**
  - Add the opt-in checked method API, scalar and read-only vector parameter metadata, shared name resolution and direct `a.Length` returns. Validate every slice length using checked conversion. Test all four element types, empty inputs, synthetic overflow, unsupported signatures, read-only IR and unchanged scalar callers. Update feature examples using the opt-in API.
  - Verified on `codex/cs2rs-001` after `7eddfc6`. All 87 standard tests, 9 doctests, offline Roslyn comparison, lint, formatting and generated docs passed. Generated Rust ran with warnings denied. Oversized lengths used synthetic inputs. The scalar CLI rejected an array signature with exit 1. No indexing or writes.
- [x] **CS2RS-020B | P2 | M | Done after 020A - Signed element reads**
  - Add direct `a[i]` returns with exact element result, checked scalar int index, single evaluation and safe bounds checks. Compile/run both overflow modes. Verify updates, alias-safe reads, invalid conversions, negative and upper bounds, rejected writes and calls. Include focused Roslyn comparisons.
  - Verified on `codex/cs2rs-001` after `21cd5c9`. All 88 standard tests, 9 doctests, formatting, generated docs, Clippy and offline Roslyn comparisons passed. The read fixtures ran with warnings denied and overflow checks on and off. C# bounds exceptions and Rust conversion or indexing panics were checked separately. No writes to arrays, nested reads or forwarding.
- [x] **CS2RS-020C | P2 | S | Done after 020B - Differential boundary matrix**
  - Expand the offline oracle to the full element, signed-zero, alias and failure matrix in the design. Separate exception and panic probes. Confirm default tests run without .NET.
  - Verified on `codex/cs2rs-001` after `7471456`. With dotnet absent from PATH, 88 standard tests and 9 doctests passed and both opt-in tests were skipped. Formatting, generated inventory and Clippy passed. With PATH restored, both offline Roslyn suites passed. The array matrix checks all four types and 48 isolated invalid accesses per Rust overflow mode with warnings denied. No change to supported syntax.
- [x] **CS2RS-020D | P3 | Design complete after 020C - Composition and forwarding**
  - [Composition proposal](docs/array-design.md#cs2rs-020d-composition-proposal) against `cc93494` on `codex/cs2rs-001`. Reviewed the direct-return checker, scalar flow, loop lowering, call representation and emitter. Documentation only.
  - **Review gate:** D1 through D4 approved for the opt-in arrays::v2 path with shared scalar checking and explicit typed accessor metadata. Each requires its own run and standard gates. Forwarding (D5), mutation (E) and allocation (F) remain unapproved.
- [x] **CS2RS-020D1 | P2 | S | Done after 020D review - Shared header and scope**
  - Extract the shared array header and opt-in receiver registry. Reserve names across scalar and array bindings. Test nested shadowing, snake-case collisions, empty scalar context and identical direct-return output. Verify unchanged scalar metadata literals, exhaustive enum matches and existing negative diagnostics. No new public syntax.
  - Verified on `codex/cs2rs-001` after `cbb479d`. Shared header and scoped parameter registry preserve direct output, diagnostic order and metadata. Arrays remain outside scalar assignment flow. All 91 standard tests, 9 doctests, both offline Roslyn suites, formatting, generated docs and Clippy passed. No public syntax added.
- [x] **CS2RS-020D2 | P2 | M | Done after 020D1 - Checked scalar read operands**
  - Add private prelude descriptors and typed accessor lowering to the existing expression checker and emitter. Keep the path internal. Test exact int indices, ordinal lookup, scalar result widening, mutable index flow, helper name collisions and copy-through-clone. Compile and run paired reads and guarded empty input. Reject bare arrays, writes, nested array indices and calls.
  - Verified on `codex/cs2rs-001` after `bb98ce8`. Private accessor identity survives cloning, and checked reads share scalar flow and emission. Internal Rust fixtures passed with warnings denied in both overflow modes. All 94 standard tests, 9 doctests, both existing offline Roslyn suites, formatting, generated docs and Clippy passed. No new public syntax.
- [x] **CS2RS-020D3 | P2 | M | Done after 020D2 - Opt-in summation API**
  - Expose the versioned checked single-method API using shared block and loop checking. Compile-fail forged IR. Compare the documented sum with Roslyn for empty, singleton, mixed signs and wrapping totals in both Rust overflow modes. Require warnings denied, lazy guard and invalid assignment regressions before enabling this path. Update generated inventory and API examples.
  - Verified on `codex/cs2rs-001` after `aa31483`. Shared body checking, typed read metadata and generated sum example. Formatting, docs, Clippy, 96 default tests, 10 doctests and both offline Roslyn suites passed. Generated sum and lazy guards ran with warnings denied in both overflow modes.
- [x] **CS2RS-020D4 | P2 | S | Done after 020D3 - Flow and failure matrix**
  - Extend the offline oracle across bool and floating reads, both short-circuit operators, ternaries, index side effects, while/for zero trips, continue updates, break and early return. Check skipped faults and evaluated negative and upper bounds independently. Require specific C# exceptions and Rust failures, never compile failures or unrelated crashes. Verify default tests without .NET.
  - Verified 96 default tests and 10 doctests without dotnet on PATH. Both offline suites passed with the SDK restored. The array oracle checks 60 bounds failures per overflow mode, including 12 v2 cases, with warnings denied. Same-type floating ternaries passed.
  - [x] Follow-up after `a00fcd6`. Reproduced Rust `unused_parens` for `first ? (double)a[i] : b[i]` with float and double inputs. Both arms now use return-value emission, preserving grouping inside casts and comparisons. The warning-denied regression and offline Roslyn checks cover lazy selection, signed zero, finite values, infinities and NaN classification in both overflow modes.
- [x] **CS2RS-020D5 | P3 | Design approved at 8218d84 - Borrowed forwarding**
  - Specify versioned program argument nodes, ordered shared reborrows and scalar evaluation. Require cases for duplicate aliases, forward calls, mixed argument side effects, first-fault order, exact element mismatch, recursion and escape rejection. Implementation proceeds in D5a through D5c. Mutation and allocation remain outside D1 through D5.
  - [D5 proposal](docs/array-design.md#d5-review-proposal). Approved the scalar child projection, program-only method view and expression-only call scope.
- [x] **CS2RS-020D5a | P3 | Done after D5 approval | Internal signatures**
  - Collect mixed ordered signatures and resolve forward targets. Test source ordinals, shadowing, collisions and duplicate rejection. No public entry point.
  - Verified 99 default tests, 10 doctests, both offline suites, formatting, generated docs, Clippy and CLI scalar success and array rejection. Mixed signatures remain internal.
- [x] **CS2RS-020D5b | P3 | Done after D5a | Checked argument slots**
  - Check scalar flow, exact slice bindings and cycles. Test cloned slots, duplicate aliases, mismatches and escape rejection.
  - Private checker verified with cloned ordered slots, scalar flow and widening, duplicate aliases, invalid argument forms and cycles. All 101 default tests, 10 doctests, both existing offline suites, CLI smoke checks and standard gates passed. Forwarding execution awaits D5c.
- [x] **CS2RS-020D5c | P3 | Done after D5b | Program emission and conformance**
  - Verify ordered emission, callee checks, guarded calls and first faults with the D5 probes before exposing the versioned API. Require compatibility and offline differential gates.
  - Verified borrowed views, scalar and slice order, duplicate aliases, guards, name collisions, first faults and callee length checks. Generated Rust ran with warnings denied in both overflow modes. Both offline suites passed. CLI remains scalar-only.
- [x] **CS2RS-020E | P3 | Design approved at 1f29667 | Depends on 020 review - Mutation and reference semantics**
  - Specify identity, nullability, alias-observable writes and rebinding using same-array counterexamples. No automatic exclusive borrows.
  - [Mutation design and verified host probes](docs/array-design.md#cs2rs-020e-mutation-design). Approved shared Cell inputs, caller alias obligations, fault timing and the opt-in v3 host boundary.
- [x] **CS2RS-020E1 | P3 | Done after E approval - Checked element stores**
  - Private places, exact scalar stores, caller adaptation and alias tests. Check diagnostics and legacy rejection.
  - Verified private statement stores with exact element types, RHS effects before bounds faults, aliasing and diagnostics. Generated Rust passed in both overflow modes. Public paths remain closed. Full mutation comparisons await E3.
- [x] **CS2RS-020E2 | P3 | Done after E1 - Mutation expressions**
  - Verify nested alias writes, returned values, compound capture and updates against the E probes.
  - Private assignment results, scalar widening on simple stores, matching numeric compounds and prefix/postfix updates passed warning-denied execution in both overflow modes. Roslyn spot checks matched aliasing, update order, loop timing, rounding and signed zero. Mixed compounds and public mutation remain disabled.
- [x] **CS2RS-020E3 | P3 | Done after E2 and API review - Host conformance**
  - Gate public exposure on offline Roslyn comparisons, fault order, final buffers and both Rust overflow modes.
  - Exposed opaque v3 programs and typed mutation, parameter and call views after private Rust/Roslyn agreement. Verified 107 default tests and 12 doctests without dotnet on PATH, then all three offline suites. The mutation oracle checks values, buffers, aliases and failure order with warnings denied in both overflow modes. Single-threaded hosts only.
- [x] **CS2RS-020F | P3 | Scoped model approved, owned ABI pending | Depends on 020E - Allocation and escaping arrays**
  - Decide ownership, zero initialization, failure and return lifetimes. Leave jagged and multidimensional shapes for separate proposals.
  - [Allocation and escape proposal](docs/array-design.md#cs2rs-020f-allocation-and-escape-proposal). Standalone probes agreed on defaults, dynamic negative sizes, argument order and returned aliases. Only scoped ownership approved at `e8585f4`.
- [x] **CS2RS-020F1 | P3 | Done after scoped approval - Private local allocation**
  - Explicit matching declarations, lexical binding IDs, checked literal or variable length, default initialization and diagnostics. Verify scope and negative sizes.
  - Private allocation verified for signed decimal literals and assigned int variables. Checked lexical IDs, four zero defaults, negative lengths and synthetic capacity failures. Public APIs still reject allocation. Local access awaits F2.
- [x] **CS2RS-020F2 | P3 | Done after F1 - Local reads, writes and borrowed calls**
  - Test loop freshness, same-buffer forwarding and no escape. Require constant analysis before effectful sizes.
  - Private local Length, reads, mutations and borrowed calls retain typed origins. Both overflow modes and a Roslyn spot check matched on fresh loops, guards, duplicate aliases and zero bounds. Effectful lengths remain deferred pending complete constant analysis. Public scoped access awaits F3.
- [x] **CS2RS-020F3 | P3 | Done after F2 and scoped API approval - Scoped conformance**
  - Gate exposure on the F3 Roslyn, warning and compatibility checks.
  - Exposed opaque arrays::scoped programs and borrowed origin views after private comparison. Public matrix passed with warnings denied in both overflow modes, including fresh defaults, aliases, external buffers and 48 guarded fault/order cases. All 114 default tests and 13 doctests passed without dotnet on PATH. All four offline suites passed. Effectful lengths and escaping handles remain excluded.
- [ ] **CS2RS-020F4 | P3 | Depends on F3 and separate ownership approval - Private owned handles**
  - Verify fresh and aliased returns across calls without copying, including distinct equal buffers.
- [ ] **CS2RS-020F5 | P3 | Depends on F4 and owned API review - Rebinding and conformance**
  - Test capture order, failed rebinding, old aliases and final buffers before owned exposure.

## Later / not ready for autonomous implementation

- [ ] **CS2RS-021 · P3 · L — Expand scalar types**: prioritize `uint`, `long`, `ulong`; split literal typing, operator promotion and casts per type. `byte`, `short`, `char`, `decimal` each have separate semantics. No bulk type mapping.
- [ ] **CS2RS-022 · P3 · L — Namespaces, multiple classes, multiple files and using directives**: design symbol resolution and Rust module layout incrementally, with collision/visibility tests; no fake import support.
- [ ] **CS2RS-023 · P3 · L — String, reference/nullability and enum semantics**: plan individually; avoid pretending Rust ownership and C# identity/UTF-16/nullability are the same.
- [ ] **CS2RS-024 · P3 · L — Classes, fields/properties, constructors, generics and interfaces**: explicit design milestones, not one implementation ticket. Keep OO, LINQ, async and full exception semantics out of the near-term queue.

## Recommended first run

Use CS2RS-001. It is a bounded semantic-correctness issue inferred from actual code; even if disproved, a regression test and explanation are useful. Then work through the P0 guardrails before expanding the language. Suggested first scalar milestone: `%`, bitwise operations, `?:`, compound assignment, `var`, widening and classic loops. Do not tie an automatic release to completion of a checklist.

**Codex prompt:**

> Read `BACKLOG.md` and repository instructions. Reconcile the backlog with the current checkout. Pick exactly one highest-priority task eligible under the readiness and dependency rules above. Work on an isolated branch/worktree, reproduce any suspected defect, implement only that task, add focused behavioral and negative tests, regenerate feature documentation where applicable, and run the definition-of-done checks. Record the outcome and remaining limitations in `BACKLOG.md`. Stop when the task is complete or genuinely blocked. Do not publish, tag, push main or start another task.

Source: [public repository](https://github.com/berkid89/csharp-to-rust), [feature inventory](https://github.com/berkid89/csharp-to-rust/blob/b5d036f3f3ebf94fe4f375882f85aacd58cd8a90/docs/features.md), [CI](https://github.com/berkid89/csharp-to-rust/blob/b5d036f3f3ebf94fe4f375882f85aacd58cd8a90/.github/workflows/ci.yml).
