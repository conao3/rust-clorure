use std::collections::{HashMap, HashSet};
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::clorure::analyzer::{AnalyzerError, analyze};
use crate::clorure::ast::{AstNode, AstOp};
use crate::clorure::backend::bytecode::{BytecodeProgram, SharedGlobals, Vm};
use crate::clorure::bootstrap;
use crate::clorure::compiler::{BackendTarget, CompiledArtifact, compile};
use crate::clorure::env::{AnalysisEnv, CompilerState, CompilerWarning};
use crate::clorure::forms::{Form, FormKind, Symbol};
use crate::clorure::reader::{Reader, ReaderOptions};
use crate::clorure::runtime::builtin::BuiltinRegistry;
use crate::clorure::runtime::value::{FnValue, Value};

pub trait Loader: Send + Sync {
    fn load_file(&self, path: &Path) -> Result<String, String>;
    fn load_ns(&self, ns: &Symbol) -> Result<String, String>;
}

#[derive(Default)]
pub struct FileSystemLoader {
    roots: Vec<PathBuf>,
}

impl FileSystemLoader {
    pub fn with_roots(roots: Vec<PathBuf>) -> Self {
        Self { roots }
    }
}

fn validate_namespace_path(ns: &Symbol) -> Result<(PathBuf, &'static [&'static str]), String> {
    if ns.is_qualified() {
        return Err(format!("invalid namespace name '{ns}'"));
    }
    let raw = ns.name();
    let (base, extensions): (&str, &'static [&'static str]) =
        if let Some(trimmed) = raw.strip_suffix("$macros") {
            (trimmed, &["cljc", "clj"])
        } else {
            (raw, &["cljs", "cljc", "clj"])
        };
    if base.is_empty() {
        return Err(format!("invalid namespace name '{ns}'"));
    }
    let mut rel_path = PathBuf::new();
    for segment in base.split('.') {
        if segment.is_empty()
            || segment == "."
            || segment == ".."
            || segment.contains(['/', '\\', ':', '\0'])
        {
            return Err(format!("invalid namespace name '{ns}'"));
        }
        rel_path.push(segment);
    }
    if rel_path.as_os_str().is_empty()
        || !rel_path
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
    {
        return Err(format!("invalid namespace name '{ns}'"));
    }
    Ok((rel_path, extensions))
}

impl Loader for FileSystemLoader {
    fn load_file(&self, path: &Path) -> Result<String, String> {
        fs::read_to_string(path).map_err(|error| error.to_string())
    }

    fn load_ns(&self, ns: &Symbol) -> Result<String, String> {
        if let Some(source) = crate::clorure::core::embedded_namespace_source(ns) {
            return Ok(source.to_string());
        }
        let (stem_path, extensions) = validate_namespace_path(ns)?;
        let stem = stem_path.to_string_lossy();
        for ext in extensions {
            let relative = format!("{stem}.{ext}");
            if self.roots.is_empty() {
                if let Ok(source) = fs::read_to_string(&relative) {
                    return Ok(source);
                }
            } else {
                for root in &self.roots {
                    let candidate = root.join(&relative);
                    if let Ok(source) = fs::read_to_string(&candidate) {
                        return Ok(source);
                    }
                }
            }
        }
        Err(format!("namespace source for '{ns}' was not found"))
    }
}

pub trait Evaluator: Send + Sync {
    fn eval(&self, globals: &SharedGlobals, program: &BytecodeProgram) -> Result<Value, String>;
}

#[derive(Default)]
pub struct VmEvaluator;

