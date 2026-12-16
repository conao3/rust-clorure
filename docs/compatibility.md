# rust-clorure compatibility

`rust-clorure` tracks `.cljc` compatibility as phased capability instead of a binary promise.

| Area | Phase 1 | Phase 2 | Phase 3 |
|------|---------|---------|---------|
| forms | yes | yes | yes |
| basic seq | yes | yes | yes |
| map/vector/set | yes | yes | yes |
| `defn`, `let`, `if`, `loop/recur` | yes | yes | yes |
| basic macros | yes | yes | yes |
| metadata | no | yes | yes |
| protocols | no | yes | yes |
| exception handling | no | yes | yes |
| multi-arity | no | yes | yes |
| multimethod | no | no | yes |
| advanced macro helpers | no | no | yes |
| AOT export support | no | no | yes |

Host conditionals are handled with `:clorure` as the first-class branch. Reader conditionals continue to accept fallback branches for compatibility-oriented sources, while host interop remains explicitly opt-in through registered builtins and adapters.

## Current reader and VM behavior

- `#_` discards the next readable form, including in collections or before a
  quoted form. The discarded syntax is still checked, but registered tagged
  literal handlers are not called for it.
- Strings support the basic escapes and four-hex-digit `\uNNNN` escapes.
  A UTF-16 surrogate pair is decoded as one Unicode scalar; an unpaired
  surrogate or malformed escape is a reader error.
- Reader conditional splicing accepts a list or vector in lists, vectors, and
  maps. A map must still have an even number of forms after splicing. `:clorure`
  takes precedence over `:clj`; qualified keywords do not select either branch.
- `recur` rebinds the innermost loop or function method in parallel. It must be
  in tail position and cannot cross a `try` boundary. In a variadic method, the
  rest local counts as one argument to `recur`.
- Reader, analyzer, and VM errors include line and column. When the caller
  supplies a source name, it appears in the diagnostic as well.

This remains a subset of Clojure. The reader does not interpret ratios or
namespace maps as literals, and the VM's single untyped `catch` handles
explicit throws in that VM frame, not host errors or throws across calls.
