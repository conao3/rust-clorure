# clorure

Embed `.cljc` evaluation directly inside a Rust application without bundling a JVM or Node.js runtime. `clorure` implements a self-contained Clojure/ClojureScript-style reader, lexical analyzer, macro expander, and stack-based bytecode VM in pure Rust with zero external crate dependencies.

## Quick check

Run formatting, strict Clippy, unit/integration/property tests, and doctests in one command with the pinned Nix development shell:

```sh
CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 nix develop --command sh -c \
  'cargo fmt --all --check && cargo clippy --locked --all-targets -- -D warnings && cargo test --locked'
```

## Before and after

Input `.cljc` source using reader conditionals (`:clorure` branch selection), `#_` form discard, namespace switching, macros, and `loop`/`recur`:

```clojure
(ns app.pricing)
#_ :ignored-draft
(defn sum-up-to [limit]
  (loop [n limit acc 0]
    (if (zero? n)
      acc
      (recur (dec n) (+ acc #?(:clorure n :cljs 0))))))
(sum-up-to 5)
```

Evaluated Rust `EvalOutcome` result:

```text
produced_vars: [Symbol("app.pricing/sum-up-to")]
return_value:  Some(Value::Int(15))
```

## Embedding in Rust

```rust
use rust_clorure::clorure::env::AnalysisEnv;
use rust_clorure::clorure::forms::Symbol;
use rust_clorure::clorure::runtime::value::Value;
use rust_clorure::clorure::session::Session;

let mut session = Session::default();
let outcome = session
    .eval_str(
        "(ns app.pricing)
         #_ :ignored-draft
         (defn sum-up-to [limit]
           (loop [n limit acc 0]
             (if (zero? n)
               acc
               (recur (dec n) (+ acc #?(:clorure n :cljs 0))))))
         (sum-up-to 5)",
        AnalysisEnv::default(),
    )
    .expect("valid .cljc source should evaluate");

assert_eq!(outcome.produced_vars, vec![Symbol::parse("app.pricing/sum-up-to")]);
assert_eq!(outcome.return_value, Some(Value::Int(15)));
```

## Documentation

- [Architecture](docs/architecture.md): compilation pipeline and runtime module boundaries.
- [Compatibility](docs/compatibility.md): phased `.cljc` feature matrix and current reader/VM semantics.

## License

Licensed under Apache-2.0.
