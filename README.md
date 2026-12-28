# clorure

Embedding a Clojure or ClojureScript runtime in a Rust application usually means bundling a JVM or Node.js process alongside your binary. `clorure` embeds `.cljc` evaluation directly inside Rust through a self-contained reader, lexical analyzer, macro expander, and stack-based bytecode VM with zero external crate dependencies.

## Quick Start

Enter the Nix development shell and evaluate an expression with the bundled example:

```bash
nix develop
cargo run --example eval -- '(defn square [x] (* x x)) (square 12)'
```

To embed `clorure` in a Rust project, add it as a path or Git dependency in `Cargo.toml`.

## Example

Evaluating a `.cljc` namespace with `Session::eval_str` returns an `EvalOutcome` containing the defined vars and final value:

```clojure
(ns app.pricing)

(defn sum-up-to [n]
  (loop [i 1 acc 0]
    (if (> i n)
      acc
      (recur (+ i 1) (+ acc i)))))

(sum-up-to 5)
```

Resulting `EvalOutcome`:

```text
EvalOutcome {
    produced_vars: [Symbol("app.pricing/sum-up-to")],
    return_value: Some(Value::Int(15)),
}
```

## Capabilities

- **Zero external crate dependencies**: pure Rust reader, lexical analyzer, macro expander, and stack-based bytecode VM.
- **Clojure/ClojureScript `.cljc` support**: reader conditionals select the `:clorure` branch, with `#_` discard forms, `ns` switching, macros, and `loop`/`recur`.
- **Project namespace loading**: load multi-file namespaces from disk via `FileSystemLoader::with_roots`.
- **Bounded execution**: enforce call depth and instruction budgets with `VmEvaluator::with_limits(VmLimits { max_call_depth, fuel })`, returning `VmErrorKind::ResourceLimit` when a limit is hit.
- **Capability-gated host interop**: expose host objects through `Session::bind_host_adapter` and invoke them via `(clorure.host/invoke handle 'method arg ...)` gated by `Capability`.

## Development

Run formatting, lints, and tests inside the Nix shell:

```bash
CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 nix develop --command sh -c \
  'cargo fmt --all --check && cargo clippy --locked --all-targets -- -D warnings && cargo test --locked'
```

## Documentation

- [Architecture](docs/architecture.md)
- [Compatibility](docs/compatibility.md)
- [Release](docs/release.md)
- [Changelog](CHANGELOG.md)

## License

Licensed under the [Apache-2.0](https://github.com/conao3/rust-clorure/blob/master/LICENSE) license.
