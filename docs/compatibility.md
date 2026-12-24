# clorure compatibility

`clorure` tracks `.cljc` compatibility by area, phase target, and current implementation status.

| Area | Phase 1 | Phase 2 | Phase 3 | Status | Notes |
|------|---------|---------|---------|--------|-------|
| `forms` | yes | yes | yes | Implemented | `nil`, booleans, `i64`, strings, symbols, keywords, lists, vectors, maps, quotes, `#_`, `#?`, `#?@`, tagged literals; duplicate map keys are rejected |
| `basic-seq` | yes | yes | yes | Implemented | `list`, `vector`, `count`, `first`, `rest`, `conj`, `nth`, `seq`, `empty`, `concat`, `apply`; `nil` is an empty sequence, and maps and sets are seqable |
| `collections` | yes | yes | yes | Partial | List, vector, and map literals are read and their elements evaluated; `hash-map`, `get`, and `(:key map default)` build and look up maps; `PersistentSet` exists at runtime, while `#{}` set literals are rejected by the reader |
| `special-forms` | yes | yes | yes | Implemented | `ns`, `def`, `defn`, `fn` (including named self-recursion), `let`, `if`, `do`, `loop`/`recur`, `quote`, `var` |
| `basic-macros` | yes | yes | yes | Implemented | `defmacro`, `when`, `when-not`, `if-not`, `cond`, `and`, `or`, `$macros` namespaces, shared expansion budget |
| `metadata` | no | yes | yes | Implemented | `^` reader metadata desugaring to `with-meta` and runtime `meta` lookup |
| `protocols` | no | yes | yes | Implemented | `defprotocol` and cross-namespace `extend-type` with runtime type-tag dispatch |
| `exception-handling` | no | yes | yes | Partial | `try`, `finally`, `throw`, and a single untyped `catch` that intercepts thrown values and runtime errors across function calls; typed `catch` clauses are not supported |
| `multi-arity` | no | yes | yes | Implemented | Fixed and variadic `& rest` arity dispatch in `fn` and `defn` |
| `multimethod` | no | no | yes | Planned | Reserved for Phase 3; not yet implemented in analyzer or VM |
| `advanced-macro-helpers` | no | no | yes | Implemented | Syntax-quote with symbol resolution, auto-gensym (`foo#`), runtime `~` and `~@`, and nesting up to 3 levels |
| `aot-export` | no | no | yes | Partial | `Session::emit_rust` and `aot` emit valid Rust registration scaffolding with manifest entrypoints and constant tables |

## Reader and VM behavior

- `#_` discards the next readable form, including nested `#_` and forms inside collections or before quotes. Discarded syntax is still validated, while registered tagged-literal handlers are suppressed.
- Strings support standard escapes (`\n`, `\r`, `\t`, `\b`, `\f`, `\\`, `\"`) and four-hex-digit `\uNNNN` escapes. UTF-16 surrogate pairs decode to a single Unicode scalar; unpaired surrogates and malformed escapes fail with a `ReaderError`.
- Reader conditionals (`#?` and `#?@`) select `:clorure` first and `:clj` as fallback. Only unqualified `:clorure` and `:clj` feature keywords match; forms without either branch return a reader error unless discarded by `#_`.
- Unsupported reader syntax (`#{...}`, `#(...)`, `@x`, `\a`, floating-point or malformed numeric tokens, and malformed `:` or `/` tokens) fails explicitly with a `ReaderError` instead of falling back to symbols.
- `recur` rebinds the innermost `loop` or `fn` method in parallel. It must appear in tail position and cannot cross a `try` boundary. In a variadic method, the `& rest` parameter counts as one `recur` argument.
- Reader, analyzer, macro, and VM diagnostics report `file:line:column` when a source file name is supplied (or `line:column` otherwise), with caller locations formatted as `, called from ...` across nested closure calls.
- `=` accepts one or more values. Lists and vectors with equal elements are equal, maps and sets compare regardless of order, metadata is ignored, and functions are equal only to themselves.
- Map literals, `hash-map`, and the Rust constructors `Value::map` and `Value::set` reject duplicate keys.
- Quoting yields data: `'(a b)` is a list and `'a` is a symbol. Vector and map literals evaluate their elements.
- `+`, `-`, `*`, and `/` take any number of `i64` values that Clojure accepts. Overflow, division by zero, and quotients that are not integers are errors.
- `when`, `when-not`, and `when-let` accept any number of body forms, and the else branch of `if-not` is optional.
- `str` concatenates the printed form of its arguments, with `nil` as the empty string and top-level strings unquoted.
- `catch` binds the thrown value, or `{:message "..."}` for a runtime error. An error that passes through `finally` keeps its message and locations. Exceeding a VM limit cannot be caught.
- Inside a source-defined macro, literal arguments are plain values, while symbols and collections are forms that sequence functions, `get`, and `=` treat as data.
- A `def` initializer can refer to the name it defines.
