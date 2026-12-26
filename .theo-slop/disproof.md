# Independent disproof for rust-clorure

Reviewed `dd108732c16d29f5d118f670da3e17e96c1f58a4` against base `2979077e447068d49b6f037de5ccb531aff2a159`.

Survived 15 / Disproved 6 / Vetoed 2

Counts cover the 23 audit.json findings. Auxiliary leads are separate. No intentional timeout or cancellation victim sleeps found. Preserve every public path in api-surface.before.txt and all existing test coverage.

Pinned Rust 1.100.1 with two build jobs and two test threads. Formatting, Clippy with warnings denied, 95 tests including two doctests and documentation with warnings denied passed directly through Cargo. Nix was unavailable. Reproductions used the unchanged eval example and an external Rust client.

## Audit decisions

### S01 - survived - `tests/pbt.rs:295-305`

BuiltinRegistry::new delegates to an empty default HashMap. Neither instance registers anything before exported_values sorts by symbol text (runtime/builtin.rs:58-78). Both lists stay empty even if sorting breaks. Check a fixed nonempty order across opposite insertion orders. Keep the independent session and AST checks.

### S02 - disproved - `tests/macro.rs:107`

macro_support.rs:135-152 returns None before accounting for an unknown head. Equality still tests that macroexpand preserves the input. tests/macro.rs separately covers recursive depth, branching count and policy rejection. The test name overstates this one assertion, which remains useful.

### S03 - survived - `tests/pbt.rs:245-278`

Both 1,200-case loops guard every verifier call with successful analysis. The string loop also skips reader errors. Zero accepted forms would pass either loop. Require a positive verification count separately for each seed. Keep rejection sampling and both emitters.

### S04 - vetoed - `src/clorure/repl.rs:5-19`

src/lib.rs exports repl. tests/repl.rs:19-26 imports both free functions and passes a mutable Session. Removing either path breaks callers even though the methods remain.

### S05 - vetoed - `src/clorure/core/mod.rs:272`

core::default_call_context is public through src/lib.rs and used directly by tests/compat.rs:52-140. CallContext::default has equivalent behavior but cannot preserve existing imports on removal.

### S06 - disproved - `tests/semantics.rs:15`

The helper compares to Ok(Value::Bool(true)) for every expression in a shared session. Its short comment accurately describes the assertion. Deleting one line gives no actionable improvement.

### S07 - survived - `src/clorure/reader.rs:64,95,704`

Private Cursor.offset is initialized and incremented alongside index in bump. peek indexes chars with index and ReaderMeta uses line, column and file. Cursor copies add no observer. Preserve last_consumed and Unicode span tests in tests/reader.rs.

### S08 - survived - `src/clorure/analyzer.rs:1218-1234`

A rest parameter before the final method immediately returns the last-method error. Only the final iteration can set variadic_seen. Two variadic methods triggered that earlier error in eval. Retain the diagnostic asserted in tests/analyzer.rs:195 and fixed-arity checks.

### S09 - survived - `src/clorure/reader.rs:110,350`

read_item passes false from read_form through to read_dispatch. The only Splice constructor at reader.rs:384 requires true. Top-level #?@(:clorure [1]) failed at 1:1 while the bracketed version returned [1]. Only the redundant outer diagnostic is dead. Keep exhaustive handling, dispatch validation and collection splicing (tests/reader.rs:263-290).

### S10 - survived - `src/clorure/session.rs:71`

session.rs:85-100 splits the stripped base on every ASCII dot. No segment can contain a dot. Empty segments still reject leading, trailing and repeated dots. Only the two equality tests are redundant. Preserve qualification, separator and normal-component checks.

### S11 - disproved - `tests/vm.rs:15,72`

tests/vm.rs registers identical native addition in two independent states. One test checks BranchNil and a let call, the other self-call and shadowing. Sharing a fixture is optional cleanup with no demonstrated defect or measured gain.

### S12 - disproved - `src/clorure/analyzer.rs:746,892`

analyze_let inherits recur_arity while analyze_loop enters a loop and sets Return with a new arity. Both correctly extend scope after each initializer, as required by sequential bindings in tests/repl.rs:709-710. Extraction alone offers no verified benefit.

### S13 - disproved - `src/clorure/core/mod.rs:337,350`

expand_when and expand_when_not share special_form and nil_form already. Opposite branch placement and distinct missing-test errors are intentional. tests/repl.rs exercises both. Combining the functions would only parameterize that distinction.

### S14 - disproved - `src/clorure/session.rs:329,353`

Session::analyze_str switches namespace after analysis. eval_str must first evaluate and apply runtime effects. Both synchronize the reader before its next form. No stale qualification demonstrated. A shared helper alone is speculative.

