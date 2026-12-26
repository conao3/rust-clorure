use std::collections::HashMap;
use std::sync::Arc;

use crate::clorure::env::CompilerState;
use crate::clorure::error::ClorureError;
use crate::clorure::forms::{Form, FormKind, ReaderMeta, Symbol};
use crate::clorure::runtime::builtin::{BuiltinFn, BuiltinRegistry, CallContext};
use crate::clorure::runtime::value::{FnValue, Value};

pub const CORE_NS: &str = "clrs.core";
pub const CORE_MACROS_NS: &str = "clrs.core$macros";
pub const BOOTSTRAP_NS: &str = "clorure.bootstrap.primitives";
pub const CORE_SOURCE_PATH: &str = "clrs/core.cljs";
pub const CORE_MACROS_SOURCE_PATH: &str = "clrs/core.cljc";
const CORE_SOURCE: &str = include_str!("../../../clrs/core.cljs");
const CORE_MACROS_SOURCE: &str = include_str!("../../../clrs/core.cljc");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompatibilityPhase {
    Phase1,
    Phase2,
    Phase3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImplementationStatus {
    Implemented,
    Partial,
    Planned,
}

impl ImplementationStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Implemented => "Implemented",
            Self::Partial => "Partial",
            Self::Planned => "Planned",
        }
    }
}

impl std::fmt::Display for ImplementationStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeatureStatus {
    pub area: &'static str,
    pub phase1: bool,
    pub phase2: bool,
    pub phase3: bool,
}

impl FeatureStatus {
    pub fn status(&self) -> ImplementationStatus {
        match self.area {
            "forms"
            | "basic-seq"
            | "special-forms"
            | "basic-macros"
            | "metadata"
            | "protocols"
            | "multi-arity"
            | "advanced-macro-helpers" => ImplementationStatus::Implemented,
            "collections" | "exception-handling" | "aot-export" => ImplementationStatus::Partial,
            _ => ImplementationStatus::Planned,
        }
    }
}

pub fn feature_matrix() -> Vec<FeatureStatus> {
    vec![
        FeatureStatus {
            area: "forms",
            phase1: true,
            phase2: true,
            phase3: true,
        },
        FeatureStatus {
            area: "basic-seq",
            phase1: true,
            phase2: true,
            phase3: true,
        },
        FeatureStatus {
            area: "collections",
            phase1: true,
            phase2: true,
            phase3: true,
        },
        FeatureStatus {
            area: "special-forms",
            phase1: true,
            phase2: true,
            phase3: true,
        },
        FeatureStatus {
            area: "basic-macros",
            phase1: true,
            phase2: true,
            phase3: true,
        },
        FeatureStatus {
            area: "metadata",
            phase1: false,
            phase2: true,
            phase3: true,
        },
        FeatureStatus {
            area: "protocols",
            phase1: false,
            phase2: true,
            phase3: true,
        },
        FeatureStatus {
            area: "exception-handling",
            phase1: false,
            phase2: true,
            phase3: true,
        },
        FeatureStatus {
            area: "multi-arity",
            phase1: false,
            phase2: true,
            phase3: true,
        },
        FeatureStatus {
            area: "multimethod",
            phase1: false,
            phase2: false,
            phase3: true,
        },
        FeatureStatus {
            area: "advanced-macro-helpers",
            phase1: false,
            phase2: false,
            phase3: true,
        },
        FeatureStatus {
            area: "aot-export",
            phase1: false,
            phase2: false,
            phase3: true,
        },
    ]
}

/// Core functions implemented in Rust.
const CORE_FUNCTIONS: &[&str] = &[
    "+",
    "-",
    "*",
    "/",
    "=",
    "apply",
    "boolean",
    "concat",
    "conj",
    "count",
    "empty",
    "first",
    "get",
    "hash-map",
    "list",
    "meta",
    "nil?",
    "nth",
    "rest",
    "seq",
    "some?",
    "str",
    "vector",
    "with-meta",
];

