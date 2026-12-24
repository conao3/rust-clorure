# clorure

Embed `.cljc` evaluation directly inside a Rust application without bundling a JVM or Node.js runtime. `clorure` implements a self-contained Clojure/ClojureScript-style reader, lexical analyzer, macro expander, and stack-based bytecode VM in pure Rust with zero external crate dependencies.

## Quick check

Run formatting, strict Clippy, unit/integration/property tests, and doctests in one command with the pinned Nix development shell:

```sh
CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 nix develop --command sh -c \
  'cargo fmt --all --check && cargo clippy --locked --all-targets -- -D warnings && cargo test --locked'
```

## Try an expression

Evaluate source given as arguments or on standard input:

```sh
cargo run --example eval -- '(defn square [x] (* x x)) (square 12)'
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
use clorure::{AnalysisEnv, Session, Symbol, Value};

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

`Session::default()` serves only the embedded core namespaces. Pass explicit source roots to load project namespaces, and limits to bound untrusted scripts:

```rust
use std::sync::Arc;

use clorure::{AnalysisEnv, FileSystemLoader, Session, VmErrorKind, VmEvaluator, VmLimits};

let mut session = Session::new(
    Arc::new(FileSystemLoader::with_roots(vec!["src/scripts".into()])),
    Arc::new(VmEvaluator::with_limits(VmLimits {
        max_call_depth: 1_000,
        fuel: Some(100_000),
    })),
);
let error = session
    .eval_str("(loop [] (recur))", AnalysisEnv::default())
    .unwrap_err();

assert_eq!(error.as_vm().unwrap().kind, VmErrorKind::ResourceLimit);
```

Host objects are reachable through `Session::bind_host_adapter` and `(clorure.host/invoke handle 'method arg ...)`, once the session holds every `Capability` that the adapter requires.

## Documentation

- [Architecture](docs/architecture.md): compilation pipeline and runtime module boundaries.
- [Compatibility](docs/compatibility.md): phased `.cljc` feature matrix and current reader/VM semantics.
- [Release](docs/release.md): versioning and the tag-driven GitHub release.
- [Changelog](CHANGELOG.md): contents of each version.

## License

Licensed under Apache-2.0.