impl Evaluator for VmEvaluator {
    fn eval(&self, globals: &SharedGlobals, program: &BytecodeProgram) -> Result<Value, String> {
        Vm::with_shared_globals(Arc::clone(globals))
            .run(program)
            .map_err(|error| error.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvalOutcome {
    pub warnings: Vec<CompilerWarning>,
    pub errors: Vec<String>,
    pub produced_vars: Vec<Symbol>,
    pub return_value: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalysisOutcome {
    pub warnings: Vec<CompilerWarning>,
    pub asts: Vec<AstNode>,
}

pub struct Session {
    pub compiler_state: CompilerState,
    pub runtime_state: HashMap<Symbol, Value>,
    pub source_cache: HashMap<String, String>,
    pub bytecode_cache: HashMap<String, BytecodeProgram>,
    pub builtin_registry: BuiltinRegistry,
    shared_globals: SharedGlobals,
    protocol_impls: Arc<Mutex<HashMap<(Symbol, String), Value>>>,
    loading_namespaces: HashSet<Symbol>,
    loader: Arc<dyn Loader>,
    evaluator: Arc<dyn Evaluator>,
}

impl Default for Session {
    fn default() -> Self {
        Self::new(Arc::new(FileSystemLoader::default()), Arc::new(VmEvaluator))
    }
}

impl Session {
    pub fn try_new(loader: Arc<dyn Loader>, evaluator: Arc<dyn Evaluator>) -> Result<Self, String> {
        let compiler_state = bootstrap::empty_state();
        let runtime_state = bootstrap::bootstrap_runtime_state(&compiler_state);
        let mut session = Self {
            shared_globals: Arc::new(Mutex::new(runtime_state.clone())),
            protocol_impls: Arc::new(Mutex::new(HashMap::new())),
            loading_namespaces: HashSet::new(),
            runtime_state,
            compiler_state,
            source_cache: HashMap::new(),
            bytecode_cache: HashMap::new(),
            builtin_registry: BuiltinRegistry::new(),
            loader,
            evaluator,
        };
        session.load_ns(
            &Symbol::parse(crate::clorure::core::CORE_NS),
            AnalysisEnv::default(),
        )?;
        session.load_ns(
            &Symbol::parse(crate::clorure::core::CORE_MACROS_NS),
            AnalysisEnv::default(),
        )?;
        Ok(session)
    }

    pub fn new(loader: Arc<dyn Loader>, evaluator: Arc<dyn Evaluator>) -> Self {
        Self::try_new(loader, evaluator)
            .expect("clrs.core and clrs.core$macros should bootstrap into the session")
    }

    pub fn bind_global(&mut self, symbol: Symbol, value: Value) {
        self.runtime_state.insert(symbol.clone(), value.clone());
        self.compiler_state
            .register_var(symbol.clone(), value.clone());
        self.shared_globals
            .lock()
            .expect("globals mutex should not be poisoned")
            .insert(symbol, value);
    }

    pub fn analyze_str(
        &mut self,
        source: &str,
        env: AnalysisEnv,
    ) -> Result<AnalysisOutcome, AnalyzerError> {
        let mut current_env = env;
        let mut reader = Reader::with_options(source, reader_options(&current_env));
        let mut asts = Vec::new();
        let base_warning_len = self.compiler_state.warnings.len();
        while let Some(form) = reader.read_form().map_err(|error| {
            AnalyzerError::new(error.message, Form::new(FormKind::Nil, error.meta))
        })? {
            let ast = analyze(form, &mut self.compiler_state, current_env.clone())?;
            if ast.op == AstOp::Ns
                && let Some(Value::Symbol(ns)) = ast.attrs.get("ns")
            {
                current_env = current_env.with_ns(ns.symbol.clone());
                reader.set_current_ns(current_env.ns.to_string());
            }
            asts.push(ast);
        }
        let warnings = self.compiler_state.warnings[base_warning_len..].to_vec();
        Ok(AnalysisOutcome { warnings, asts })
    }

    pub fn eval_str(&mut self, source: &str, env: AnalysisEnv) -> Result<EvalOutcome, String> {
        let mut current_env = env;
        let mut reader = Reader::with_options(source, reader_options(&current_env));
        let mut produced_vars = Vec::new();
        let mut return_value = None;
        let base_warning_len = self.compiler_state.warnings.len();

        while let Some(form) = reader.read_form().map_err(|error| error.to_string())? {
            let ast = analyze(form, &mut self.compiler_state, current_env.clone())
                .map_err(|error| error.to_string())?;
            let CompiledArtifact::Bytecode(program) = compile(&ast, BackendTarget::Bytecode) else {
                unreachable!();
            };
            produced_vars.extend(program.produced_vars.clone());
            produced_vars.extend(program.produced_macros.clone());
            let evaluated = self.evaluator.eval(&self.shared_globals, &program)?;
            return_value = Some(evaluated.clone());
            self.apply_special_runtime_effects(&ast)?;
            if ast.op == AstOp::Ns
                && let Some(Value::Symbol(ns)) = ast.attrs.get("ns")
            {
                current_env = current_env.with_ns(ns.symbol.clone());
                reader.set_current_ns(current_env.ns.to_string());
            }

            let pending_globals = {
                let globals = self
                    .shared_globals
                    .lock()
                    .expect("globals mutex should not be poisoned");
                program
                    .produced_vars
                    .iter()
                    .chain(program.produced_macros.iter())
                    .map(|symbol| {
                        (
                            symbol.clone(),
                            globals
                                .get(symbol)
                                .cloned()
                                .unwrap_or_else(|| evaluated.clone()),
                        )
                    })
                    .collect::<HashMap<_, _>>()
            };

            for symbol in &program.produced_vars {
                let var_value = pending_globals
                    .get(symbol)
                    .cloned()
                    .unwrap_or_else(|| evaluated.clone());
                self.bind_global(symbol.clone(), var_value.clone());
                if symbol.namespace() == Some(crate::clorure::core::CORE_NS) {
                    self.bind_global(Symbol::parse(symbol.name()), var_value);
                }
            }
            for symbol in &program.produced_macros {
                let current = pending_globals
                    .get(symbol)
                    .cloned()
                    .unwrap_or_else(|| evaluated.clone());
                let macro_value = match current {
                    Value::Fn(function) => Value::Macro(function),
                    Value::Macro(function) => Value::Macro(function),
                    other => other,
                };
                self.bind_global(symbol.clone(), macro_value);
            }
            self.bytecode_cache
                .insert(cache_key(&current_env, source, &ast), program);
        }

        Ok(EvalOutcome {
            warnings: self.compiler_state.warnings[base_warning_len..].to_vec(),
            errors: Vec::new(),
            produced_vars,
            return_value,
        })
    }

    pub fn load_file(&mut self, path: &Path, mut env: AnalysisEnv) -> Result<EvalOutcome, String> {
        let source = self.loader.load_file(path)?;
        self.source_cache
            .insert(path.display().to_string(), source.clone());
        env.file.get_or_insert_with(|| path.display().to_string());
        self.eval_str(&source, env)
    }

    pub fn load_ns(&mut self, ns: &Symbol, env: AnalysisEnv) -> Result<EvalOutcome, String> {
        if !self.loading_namespaces.insert(ns.clone()) {
            return Err(format!("circular namespace require detected for '{ns}'"));
        }
        let result = (|| {
            let source = self.loader.load_ns(ns)?;
            self.source_cache.insert(ns.to_string(), source.clone());
            self.preload_required_namespaces(&source, ns)?;
            let mut ns_env = env.with_ns(ns.clone());
            if ns_env.file.is_none() {
                ns_env.file = match ns.to_string().as_str() {
                    crate::clorure::core::CORE_NS | "clorure.core" => {
                        Some(crate::clorure::core::CORE_SOURCE_PATH.to_string())
                    }
                    crate::clorure::core::CORE_MACROS_NS => {
                        Some(crate::clorure::core::CORE_MACROS_SOURCE_PATH.to_string())
                    }
                    _ => None,
                };
            }
            self.eval_str(&source, ns_env)
        })();
        self.loading_namespaces.remove(ns);
        result
    }

    fn preload_required_namespaces(&mut self, source: &str, ns: &Symbol) -> Result<(), String> {
        let mut reader = Reader::with_options(source, ReaderOptions::default());
        let Some(first) = reader.read_form().map_err(|error| error.to_string())? else {
            return Ok(());
        };
        let is_ns_form = matches!(
            &first.value,
            FormKind::List(items)
                if matches!(
                    items.first().map(|item| &item.value),
                    Some(FormKind::Symbol(head)) if !head.is_qualified() && head.name() == "ns"
                )
        );
        if !is_ns_form {
            return Ok(());
        }
        let _ = analyze(first, &mut self.compiler_state, AnalysisEnv::default())
            .map_err(|error| error.to_string())?;
        let Some(analysis) = self.compiler_state.namespace_analysis(ns).cloned() else {
            return Ok(());
        };

        for required in analysis.requires.into_values() {
            if required != *ns && self.loading_namespaces.contains(&required) {
                return Err(format!(
                    "circular namespace require detected for '{required}'"
                ));
            }
            if required != *ns && !self.source_cache.contains_key(&required.to_string()) {
                let _ = self.load_ns(&required, AnalysisEnv::default())?;
            }
        }
        for required in analysis.require_macros.into_values() {
            if required != *ns && self.loading_namespaces.contains(&required) {
                return Err(format!(
                    "circular namespace require detected for '{required}'"
                ));
            }
            if required != *ns && !self.source_cache.contains_key(&required.to_string()) {
                let _ = self.load_ns(&required, AnalysisEnv::default())?;
            }
        }
        Ok(())
    }

    fn apply_special_runtime_effects(&mut self, ast: &AstNode) -> Result<(), String> {
        match ast.op {
            AstOp::DefProtocol => self.install_protocol_dispatch(ast),
            AstOp::ExtendType => self.install_protocol_extension(ast),
            _ => Ok(()),
        }
    }

    fn install_protocol_dispatch(&mut self, ast: &AstNode) -> Result<(), String> {
        let methods = match ast.attrs.get("methods") {
            Some(Value::Vector(vector)) => vector.items.as_ref().clone(),
            _ => return Ok(()),
        };

        for value in methods {
            let Value::Symbol(symbol) = value else {
                continue;
            };
            let method_symbol = symbol.symbol.clone();
            let registry = Arc::clone(&self.protocol_impls);
            let dispatch_symbol = method_symbol.clone();
            let dispatch = Value::Fn(FnValue {
                name: Some(method_symbol.clone()),
                arity: usize::MAX,
                func: Arc::new(move |args| {
                    let Some(target) = args.first() else {
                        return Err(format!(
                            "protocol method '{}' expects at least one argument",
                            dispatch_symbol
                        ));
                    };
                    let type_tag = protocol_type_tag(target);
                    let implementation = registry
                        .lock()
                        .expect("protocol registry mutex should not be poisoned")
                        .get(&(dispatch_symbol.clone(), type_tag))
                        .cloned()
                        .ok_or_else(|| {
                            format!("no protocol implementation for '{}'", dispatch_symbol)
                        })?;
                    implementation.invoke(args)
                }),
                meta: None,
            });
            self.bind_global(method_symbol, dispatch);
        }

        Ok(())
    }

    fn install_protocol_extension(&mut self, ast: &AstNode) -> Result<(), String> {
        let target_type = match ast.attrs.get("target_type") {
            Some(Value::Symbol(symbol)) => symbol.symbol.name().to_ascii_lowercase(),
            _ => return Ok(()),
        };
        let methods = match ast.attrs.get("methods") {
            Some(Value::Vector(vector)) => vector.items.as_ref().clone(),
            _ => return Ok(()),
        };

        for (method_value, method_ast) in methods.into_iter().zip(ast.children.iter()) {
            let Value::Symbol(method_symbol) = method_value else {
                continue;
            };
            let CompiledArtifact::Bytecode(program) = compile(method_ast, BackendTarget::Bytecode)
            else {
                unreachable!();
            };
            let implementation = self.evaluator.eval(&self.shared_globals, &program)?;
            self.protocol_impls
                .lock()
                .expect("protocol registry mutex should not be poisoned")
                .insert(
                    (method_symbol.symbol.clone(), target_type.clone()),
                    implementation,
                );
        }

        Ok(())
    }
}

fn reader_options(env: &AnalysisEnv) -> ReaderOptions {
    ReaderOptions {
        file: env.file.clone(),
        current_ns: env.ns.to_string(),
        ..ReaderOptions::default()
    }
}

fn cache_key(env: &AnalysisEnv, source: &str, ast: &AstNode) -> String {
    let mut hasher = DefaultHasher::new();
    source.hash(&mut hasher);
    let source_hash = hasher.finish();
    let file = env.file.as_deref().unwrap_or("<eval>");
    format!(
        "{file}:{}:{source_hash:016x}:{}:{}",
        env.ns, ast.form.meta.line, ast.form.meta.column
    )
}

fn protocol_type_tag(value: &Value) -> String {
    match value {
        Value::Nil => "nil".to_string(),
        Value::Bool(_) => "bool".to_string(),
        Value::Int(_) => "int".to_string(),
        Value::String(_) => "string".to_string(),
        Value::Keyword(_) => "keyword".to_string(),
        Value::Symbol(_) => "symbol".to_string(),
        Value::List(_) => "list".to_string(),
        Value::Vector(_) => "vector".to_string(),
        Value::Map(_) => "map".to_string(),
        Value::Set(_) => "set".to_string(),
        Value::Form(_) => "form".to_string(),
        Value::Fn(_) => "fn".to_string(),
        Value::Macro(_) => "macro".to_string(),
        Value::OpaqueHandle(_) => "opaquehandle".to_string(),
    }
}