pub fn install_phase1(registry: &mut BuiltinRegistry) {
    for namespace in [CORE_NS, "clorure.core"] {
        for name in CORE_FUNCTIONS {
            register_core_symbol(registry, namespace, name, core_builtin(name));
        }
    }
}

pub fn install_bootstrap_primitives(
    state: &mut CompilerState,
    runtime_state: &mut HashMap<Symbol, Value>,
) {
    state.register_ns(Symbol::parse(BOOTSTRAP_NS));
    for (symbol, value) in bootstrap_primitives() {
        let short = Symbol::parse(symbol.name());
        state.register_var(symbol.clone(), value.clone());
        state.register_var(short.clone(), value.clone());
        runtime_state.insert(symbol, value.clone());
        runtime_state.insert(short, value);
    }
}

pub fn install_into_state(
    state: &mut CompilerState,
    runtime_state: &mut HashMap<Symbol, Value>,
    registry: &BuiltinRegistry,
) {
    state.register_ns(Symbol::parse(CORE_NS));
    state.register_ns(Symbol::parse(CORE_MACROS_NS));
    state.register_ns(Symbol::parse("clorure.core"));
    for (symbol, value) in registry.exported_values() {
        state.register_var(symbol.clone(), value.clone());
        runtime_state.insert(symbol.clone(), value.clone());
        if symbol.is_qualified() {
            let short = Symbol::parse(symbol.name());
            state.register_var(short.clone(), value.clone());
            runtime_state.insert(short, value);
        }
    }
}

pub fn core_source() -> String {
    CORE_SOURCE.to_string()
}

pub fn core_macros_source() -> String {
    CORE_MACROS_SOURCE.to_string()
}

pub fn source_map_for(ns: &Symbol) -> Option<String> {
    match ns.to_string().as_str() {
        CORE_NS => Some(format!("bootstrap://{CORE_SOURCE_PATH}")),
        CORE_MACROS_NS => Some(format!("bootstrap://{CORE_MACROS_SOURCE_PATH}")),
        _ => None,
    }
}

pub fn embedded_namespace_source(ns: &Symbol) -> Option<&'static str> {
    match ns.to_string().as_str() {
        CORE_NS | "clorure.core" => Some(CORE_SOURCE),
        CORE_MACROS_NS => Some(CORE_MACROS_SOURCE),
        _ => None,
    }
}

pub fn phase_for(feature: &str) -> Option<CompatibilityPhase> {
    feature_matrix().into_iter().find_map(|status| {
        if status.area == feature {
            if status.phase1 {
                Some(CompatibilityPhase::Phase1)
            } else if status.phase2 {
                Some(CompatibilityPhase::Phase2)
            } else if status.phase3 {
                Some(CompatibilityPhase::Phase3)
            } else {
                None
            }
        } else {
            None
        }
    })
}

pub fn is_compat_branch_supported(feature: &str, phase: CompatibilityPhase) -> bool {
    feature_matrix()
        .into_iter()
        .find(|status| status.area == feature)
        .is_some_and(|status| match phase {
            CompatibilityPhase::Phase1 => status.phase1,
            CompatibilityPhase::Phase2 => status.phase2,
            CompatibilityPhase::Phase3 => status.phase3,
        })
}

pub fn default_call_context() -> CallContext {
    CallContext::default()
}

fn register_core_symbol(
    registry: &mut BuiltinRegistry,
    namespace: &str,
    name: &str,
    function: BuiltinFn,
) {
    registry.register(Symbol::parse(&format!("{namespace}/{name}")), function);
}

type MacroFn = fn(&[Form]) -> Result<Form, ClorureError>;

const CORE_MACROS: &[(&str, MacroFn)] = &[
    ("->", |forms| expand_thread("->", forms, false)),
    ("->>", |forms| expand_thread("->>", forms, true)),
    ("and", |forms| Ok(expand_and(forms))),
    ("cond", expand_cond_macro),
    ("defn", expand_defn),
    ("if-not", expand_if_not),
    ("or", |forms| Ok(expand_or(forms))),
    ("when", expand_when),
    ("when-let", expand_when_let),
    ("when-not", expand_when_not),
];

