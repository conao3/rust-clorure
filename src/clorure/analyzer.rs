use crate::clorure::ast::{AstNode, AstOp};
use crate::clorure::core::{CORE_MACROS_NS, CORE_NS};
use crate::clorure::env::{
    AnalysisContext, AnalysisEnv, CompilerState, CompilerWarning, NamespaceAnalysis,
};
use crate::clorure::forms::{Form, FormKind, ReaderMeta, Symbol};
use crate::clorure::macro_support::{CompileTimeEffect, MacroError, MacroExpander};
use crate::clorure::runtime::value::Value;

const MAX_ANALYSIS_DEPTH: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalyzerError {
    pub message: String,
    pub form: Box<Form>,
    /// The macro expansion failure behind this error, if there is one.
    pub macro_error: Option<Box<MacroError>>,
}

type ParsedFnMethod = (Vec<Symbol>, Option<Symbol>, Vec<Form>);

impl AnalyzerError {
    pub(crate) fn new(message: impl Into<String>, form: Form) -> Self {
        Self {
            message: message.into(),
            form: Box::new(form),
            macro_error: None,
        }
    }

    fn from_macro(error: MacroError) -> Self {
        Self {
            message: error.message.clone(),
            form: Box::new(Form::new(FormKind::Nil, error.meta.clone())),
            macro_error: Some(Box::new(error)),
        }
    }
}

impl std::fmt::Display for AnalyzerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} at {}", self.message, self.form.meta)
    }
}

impl std::error::Error for AnalyzerError {}

pub fn analyze(
    form: Form,
    state: &mut CompilerState,
    env: AnalysisEnv,
) -> Result<AstNode, AnalyzerError> {
    let mut expander = MacroExpander::default();
    analyze_with_expander(form, state, env, &mut expander)
}

pub fn analyze_with_expander(
    form: Form,
    state: &mut CompilerState,
    env: AnalysisEnv,
    expander: &mut MacroExpander,
) -> Result<AstNode, AnalyzerError> {
    analyze_at(form, state, env, None, expander, 0)
}

// A recur target is only passed to forms in the tail position of its loop or method.
fn analyze_at(
    form: Form,
    state: &mut CompilerState,
    env: AnalysisEnv,
    recur_arity: Option<usize>,
    expander: &mut MacroExpander,
    depth: usize,
) -> Result<AstNode, AnalyzerError> {
    if depth >= MAX_ANALYSIS_DEPTH {
        return Err(AnalyzerError::new(
            format!("maximum analysis nesting depth ({MAX_ANALYSIS_DEPTH}) exceeded"),
            form,
        ));
    }
    let next_depth = depth + 1;
    match form.value.clone() {
        FormKind::Nil
        | FormKind::Bool(_)
        | FormKind::Int(_)
        | FormKind::String(_)
        | FormKind::Keyword(_) => analyze_constant(form, state, env),
        FormKind::Vector(_) | FormKind::Map(_) if is_constant(&form) => {
            analyze_constant(form, state, env)
        }
        FormKind::Vector(items) => {
            analyze_collection(AstOp::Vector, form, items, state, env, expander, next_depth)
        }
        FormKind::Map(entries) => {
            let items = entries.into_iter().flat_map(|(key, value)| [key, value]);
            let items = items.collect();
            analyze_collection(AstOp::Map, form, items, state, env, expander, next_depth)
        }
        FormKind::Symbol(symbol) => analyze_symbol(form, symbol, state, env),
        FormKind::Quote(inner) => analyze_quote(form, &inner, env),
        FormKind::List(items) => {
            analyze_list(form, items, state, env, recur_arity, expander, next_depth)
        }
        FormKind::SyntaxQuote(inner) => {
            let expanded = SyntaxQuoteExpander { state, env: &env }.expand(&inner, 0)?;
            if let FormKind::Quote(quoted) = &expanded.value {
                return analyze_quote(form, quoted, env);
            }
            analyze_at(expanded, state, env, None, expander, next_depth)
        }
        FormKind::Unquote(_) | FormKind::UnquoteSplicing(_) => Err(AnalyzerError::new(
            "unquote forms are only valid inside syntax-quote",
            form,
        )),
        FormKind::TaggedLiteral { .. } => analyze_constant(form, state, env),
    }
}

fn analyze_constant(
    form: Form,
    state: &mut CompilerState,
    env: AnalysisEnv,
) -> Result<AstNode, AnalyzerError> {
    let value = Value::from_form(&form)
        .map_err(|error| AnalyzerError::new(error.to_string(), form.clone()))?;
    let idx = state.add_constant(value.clone());
    Ok(AstNode::new(AstOp::Constant, env, form)
        .with_tag(Symbol::parse("const"))
        .with_attr("constant_index", Value::Int(idx as i64))
        .with_attr("value", value))
}

fn analyze_symbol(
    form: Form,
    symbol: Symbol,
    state: &mut CompilerState,
    env: AnalysisEnv,
) -> Result<AstNode, AnalyzerError> {
    let is_local = !symbol.is_qualified() && env.locals.contains_key(symbol.name());
    let resolved = if is_local {
        symbol.clone()
    } else {
        resolve_symbol(state, &env, &symbol)
    };
    if !is_local
        && !state.vars.contains_key(&resolved)
        && !state.vars.contains_key(&symbol)
        && !symbol.is_qualified()
    {
        state.add_warning(CompilerWarning::new(
            "unresolved-symbol",
            format!("symbol '{symbol}' is not defined in the current analysis env"),
            form.meta.clone(),
        ));
    }

    Ok(AstNode::new(AstOp::SymbolRef, env, form).with_attr("symbol", Value::symbol(resolved)))
}

fn analyze_quote(form: Form, quoted: &Form, env: AnalysisEnv) -> Result<AstNode, AnalyzerError> {
    let value = Value::from_form(quoted)
        .map_err(|error| AnalyzerError::new(error.to_string(), form.clone()))?;
    Ok(AstNode::new(AstOp::Quote, env, form).with_attr("quoted", value))
}

/// Reports whether a form evaluates to itself.
fn is_constant(form: &Form) -> bool {
    match &form.value {
        FormKind::Nil
        | FormKind::Bool(_)
        | FormKind::Int(_)
        | FormKind::String(_)
        | FormKind::Keyword(_) => true,
        FormKind::Vector(items) => items.iter().all(is_constant),
        FormKind::Map(entries) => entries
            .iter()
            .all(|(key, value)| is_constant(key) && is_constant(value)),
        _ => false,
    }
}

