# CI execution time

One candidate applies to the Nix job in `.github/workflows/ci.yml`. Queue time is excluded. Workflow and action lock changes are unnecessary for this audit.

## Skip the release build in checks.test

In `flake.nix`, checks.test uses buildRustPackage with its default build phase. Its custom checkPhase runs debug tests and documentation, and installPhase only creates an output directory. Set `dontBuild = true` on this check alone if the release build is incidental. Keep the default package build intact. Validate the test, documentation and formal outputs with `nix flake check --print-build-logs` before adoption. Retain a separate release check if release compilation is intentional.

| Local Cargo phase | Wall seconds |
| --- | ---: |
| cargo build --offline --release --locked --lib | 7.572285225 |
| cargo test --offline --locked -- --test-threads=2 | 8.916966153 |

The estimated avoidable work is **7.57 runner seconds per uncached execution**. This single local proxy uses Rust 1.100.1 with CARGO_BUILD_JOBS=2, RUST_TEST_THREADS=2 and a fresh CARGO_TARGET_DIR shared by the two successive commands. Nix is unavailable in this VM. Actual Nix flags, cache hits and runner speed can change the result. Parallel jobs can hide the wall-time benefit. Verified hosted savings remain unknown.

## Other checks

- Workflow concurrency cancels superseded runs by ref. Rust, Nix and release jobs have 20, 30 and 5 minute timeouts.
- Cargo.lock contains only this crate. There is no dependency download cache to populate. Neither Cargo target nor Nix store caching is configured explicitly. No cache transfer savings are measured.
- Rust checks also run under Nix, which validates the pinned environment and Lean models. Keep that coverage. No single-job override or source-built CI tool appears in the workflow.
- Checkout and install-nix use release tags v7.0.1 and v32.1.1. The release job remains tag-only.

WORKFLOW_ACTIONS_LOCK_NEEDED: no