fn bootstrap_primitives() -> Vec<(Symbol, Value)> {
    let functions = CORE_FUNCTIONS.iter().map(|name| {
        let symbol = Symbol::new(Some(BOOTSTRAP_NS.to_string()), *name);
        let builtin = core_builtin(name);
        let context = CallContext::default();
        let function = FnValue::native(Some(symbol.clone()), usize::MAX, move |args| {
            builtin(args, &context)
        });
        (symbol, Value::Fn(function))
    });
    let macros = CORE_MACROS.iter().map(|(name, expand)| {
        let symbol = Symbol::new(Some(BOOTSTRAP_NS.to_string()), *name);
        let function = FnValue::native(Some(symbol.clone()), usize::MAX, move |args| {
            let forms = args
                .iter()
                .map(expect_macro_form)
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Value::Form(Box::new(expand(&forms)?)))
        });
        (symbol, Value::Macro(function))
    });
    functions.chain(macros).collect()
}

fn list_form(items: Vec<Form>, meta: &ReaderMeta) -> Form {
    Form::new(FormKind::List(items), meta.clone())
}

fn special_form(name: &str, args: impl IntoIterator<Item = Form>, meta: &ReaderMeta) -> Form {
    let head = Form::symbol(None, name, meta.clone());
    list_form(std::iter::once(head).chain(args).collect(), meta)
}

fn nil_form(meta: &ReaderMeta) -> Form {
    Form::new(FormKind::Nil, meta.clone())
}

fn expand_when(forms: &[Form]) -> Result<Form, ClorureError> {
    let [test, body @ ..] = forms else {
        return Err(ClorureError::runtime("when expects a test"));
    };
    let meta = &test.meta;
    let body = special_form("do", body.iter().cloned(), meta);
    Ok(special_form(
        "if",
        [test.clone(), body, nil_form(meta)],
        meta,
    ))
}

fn expand_when_not(forms: &[Form]) -> Result<Form, ClorureError> {
    let [test, body @ ..] = forms else {
        return Err(ClorureError::runtime("when-not expects a test"));
    };
    let meta = &test.meta;
    let body = special_form("do", body.iter().cloned(), meta);
    Ok(special_form(
        "if",
        [test.clone(), nil_form(meta), body],
        meta,
    ))
}

fn expand_if_not(forms: &[Form]) -> Result<Form, ClorureError> {
    let (test, then_branch, else_branch) = match forms {
        [test, then_branch] => (test, then_branch, nil_form(&then_branch.meta)),
        [test, then_branch, else_branch] => (test, then_branch, else_branch.clone()),
        _ => {
            return Err(ClorureError::runtime(
                "if-not expects a test, a then branch, and an optional else branch",
            ));
        }
    };
    Ok(special_form(
        "if",
        [test.clone(), else_branch, then_branch.clone()],
        &test.meta,
    ))
}

fn expand_when_let(forms: &[Form]) -> Result<Form, ClorureError> {
    let [binding_form, body @ ..] = forms else {
        return Err(ClorureError::runtime("when-let expects a binding vector"));
    };
    let FormKind::Vector(bindings) = &binding_form.value else {
        return Err(ClorureError::runtime("when-let expects a binding vector"));
    };
    let [name, _init] = bindings.as_slice() else {
        return Err(ClorureError::runtime(
            "when-let expects exactly one binding pair",
        ));
    };
    let meta = &binding_form.meta;
    let body = special_form("do", body.iter().cloned(), meta);
    let guarded = special_form("if", [name.clone(), body, nil_form(meta)], meta);
    Ok(special_form("let", [binding_form.clone(), guarded], meta))
}

fn expand_cond_macro(forms: &[Form]) -> Result<Form, ClorureError> {
    if !forms.len().is_multiple_of(2) {
        return Err(ClorureError::runtime(
            "cond expects an even number of forms",
        ));
    }
    Ok(expand_cond(forms))
}

