use std::collections::{HashMap, HashSet};
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::clorure::analyzer::analyze;
use crate::clorure::ast::{AstNode, AstOp};
use crate::clorure::backend::bytecode::{
    BudgetScope, BytecodeProgram, SharedGlobals, Vm, VmError, VmLimits,
};
use crate::clorure::backend::rust_backend::{AotManifest, emit_with_manifest};
use crate::clorure::backend::verify::verify_bytecode;
use crate::clorure::bootstrap;
use crate::clorure::compiler::{BackendTarget, CompiledArtifact, compile};
use crate::clorure::core::{
    CORE_MACROS_NS, CORE_MACROS_SOURCE_PATH, CORE_NS, CORE_SOURCE_PATH, embedded_namespace_source,
};
use crate::clorure::env::{AnalysisEnv, CompilerState, CompilerWarning};
use crate::clorure::error::{ClorureError, LoadError, LoadErrorKind};
use crate::clorure::forms::{FormKind, Symbol};
use crate::clorure::interop::rust::{Capability, HostAdapter, InteropRegistry};
use crate::clorure::reader::{Reader, ReaderOptions};
use crate::clorure::runtime::builtin::CallContext;
use crate::clorure::runtime::cycles::{ProtocolImpls, release_globals};
use crate::clorure::runtime::value::{FnBody, FnValue, NativeFn, Value};

/// Function through which scripts call host adapters.
const HOST_INVOKE: &str = "clorure.host/invoke";

pub trait Loader: Send + Sync {
    fn load_file(&self, path: &Path) -> Result<String, ClorureError>;
    fn load_ns(&self, ns: &Symbol) -> Result<String, ClorureError>;
}

/// Loader that searches an explicit list of root directories in order.
///
/// With no roots it serves only the embedded core namespaces and absolute file paths.
pub struct FileSystemLoader {
    roots: Vec<PathBuf>,
}

impl FileSystemLoader {
    pub fn with_roots(roots: Vec<PathBuf>) -> Self {
        Self { roots }
    }

    /// Reads the first candidate that exists.
    fn read_first(
        candidates: impl IntoIterator<Item = PathBuf>,
    ) -> Result<Option<String>, LoadError> {
        for candidate in candidates {
            match fs::read_to_string(&candidate) {
                Ok(source) => return Ok(Some(source)),
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                    ) => {}
                Err(error) => {
                    let target = candidate.display().to_string();
                    let message = format!("cannot read '{target}': {error}");
                    return Err(LoadError::new(LoadErrorKind::Io, target, message));
                }
            }
        }
        Ok(None)
    }
}

fn validate_namespace_path(ns: &Symbol) -> Result<(PathBuf, &'static [&'static str]), LoadError> {
    if ns.is_qualified() {
        return Err(LoadError::invalid_name(ns));
    }
    let raw = ns.name();
    let (base, extensions): (&str, &'static [&'static str]) =
        if let Some(trimmed) = raw.strip_suffix("$macros") {
            (trimmed, &["cljc", "clj"])
        } else {
            (raw, &["cljs", "cljc", "clj"])
        };
    if base.is_empty() {
        return Err(LoadError::invalid_name(ns));
    }
    let mut rel_path = PathBuf::new();
    for segment in base.split('.') {
        if segment.is_empty() || segment.contains(['/', '\\', ':', '\0']) {
            return Err(LoadError::invalid_name(ns));
        }
        rel_path.push(segment);
    }
    if rel_path.as_os_str().is_empty()
        || !rel_path
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
    {
        return Err(LoadError::invalid_name(ns));
    }
    Ok((rel_path, extensions))
}

impl Loader for FileSystemLoader {
    fn load_file(&self, path: &Path) -> Result<String, ClorureError> {
        let candidates = if path.is_absolute() {
            vec![path.to_path_buf()]
        } else {
            self.roots.iter().map(|root| root.join(path)).collect()
        };
        Self::read_first(candidates)?.ok_or_else(|| {
            let target = path.display().to_string();
            let message = format!("source file '{target}' was not found");
            LoadError::new(LoadErrorKind::NotFound, target, message).into()
        })
    }