### S15 - survived - `src/clorure/core/mod.rs:466`

eval printed false for (and nil 1), nil for (and 1 nil) and false for (and false (throw 2)). expand_and substitutes Bool(false) for every nonfinal falsey operand. Preserve the actual value, single evaluation and short-circuiting. tests/repl.rs:196 covers truthy operands.

### S16 - survived - `src/clorure/session.rs:382-424`

After (if false (def x 1) 7), Session::global(user/x) returned Some(Int(7)). Bytecode emission records both branches statically. Missing globals fall back to the expression result in eval_str even without SetGlobal execution. Preserve public Evaluator behavior and distinguish actual writes from produced_vars metadata.

### S17 - survived - `src/clorure/analyzer.rs:988`

After (def x 42), (var x) failed with unknown global 'x' at 1:12 while (var user/x) returned 42. analyze_var ignores state and bytecode.rs:314 emits raw LookupVar. Resolve globals in namespace context without capturing a same-name local. Preserve the existing value representation.

### S18 - survived - `src/clorure/analyzer.rs:1512`

Defined a/x=1 and b/y=2, then required a in c with :refer [x] :rename {x y}. [y b/y] returned [1 1]. resolve_symbol falls through from a missing alias to a bare-name rename even for qualified symbols. Preserve aliases and the unqualified rename tested in tests/analyzer.rs:77.

### S19 - survived - `src/clorure/macro_support.rs:212-240`

(+ 1 2) returned 3 alone and 42 after (defmacro __missing__/macro [& xs] 42). resolve_macro probes this legal symbol when mappings are absent. Skip absent entries while retaining the lookup priority for actual renamed, referred, current and core macros.

### S20 - survived - `src/clorure/session.rs:448-512`

A counting Loader served (ns a (:require [b :as b])) 17 and (ns b) (throw 99). Two load_ns(a) calls in one session loaded a,b then only a. The first threw 99 at 1:8 and the second returned 17. session.rs:455-510 treats cached source as successful initialization. Preserve cycle detection and public source_cache access.

### S21 - survived - `src/clorure/backend/bytecode.rs:571,719`

A delegating Evaluator retained only Arc::downgrade(globals). After a scalar result and Session drop the weak handle reported 11 strong owners. Clearing the map through a temporary upgrade left zero. SetGlobal stores closures that clone the same Arc (bytecode.rs:761,797). Session::try_new loads core including inc. Preserve SharedGlobals, external closures and live global rebinding. A weak-only capture could break escaped functions.

### S22 - survived - `src/clorure/env.rs:162`

Chaining AnalysisEnv::with_local for x, x, y yielded simultaneous public slots 1 and 1. Replacing x leaves map length at one. This is observable in LocalBinding metadata. The bytecode compiler uses independent local_slots (bytecode.rs:104-121), so no VM misexecution is established.

### S23 - survived - `src/clorure/analyzer.rs:119`

With allow_constant_generation=false the expander denied ConstantGeneration for the span of 42, yet analyze_with_expander succeeded and changed an empty constant_table to [Int(42)]. analyze_constant unconditionally calls add_constant. Unlike namespace and macro checks in tests/macro.rs:205, this effect has no analyzer guard. Limit the finding to table generation. No broader prohibition on reading literals is implied.

## Auxiliary leads

Recalculated from the supplied pairs using mean(log(A/B)) plus or minus 2.201 sample standard errors, then exponentiated. Fixed AB order may bias results. No modified binaries were built or timed in Stage 2. Ratios apply only to the stated stress cases.

### 10wh.md - many forms - survived

Recomputed 12 paired log ratios from Stage 1. Geometric mean 5.232x, 95% lower endpoint 4.619x, minimum pair 3.724x. eval_str hashes the same immutable 60,000 bytes 6,000 times. Only the source hash is invariant. Keep file, namespace, line and column per form and preserve observable bytecode_cache keys.

### 10wh.md - map first - survived

Geometric mean 10.580x, 95% lower endpoint 9.424x, minimum pair 7.899x for 501 calls on 2,000 entries. core::first uses Value::seq_items (runtime/value.rs:571), building a vector for every entry in storage order. entries().first() preserves that order if it returns the same key-value vector and nil on empty maps. Keep opened() handling.

### ci-wins.md - skip release compilation - disproved

flake.nix:83-94 leaves the build phase enabled. The CI workflow runs nix flake check and the Rust job checks debug builds. Removing the release build could drop coverage. A single local Cargo phase time cannot establish an equivalent Nix check or hosted savings. Keep the workflow and flake unchanged.

WORKFLOW_ACTIONS_LOCK_NEEDED: no