fn expand_defn(forms: &[Form]) -> Result<Form, ClorureError> {
    let [name, fn_tail @ ..] = forms else {
        return Err(ClorureError::runtime(
            "defn expects a symbol and a function body",
        ));
    };
    if !matches!(name.value, FormKind::Symbol(_)) {
        return Err(ClorureError::runtime("defn expects a symbol name"));
    }
    if fn_tail.is_empty() {
        return Err(ClorureError::runtime(
            "defn expects at least one function body form",
        ));
    }
    let function = special_form("fn", fn_tail.iter().cloned(), &name.meta);
    Ok(special_form("def", [name.clone(), function], &name.meta))
}

fn expand_thread(name: &str, forms: &[Form], last: bool) -> Result<Form, ClorureError> {
    let [first, steps @ ..] = forms else {
        return Err(ClorureError::runtime(format!(
            "{name} expects at least one form"
        )));
    };
    steps.iter().try_fold(first.clone(), |current, step| {
        let items = match &step.value {
            FormKind::Symbol(_) | FormKind::Keyword(_) => vec![step.clone(), current],
            FormKind::List(items) if items.is_empty() => {
                return Err(ClorureError::runtime(format!(
                    "{name} steps cannot be empty lists"
                )));
            }
            FormKind::List(items) => {
                let mut items = items.clone();
                let position = if last { items.len() } else { 1 };
                items.insert(position, current);
                items
            }
            _ => {
                return Err(ClorureError::runtime(format!(
                    "{name} steps must be symbols, keywords, or lists"
                )));
            }
        };
        Ok(list_form(items, &step.meta))
    })
}

fn expect_macro_form(value: &Value) -> Result<Form, ClorureError> {
    match value {
        Value::Form(form) => Ok((**form).clone()),
        _ => Err(ClorureError::runtime("macro expects reader forms")),
    }
}

fn default_meta() -> ReaderMeta {
    ReaderMeta::new(1, 1, 1, 1, None)
}

/// Binds each operand but the last to a temporary that later steps test, so that the value of the
/// first falsey operand is the result. The bindings share one `let` to keep the nesting flat, and
/// the last operand stays in tail position.
fn expand_and(forms: &[Form]) -> Form {
    let Some((last, init)) = forms.split_last() else {
        return Form::new(FormKind::Bool(true), default_meta());
    };
    let Some(first) = init.first() else {
        return last.clone();
    };
    let when_truthy = |previous: &Option<Form>, form: &Form| match previous {
        Some(previous) => special_form(
            "if",
            [previous.clone(), form.clone(), previous.clone()],
            &form.meta,
        ),
        None => form.clone(),
    };
    let mut bindings = Vec::with_capacity(init.len() * 2);
    let mut previous = None;
    for form in init {
        let temp = crate::clorure::macro_support::gensym(Some("and__"));
        let temp = Form::new(FormKind::Symbol(temp), form.meta.clone());
        bindings.push(temp.clone());
        bindings.push(when_truthy(&previous, form));
        previous = Some(temp);
    }
    let bindings = Form::new(FormKind::Vector(bindings), first.meta.clone());
    special_form("let", [bindings, when_truthy(&previous, last)], &first.meta)
}

fn expand_or(forms: &[Form]) -> Form {
    match forms {
        [] => Form::new(FormKind::Nil, default_meta()),
        [single] => single.clone(),
        [first, rest @ ..] => {
            let temp = crate::clorure::macro_support::gensym(Some("or__"));
            let temp_form = Form::new(FormKind::Symbol(temp), first.meta.clone());
            Form::new(
                FormKind::List(vec![
                    Form::symbol(None, "let", first.meta.clone()),
                    Form::new(
                        FormKind::Vector(vec![temp_form.clone(), first.clone()]),
                        first.meta.clone(),
                    ),
                    Form::new(
                        FormKind::List(vec![
                            Form::symbol(None, "if", first.meta.clone()),
                            temp_form.clone(),
                            temp_form,
                            expand_or(rest),
                        ]),
                        first.meta.clone(),
                    ),
                ]),
                first.meta.clone(),
            )
        }
    }
}