    fn load_ns(&self, ns: &Symbol) -> Result<String, ClorureError> {
        if let Some(source) = embedded_namespace_source(ns) {
            return Ok(source.to_string());
        }
        let (stem, extensions) = validate_namespace_path(ns)?;
        let candidates = extensions.iter().flat_map(|extension| {
            let relative = format!("{}.{extension}", stem.to_string_lossy());
            self.roots.iter().map(move |root| root.join(&relative))
        });
        Self::read_first(candidates)?.ok_or_else(|| {
            let message = format!("namespace source for '{ns}' was not found");
            LoadError::new(LoadErrorKind::NotFound, ns.to_string(), message).into()
        })
    }
}

pub trait Evaluator: Send + Sync {
    fn eval(
        &self,
        globals: &SharedGlobals,
        program: &BytecodeProgram,
    ) -> Result<Value, ClorureError>;

    /// Limits that bound each session call as a whole, macro expansion included.
    fn limits(&self) -> VmLimits {
        VmLimits::default()
    }
}

/// Evaluator that verifies each program and runs it on the bytecode VM.
#[derive(Debug, Clone, Default)]
pub struct VmEvaluator {
    limits: VmLimits,
}

impl VmEvaluator {
    pub fn with_limits(limits: VmLimits) -> Self {
        Self { limits }
    }
}

impl Evaluator for VmEvaluator {
    fn eval(
        &self,
        globals: &SharedGlobals,
        program: &BytecodeProgram,
    ) -> Result<Value, ClorureError> {
        verify_bytecode(program).map_err(|error| VmError::runtime(error.to_string()))?;
        Ok(Vm::with_shared_globals(Arc::clone(globals))
            .with_limits(self.limits)
            .run(program)?)
    }