/// Builds a node whose children are the items, evaluated in order.
fn analyze_collection(
    op: AstOp,
    form: Form,
    items: Vec<Form>,
    state: &mut CompilerState,
    env: AnalysisEnv,
    expander: &mut MacroExpander,
    depth: usize,
) -> Result<AstNode, AnalyzerError> {
    let mut children = Vec::with_capacity(items.len());
    for item in items {
        children.push(analyze_at(item, state, env.clone(), None, expander, depth)?);
    }
    Ok(AstNode::new(op, env, form).with_children(children))
}

/// Deepest nesting of syntax-quotes inside one another; each level multiplies the expansion size.
const MAX_SYNTAX_QUOTE_NESTING: usize = 3;

/// Lowers a syntax-quoted form to calls that build the form when evaluated.
struct SyntaxQuoteExpander<'a> {
    state: &'a CompilerState,
    env: &'a AnalysisEnv,
}

impl SyntaxQuoteExpander<'_> {
    fn expand(&self, form: &Form, nesting: usize) -> Result<Form, AnalyzerError> {
        let meta = &form.meta;
        match &form.value {
            FormKind::Nil
            | FormKind::Bool(_)
            | FormKind::Int(_)
            | FormKind::String(_)
            | FormKind::Keyword(_) => Ok(form.clone()),
            FormKind::Unquote(inner) => Ok(inner.as_ref().clone()),
            FormKind::UnquoteSplicing(_) => Err(AnalyzerError::new(
                "unquote-splicing is only valid inside a collection",
                form.clone(),
            )),
            FormKind::SyntaxQuote(inner) => {
                if nesting >= MAX_SYNTAX_QUOTE_NESTING {
                    return Err(AnalyzerError::new(
                        format!(
                            "maximum syntax-quote nesting ({MAX_SYNTAX_QUOTE_NESTING}) exceeded"
                        ),
                        form.clone(),
                    ));
                }
                let expanded = self.expand(inner, nesting + 1)?;
                self.expand(&expanded, nesting + 1)
            }
            _ if !contains_unquote(form) => Ok(Form::new(
                FormKind::Quote(Box::new(self.resolve(form))),
                meta.clone(),
            )),
            FormKind::List(items) => self.expand_items(items.iter(), nesting, meta),
            FormKind::Quote(inner) => {
                let quote = Form::symbol(None, "quote", meta.clone());
                self.expand_items([&quote, inner.as_ref()].into_iter(), nesting, meta)
            }
            FormKind::Vector(items) => {
                let items = self.expand_items(items.iter(), nesting, meta)?;
                Ok(apply_core("vector", items, meta))
            }
            FormKind::Map(entries) => {
                let items = entries.iter().flat_map(|(key, value)| [key, value]);
                let items = self.expand_items(items, nesting, meta)?;
                Ok(apply_core("hash-map", items, meta))
            }
            FormKind::Symbol(_) | FormKind::TaggedLiteral { .. } => Err(AnalyzerError::new(
                "unquote is not supported inside a tagged literal",
                form.clone(),
            )),
        }
    }

    fn expand_items<'f>(
        &self,
        items: impl Iterator<Item = &'f Form>,
        nesting: usize,
        meta: &ReaderMeta,
    ) -> Result<Form, AnalyzerError> {
        let parts = items
            .map(|item| match &item.value {
                FormKind::UnquoteSplicing(inner) => Ok(inner.as_ref().clone()),
                _ => Ok(core_call(
                    "list",
                    vec![self.expand(item, nesting)?],
                    &item.meta,
                )),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let concat = core_call("concat", parts, meta);
        Ok(core_call("seq", vec![concat], meta))
    }

    fn resolve(&self, form: &Form) -> Form {
        let resolve_all = |items: &[Form]| items.iter().map(|item| self.resolve(item)).collect();
        let value = match &form.value {
            FormKind::Symbol(symbol) => FormKind::Symbol(self.resolve_symbol(symbol)),
            FormKind::List(items) => FormKind::List(resolve_all(items)),
            FormKind::Vector(items) => FormKind::Vector(resolve_all(items)),
            FormKind::Map(entries) => FormKind::Map(
                entries
                    .iter()
                    .map(|(key, value)| (self.resolve(key), self.resolve(value)))
                    .collect(),
            ),
            FormKind::Quote(inner) => FormKind::Quote(Box::new(self.resolve(inner))),
            other => other.clone(),
        };
        Form::new(value, form.meta.clone())
    }

    /// Replaces the current-namespace or alias qualifier written by the reader with the namespace
    /// that defines the name.
    fn resolve_symbol(&self, symbol: &Symbol) -> Symbol {
        let Some(namespace) = symbol.namespace() else {
            return symbol.clone();
        };
        let analysis = self.state.namespace_analysis(&self.env.ns);
        if let Some(target) = analysis.and_then(|analysis| {
            analysis
                .requires
                .get(namespace)
                .or_else(|| analysis.require_macros.get(namespace))
        }) {
            return Symbol::new(Some(target.to_string()), symbol.name());
        }
        if self.env.ns.to_string() != namespace || self.state.vars.contains_key(symbol) {
            return symbol.clone();
        }
        if let Some(target) = analysis.and_then(|analysis| {
            [
                &analysis.renames,
                &analysis.uses,
                &analysis.rename_macros,
                &analysis.use_macros,
            ]
            .into_iter()
            .find_map(|table| table.get(symbol.name()))
        }) {
            return target.clone();
        }
        let defined_in = |ns: &str| {
            let candidate = Symbol::new(Some(ns.to_string()), symbol.name());
            self.state.vars.contains_key(&candidate)
        };
        if defined_in(CORE_NS) || defined_in(CORE_MACROS_NS) {
            return Symbol::new(Some(CORE_NS.to_string()), symbol.name());
        }
        symbol.clone()
    }
}

fn contains_unquote(form: &Form) -> bool {
    match &form.value {
        FormKind::Unquote(_) | FormKind::UnquoteSplicing(_) | FormKind::SyntaxQuote(_) => true,
        FormKind::List(items) | FormKind::Vector(items) => items.iter().any(contains_unquote),
        FormKind::Map(entries) => entries
            .iter()
            .any(|(key, value)| contains_unquote(key) || contains_unquote(value)),
        FormKind::Quote(inner) | FormKind::TaggedLiteral { value: inner, .. } => {
            contains_unquote(inner)
        }
        _ => false,
    }
}

fn core_symbol(name: &str, meta: &ReaderMeta) -> Form {
    Form::symbol(Some(CORE_NS.to_string()), name, meta.clone())
}

fn core_call(name: &str, args: Vec<Form>, meta: &ReaderMeta) -> Form {
    let items = std::iter::once(core_symbol(name, meta))
        .chain(args)
        .collect();
    Form::new(FormKind::List(items), meta.clone())
}

fn apply_core(name: &str, items: Form, meta: &ReaderMeta) -> Form {
    core_call("apply", vec![core_symbol(name, meta), items], meta)
}

fn analyze_list(
    form: Form,
    items: Vec<Form>,
    state: &mut CompilerState,
    env: AnalysisEnv,
    recur_arity: Option<usize>,
    expander: &mut MacroExpander,
    depth: usize,
) -> Result<AstNode, AnalyzerError> {
    if items.is_empty() {
        return analyze_constant(form, state, env);
    }

    let head = items[0].clone();
    if let FormKind::Symbol(symbol) = &head.value
        && !symbol.is_qualified()
        && env.locals.contains_key(symbol.name())
    {
        return analyze_collection(AstOp::Invoke, form, items, state, env, expander, depth);
    }

    if let Some(expanded) = expander
        .macroexpand_1(&form, state, &env)
        .map_err(AnalyzerError::from_macro)?
    {
        return analyze_at(
            expanded,
            state,
            env.enter_macroexpansion(),
            recur_arity,
            expander,
            depth,
        );
    }

    if let FormKind::Symbol(symbol) = &head.value
        && !symbol.is_qualified()
    {
        return match symbol.name() {
            "ns" => analyze_ns(form, &items[1..], state, env, expander),
            "def" => analyze_def(form, &items[1..], state, env, expander, depth),
            "defmacro" => analyze_defmacro(form, &items[1..], state, env, expander, depth),
            "defprotocol" => analyze_defprotocol(form, &items[1..], state, env),
            "extend-type" => analyze_extend_type(form, &items[1..], state, env, expander, depth),
            "fn" => analyze_fn(form, &items[1..], state, env, expander, depth),
            "let" => analyze_let(form, &items[1..], state, env, recur_arity, expander, depth),
            "if" => analyze_if(form, &items[1..], state, env, recur_arity, expander, depth),
            "do" => analyze_do(form, &items[1..], state, env, recur_arity, expander, depth),
            "loop" => analyze_loop(form, &items[1..], state, env, expander, depth),
            "recur" => analyze_recur(form, &items[1..], state, env, recur_arity, expander, depth),
            "quote" => analyze_quote_special(form, &items[1..], env),
            "var" => analyze_var(form, &items[1..], state, env),
            "try" => analyze_try(form, &items[1..], state, env, expander, depth),
            "throw" => analyze_throw(form, &items[1..], state, env, expander, depth),
            _ => analyze_collection(AstOp::Invoke, form, items, state, env, expander, depth),
        };
    }

    analyze_collection(AstOp::Invoke, form, items, state, env, expander, depth)
}

fn analyze_ns(
    form: Form,
    args: &[Form],
    state: &mut CompilerState,
    env: AnalysisEnv,
    expander: &MacroExpander,
) -> Result<AstNode, AnalyzerError> {
    expander
        .ensure_effect_allowed(CompileTimeEffect::DefineNamespace, form.meta.clone())
        .map_err(AnalyzerError::from_macro)?;
    let ns_form = args
        .first()
        .cloned()
        .ok_or_else(|| AnalyzerError::new("ns requires a namespace symbol", form.clone()))?;
    let ns_symbol = expect_symbol(ns_form)?;
    let analysis = parse_ns_metadata(state, &ns_symbol, &args[1..])?;
    state.register_ns_with_analysis(ns_symbol.clone(), analysis.clone());
    Ok(
        AstNode::new(AstOp::Ns, env.with_ns(ns_symbol.clone()), form)
            .with_tag(Symbol::parse("ns"))
            .with_attr("ns", Value::symbol(ns_symbol)),
    )
}

fn analyze_def(
    form: Form,
    args: &[Form],
    state: &mut CompilerState,
    env: AnalysisEnv,
    expander: &mut MacroExpander,
    depth: usize,
) -> Result<AstNode, AnalyzerError> {
    if args.len() != 2 {
        return Err(AnalyzerError::new(
            "def requires a symbol and a value",
            form,
        ));
    }
    let symbol = expect_symbol(args[0].clone())?;
    let qualified = symbol.qualify(env.ns.to_string());
    let init = analyze_definition(&qualified, args[1].clone(), state, &env, expander, depth)?;
    Ok(AstNode::new(AstOp::Def, env, form)
        .with_tag(Symbol::parse("var"))
        .with_children(vec![init])
        .with_attr("name", Value::symbol(qualified)))
}

/// Analyzes an initializer that may refer to the name being defined.
fn analyze_definition(
    name: &Symbol,
    init: Form,
    state: &mut CompilerState,
    env: &AnalysisEnv,
    expander: &mut MacroExpander,
    depth: usize,
) -> Result<AstNode, AnalyzerError> {
    let is_new = state.resolve_var(name).is_none();
    if is_new {
        state.register_var(name.clone(), Value::Nil);
    }
    let result = analyze_at(init, state, env.clone(), None, expander, depth);
    if result.is_ok() {
        state.register_var(name.clone(), Value::Nil);
    } else if is_new {
        state.unregister_var(name);
    }
    result
}

fn analyze_defmacro(
    form: Form,
    args: &[Form],
    state: &mut CompilerState,
    env: AnalysisEnv,
    expander: &mut MacroExpander,
    depth: usize,
) -> Result<AstNode, AnalyzerError> {
    expander
        .ensure_effect_allowed(CompileTimeEffect::DefineMacro, form.meta.clone())
        .map_err(AnalyzerError::from_macro)?;
    let (symbol_form, fn_form) = match args {
        [symbol, fn_form] => (symbol.clone(), fn_form.clone()),
        [symbol, params_form, body @ ..] => (
            symbol.clone(),
            Form::new(
                FormKind::List(
                    std::iter::once(Form::symbol(None, "fn", form.meta.clone()))
                        .chain(std::iter::once(params_form.clone()))
                        .chain(body.iter().cloned())
                        .collect(),
                ),
                form.meta.clone(),
            ),
        ),
        _ => {
            return Err(AnalyzerError::new(
                "defmacro requires a symbol, params, and a body",
                form,
            ));
        }
    };
    let symbol = expect_symbol(symbol_form)?;
    let qualified = symbol.qualify(env.ns.to_string());
    let init = analyze_definition(&qualified, fn_form, state, &env, expander, depth)?;
    Ok(AstNode::new(AstOp::DefMacro, env, form)
        .with_tag(Symbol::parse("var"))
        .with_children(vec![init])
        .with_attr("name", Value::symbol(qualified)))
}

fn analyze_defprotocol(
    form: Form,
    args: &[Form],
    state: &mut CompilerState,
    env: AnalysisEnv,
) -> Result<AstNode, AnalyzerError> {
    let Some(name_form) = args.first().cloned() else {
        return Err(AnalyzerError::new(
            "defprotocol requires a protocol name",
            form,
        ));
    };
    let protocol_symbol = expect_symbol(name_form)?;
    let qualified_protocol = protocol_symbol.qualify(env.ns.to_string());

    let mut methods = Vec::new();
    for method_form in &args[1..] {
        let FormKind::List(items) = &method_form.value else {
            return Err(AnalyzerError::new(
                "defprotocol method declarations must be lists",
                method_form.clone(),
            ));
        };
        let Some(method_name_form) = items.first().cloned() else {
            return Err(AnalyzerError::new(
                "defprotocol method declarations must start with a symbol",
                method_form.clone(),
            ));
        };
        let method_name = expect_symbol(method_name_form)?;
        let qualified_method = method_name.qualify(env.ns.to_string());
        let Some(signature_form) = items.get(1).cloned() else {
            return Err(AnalyzerError::new(
                "defprotocol methods require an argument vector",
                method_form.clone(),
            ));
        };
        let _ = expect_fn_params(signature_form)?;
        methods.push(qualified_method);
    }

    state
        .protocol_definitions
        .push(crate::clorure::env::ProtocolDefinition {
            name: qualified_protocol.clone(),
            methods: methods.clone(),
        });
    state.register_var(qualified_protocol.clone(), Value::Nil);
    for method in &methods {
        state.register_var(method.clone(), Value::Nil);
    }

    Ok(AstNode::new(AstOp::DefProtocol, env, form)
        .with_tag(Symbol::parse("protocol"))
        .with_attr("name", Value::symbol(qualified_protocol))
        .with_attr(
            "methods",
            Value::vector(methods.into_iter().map(Value::symbol).collect()),
        ))
}

fn analyze_extend_type(
    form: Form,
    args: &[Form],
    state: &mut CompilerState,
    env: AnalysisEnv,
    expander: &mut MacroExpander,
    depth: usize,
) -> Result<AstNode, AnalyzerError> {
    if args.len() < 3 {
        return Err(AnalyzerError::new(
            "extend-type requires a target type, protocol, and method implementations",
            form,
        ));
    }
    let target_type = expect_symbol(args[0].clone())?;
    let protocol_sym = expect_symbol(args[1].clone())?;
    let resolved_protocol = resolve_symbol(state, &env, &protocol_sym);
    let protocol = if resolved_protocol.is_qualified() {
        resolved_protocol
    } else {
        resolved_protocol.qualify(env.ns.to_string())
    };
    let protocol_ns = protocol.namespace().map(str::to_string);

    let mut method_names = Vec::new();
    let mut method_nodes = Vec::new();
    for method_form in &args[2..] {
        let FormKind::List(items) = &method_form.value else {
            return Err(AnalyzerError::new(
                "extend-type method implementations must be lists",
                method_form.clone(),
            ));
        };
        let Some(method_name_form) = items.first().cloned() else {
            return Err(AnalyzerError::new(
                "extend-type methods must start with a symbol",
                method_form.clone(),
            ));
        };
        let method_sym = expect_symbol(method_name_form)?;
        let resolved_method = resolve_symbol(state, &env, &method_sym);
        let method_name = if resolved_method.is_qualified() {
            resolved_method
        } else if let Some(ref proto_ns) = protocol_ns {
            resolved_method.qualify(proto_ns.clone())
        } else {
            resolved_method.qualify(env.ns.to_string())
        };
        let Some(params_form) = items.get(1).cloned() else {
            return Err(AnalyzerError::new(
                "extend-type methods require an argument vector",
                method_form.clone(),
            ));
        };
        let body_forms = &items[2..];
        if body_forms.is_empty() {
            return Err(AnalyzerError::new(
                "extend-type methods require a body",
                method_form.clone(),
            ));
        }

        let fn_form = Form::new(
            FormKind::List(
                std::iter::once(Form::symbol(None, "fn", method_form.meta.clone()))
                    .chain(std::iter::once(params_form))
                    .chain(body_forms.iter().cloned())
                    .collect(),
            ),
            method_form.meta.clone(),
        );
        method_names.push(method_name);
        method_nodes.push(analyze_at(
            fn_form,
            state,
            env.clone(),
            None,
            expander,
            depth,
        )?);
    }

    Ok(AstNode::new(AstOp::ExtendType, env, form)
        .with_tag(Symbol::parse("protocol-extension"))
        .with_children(method_nodes)
        .with_attr("target_type", Value::symbol(target_type))
        .with_attr("protocol", Value::symbol(protocol))
        .with_attr(
            "methods",
            Value::vector(method_names.into_iter().map(Value::symbol).collect()),
        ))
}

fn analyze_fn(
    form: Form,
    args: &[Form],
    state: &mut CompilerState,
    env: AnalysisEnv,
    expander: &mut MacroExpander,
    depth: usize,
) -> Result<AstNode, AnalyzerError> {
    let (name, methods) = parse_fn_methods(args, &form)?;
    let mut method_bodies = Vec::new();
    let mut method_params = Vec::new();
    let mut method_rests = Vec::new();
    for (params, rest, body_forms) in methods {
        let mut fn_env = env.with_context(AnalysisContext::Return);
        if let Some(ref self_name) = name
            && !self_name.is_qualified()
        {
            fn_env = fn_env.with_local(self_name.clone());
        }
        for param in &params {
            fn_env = fn_env.with_local(param.clone());
        }
        if let Some(rest) = &rest {
            fn_env = fn_env.with_local(rest.clone());
        }
        method_bodies.push(analyze_do_body(
            &body_forms,
            state,
            fn_env,
            Some(params.len() + usize::from(rest.is_some())),
            expander,
            depth,
        )?);
        method_params.push(Value::vector(
            params.into_iter().map(Value::symbol).collect(),
        ));
        method_rests.push(rest.map_or(Value::Nil, Value::symbol));
    }
    let mut node = AstNode::new(AstOp::Fn, env, form)
        .with_children(method_bodies)
        .with_attr("methods", Value::vector(method_params.clone()))
        .with_attr("rests", Value::vector(method_rests.clone()));
    if let [single] = method_params.as_slice() {
        node = node.with_attr("params", single.clone());
    }
    if let [single] = method_rests.as_slice() {
        node = node.with_attr("rest", single.clone());
    }
    if let Some(name) = name {
        node = node.with_attr("name", Value::symbol(name));
    }
    Ok(node)
}

fn analyze_let(
    form: Form,
    args: &[Form],
    state: &mut CompilerState,
    env: AnalysisEnv,
    recur_arity: Option<usize>,
    expander: &mut MacroExpander,
    depth: usize,
) -> Result<AstNode, AnalyzerError> {
    let [bindings_form, body @ ..] = args else {
        return Err(AnalyzerError::new("let requires bindings and a body", form));
    };

    let bindings = expect_binding_vector(bindings_form.clone())?;
    let mut let_env = env.clone();
    let mut children = Vec::new();
    for (symbol, init_form) in &bindings {
        let init = analyze_at(
            init_form.clone(),
            state,
            let_env.clone(),
            None,
            expander,
            depth,
        )?;
        children.push(init);
        let_env = let_env.with_local(symbol.clone());
    }
    children.push(analyze_do_body(
        body,
        state,
        let_env,
        recur_arity,
        expander,
        depth,
    )?);

    Ok(AstNode::new(AstOp::Let, env, form)
        .with_children(children)
        .with_attr(
            "bindings",
            Value::vector(
                bindings
                    .into_iter()
                    .map(|(symbol, _)| Value::symbol(symbol))
                    .collect(),
            ),
        ))
}

fn analyze_if(
    form: Form,
    args: &[Form],
    state: &mut CompilerState,
    env: AnalysisEnv,
    recur_arity: Option<usize>,
    expander: &mut MacroExpander,
    depth: usize,
) -> Result<AstNode, AnalyzerError> {
    if !(2..=3).contains(&args.len()) {
        return Err(AnalyzerError::new(
            "if requires condition, then, and optional else",
            form,
        ));
    }
    let cond = analyze_at(args[0].clone(), state, env.clone(), None, expander, depth)?;
    let then_branch = analyze_at(
        args[1].clone(),
        state,
        env.clone(),
        recur_arity,
        expander,
        depth,
    )?;
    let else_branch = if args.len() == 3 {
        analyze_at(
            args[2].clone(),
            state,
            env.clone(),
            recur_arity,
            expander,
            depth,
        )?
    } else {
        analyze_at(
            Form::new(FormKind::Nil, args[1].meta.clone()),
            state,
            env.clone(),
            None,
            expander,
            depth,
        )?
    };

    Ok(AstNode::new(AstOp::If, env, form).with_children(vec![cond, then_branch, else_branch]))
}

fn analyze_do(
    form: Form,
    args: &[Form],
    state: &mut CompilerState,
    env: AnalysisEnv,
    recur_arity: Option<usize>,
    expander: &mut MacroExpander,
    depth: usize,
) -> Result<AstNode, AnalyzerError> {
    let body = analyze_do_body(args, state, env.clone(), recur_arity, expander, depth)?;
    Ok(AstNode::new(AstOp::Do, env, form).with_children(body.children))
}

fn analyze_do_body(
    forms: &[Form],
    state: &mut CompilerState,
    env: AnalysisEnv,
    recur_arity: Option<usize>,
    expander: &mut MacroExpander,
    depth: usize,
) -> Result<AstNode, AnalyzerError> {
    let mut children = Vec::new();
    for (idx, form) in forms.iter().enumerate() {
        let is_last = idx + 1 == forms.len();
        let context = if is_last {
            env.context.clone()
        } else {
            AnalysisContext::Statement
        };
        children.push(analyze_at(
            form.clone(),
            state,
            env.with_context(context),
            if is_last { recur_arity } else { None },
            expander,
            depth,
        )?);
    }
    Ok(AstNode::new(
        AstOp::Do,
        env,
        Form::new(
            FormKind::Nil,
            forms.first().map_or_else(default_meta, |f| f.meta.clone()),
        ),
    )
    .with_children(children))
}

fn analyze_loop(
    form: Form,
    args: &[Form],
    state: &mut CompilerState,
    env: AnalysisEnv,
    expander: &mut MacroExpander,
    depth: usize,
) -> Result<AstNode, AnalyzerError> {
    let [bindings_form, body @ ..] = args else {
        return Err(AnalyzerError::new(
            "loop requires bindings and a body",
            form,
        ));
    };
    let bindings = expect_binding_vector(bindings_form.clone())?;
    let mut loop_env = env.clone();
    let mut children = Vec::new();
    for (symbol, init_form) in &bindings {
        children.push(analyze_at(
            init_form.clone(),
            state,
            loop_env.clone(),
            None,
            expander,
            depth,
        )?);
        loop_env = loop_env.with_local(symbol.clone());
    }
    let arity = bindings.len();
    children.push(analyze_do_body(
        body,
        state,
        loop_env.enter_loop().with_context(AnalysisContext::Return),
        Some(arity),
        expander,
        depth,
    )?);
    Ok(AstNode::new(AstOp::Loop, env, form)
        .with_children(children)
        .with_attr(
            "bindings",
            Value::vector(
                bindings
                    .into_iter()
                    .map(|(symbol, _)| Value::symbol(symbol))
                    .collect(),
            ),
        ))
}

fn analyze_recur(
    form: Form,
    args: &[Form],
    state: &mut CompilerState,
    env: AnalysisEnv,
    recur_arity: Option<usize>,
    expander: &mut MacroExpander,
    depth: usize,
) -> Result<AstNode, AnalyzerError> {
    let Some(arity) = recur_arity else {
        return Err(AnalyzerError::new(
            "recur is only valid in loop or fn tail position without crossing try",
            form,
        ));
    };
    if args.len() != arity {
        return Err(AnalyzerError::new(
            format!("recur expects {arity} argument(s), got {}", args.len()),
            form,
        ));
    }
    let mut children = Vec::new();
    for arg in args {
        children.push(analyze_at(
            arg.clone(),
            state,
            env.clone(),
            None,
            expander,
            depth,
        )?);
    }
    Ok(AstNode::new(AstOp::Recur, env, form).with_children(children))
}

fn analyze_quote_special(
    form: Form,
    args: &[Form],
    env: AnalysisEnv,
) -> Result<AstNode, AnalyzerError> {
    let [quoted] = args else {
        return Err(AnalyzerError::new("quote requires one form", form));
    };
    analyze_quote(form, quoted, env)
}

fn analyze_var(
    form: Form,
    args: &[Form],
    _state: &mut CompilerState,
    env: AnalysisEnv,
) -> Result<AstNode, AnalyzerError> {
    if args.len() != 1 {
        return Err(AnalyzerError::new("var requires a single symbol", form));
    }
    let symbol = expect_symbol(args[0].clone())?;
    Ok(AstNode::new(AstOp::Var, env, form).with_attr("symbol", Value::symbol(symbol)))
}

fn analyze_try(
    form: Form,
    args: &[Form],
    state: &mut CompilerState,
    env: AnalysisEnv,
    expander: &mut MacroExpander,
    depth: usize,
) -> Result<AstNode, AnalyzerError> {
    if args.is_empty() {
        return Err(AnalyzerError::new("try requires a body", form));
    }

    let mut body_forms = Vec::new();
    let mut catch_clause = None;
    let mut finally_clause = None;

    for arg in args {
        match &arg.value {
            FormKind::List(items)
                if items
                    .first()
                    .is_some_and(|first| matches!(&first.value, FormKind::Symbol(symbol) if !symbol.is_qualified() && symbol.name() == "catch")) =>
            {
                if catch_clause.is_some() || finally_clause.is_some() {
                    return Err(AnalyzerError::new(
                        "catch must appear at most once and before finally",
                        arg.clone(),
                    ));
                }
                catch_clause = Some(arg.clone());
            }
            FormKind::List(items)
                if items
                    .first()
                    .is_some_and(|first| matches!(&first.value, FormKind::Symbol(symbol) if !symbol.is_qualified() && symbol.name() == "finally")) =>
            {
                if finally_clause.is_some() {
                    return Err(AnalyzerError::new(
                        "try supports at most one finally clause",
                        arg.clone(),
                    ));
                }
                finally_clause = Some(arg.clone());
            }
            _ if catch_clause.is_some() || finally_clause.is_some() => {
                return Err(AnalyzerError::new(
                    "forms after catch/finally are not supported",
                    arg.clone(),
                ));
            }
            _ => body_forms.push(arg.clone()),
        }
    }

    let body = analyze_do_body(&body_forms, state, env.clone(), None, expander, depth)?;
    let mut children = vec![body];
    let mut catch_binding = None;

    if let Some(catch_form) = catch_clause {
        let FormKind::List(ref items) = catch_form.value else {
            unreachable!();
        };
        let [_, binding_form, handler_body @ ..] = items.as_slice() else {
            return Err(AnalyzerError::new(
                "catch requires a binding symbol and a body",
                catch_form.clone(),
            ));
        };
        let binding = expect_local_symbol(binding_form.clone())?;
        let catch_env = env.with_local(binding.clone());
        let handler = analyze_do_body(handler_body, state, catch_env, None, expander, depth)?;
        catch_binding = Some(binding);
        children.push(handler);
    }

    if let Some(finally_form) = finally_clause {
        let FormKind::List(ref items) = finally_form.value else {
            unreachable!();
        };
        let [_, finally_body @ ..] = items.as_slice() else {
            return Err(AnalyzerError::new(
                "finally requires a body",
                finally_form.clone(),
            ));
        };
        if finally_body.is_empty() {
            return Err(AnalyzerError::new(
                "finally requires a body",
                finally_form.clone(),
            ));
        }
        let finally_node =
            analyze_do_body(finally_body, state, env.clone(), None, expander, depth)?;
        children.push(finally_node);
    }

    let mut node = AstNode::new(AstOp::Try, env, form).with_children(children);
    if let Some(binding) = catch_binding {
        node = node.with_attr("catch_binding", Value::symbol(binding));
    }
    Ok(node)
}

fn analyze_throw(
    form: Form,
    args: &[Form],
    state: &mut CompilerState,
    env: AnalysisEnv,
    expander: &mut MacroExpander,
    depth: usize,
) -> Result<AstNode, AnalyzerError> {
    if args.len() != 1 {
        return Err(AnalyzerError::new("throw requires one argument", form));
    }
    let value = analyze_at(args[0].clone(), state, env.clone(), None, expander, depth)?;
    Ok(AstNode::new(AstOp::Throw, env, form).with_children(vec![value]))
}

fn expect_symbol(form: Form) -> Result<Symbol, AnalyzerError> {
    match form.value {
        FormKind::Symbol(symbol) => Ok(symbol),
        _ => Err(AnalyzerError::new("expected symbol", form)),
    }
}

fn expect_local_symbol(form: Form) -> Result<Symbol, AnalyzerError> {
    let symbol = expect_symbol(form.clone())?;
    if symbol.is_qualified() {
        return Err(AnalyzerError::new(
            "binding requires an unqualified symbol",
            form,
        ));
    }
    Ok(symbol)
}

fn parse_fn_methods(
    args: &[Form],
    form: &Form,
) -> Result<(Option<Symbol>, Vec<ParsedFnMethod>), AnalyzerError> {
    let parsed = match args {
        [params, body @ ..] if matches!(params.value, FormKind::Vector(_)) => Ok((
            None,
            vec![{
                let (params, rest) = expect_fn_params(params.clone())?;
                (params, rest, body.to_vec())
            }],
        )),
        [name_form, params, body @ ..] if matches!(params.value, FormKind::Vector(_)) => Ok((
            Some(expect_symbol(name_form.clone())?),
            vec![{
                let (params, rest) = expect_fn_params(params.clone())?;
                (params, rest, body.to_vec())
            }],
        )),
        methods if methods.iter().all(is_fn_method_form) => Ok((
            None,
            methods
                .iter()
                .cloned()
                .map(parse_fn_method_form)
                .collect::<Result<_, _>>()?,
        )),
        [name_form, methods @ ..]
            if matches!(name_form.value, FormKind::Symbol(_))
                && methods.iter().all(is_fn_method_form) =>
        {
            Ok((
                Some(expect_symbol(name_form.clone())?),
                methods
                    .iter()
                    .cloned()
                    .map(parse_fn_method_form)
                    .collect::<Result<_, _>>()?,
            ))
        }
        _ => Err(AnalyzerError::new(
            "fn requires an optional name and one or more arity clauses",
            form.clone(),
        )),
    }?;
    validate_fn_methods(&parsed.1, form)?;
    Ok(parsed)
}

fn is_fn_method_form(form: &Form) -> bool {
    matches!(
        &form.value,
        FormKind::List(items)
            if items
                .first()
                .is_some_and(|first| matches!(first.value, FormKind::Vector(_)))
    )
}

fn parse_fn_method_form(form: Form) -> Result<ParsedFnMethod, AnalyzerError> {
    let FormKind::List(items) = form.value else {
        return Err(AnalyzerError::new("fn method must be a list", form));
    };
    let Some((params_form, body_forms)) = items.split_first() else {
        return Err(AnalyzerError::new(
            "fn method requires params and a body",
            Form::new(FormKind::List(items), default_meta()),
        ));
    };
    let (params, rest) = expect_fn_params(params_form.clone())?;
    Ok((params, rest, body_forms.to_vec()))
}

fn validate_fn_methods(methods: &[ParsedFnMethod], form: &Form) -> Result<(), AnalyzerError> {
    if methods.is_empty() {
        return Err(AnalyzerError::new(
            "fn requires at least one arity",
            form.clone(),
        ));
    }
    let mut fixed_arities = std::collections::BTreeSet::new();
    let mut variadic_seen = false;

    for (idx, (params, rest, _)) in methods.iter().enumerate() {
        if rest.is_some() {
            if variadic_seen {
                return Err(AnalyzerError::new(
                    "fn cannot define more than one variadic arity",
                    form.clone(),
                ));
            }
            if idx + 1 != methods.len() {
                return Err(AnalyzerError::new(
                    "variadic fn arity must be the last method",
                    form.clone(),
                ));
            }
            variadic_seen = true;
        } else if !fixed_arities.insert(params.len()) {
            return Err(AnalyzerError::new(
                format!("duplicate fn arity '{}'", params.len()),
                form.clone(),
            ));
        }
    }

    Ok(())
}

fn parse_ns_metadata(
    state: &CompilerState,
    ns_symbol: &Symbol,
    clauses: &[Form],
) -> Result<NamespaceAnalysis, AnalyzerError> {
    let mut analysis = NamespaceAnalysis::default();
    for clause in clauses {
        let FormKind::List(items) = &clause.value else {
            return Err(AnalyzerError::new(
                "ns clauses must be lists",
                clause.clone(),
            ));
        };
        let Some(Form {
            value: FormKind::Keyword(kind),
            ..
        }) = items.first()
        else {
            return Err(AnalyzerError::new(
                "ns clauses must start with a keyword",
                clause.clone(),
            ));
        };

        if kind.namespace().is_some() {
            continue;
        }
        match kind.name() {
            "require" => {
                for spec in &items[1..] {
                    let parsed = parse_require_spec(spec.clone(), false)?;
                    let alias = parsed.alias.unwrap_or_else(|| parsed.ns.name().to_string());
                    analysis.requires.insert(alias.clone(), parsed.ns.clone());
                    for referred in parsed.refer {
                        analysis.uses.insert(
                            referred.name().to_string(),
                            referred.qualify(parsed.ns.to_string()),
                        );
                    }
                    if parsed.refer_all {
                        for public in namespace_publics(state, &parsed.ns) {
                            analysis.uses.insert(public.name().to_string(), public);
                        }
                    }
                    for renamed in parsed.rename {
                        analysis.renames.insert(
                            renamed.1.name().to_string(),
                            renamed.0.qualify(parsed.ns.to_string()),
                        );
                    }
                    if parsed.include_macros
                        || !parsed.refer_macros.is_empty()
                        || !parsed.rename_macros.is_empty()
                    {
                        analysis.require_macros.insert(alias, macro_ns(&parsed.ns));
                    }
                    for referred in parsed.refer_macros {
                        analysis.use_macros.insert(
                            referred.name().to_string(),
                            referred.qualify(macro_ns(&parsed.ns).to_string()),
                        );
                    }
                    if parsed.include_macros || parsed.refer_macros_all {
                        for public in namespace_publics(state, &macro_ns(&parsed.ns)) {
                            analysis
                                .use_macros
                                .insert(public.name().to_string(), public);
                        }
                    }
                    for renamed in parsed.rename_macros {
                        analysis.rename_macros.insert(
                            renamed.1.name().to_string(),
                            renamed.0.qualify(macro_ns(&parsed.ns).to_string()),
                        );
                    }
                }
            }
            "require-macros" => {
                for spec in &items[1..] {
                    let parsed = parse_require_spec(spec.clone(), true)?;
                    let alias = parsed.alias.unwrap_or_else(|| parsed.ns.name().to_string());
                    analysis.require_macros.insert(alias, macro_ns(&parsed.ns));
                    for referred in parsed.refer {
                        analysis.use_macros.insert(
                            referred.name().to_string(),
                            referred.qualify(macro_ns(&parsed.ns).to_string()),
                        );
                    }
                    if parsed.refer_all {
                        for public in namespace_publics(state, &macro_ns(&parsed.ns)) {
                            analysis
                                .use_macros
                                .insert(public.name().to_string(), public);
                        }
                    }
                    for renamed in parsed.rename {
                        analysis.rename_macros.insert(
                            renamed.1.name().to_string(),
                            renamed.0.qualify(macro_ns(&parsed.ns).to_string()),
                        );
                    }
                }
            }
            _ => {}
        }
    }
    if ns_symbol.to_string() == CORE_NS {
        analysis
            .require_macros
            .insert(CORE_MACROS_NS.to_string(), Symbol::parse(CORE_MACROS_NS));
    }
    Ok(analysis)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RequireSpec {
    ns: Symbol,
    alias: Option<String>,
    refer: Vec<Symbol>,
    refer_all: bool,
    refer_macros: Vec<Symbol>,
    refer_macros_all: bool,
    rename: Vec<(Symbol, Symbol)>,
    rename_macros: Vec<(Symbol, Symbol)>,
    include_macros: bool,
}

impl RequireSpec {
    fn new(ns: Symbol) -> Self {
        Self {
            ns,
            alias: None,
            refer: Vec::new(),
            refer_all: false,
            refer_macros: Vec::new(),
            refer_macros_all: false,
            rename: Vec::new(),
            rename_macros: Vec::new(),
            include_macros: false,
        }
    }
}

fn parse_require_spec(form: Form, macro_only: bool) -> Result<RequireSpec, AnalyzerError> {
    let original = form.clone();
    let FormKind::Vector(items) = form.value else {
        return Err(AnalyzerError::new(
            "require specs must be vectors",
            original,
        ));
    };
    let Some(first) = items.first() else {
        return Err(AnalyzerError::new(
            "require specs must include a namespace symbol",
            original,
        ));
    };
    let ns = expect_symbol(first.clone())?;
    let mut spec = RequireSpec::new(ns);

    let mut idx = 1usize;
    while idx < items.len() {
        let FormKind::Keyword(keyword) = &items[idx].value else {
            return Err(AnalyzerError::new(
                "require options must be keywords",
                items[idx].clone(),
            ));
        };
        let value = items.get(idx + 1).cloned().ok_or_else(|| {
            AnalyzerError::new("require option is missing a value", items[idx].clone())
        })?;
        let option = if keyword.namespace().is_none() {
            keyword.name()
        } else {
            idx += 2;
            continue;
        };
        match option {
            "as" => {
                spec.alias = Some(expect_symbol(value)?.to_string());
            }
            "refer" => {
                let refer = parse_refer_value(value)?;
                spec.refer = refer.symbols;
                spec.refer_all = refer.all;
            }
            "refer-macros" => {
                let refer = parse_refer_value(value)?;
                spec.refer_macros = refer.symbols;
                spec.refer_macros_all = refer.all;
            }
            "rename" => {
                spec.rename = expect_rename_map(value)?;
            }
            "rename-macros" => {
                spec.rename_macros = expect_rename_map(value)?;
            }
            "include-macros" => {
                spec.include_macros = matches!(value.value, FormKind::Bool(true));
            }
            _ => {}
        }
        idx += 2;
    }

    if macro_only {
        spec.refer.extend(spec.refer_macros.clone());
        spec.rename.extend(spec.rename_macros.clone());
    }

    Ok(spec)
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct ReferSpec {
    symbols: Vec<Symbol>,
    all: bool,
}

fn parse_refer_value(form: Form) -> Result<ReferSpec, AnalyzerError> {
    match form.value {
        FormKind::Keyword(keyword) if keyword.namespace().is_none() && keyword.name() == "all" => {
            Ok(ReferSpec {
                symbols: Vec::new(),
                all: true,
            })
        }
        FormKind::Vector(items) => Ok(ReferSpec {
            symbols: items
                .into_iter()
                .map(expect_symbol)
                .collect::<Result<_, _>>()?,
            all: false,
        }),
        _ => Err(AnalyzerError::new(
            "expected :all or a vector of symbols",
            form,
        )),
    }
}

fn expect_rename_map(form: Form) -> Result<Vec<(Symbol, Symbol)>, AnalyzerError> {
    let FormKind::Map(entries) = form.value else {
        return Err(AnalyzerError::new("expected a rename map", form));
    };
    entries
        .into_iter()
        .map(|(from, to)| Ok((expect_symbol(from)?, expect_symbol(to)?)))
        .collect()
}

fn macro_ns(ns: &Symbol) -> Symbol {
    if ns.to_string().ends_with("$macros") {
        ns.clone()
    } else {
        Symbol::parse(&format!("{ns}$macros"))
    }
}

fn namespace_publics(state: &CompilerState, ns: &Symbol) -> Vec<Symbol> {
    state
        .namespace_analysis(ns)
        .map(|analysis| analysis.publics.clone())
        .unwrap_or_default()
}

fn resolve_symbol(state: &CompilerState, env: &AnalysisEnv, symbol: &Symbol) -> Symbol {
    if symbol.is_qualified() {
        if let Some(analysis) = state.namespace_analysis(&env.ns) {
            if let Some(alias_target) = symbol
                .namespace()
                .and_then(|alias| analysis.requires.get(alias))
            {
                return Symbol::parse(&format!("{}/{}", alias_target, symbol.name()));
            }
            if let Some(rename_target) = analysis.renames.get(symbol.name()) {
                return rename_target.clone();
            }
        }
        symbol.clone()
    } else if let Some(analysis) = state.namespace_analysis(&env.ns) {
        let current_ns_symbol = symbol.qualify(env.ns.to_string());
        if state.resolve_var(&current_ns_symbol).is_some() {
            return current_ns_symbol;
        }
        if let Some(renamed) = analysis.renames.get(symbol.name()) {
            return renamed.clone();
        }
        analysis
            .uses
            .get(symbol.name())
            .cloned()
            .unwrap_or_else(|| symbol.clone())
    } else {
        symbol.clone()
    }
}

fn expect_fn_params(form: Form) -> Result<(Vec<Symbol>, Option<Symbol>), AnalyzerError> {
    let meta = form.meta.clone();
    let FormKind::Vector(items) = form.value else {
        return Err(AnalyzerError::new(
            "expected vector of symbols",
            Form::new(FormKind::Nil, meta),
        ));
    };

    let mut params = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut rest = None;
    let mut iter = items.into_iter();
    while let Some(item) = iter.next() {
        let symbol = expect_local_symbol(item.clone())?;
        if symbol.name() == "&" {
            let Some(rest_symbol_form) = iter.next() else {
                return Err(AnalyzerError::new(
                    "variadic params require a rest symbol after '&'",
                    Form::new(FormKind::Nil, meta),
                ));
            };
            let rest_symbol = expect_local_symbol(rest_symbol_form.clone())?;
            if rest_symbol.name() == "&" || seen.contains(rest_symbol.name()) {
                return Err(AnalyzerError::new(
                    "invalid or duplicate rest parameter",
                    rest_symbol_form,
                ));
            }
            if iter.next().is_some() {
                return Err(AnalyzerError::new(
                    "variadic params can only include one rest symbol",
                    Form::new(FormKind::Nil, meta),
                ));
            }
            rest = Some(rest_symbol);
            break;
        }
        if !seen.insert(symbol.name().to_string()) {
            return Err(AnalyzerError::new("duplicate fn parameter", item));
        }
        params.push(symbol);
    }

    Ok((params, rest))
}

fn expect_binding_vector(form: Form) -> Result<Vec<(Symbol, Form)>, AnalyzerError> {
    let meta = form.meta.clone();
    match form.value {
        FormKind::Vector(items) => {
            let (chunks, remainder) = items.as_chunks::<2>();
            if !remainder.is_empty() {
                return Err(AnalyzerError::new(
                    "binding vector requires an even number of forms",
                    Form::new(FormKind::Nil, meta),
                ));
            }
            let mut bindings = Vec::new();
            for [name, value] in chunks {
                bindings.push((expect_local_symbol(name.clone())?, value.clone()));
            }
            Ok(bindings)
        }
        _ => Err(AnalyzerError::new(
            "expected binding vector",
            Form::new(FormKind::Nil, meta),
        )),
    }
}

fn default_meta() -> ReaderMeta {
    ReaderMeta::new(1, 1, 1, 1, None)
}
