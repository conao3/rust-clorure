# rust-clorure

An experimental Clojure/ClojureScript reader, analyzer, and bytecode VM in Rust.
The crate is a library; it has no standalone REPL executable. Use `Reader` to
read forms or `Session` to analyze and evaluate source.

```rust
use rust_clorure::clorure::env::AnalysisEnv;
use rust_clorure::clorure::runtime::value::Value;
use rust_clorure::clorure::session::Session;

let mut session = Session::default();
let result = session
    .eval_str("#_ :unused (loop [n 3] (if (zero? n) n (recur (dec n))))",
              AnalysisEnv::default())
    .expect("valid source");
assert_eq!(result.return_value, Some(Value::Int(0)));
```

See [architecture](docs/architecture.md) and [compatibility](docs/compatibility.md)
for the pipeline and supported subset.

Run the test suite, formatting check, and strict Clippy with the pinned Nix shell:

```sh
CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 nix develop --command sh -c \
  'cargo test --locked && cargo fmt --all --check && cargo clippy --locked --all-targets -- -D warnings'
```
