# clorure architecture

`clorure` mirrors the ClojureScript (`cljs.js`) compilation pipeline in pure Rust so host applications can read, analyze, macro-expand, and evaluate `.cljc` sources without a JVM or JavaScript runtime.

## Pipeline modules

1. `clorure::forms`
   Defines immutable syntax data (`Form`, `FormKind`, `Symbol`, `Keyword`, and `ReaderMeta` spans) shared across the reader, macro expander, and analyzer.
2. `clorure::reader`
   Parses UTF-8 source text incrementally into `Form` trees with line/column spans, nesting depth limits, reader conditionals (`:clorure` and `:clj`), `#_` discard, metadata desugaring, syntax-quote qualification, and opt-in tagged literal handlers.
3. `clorure::env` and `clorure::macro_support`
   Track lexical `AnalysisEnv` scopes, `CompilerState` namespaces/vars/warnings, `MacroExpander` with shared expansion budgets (`ExpansionBudget`) and compile-time effect policies (`EvalPolicy`), and deterministic `gensym` generation.
4. `clorure::analyzer`
   Resolves locals, namespace aliases/refers/renames, macros, and special forms (`ns`, `def`, `defmacro`, `defprotocol`, `extend-type`, `fn`, `let`, `if`, `do`, `loop`/`recur`, `quote`, `var`, `try`/`catch`/`finally`, `throw`) into `clorure::ast::AstNode` trees.
5. `clorure::compiler`, `clorure::backend`, and `clorure::aot`
   Dispatch analyzed ASTs to either `backend::bytecode` (producing `BytecodeProgram` instructions and source maps executed by the stack-based `Vm`) or `backend::rust_backend` / `aot` (emitting AOT Rust namespace registration scaffolding).

## Runtime and host integration modules

- `clorure::runtime`: Runtime `Value` representation (`PersistentList`, `PersistentVector`, `PersistentMap`, `PersistentSet`, `FnValue`, `OpaqueHandle`), `BuiltinRegistry`, and namespace/var containers.
- `clorure::core` and `clorure::bootstrap`: Embedded `clrs/core.cljs` and `clrs/core.cljc` sources, bootstrap primitives, compatibility feature matrix, and process-cached `OnceLock<CoreDump>` core bootstrap state.
- `clorure::interop`: Capability-gated host interop registry (`InteropRegistry` and `Capability`) for exposing Rust callbacks explicitly.
- `clorure::session` and `clorure::repl`: Stateful `Session` uniting `Loader` (`FileSystemLoader::with_roots` with path-segment validation and circular-require detection), `CompilerState`, shared runtime globals, protocol dispatch tables, and incremental `eval_str` / `analyze_str` entrypoints.
