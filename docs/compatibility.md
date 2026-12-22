# clorure compatibility

`clorure` tracks `.cljc` compatibility by area, phase target, and current implementation status.

| Area | Phase 1 | Phase 2 | Phase 3 | Status | Notes |
|------|---------|---------|---------|--------|-------|
| `forms` | yes | yes | yes | Implemented | `nil`, booleans, `i64`, strings, symbols, keywords, lists, vectors, maps, quotes, `#_`, `#?`, `#?@`, tagged literals |
| `basic-seq` | yes | yes | yes | Implemented | `list`, `vector`, `count`, `first`, `rest`, `conj`, `nth`, `seq`, `empty`, `concat`, `apply` |
| `collections` | yes | yes | yes | Partial | List, vector, and map literals are read and evaluated; `PersistentSet` exists at runtime, while `#{}` set literals are rejected by the reader |
| `special-forms` | yes | yes | yes | Implemented | `ns`, `def`, `defn`, `fn` (including named self-recursion), `let`, `if`, `do`, `loop`/`recur`, `quote`, `var` |
| `basic-macros` | yes | yes | yes | Implemented | `defmacro`, `when`, `when-not`, `if-not`, `cond`, `and`, `or`, `$macros` namespaces, shared expansion budget |
| `metadata` | no | yes | yes | Implemented | `^` reader metadata desugaring to `with-meta` and runtime `meta` lookup |
| `protocols` | no | yes | yes | Implemented | `defprotocol` and cross-namespace `extend-type` with runtime type-tag dispatch |
| `exception-handling` | no | yes | yes | Partial | `try`, single untyped `catch`, `finally`, and `throw` within the same VM frame; does not catch host errors or throws across function calls |
| `multi-arity` | no | yes | yes | Implemented | Fixed and variadic `& rest` arity dispatch in `fn` and `defn` |
| `multimethod` | no | no | yes | Planned | Reserved for Phase 3; not yet implemented in analyzer or VM |
| `advanced-macro-helpers` | no | no | yes | Partial | `gensym` and syntax-quote qualification/auto-gensym (`foo#`) are implemented; runtime `~` and `~@` evaluation inside syntax-quote is not yet desugared |
| `aot-export` | no | no | yes | Partial | `aot` and `backend::rust_backend` emit valid Rust registration scaffolding with manifest entrypoints and constant tables |

## Reader and VM behavior

- `#_` discards the next readable form, including nested `#_` and forms inside collections or before quotes. Discarded syntax is still validated, while registered tagged-literal handlers are suppressed.
- Strings support standard escapes (`\n`, `\r`, `\t`, `\b`, `\f`, `\\`, `\"`) and four-hex-digit `\uNNNN` escapes. UTF-16 surrogate pairs decode to a single Unicode scalar; unpaired surrogates and malformed escapes fail with a `ReaderError`.
- Reader conditionals (`#?` and `#?@`) select `:clorure` first and `:clj` as fallback. Only unqualified `:clorure` and `:clj` feature keywords match; forms without either branch return a reader error unless discarded by `#_`.
- Unsupported reader syntax (`#{...}`, `#(...)`, `@x`, `\a`, floating-point or malformed numeric tokens, and malformed `:` or `/` tokens) fails explicitly with a `ReaderError` instead of falling back to symbols.
- `recur` rebinds the innermost `loop` or `fn` method in parallel. It must appear in tail position and cannot cross a `try` boundary. In a variadic method, the `& rest` parameter counts as one `recur` argument.
- Reader, analyzer, macro, and VM diagnostics report `file:line:column` when a source file name is supplied (or `line:column` otherwise), with caller locations formatted as `, called from ...` across nested closure calls.