fn expand_cond(clauses: &[Form]) -> Form {
    match clauses {
        [] => Form::new(FormKind::Nil, default_meta()),
        [test, expr, rest @ ..] => {
            if matches!(
                &test.value,
                FormKind::Keyword(keyword)
                    if keyword.namespace().is_none() && keyword.name() == "else"
            ) {
                return expr.clone();
            }
            Form::new(
                FormKind::List(vec![
                    Form::symbol(None, "if", test.meta.clone()),
                    test.clone(),
                    expr.clone(),
                    expand_cond(rest),
                ]),
                test.meta.clone(),
            )
        }
        _ => Form::new(FormKind::Nil, default_meta()),
    }
}

/// Folds integers with a checked operation and reports overflow under the operator's name.
fn fold_ints(
    name: &str,
    initial: i64,
    args: &[Value],
    operation: impl Fn(i64, i64) -> Option<i64>,
) -> Result<Value, ClorureError> {
    args.iter()
        .try_fold(initial, |acc, arg| {
            let Value::Int(value) = arg else {
                return Err(ClorureError::runtime(format!(
                    "{name} expects integers, got {arg}"
                )));
            };
            operation(acc, *value)
                .ok_or_else(|| ClorureError::runtime(format!("integer overflow in {name}")))
        })
        .map(Value::Int)
}

fn divide(args: &[Value]) -> Result<Value, ClorureError> {
    let (dividend, divisors) = match args {
        [] => return Err(ClorureError::runtime("/ expects at least one integer")),
        [_] => (Value::Int(1), args),
        [first, rest @ ..] => (first.clone(), rest),
    };
    divisors.iter().try_fold(dividend, |acc, divisor| {
        let (Value::Int(left), Value::Int(right)) = (&acc, divisor) else {
            return Err(ClorureError::runtime(format!(
                "/ expects integers, got {acc} and {divisor}"
            )));
        };
        if *right == 0 {
            return Err(ClorureError::runtime("divide by zero"));
        }
        let quotient = left
            .checked_div(*right)
            .ok_or_else(|| ClorureError::runtime("integer overflow in /"))?;
        if left.wrapping_rem(*right) != 0 {
            return Err(ClorureError::runtime(format!(
                "/ cannot represent the ratio {left}/{right}"
            )));
        }
        Ok(Value::Int(quotient))
    })
}

fn seq_items(name: &str, value: &Value) -> Result<Vec<Value>, ClorureError> {
    value
        .seq_items()
        .ok_or_else(|| ClorureError::runtime(format!("{name} expects a sequence, got {value}")))
}

fn count(value: &Value) -> Result<Value, ClorureError> {
    let len = match value.opened().as_ref() {
        Value::Nil => 0,
        Value::List(list) => list.items.len(),
        Value::Vector(vector) => vector.items.len(),
        Value::Map(map) => map.entries().len(),
        Value::Set(set) => set.entries().len(),
        Value::String(value) => value.chars().count(),
        other => {
            return Err(ClorureError::runtime(format!(
                "count expects a collection, got {other}"
            )));
        }
    };
    i64::try_from(len)
        .map(Value::Int)
        .map_err(|_| ClorureError::runtime("count overflow"))
}

fn first(value: &Value) -> Result<Value, ClorureError> {
    Ok(match value.opened().as_ref() {
        Value::List(list) => list.items.first().cloned(),
        Value::Vector(vector) => vector.items.first().cloned(),
        Value::Map(map) => map
            .entries()
            .first()
            .map(|(key, value)| Value::vector(vec![key.clone(), value.clone()])),
        other => seq_items("first", other)?.into_iter().next(),
    }
    .unwrap_or(Value::Nil))
}

