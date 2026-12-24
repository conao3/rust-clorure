# Changelog

Each section describes the contents of one version, and the release workflow publishes it as the GitHub release notes.

## 0.1.0

- `.cljc` reader, analyzer, macro expander, and bytecode VM, embedded through `Session`.
- Structured `ClorureError` for every public entrypoint.
- Clojure equality, runtime syntax-quote, and `try`/`catch` across function calls.
- Call depth and instruction limits through `VmLimits`, and static checks through `verify_bytecode`.
- Capability-gated host adapters and explicit source roots.