    fn limits(&self) -> VmLimits {
        self.limits
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvalOutcome {
    pub warnings: Vec<CompilerWarning>,
    pub produced_vars: Vec<Symbol>,
    pub return_value: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalysisOutcome {
    pub warnings: Vec<CompilerWarning>,
    pub asts: Vec<AstNode>,
}

pub struct Session {
    compiler_state: CompilerState,
    source_cache: HashMap<String, String>,
    bytecode_cache: HashMap<String, BytecodeProgram>,
    shared_globals: SharedGlobals,
    protocol_impls: ProtocolImpls,
    /// Dispatch functions that own a reference to `protocol_impls`.
    protocol_dispatchers: Vec<NativeFn>,
    interop: Arc<Mutex<HostState>>,
    loading_namespaces: HashSet<Symbol>,
    /// Namespaces whose latest load ran to completion.
    loaded_namespaces: HashSet<Symbol>,
    loader: Arc<dyn Loader>,
    evaluator: Arc<dyn Evaluator>,
}

#[derive(Default)]
struct HostState {
    registry: InteropRegistry,
    context: CallContext,
}

impl Default for Session {
    /// Creates a session that can load only the embedded core namespaces and absolute file paths.
    fn default() -> Self {
        Self::new(
            Arc::new(FileSystemLoader::with_roots(Vec::new())),
            Arc::new(VmEvaluator::default()),
        )
    }
}

impl Session {
    /// Creates a session. The core library loads outside the evaluator's limits.
    pub fn try_new(
        loader: Arc<dyn Loader>,
        evaluator: Arc<dyn Evaluator>,
    ) -> Result<Self, ClorureError> {
        let compiler_state = bootstrap::empty_state();
        let globals = bootstrap::bootstrap_runtime_state(&compiler_state);
        let mut session = Self {
            compiler_state,
            source_cache: HashMap::new(),
            bytecode_cache: HashMap::new(),
            shared_globals: Arc::new(Mutex::new(globals)),
            protocol_impls: ProtocolImpls::default(),
            protocol_dispatchers: Vec::new(),
            interop: Arc::new(Mutex::new(HostState::default())),
            loading_namespaces: HashSet::new(),
            loaded_namespaces: HashSet::new(),
            loader,
            evaluator: Arc::new(VmEvaluator::default()),
        };
        for ns in [CORE_NS, CORE_MACROS_NS] {
            session.load_ns(&Symbol::parse(ns), AnalysisEnv::default())?;
        }
        let host_invoke = Symbol::parse(HOST_INVOKE);
        let interop = Arc::clone(&session.interop);
        session.bind_global(
            host_invoke.clone(),
            Value::Fn(FnValue::native(
                Some(host_invoke),
                usize::MAX,
                move |args| invoke_host(&interop, args),
            )),
        );
        session.evaluator = evaluator;
        Ok(session)
    }

    pub fn new(loader: Arc<dyn Loader>, evaluator: Arc<dyn Evaluator>) -> Self {
        Self::try_new(loader, evaluator)
            .expect("clrs.core and clrs.core$macros should bootstrap into the session")
    }

    pub fn compiler_state(&self) -> &CompilerState {
        &self.compiler_state
    }

    /// Returns the current value of a global.
    pub fn global(&self, symbol: &Symbol) -> Option<Value> {
        self.shared_globals
            .lock()
            .expect("globals mutex should not be poisoned")
            .get(symbol)
            .cloned()
    }

    /// Returns the loaded sources keyed by namespace name or file path.
    pub fn source_cache(&self) -> &HashMap<String, String> {
        &self.source_cache
    }

    /// Returns the evaluated programs keyed by source identity and position.
    pub fn bytecode_cache(&self) -> &HashMap<String, BytecodeProgram> {
        &self.bytecode_cache
    }

    pub fn bind_global(&mut self, symbol: Symbol, value: Value) {
        self.compiler_state
            .register_var(symbol.clone(), value.clone());
        let _replaced = self
            .shared_globals
            .lock()
            .expect("globals mutex should not be poisoned")
            .insert(symbol, value);
    }

    /// Binds a host adapter to a global, which scripts pass to `clorure.host/invoke`.
    pub fn bind_host_adapter(&mut self, symbol: Symbol, adapter: Arc<dyn HostAdapter>) {
        let handle = lock_host(&self.interop).registry.register_adapter(adapter);
        self.bind_global(symbol, handle);
    }

    /// Lets scripts call host adapters that need the capability.
    pub fn grant_capability(&mut self, capability: Capability) {
        lock_host(&self.interop)
            .context
            .capabilities
            .insert(capability);
    }

    pub fn revoke_capability(&mut self, capability: Capability) {
        lock_host(&self.interop)
            .context
            .capabilities
            .remove(&capability);
    }

    /// Emits Rust registration scaffolding for each top-level form without evaluating it.
    pub fn emit_rust(
        &mut self,
        source: &str,
        env: AnalysisEnv,
        manifest: &AotManifest,
    ) -> Result<Vec<String>, ClorureError> {
        let analysis = self.analyze_str(source, env)?;
        Ok(analysis
            .asts
            .iter()
            .map(|ast| emit_with_manifest(ast, manifest))
            .collect())
    }

    pub fn analyze_str(
        &mut self,
        source: &str,
        env: AnalysisEnv,
    ) -> Result<AnalysisOutcome, ClorureError> {
        let _budget = BudgetScope::enter(self.evaluator.limits());
        let mut current_env = env;
        let mut reader = Reader::with_options(source, reader_options(&current_env));
        let mut asts = Vec::new();
        let base_warning_len = self.compiler_state.warnings.len();
        while let Some(form) = reader.read_form()? {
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

    pub fn eval_str(
        &mut self,
        source: &str,
        env: AnalysisEnv,
    ) -> Result<EvalOutcome, ClorureError> {
        let _budget = BudgetScope::enter(self.evaluator.limits());
        let mut current_env = env;
        let mut reader = Reader::with_options(source, reader_options(&current_env));
        let source_hash = hash_source(source);
        let mut produced_vars = Vec::new();
        let mut return_value = None;
        let base_warning_len = self.compiler_state.warnings.len();

        while let Some(form) = reader.read_form()? {
            let ast = analyze(form, &mut self.compiler_state, current_env.clone())?;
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

            // An evaluator may return the value of a top-level definition without storing it. Any
            // other missing global belongs to a definition that did not run.
            let defined = match (&ast.op, ast.attrs.get("name")) {
                (AstOp::Def | AstOp::DefMacro, Some(Value::Symbol(name))) => Some(&name.symbol),
                _ => None,
            };
            let written = |symbols: &[Symbol]| {
                let globals = self
                    .shared_globals
                    .lock()
                    .expect("globals mutex should not be poisoned");
                symbols
                    .iter()
                    .filter_map(|symbol| {
                        let value = globals
                            .get(symbol)
                            .or_else(|| (defined == Some(symbol)).then_some(&evaluated))?;
                        Some((symbol.clone(), value.clone()))
                    })
                    .collect::<Vec<_>>()
            };
            let vars = written(&program.produced_vars);
            let macros = written(&program.produced_macros);
            for (symbol, value) in vars {
                if symbol.namespace() == Some(CORE_NS) {
                    self.bind_global(Symbol::parse(symbol.name()), value.clone());
                }
                self.bind_global(symbol, value);
            }
            for (symbol, value) in macros {
                let value = match value {
                    Value::Fn(function) => Value::Macro(function),
                    other => other,
                };
                self.bind_global(symbol, value);
            }
            self.bytecode_cache
                .insert(cache_key(&current_env, source_hash, &ast), program);
        }

        Ok(EvalOutcome {
            warnings: self.compiler_state.warnings[base_warning_len..].to_vec(),
            produced_vars,
            return_value,
        })
    }

    pub fn load_file(
        &mut self,
        path: &Path,
        mut env: AnalysisEnv,
    ) -> Result<EvalOutcome, ClorureError> {
        let source = self.loader.load_file(path)?;
        self.source_cache
            .insert(path.display().to_string(), source.clone());
        env.file.get_or_insert_with(|| path.display().to_string());
        self.eval_str(&source, env)
    }

    pub fn load_ns(&mut self, ns: &Symbol, env: AnalysisEnv) -> Result<EvalOutcome, ClorureError> {
        if !self.loading_namespaces.insert(ns.clone()) {
            return Err(LoadError::circular(ns).into());
        }
        let _budget = BudgetScope::enter(self.evaluator.limits());
        let result = (|| {
            let source = self.loader.load_ns(ns)?;
            self.source_cache.insert(ns.to_string(), source.clone());
            self.preload_required_namespaces(&source, ns)?;
            let mut ns_env = env.with_ns(ns.clone());
            if ns_env.file.is_none() {
                ns_env.file = match ns.to_string().as_str() {
                    CORE_NS | "clorure.core" => Some(CORE_SOURCE_PATH.to_string()),
                    CORE_MACROS_NS => Some(CORE_MACROS_SOURCE_PATH.to_string()),
                    _ => None,
                };
            }
            self.eval_str(&source, ns_env)
        })();
        self.loading_namespaces.remove(ns);
        if result.is_ok() {
            self.loaded_namespaces.insert(ns.clone());
        } else {
            self.loaded_namespaces.remove(ns);
        }
        result
    }

    fn preload_required_namespaces(
        &mut self,
        source: &str,
        ns: &Symbol,
    ) -> Result<(), ClorureError> {
        let mut reader = Reader::with_options(source, ReaderOptions::default());
        let Some(first) = reader.read_form()? else {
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
        let _ = analyze(first, &mut self.compiler_state, AnalysisEnv::default())?;
        let Some(analysis) = self.compiler_state.namespace_analysis(ns).cloned() else {
            return Ok(());
        };

        for required in analysis
            .requires
            .into_values()
            .chain(analysis.require_macros.into_values())
        {
            if required == *ns {
                continue;
            }
            if self.loading_namespaces.contains(&required) {
                return Err(LoadError::circular(&required).into());
            }
            if !self.loaded_namespaces.contains(&required) {
                self.load_ns(&required, AnalysisEnv::default())?;
            }
        }
        Ok(())
    }

    fn apply_special_runtime_effects(&mut self, ast: &AstNode) -> Result<(), ClorureError> {
        match ast.op {
            AstOp::DefProtocol => self.install_protocol_dispatch(ast),
            AstOp::ExtendType => self.install_protocol_extension(ast),
            _ => Ok(()),
        }
    }

    fn install_protocol_dispatch(&mut self, ast: &AstNode) -> Result<(), ClorureError> {
        let methods = match ast.attrs.get("methods") {
            Some(Value::Vector(vector)) => vector.items.as_ref().clone(),
            _ => return Ok(()),
        };

        self.protocol_dispatchers
            .retain(|dispatcher| Arc::strong_count(dispatcher) > 1);
        for value in methods {
            let Value::Symbol(symbol) = value else {
                continue;
            };
            let method_symbol = symbol.symbol.clone();
            let registry = Arc::clone(&self.protocol_impls);
            let dispatch_symbol = method_symbol.clone();
            let dispatch = move |args: &[Value]| {
                let Some(target) = args.first() else {
                    return Err(ClorureError::runtime(format!(
                        "protocol method '{dispatch_symbol}' expects at least one argument"
                    )));
                };
                let type_tag = protocol_type_tag(target);
                let implementation = registry
                    .lock()
                    .expect("protocol registry mutex should not be poisoned")
                    .get(&(dispatch_symbol.clone(), type_tag))
                    .cloned()
                    .ok_or_else(|| {
                        ClorureError::runtime(format!(
                            "no protocol implementation for '{dispatch_symbol}'"
                        ))
                    })?;
                implementation.invoke(args)
            };
            let dispatch = FnValue::native(Some(method_symbol.clone()), usize::MAX, dispatch);
            if let FnBody::Native(function) = &dispatch.body {
                self.protocol_dispatchers.push(Arc::clone(function));
            }
            self.bind_global(method_symbol, Value::Fn(dispatch));
        }

        Ok(())
    }

    fn install_protocol_extension(&mut self, ast: &AstNode) -> Result<(), ClorureError> {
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

impl Drop for Session {
    /// Closures stored in the globals keep the globals alive, so this breaks that cycle unless
    /// something outside the session can still reach them.
    fn drop(&mut self) {
        // These hold copies of the globals, which would look like outside references.
        self.compiler_state = CompilerState::default();
        self.bytecode_cache.clear();
        release_globals(
            &self.shared_globals,
            &self.protocol_impls,
            &self.protocol_dispatchers,
        );
    }
}

fn lock_host(interop: &Mutex<HostState>) -> std::sync::MutexGuard<'_, HostState> {
    interop
        .lock()
        .expect("interop mutex should not be poisoned")
}

/// Implements `(clorure.host/invoke handle 'method arg ...)`.
fn invoke_host(interop: &Mutex<HostState>, args: &[Value]) -> Result<Value, ClorureError> {
    let [
        Value::OpaqueHandle(handle),
        Value::Symbol(method),
        args @ ..,
    ] = args
    else {
        return Err(ClorureError::runtime(format!(
            "{HOST_INVOKE} expects a host handle, a method symbol, and arguments"
        )));
    };
    // The lock is released before the adapter runs, so that adapters may call back into scripts.
    let (adapter, context) = {
        let host = lock_host(interop);
        let adapter = host.registry.authorize(*handle, &host.context)?;
        (adapter, host.context.clone())
    };
    adapter.invoke_method(&method.symbol, args, &context)
}

fn reader_options(env: &AnalysisEnv) -> ReaderOptions {
    ReaderOptions {
        file: env.file.clone(),
        current_ns: env.ns.to_string(),
        ..ReaderOptions::default()
    }
}

fn hash_source(source: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    source.hash(&mut hasher);
    hasher.finish()
}

fn cache_key(env: &AnalysisEnv, source_hash: u64, ast: &AstNode) -> String {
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