fn nth(collection: &Value, index: i64) -> Result<Value, ClorureError> {
    let opened = collection.opened();
    let items = match opened.as_ref() {
        Value::List(list) => &list.items,
        Value::Vector(vector) => &vector.items,
        _ => {
            return Err(ClorureError::runtime(
                "nth expects a list or vector and an index",
            ));
        }
    };
    usize::try_from(index)
        .ok()
        .and_then(|index| items.get(index))
        .cloned()
        .ok_or_else(|| ClorureError::runtime("nth index out of bounds"))
}

fn conj(collection: &Value, values: &[Value]) -> Result<Value, ClorureError> {
    match collection.opened().as_ref() {
        Value::Vector(vector) => {
            let mut items = vector.items.as_ref().clone();
            items.extend_from_slice(values);
            Ok(Value::vector(items))
        }
        list @ (Value::Nil | Value::List(_)) => {
            let mut items: Vec<Value> = values.iter().rev().cloned().collect();
            items.extend(seq_items("conj", list)?);
            Ok(Value::list(items))
        }
        _ => Err(ClorureError::runtime(
            "conj expects nil, a list, or a vector",
        )),
    }
}

fn hash_map(args: &[Value]) -> Result<Value, ClorureError> {
    let (pairs, remainder) = args.as_chunks::<2>();
    if !remainder.is_empty() {
        return Err(ClorureError::runtime(
            "hash-map expects an even number of arguments",
        ));
    }
    Value::map(
        pairs
            .iter()
            .map(|[key, value]| (key.clone(), value.clone()))
            .collect(),
    )
}

fn with_meta(value: &Value, metadata: &Value) -> Result<Value, ClorureError> {
    let Value::Map(map) = metadata else {
        return Err(ClorureError::runtime(
            "with-meta expects a metadata map as the second argument",
        ));
    };
    let metadata = map
        .entries()
        .iter()
        .map(|(key, value)| match key {
            Value::Keyword(keyword) => Ok((keyword.clone(), value.clone())),
            _ => Err(ClorureError::runtime(
                "with-meta metadata keys must be keywords",
            )),
        })
        .collect::<Result<_, _>>()?;
    let value = value.opened().into_owned();
    if !matches!(
        value,
        Value::Symbol(_)
            | Value::List(_)
            | Value::Vector(_)
            | Value::Map(_)
            | Value::Set(_)
            | Value::Fn(_)
            | Value::Macro(_)
    ) {
        return Err(ClorureError::runtime(
            "with-meta expects a symbol, collection, or function value",
        ));
    }
    Ok(value.with_meta(metadata))
}

