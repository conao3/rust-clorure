# Stage 1 audit

Base `2979077e447068d49b6f037de5ccb531aff2a159`. Full review of src, tests, examples, clrs, formal, scripts, README doctests and flake.nix. No fixed sleeps. No whole test proven incapable of failing.

23 findings await independent review. Keep all code and tests. The first five bug entries include observed release example results. The remaining bugs are static findings with checks for the reviewer.

### S01 (test) `tests/pbt.rs:295-305`

Both export lists come from empty registries. Their equality cannot detect unstable ordering. Populate both in different orders and compare with a nonempty expected list. Keep the session and AST assertions.

### S02 (test) `tests/macro.rs:107`

The unknown macro consumes no expansion budget. This assertion cannot detect missing budget checks. The recursive and branching macro tests exercise the limits.

### S03 (test) `tests/pbt.rs:245-278`

Both generated verification loops skip every rejected input and lack a success count. An analyzer rejecting every case could pass both. Require nonzero verified cases per generator.

### S04 (wrapper) `src/clorure/repl.rs:5-19`

Both public functions simply forward to Session methods. Preserve the public paths for callers such as tests/repl.rs.

### S05 (wrapper) `src/clorure/core/mod.rs:272`

Public default_call_context only returns CallContext::default(). The compatibility tests use it, so removal would change the API.

### S06 (comment) `tests/semantics.rs:15`

The doc comment on assert_all_true restates the helper name and assertion.

### S07 (dead) `src/clorure/reader.rs:64,95,704`

Cursor.offset advances with index but no span or lookup reads it. Check all Cursor uses before simplifying.

### S08 (dead) `src/clorure/analyzer.rs:1218-1234`

variadic_seen becomes true only on the last iteration. A nonfinal variadic method returns immediately, so the second-variadic diagnostic cannot run.

### S09 (dead) `src/clorure/reader.rs:110,350`

read_form calls read_item(false). The only Splice constructor rejects that context first, leaving the outer Splice error unreachable.

### S10 (dead) `src/clorure/session.rs:71`

Splitting the namespace on a dot cannot produce a segment equal to one or two dots. Empty segments already fail validation.

### S11 (duplicate) `tests/vm.rs:15,72`

Two VM tests repeat the same native integer addition registration. Share the fixture while retaining both execution paths.

### S12 (duplicate) `src/clorure/analyzer.rs:746,892`

let and loop duplicate sequential binding analysis and symbol-vector assembly. Keep loop-specific recur arity and return context separate.

### S13 (duplicate) `src/clorure/core/mod.rs:337,350`

when and when-not repeat test extraction and do construction. Branch order and error names differ.

### S14 (duplicate) `src/clorure/session.rs:329,353`

Analysis and evaluation duplicate namespace switching and reader synchronization. Verify syntax-quote qualification after ns in both paths.

### S15 (bug) `src/clorure/core/mod.rs:466`

`(and nil 1)` prints `false` instead of `nil`. The false branch hardcodes a boolean. Preserve the first falsey value and evaluate each operand once.

### S16 (bug) `src/clorure/session.rs:382-424`

`(if false (def x 1) 7) x` prints `7`. The fallback binds the whole expression result to a skipped definition. Check that user/x has no runtime binding.

### S17 (bug) `src/clorure/analyzer.rs:988`

`(def x 42) (var x)` fails with unknown global 'x' at 1:12, while `(def x 42) (var user/x)` prints `42`. The var analyzer passes the raw symbol through.

### S18 (bug) `src/clorure/analyzer.rs:1512`

`(ns a) (def x 1) (ns b) (def y 2) (ns c (:require [a :refer [x] :rename {x y}])) b/y` prints `1` instead of `2`. An unqualified rename overrides an explicit namespace.

### S19 (bug) `src/clorure/macro_support.rs:212-240`

`(defmacro __missing__/macro [& xs] 42) (+ 1 2)` prints `42` instead of `3`. Absent rename and refer entries probe a real symbol. Skip absent entries.

### S20 (bug) `src/clorure/session.rs:448-512`

Source text enters the cache before dependency loading and evaluation succeed. Preloading treats cache presence as success. Check a second load of A requiring a failing B in the same session.

### S21 (bug) `src/clorure/backend/bytecode.rs:571,719`

A global closure owns the same SharedGlobals that stores it. Session bootstrap defines inc and other closures, creating a strong Arc cycle. Verify with a Weak reference after dropping the VM and all external handles. Preserve escaped closure behavior.

### S22 (bug) `src/clorure/env.rs:162`

with_local assigns locals.len() on shadowing without growing the map. Binding x, x, y gives the last x and y the same public slot. Bytecode allocates its own slots independently.

### S23 (bug) `src/clorure/analyzer.rs:119`

Constant analysis appends to constant_table without consulting allow_constant_generation. Check analyze_with_expander on `42` with that policy disabled against the intended effect contract.
