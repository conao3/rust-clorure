# clorure architecture

`clorure` mirrors the ClojureScript (`cljs.js`) compilation pipeline in pure Rust so host applications can read, analyze, macro-expand, and evaluate `.cljc` sources without a JVM or JavaScript runtime.

## Pipeline modules

1. `clorure::forms`
   Defines immutable syntax data (`Form`, `FormKind`, `Symbol`, `Keyword`, and `ReaderMeta` spans), span-insensitive form comparison, and process-unique gensyms shared across the reader, macro expander, and analyzer.
2. `clorure::reader`
   Parses UTF-8 source text incrementally into `Form` trees with line/column spans, nesting depth limits, reader conditionals (`:clorure` and `:clj`), `#_` discard, metadata desugaring, duplicate map key rejection, syntax-quote qualification, and opt-in tagged literal handlers.
3. `clorure::env` and `clorure::macro_support`
   Track lexical `AnalysisEnv` scopes, `CompilerState` namespaces/vars/warnings, `MacroExpander` with shared expansion budgets (`ExpansionBudget`) and compile-time effect policies (`EvalPolicy`). Host interop is denied while a macro expands unless the policy allows it.
4. `clorure::analyzer`
   Resolves locals, namespace aliases/refers/renames, macros, and special forms (`ns`, `def`, `defmacro`, `defprotocol`, `extend-type`, `fn`, `let`, `if`, `do`, `loop`/`recur`, `quote`, `var`, `try`/`catch`/`finally`, `throw`), and collection literals into `clorure::ast::AstNode` trees. Syntax-quotes that contain `~` or `~@` lower to `clrs.core/seq`, `concat`, and `list` calls, with current-namespace qualifiers replaced by the namespace that defines each name.
5. `clorure::compiler`, `clorure::backend`, and `clorure::aot`
   Dispatch analyzed ASTs to either `backend::bytecode` (producing `BytecodeProgram` instructions and source maps executed by the stack-based `Vm`, and checked by `backend::verify::verify_bytecode` before a session runs them) or `backend::rust_backend` / `aot` (emitting AOT Rust namespace registration scaffolding, also available as `Session::emit_rust`).

## Runtime and host integration modules

- `clorure::runtime`: Runtime `Value` representation (`PersistentList`, `PersistentVector`, `PersistentMap`, `PersistentSet`, `FnValue`, `OpaqueHandle`) with Clojure equality, and `BuiltinRegistry`.
- `clorure::core` and `clorure::bootstrap`: Embedded `clrs/core.cljs` and `clrs/core.cljc` sources, bootstrap primitives, compatibility feature matrix, and process-cached `OnceLock<CoreDump>` core bootstrap state.
- `clorure::interop`: Capability-gated host interop registry (`InteropRegistry` and `Capability`) for exposing Rust callbacks explicitly. `Session::bind_host_adapter` binds an adapter to a global, and scripts call it with `clorure.host/invoke` when every capability it declares is granted.
- `clorure::error`: `ClorureError`, the error type of every public entrypoint, with one variant per stage (`Reader`, `Analyzer`, `Macro`, `Vm`, `Load`).
- `clorure::session` and `clorure::repl`: Stateful `Session` uniting `Loader` (`FileSystemLoader::with_roots` with explicit roots, path-segment validation, and circular-require detection), `CompilerState`, the single store of runtime globals, protocol dispatch tables, and incremental `eval_str` / `analyze_str` entrypoints.

The crate root re-exports the pipeline modules and the main types, so hosts write `use clorure::{Session, Value};`.

## Execution bounds

- Closures run on a heap-allocated frame stack, so script recursion does not consume the Rust stack. A call in tail position of a function, outside `try`, replaces the current frame.
- `VmLimits::max_call_depth` (default 10,000) bounds active frames, and `VmLimits::fuel` (default unbounded) bounds executed instructions. One budget covers a whole `Session` call, including macro expansion and calls that re-enter the VM through native functions. Native re-entry is separately bounded at 64 levels because it uses the Rust stack.
- Exceeding a bound returns a `VmError` of kind `ResourceLimit`, which `catch` and `finally` do not intercept.
- The bounds do not limit memory use or the nesting depth of data that a script builds. Dropping a value nested tens of thousands of levels deep can exhaust the Rust stack, so run untrusted scripts in a separate process.
- Analysis recurses on the Rust stack up to 128 levels. That needs about 1 MiB in optimized builds and up to 4 MiB in unoptimized ones.

## Formal models

`formal/` holds Lean 4 models that `nix flake check` compiles: `Utf16.lean` proves that surrogate decoding inverts encoding and yields valid scalar values, and `StackDepth.lean` proves that a program accepted by the operand-stack rules of the verifier never underflows and reaches each instruction at a fixed depth. Exception handlers are outside the model.