fn core_builtin(name: &str) -> BuiltinFn {
    let arity_error = |usage: &str| {
        let message = format!("{name} expects {usage}");
        move || ClorureError::runtime(message.clone())
    };
    let one = arity_error("one value");
    match name {
        "+" => Arc::new(|args, _| fold_ints("+", 0, args, i64::checked_add)),
        "*" => Arc::new(|args, _| fold_ints("*", 1, args, i64::checked_mul)),
        "-" => Arc::new(|args, _| match args {
            [] => Err(ClorureError::runtime("- expects at least one integer")),
            [Value::Int(first), rest @ ..] if !rest.is_empty() => {
                fold_ints("-", *first, rest, i64::checked_sub)
            }
            _ => fold_ints("-", 0, args, i64::checked_sub),
        }),
        "/" => Arc::new(|args, _| divide(args)),
        "=" => Arc::new(|args, _| match args {
            [] => Err(ClorureError::runtime("= expects at least one value")),
            [first, rest @ ..] => Ok(Value::Bool(rest.iter().all(|value| value == first))),
        }),
        "vector" => Arc::new(|args, _| Ok(Value::vector(args.to_vec()))),
        "list" => Arc::new(|args, _| Ok(Value::list(args.to_vec()))),
        "hash-map" => Arc::new(|args, _| hash_map(args)),
        "str" => Arc::new(|args, _| {
            Ok(Value::String(
                args.iter()
                    .map(|value| match value {
                        Value::Nil => String::new(),
                        Value::String(value) => value.clone(),
                        other => other.to_string(),
                    })
                    .collect(),
            ))
        }),
        "get" => {
            let usage = arity_error("a collection, a key, and an optional default");
            Arc::new(move |args, _| match args {
                [collection, key] => Ok(collection.get(key).unwrap_or(Value::Nil)),
                [collection, key, default] => {
                    Ok(collection.get(key).unwrap_or_else(|| default.clone()))
                }
                _ => Err(usage()),
            })
        }
        "count" => Arc::new(move |args, _| match args {
            [value] => count(value),
            _ => Err(one()),
        }),
        "first" => Arc::new(move |args, _| match args {
            [value] => first(value),
            _ => Err(one()),
        }),
        "rest" => Arc::new(move |args, _| match args {
            [value] => Ok(Value::list(
                seq_items("rest", value)?.into_iter().skip(1).collect(),
            )),
            _ => Err(one()),
        }),
        "seq" => Arc::new(move |args, _| match args {
            [value] => {
                let items = seq_items("seq", value)?;
                Ok(if items.is_empty() {
                    Value::Nil
                } else {
                    Value::list(items)
                })
            }
            _ => Err(one()),
        }),
        "nil?" => Arc::new(move |args, _| match args {
            [value] => Ok(Value::Bool(matches!(value, Value::Nil))),
            _ => Err(one()),
        }),
        "some?" => Arc::new(move |args, _| match args {
            [value] => Ok(Value::Bool(!matches!(value, Value::Nil))),
            _ => Err(one()),
        }),
        "boolean" => Arc::new(move |args, _| match args {
            [value] => Ok(Value::Bool(value.is_truthy())),
            _ => Err(one()),
        }),
        "conj" => {
            let usage = arity_error("a collection and values");
            Arc::new(move |args, _| match args {
                [collection, values @ ..] => conj(collection, values),
                [] => Err(usage()),
            })
        }
        "nth" => {
            let usage = arity_error("a list or vector and an index");
            Arc::new(move |args, _| match args {
                [collection, Value::Int(index)] => nth(collection, *index),
                _ => Err(usage()),
            })
        }
        "empty" => Arc::new(move |args, _| match args {
            [value] => Ok(match value.opened().as_ref() {
                Value::List(_) => Value::list(Vec::new()),
                Value::Vector(_) => Value::vector(Vec::new()),
                Value::Map(_) => Value::map(Vec::new())?,
                Value::Set(_) => Value::set(Vec::new())?,
                _ => Value::Nil,
            }),
            _ => Err(one()),
        }),
        "apply" => {
            let usage = arity_error("a function and a final sequence argument");
            Arc::new(move |args, _| {
                let [function, leading @ .., last] = args else {
                    return Err(usage());
                };
                let mut expanded = leading.to_vec();
                expanded.extend(seq_items("apply", last)?);
                function.invoke(&expanded)
            })
        }
        "concat" => Arc::new(|args, _| {
            let mut items = Vec::new();
            for arg in args {
                items.extend(seq_items("concat", arg)?);
            }
            Ok(Value::list(items))
        }),
        "meta" => Arc::new(move |args, _| match args {
            [value] => value.meta().map_or(Ok(Value::Nil), |meta| {
                Value::map(
                    meta.iter()
                        .map(|(key, value)| (Value::Keyword(key.clone()), value.clone()))
                        .collect(),
                )
            }),
            _ => Err(one()),
        }),
        "with-meta" => {
            let usage = arity_error("a value and a metadata map");
            Arc::new(move |args, _| match args {
                [value, metadata] => with_meta(value, metadata),
                _ => Err(usage()),
            })
        }
        _ => {
            let message = format!("unknown core builtin '{name}'");
            Arc::new(move |_, _| Err(ClorureError::runtime(message.clone())))
        }
    }
}
