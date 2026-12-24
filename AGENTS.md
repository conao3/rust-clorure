# Repository Guidelines for Agents

## Verification command

Run all checks with bounded parallelism inside the Nix development shell before committing:

```sh
CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 nix develop --command sh -c \
  'cargo fmt --all --check && cargo clippy --locked --all-targets -- -D warnings && cargo test --locked && RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps'
```

## Pipeline boundaries

Keep module responsibilities strictly separated across `src/clorure/`:

The crate root re-exports these modules, so hosts and tests import `clorure::session` rather than an inner path.

1. `forms` and `reader`: Pure syntax parsing, source span tracking (`ReaderMeta`), reader conditionals (`:clorure` and `:clj`), `#_` discard, and nesting depth bounds. Do not leak runtime or VM state into the reader.
2. `env`, `macro_support`, `analyzer`, and `ast`: Lexical scoping, namespace alias/refer/rename tables, macro expansion budgets (`ExpansionBudget`), compile-time effect checks (`EvalPolicy`), and special-form lowering to `AstNode`.
3. `compiler`, `backend::bytecode`, `backend::verify`, `backend::rust_backend`, and `aot`: Lowering `AstNode` trees to stack-VM `BytecodeProgram` instructions or valid AOT Rust scaffolding, and running verified programs within `VmLimits`. Every emitted program must pass `verify_bytecode`; update the verifier and `formal/StackDepth.lean` when instructions change.
4. `error`: `ClorureError` with one variant per stage, returned by every public entrypoint.
5. `runtime`, `core`, `bootstrap`, `interop`, `session`, and `repl`: Runtime `Value` types, embedded core bootstrap (`OnceLock<CoreDump>`), capability-gated host callbacks, namespace loading from explicit roots (`FileSystemLoader::with_roots`), and incremental evaluation.

## Bootstrap and compatibility synchronization

- `clrs/core.cljs` (`clrs.core`) and `clrs/core.cljc` (`clrs.core$macros`) are embedded at compile time via `include_str!` in `src/clorure/core/mod.rs` and evaluated once into `bootstrap::dump_core()`.
- Whenever `clrs/core.cljs`, `clrs/core.cljc`, or bootstrap primitives change, verify `cargo test --locked --test bootstrap --test repl --test pbt` and confirm that `Session::default()` bootstraps deterministically without duplicate `publics`.
- Whenever supported reader, analyzer, macro, or VM features change, update `core::feature_matrix()` and `docs/compatibility.md` together so `cargo test --locked --test compat` passes.

## Code, test, and documentation hygiene

- Write all code, comments, documentation, and commit messages in clear English.
- Never use forbidden punctuation code points: katakana middle dot (`U+30FB`), middle dot (`U+00B7`), or em dash (`U+2014`). Use ASCII `-`, `:`, or `,` instead.
- Never call `std::env::set_current_dir` in tests. Isolate filesystem and namespace-loader tests with per-test unique temporary directories (PID plus atomic counter with a `Drop` cleanup guard) and `FileSystemLoader::with_roots`.
- Run `nix flake check` after changing `flake.nix`, `rust-toolchain.toml`, or `formal/`; it builds the package with the pinned toolchain and compiles the Lean models.
- Keep `README.md` examples runnable; `src/lib.rs` includes `README.md` via `#![doc = include_str!("../README.md")]` so `cargo test --doc --locked` validates every Rust snippet.
