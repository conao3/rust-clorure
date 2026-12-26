use std::cell::Cell;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::clorure::ast::{AstNode, AstOp};
use crate::clorure::error::ClorureError;
use crate::clorure::forms::{Keyword, ReaderMeta, Symbol};
use crate::clorure::runtime::value::{FnBody, FnValue, Value};

/// One arity of a compiled closure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosureMethod {
    pub params: Vec<String>,
    pub rest: Option<String>,
    pub body: BytecodeProgram,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Instruction {
    Const(Value),
    /// Pops the given number of elements and pushes a vector of them.
    MakeVector(usize),
    /// Pops the given number of key-value pairs and pushes a map of them.
    MakeMap(usize),
    LookupVar(Symbol),
    LookupLocal(String),
    SetLocal(String),
    SetGlobal(Symbol),
    /// Pops the arguments and the callee, and pushes the result.
    Call(usize),
    /// Calls like [`Instruction::Call`], but a closure callee replaces the current frame.
    TailCall(usize),
    Jump(usize),
    BranchNil(usize),
    MakeClosure {
        self_name: Option<String>,
        methods: Arc<Vec<ClosureMethod>>,
        captured: Vec<String>,
    },
    RecurTo {
        bindings: Vec<String>,
        target: usize,
    },
    /// Installs a handler that resumes at the target with the caught value on the stack.
    PushHandler(usize),
    /// Installs a cleanup that resumes at the target and keeps the error pending.
    PushFinally(usize),
    PopHandler,
    /// Enters a `finally` body without a pending error.
    EnterFinally,
    /// Leaves a `finally` body and raises the pending error again, if there is one.
    EndFinally,
    Throw,
    Pop,
    Return,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BytecodeProgram {
    pub instructions: Vec<Instruction>,
    pub source_map: Vec<ReaderMeta>,
    pub produced_vars: Vec<Symbol>,
    pub produced_macros: Vec<Symbol>,
}

pub fn emit(node: &AstNode) -> BytecodeProgram {
    BytecodeCompiler {
        local_slots: node
            .env
            .locals
            .keys()
            .map(|name| (name.clone(), name.clone()))
            .collect(),
        ..BytecodeCompiler::default()
    }
    .emit(node)
}

#[derive(Default)]
struct BytecodeCompiler {
    instructions: Vec<Instruction>,
    source_map: Vec<ReaderMeta>,
    produced_vars: Vec<Symbol>,
    produced_macros: Vec<Symbol>,
    local_slots: HashMap<String, String>,
    next_slot: usize,
    recur_target: Option<(Vec<String>, usize)>,
    in_fn: bool,
}

impl BytecodeCompiler {
    fn emit(mut self, node: &AstNode) -> BytecodeProgram {
        let tail = self.in_fn;
        self.compile_node(node, tail);
        self.push(Instruction::Return, node.form.meta.clone());
        BytecodeProgram {
            instructions: self.instructions,
            source_map: self.source_map,
            produced_vars: self.produced_vars,
            produced_macros: self.produced_macros,
        }
    }

    fn bind_local(&mut self, name: String) -> String {
        let slot = format!("\0local_{}", self.next_slot);
        self.next_slot += 1;
        self.local_slots.insert(name, slot.clone());
        slot
    }

    fn compile_catch(&mut self, binding: &Symbol, body: &AstNode, meta: &ReaderMeta) {
        let name = binding.name().to_string();
        let old_slot = self.local_slots.get(&name).cloned();
        let slot = self.bind_local(name.clone());
        self.push(Instruction::SetLocal(slot), meta.clone());
        self.push(Instruction::Pop, meta.clone());
        self.compile_node(body, false);
        if let Some(old_slot) = old_slot {
            self.local_slots.insert(name, old_slot);
        } else {
            self.local_slots.remove(&name);
        }
    }

    /// Compiles the body and the optional `catch` of a `try`, leaving one value on the stack.
    fn compile_protected(&mut self, node: &AstNode) {
        let Some(Value::Symbol(binding)) = node.attrs.get("catch_binding") else {
            self.compile_node(&node.children[0], false);
            return;
        };
        let meta = &node.form.meta;
        let handler_idx = self.instructions.len();
        self.push(Instruction::PushHandler(usize::MAX), meta.clone());
        self.compile_node(&node.children[0], false);
        self.push(Instruction::PopHandler, meta.clone());
        let jump_idx = self.instructions.len();
        self.push(Instruction::Jump(usize::MAX), meta.clone());
        let catch_start = self.instructions.len();
        self.compile_catch(&binding.symbol, &node.children[1], meta);
        let end_idx = self.instructions.len();
        self.patch(handler_idx, Instruction::PushHandler(catch_start));
        self.patch(jump_idx, Instruction::Jump(end_idx));
    }

    fn push(&mut self, instruction: Instruction, meta: ReaderMeta) {
        self.instructions.push(instruction);
        self.source_map.push(meta);
    }

    fn patch(&mut self, index: usize, instruction: Instruction) {
        self.instructions[index] = instruction;
    }

    fn compile_node(&mut self, node: &AstNode, tail: bool) {
        match node.op {
            AstOp::Constant | AstOp::Quote => {
                let value = node
                    .attrs
                    .get("value")
                    .cloned()
                    .or_else(|| node.attrs.get("quoted").cloned())
                    .unwrap_or(Value::Nil);
                self.push(Instruction::Const(value), node.form.meta.clone());
            }
            AstOp::SymbolRef => {
                if let Some(Value::Symbol(symbol)) = node.attrs.get("symbol") {
                    if !symbol.symbol.is_qualified()
                        && let Some(slot) = self.local_slots.get(symbol.symbol.name())
                    {
                        self.push(
                            Instruction::LookupLocal(slot.clone()),
                            node.form.meta.clone(),
                        );
                    } else {
                        self.push(
                            Instruction::LookupVar(symbol.symbol.clone()),
                            node.form.meta.clone(),
                        );
                    }
                }
            }
            AstOp::Ns | AstOp::DefProtocol | AstOp::ExtendType => {
                self.push(Instruction::Const(Value::Nil), node.form.meta.clone());
            }
            AstOp::Def | AstOp::DefMacro => {
                if let Some(child) = node.children.first() {
                    self.compile_node(child, false);
                } else {
                    self.push(Instruction::Const(Value::Nil), node.form.meta.clone());
                }
                if let Some(Value::Symbol(symbol)) = node.attrs.get("name") {
                    if matches!(node.op, AstOp::DefMacro) {
                        self.produced_macros.push(symbol.symbol.clone());
                    } else {
                        self.produced_vars.push(symbol.symbol.clone());
                    }
                    self.push(
                        Instruction::SetGlobal(symbol.symbol.clone()),
                        node.form.meta.clone(),
                    );
                }
            }
            AstOp::Fn => {
                let mut captures = self.local_slots.values().cloned().collect::<Vec<_>>();
                captures.sort_unstable();
                let self_binding = match node.attrs.get("name") {
                    Some(Value::Symbol(symbol)) if !symbol.symbol.is_qualified() => {
                        let slot = format!("\0self_{}", self.next_slot);
                        self.next_slot += 1;
                        Some((symbol.symbol.name().to_string(), slot))
                    }
                    _ => None,
                };
                let self_slot = self_binding.as_ref().map(|(_, slot)| slot.clone());
                let methods = closure_methods(node, self, self_binding.as_ref());
                self.push(
                    Instruction::MakeClosure {
                        self_name: self_slot,
                        methods: Arc::new(methods),
                        captured: captures,
                    },
                    node.form.meta.clone(),
                );
            }
            AstOp::Vector | AstOp::Map => {
                for child in &node.children {
                    self.compile_node(child, false);
                }
                let instruction = if matches!(node.op, AstOp::Vector) {
                    Instruction::MakeVector(node.children.len())
                } else {
                    Instruction::MakeMap(node.children.len() / 2)
                };
                self.push(instruction, node.form.meta.clone());
            }
            AstOp::Let | AstOp::Loop => {
                let binding_names = match node.attrs.get("bindings") {
                    Some(Value::Vector(vector)) => vector
                        .items
                        .iter()
                        .filter_map(|value| match value {
                            Value::Symbol(symbol) => Some(symbol.symbol.name().to_string()),
                            _ => None,
                        })
                        .collect::<Vec<_>>(),
                    _ => Vec::new(),
                };
                let saved_slots = self.local_slots.clone();
                let mut slots = Vec::new();
                let init_count = binding_names
                    .len()
                    .min(node.children.len().saturating_sub(1));
                for (binding, child) in binding_names
                    .iter()
                    .zip(node.children.iter().take(init_count))
                {
                    self.compile_node(child, false);
                    let slot = self.bind_local(binding.clone());
                    self.push(Instruction::SetLocal(slot.clone()), child.form.meta.clone());
                    self.push(Instruction::Pop, child.form.meta.clone());
                    slots.push(slot);
                }
                let saved_target = self.recur_target.clone();
                if matches!(node.op, AstOp::Loop) {
                    self.recur_target = Some((slots, self.instructions.len()));
                }
                if let Some(body) = node.children.get(init_count) {
                    self.compile_node(body, tail);
                } else {
                    self.push(Instruction::Const(Value::Nil), node.form.meta.clone());
                }
                self.recur_target = saved_target;
                self.local_slots = saved_slots;
            }
            AstOp::If => {
                self.compile_node(&node.children[0], false);
                let branch_idx = self.instructions.len();
                self.push(Instruction::BranchNil(usize::MAX), node.form.meta.clone());
                self.compile_node(&node.children[1], tail);
                let jump_idx = self.instructions.len();
                self.push(Instruction::Jump(usize::MAX), node.form.meta.clone());
                let else_idx = self.instructions.len();
                self.compile_node(&node.children[2], tail);
                let end_idx = self.instructions.len();
                self.patch(branch_idx, Instruction::BranchNil(else_idx));
                self.patch(jump_idx, Instruction::Jump(end_idx));
            }
            AstOp::Do => {
                if node.children.is_empty() {
                    self.push(Instruction::Const(Value::Nil), node.form.meta.clone());
                }
                for (idx, child) in node.children.iter().enumerate() {
                    let is_last = idx + 1 == node.children.len();
                    self.compile_node(child, tail && is_last);
                    if !is_last {
                        self.push(Instruction::Pop, child.form.meta.clone());
                    }
                }
            }
            AstOp::Recur => {
                for child in &node.children {
                    self.compile_node(child, false);
                }
                if let Some((bindings, target)) = &self.recur_target {
                    self.push(
                        Instruction::RecurTo {
                            bindings: bindings.clone(),
                            target: *target,
                        },
                        node.form.meta.clone(),
                    );
                }
            }
            AstOp::Var => {
                if let Some(Value::Symbol(symbol)) = node.attrs.get("symbol") {
                    self.push(
                        Instruction::LookupVar(symbol.symbol.clone()),
                        node.form.meta.clone(),
                    );
                }
            }
            AstOp::Try => {
                let finally_idx = if node.attrs.contains_key("catch_binding") {
                    2
                } else {
                    1
                };
                let Some(finally_node) = node.children.get(finally_idx) else {
                    self.compile_protected(node);
                    return;
                };
                let meta = &node.form.meta;
                let result_slot = format!("\0try_result_{}", self.instructions.len());
                let cleanup_idx = self.instructions.len();
                self.push(Instruction::PushFinally(usize::MAX), meta.clone());
                self.compile_protected(node);
                self.push(Instruction::PopHandler, meta.clone());
                self.push(Instruction::SetLocal(result_slot.clone()), meta.clone());
                self.push(Instruction::Pop, meta.clone());
                self.push(Instruction::EnterFinally, meta.clone());
                let finally_start = self.instructions.len();
                self.compile_node(finally_node, false);
                self.push(Instruction::Pop, meta.clone());
                self.push(Instruction::EndFinally, meta.clone());
                self.push(Instruction::LookupLocal(result_slot), meta.clone());
                self.patch(cleanup_idx, Instruction::PushFinally(finally_start));
            }
            AstOp::Throw => {
                if let Some(child) = node.children.first() {
                    self.compile_node(child, false);
                } else {
                    self.push(Instruction::Const(Value::Nil), node.form.meta.clone());
                }
                self.push(Instruction::Throw, node.form.meta.clone());
            }
            AstOp::Invoke => {
                for child in &node.children {
                    self.compile_node(child, false);
                }
                let argc = node.children.len().saturating_sub(1);
                let instruction = if tail {
                    Instruction::TailCall(argc)
                } else {
                    Instruction::Call(argc)
                };
                self.push(instruction, node.form.meta.clone());
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackTraceFrame {
    pub ip: usize,
    pub span: ReaderMeta,
}

/// Largest number of frames recorded in a [`VmError`] stack trace.
const MAX_STACKTRACE_FRAMES: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VmErrorKind {
    /// Failure reported by the VM, a core function, or a host callback.
    Runtime,
    /// Value raised with `throw`.
    Thrown,
    /// Exceeded [`VmLimits`]; `catch` and `finally` do not run for it.
    ResourceLimit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VmError {
    pub kind: VmErrorKind,
    pub message: String,
    /// The value given to `throw`.
    pub thrown: Option<Box<Value>>,
    /// Source locations from the failing call outward, limited to the innermost 64 frames.
    pub stacktrace: Vec<StackTraceFrame>,
}

impl VmError {
    fn new(kind: VmErrorKind, message: impl Into<String>, thrown: Option<Box<Value>>) -> Self {
        Self {
            kind,
            message: message.into(),
            thrown,
            stacktrace: Vec::new(),
        }
    }

    pub fn runtime(message: impl Into<String>) -> Self {
        Self::new(VmErrorKind::Runtime, message, None)
    }

    pub fn thrown(value: Value) -> Self {
        let message = format!("uncaught throw: {value}");
        Self::new(VmErrorKind::Thrown, message, Some(Box::new(value)))
    }

    fn resource_limit(message: impl Into<String>) -> Self {
        Self::new(VmErrorKind::ResourceLimit, message, None)
    }

    /// Returns the value a `catch` clause binds: the thrown value, or `{:message "..."}` for a
    /// runtime failure.
    pub fn caught_value(&self) -> Value {
        self.thrown.as_deref().cloned().unwrap_or_else(|| {
            Value::map(vec![(
                Value::Keyword(Keyword::new(None, "message")),
                Value::String(self.message.clone()),
            )])
            .expect("a single-entry map has no duplicate keys")
        })
    }

    fn record_frame(&mut self, frame: &Frame<'_>) {
        if self.stacktrace.len() < MAX_STACKTRACE_FRAMES {
            let span = frame
                .code
                .program()
                .source_map
                .get(frame.ip)
                .cloned()
                .unwrap_or_else(|| ReaderMeta::new(1, 1, 1, 1, None));
            self.stacktrace.push(StackTraceFrame { ip: frame.ip, span });
        }
    }
}

impl From<ClorureError> for VmError {
    fn from(error: ClorureError) -> Self {
        match error {
            ClorureError::Vm(error) => *error,
            other => Self::runtime(other.to_string()),
        }
    }
}

impl std::fmt::Display for VmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)?;
        for (idx, frame) in self.stacktrace.iter().enumerate() {
            if idx == 0 {
                write!(f, " at {}", frame.span)?;
            } else {
                write!(f, ", called from {}", frame.span)?;
            }
        }
        Ok(())
    }
}

impl std::error::Error for VmError {}

/// Bounds on one evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VmLimits {
    /// Largest number of simultaneously active closure frames.
    pub max_call_depth: usize,
    /// Largest number of executed instructions, or `None` for no bound.
    pub fuel: Option<u64>,
}

impl Default for VmLimits {
    fn default() -> Self {
        Self {
            max_call_depth: 10_000,
            fuel: None,
        }
    }
}

/// Largest number of VM runs nested through native functions, each of which uses the Rust stack.
const MAX_NATIVE_REENTRY: usize = 64;

#[derive(Debug, Clone, Copy)]
struct Budget {
    fuel: Option<u64>,
    max_call_depth: usize,
    call_depth: usize,
    native_reentry: usize,
}

thread_local! {
    static BUDGET: Cell<Option<Budget>> = const { Cell::new(None) };
}

/// Applies [`VmLimits`] to every VM run on this thread until it is dropped.
///
/// A nested scope is bounded by both its own limits and what is left of the enclosing scope, and
/// the fuel it spends is charged to the enclosing scope.
pub(crate) struct BudgetScope {
    parent: Option<Budget>,
    initial_fuel: Option<u64>,
}

impl BudgetScope {
    pub(crate) fn enter(limits: VmLimits) -> Self {
        let parent = BUDGET.get();
        let fuel = match (limits.fuel, parent.and_then(|budget| budget.fuel)) {
            (Some(own), Some(outer)) => Some(own.min(outer)),
            (own, outer) => own.or(outer),
        };
        BUDGET.set(Some(Budget {
            fuel,
            max_call_depth: parent.map_or(limits.max_call_depth, |budget| {
                budget.max_call_depth.min(limits.max_call_depth)
            }),
            call_depth: parent.map_or(0, |budget| budget.call_depth),
            native_reentry: parent.map_or(0, |budget| budget.native_reentry),
        }));
        Self {
            parent,
            initial_fuel: fuel,
        }
    }
}

impl Drop for BudgetScope {
    fn drop(&mut self) {
        let remaining = BUDGET.get().and_then(|budget| budget.fuel);
        let spent = match (self.initial_fuel, remaining) {
            (Some(initial), Some(remaining)) => initial - remaining,
            _ => 0,
        };
        BUDGET.set(self.parent.map(|budget| Budget {
            fuel: budget.fuel.map(|fuel| fuel.saturating_sub(spent)),
            ..budget
        }));
    }
}

fn update_budget<T>(update: impl FnOnce(&mut Budget) -> T) -> T {
    let mut budget = BUDGET.get().expect("the VM runs inside a budget scope");
    let result = update(&mut budget);
    BUDGET.set(Some(budget));
    result
}

pub type SharedGlobals = Arc<Mutex<HashMap<Symbol, Value>>>;

/// Compiled function together with its captured locals and the globals it was created in.
pub struct Closure {
    globals: SharedGlobals,
    limits: VmLimits,
    self_name: Option<String>,
    methods: Arc<Vec<ClosureMethod>>,
    captured: HashMap<String, Value>,
}

impl Closure {
    pub(crate) fn globals(&self) -> &SharedGlobals {
        &self.globals
    }

    pub(crate) fn captured(&self) -> impl Iterator<Item = &Value> {
        self.captured.values()
    }

    pub(crate) fn call(self: &Arc<Self>, args: &[Value]) -> Result<Value, ClorureError> {
        let frame = self.frame(args.to_vec())?;
        Ok(execute(frame, self.limits)?)
    }

    fn value(self: Arc<Self>) -> Value {
        let arity = match self.methods.as_slice() {
            [method] if method.rest.is_none() => method.params.len(),
            _ => usize::MAX,
        };
        Value::Fn(FnValue {
            name: None,
            arity,
            body: FnBody::Closure(self),
            meta: None,
        })
    }

    fn frame<'a>(self: &Arc<Self>, mut args: Vec<Value>) -> Result<Frame<'a>, VmError> {
        let Some(index) = select_method(&self.methods, args.len()) else {
            return Err(VmError::runtime(format!(
                "no matching arity for {} argument(s)",
                args.len()
            )));
        };
        let method = &self.methods[index];
        let mut locals = self.captured.clone();
        if let Some(slot) = &self.self_name {
            locals.insert(slot.clone(), Arc::clone(self).value());
        }
        let rest_args = args.split_off(method.params.len());
        for (param, value) in method.params.iter().zip(args) {
            locals.insert(param.clone(), value);
        }
        if let Some(rest) = &method.rest {
            locals.insert(rest.clone(), Value::list(rest_args));
        }
        Ok(Frame::new(
            Code::Method(Arc::clone(self), index),
            Arc::clone(&self.globals),
            locals,
        ))
    }
}

#[derive(Clone)]
enum Code<'a> {
    Program(&'a BytecodeProgram),
    Method(Arc<Closure>, usize),
}

impl Code<'_> {
    fn program(&self) -> &BytecodeProgram {
        match self {
            Self::Program(program) => program,
            Self::Method(closure, index) => &closure.methods[*index].body,
        }
    }
}

#[derive(Clone, Copy)]
enum HandlerKind {
    Catch,
    Finally,
}

struct Handler {
    kind: HandlerKind,
    target: usize,
    stack_depth: usize,
    pending_depth: usize,
}

struct Frame<'a> {
    code: Code<'a>,
    globals: SharedGlobals,
    ip: usize,
    locals: HashMap<String, Value>,
    stack: Vec<Value>,
    handlers: Vec<Handler>,
    /// One entry per active `finally` body, holding the error to raise when the body ends.
    pending: Vec<Option<VmError>>,
}

enum Flow {
    Next,
    /// Calls a value that runs on the Rust stack. The interpreter loop performs the call, so that
    /// nested runs do not hold the stack frame of [`Frame::step`].
    Native(Value, Vec<Value>),
    Goto(usize),
    Call(Arc<Closure>, Vec<Value>),
    TailCall(Arc<Closure>, Vec<Value>),
    Return(Value),
}

struct Raised {
    error: VmError,
    /// Whether the stack trace already includes the raising frame.
    located: bool,
}

impl From<VmError> for Raised {
    fn from(error: VmError) -> Self {
        Self {
            error,
            located: false,
        }
    }
}

impl<'a> Frame<'a> {
    fn new(code: Code<'a>, globals: SharedGlobals, locals: HashMap<String, Value>) -> Self {
        Self {
            code,
            globals,
            ip: 0,
            locals,
            stack: Vec::new(),
            handlers: Vec::new(),
            pending: Vec::new(),
        }
    }

    fn pop(&mut self) -> Result<Value, VmError> {
        self.stack
            .pop()
            .ok_or_else(|| VmError::runtime("stack underflow"))
    }

    fn pop_many(&mut self, count: usize) -> Result<Vec<Value>, VmError> {
        let start = self
            .stack
            .len()
            .checked_sub(count)
            .ok_or_else(|| VmError::runtime("stack underflow"))?;
        Ok(self.stack.split_off(start))
    }

    fn push_handler(&mut self, kind: HandlerKind, target: usize) {
        self.handlers.push(Handler {
            kind,
            target,
            stack_depth: self.stack.len(),
            pending_depth: self.pending.len(),
        });
    }

    fn step(&mut self, instruction: &Instruction, limits: VmLimits) -> Result<Flow, Raised> {
        match instruction {
            Instruction::Const(value) => self.stack.push(value.clone()),
            Instruction::MakeVector(count) => {
                let items = self.pop_many(*count)?;
                self.stack.push(Value::vector(items));
            }
            Instruction::MakeMap(count) => {
                let mut items = self.pop_many(count.saturating_mul(2))?.into_iter();
                let mut entries = Vec::with_capacity(*count);
                while let (Some(key), Some(value)) = (items.next(), items.next()) {
                    entries.push((key, value));
                }
                self.stack.push(Value::map(entries).map_err(VmError::from)?);
            }
            Instruction::LookupVar(symbol) => {
                let value = self
                    .globals
                    .lock()
                    .expect("globals mutex should not be poisoned")
                    .get(symbol)
                    .cloned()
                    .ok_or_else(|| VmError::runtime(format!("unknown global '{symbol}'")))?;
                self.stack.push(value);
            }
            Instruction::LookupLocal(name) => {
                let value = self
                    .locals
                    .get(name)
                    .cloned()
                    .ok_or_else(|| VmError::runtime(format!("unknown local '{name}'")))?;
                self.stack.push(value);
            }
            Instruction::SetLocal(name) => {
                let value = self.pop()?;
                self.locals.insert(name.clone(), value.clone());
                self.stack.push(value);
            }
            Instruction::SetGlobal(symbol) => {
                let value = self.pop()?;
                // The replaced value is dropped after the lock is released.
                let _replaced = self
                    .globals
                    .lock()
                    .expect("globals mutex should not be poisoned")
                    .insert(symbol.clone(), value.clone());
                self.stack.push(value);
            }
            Instruction::Call(argc) | Instruction::TailCall(argc) => {
                let args = self.pop_many(*argc)?;
                let callee = self.pop()?;
                if let Value::Fn(function) | Value::Macro(function) = &callee
                    && let FnBody::Closure(closure) = &function.body
                {
                    let closure = Arc::clone(closure);
                    return Ok(match instruction {
                        Instruction::TailCall(_) => Flow::TailCall(closure, args),
                        _ => Flow::Call(closure, args),
                    });
                }
                return Ok(Flow::Native(callee, args));
            }
            Instruction::Jump(target) => return Ok(Flow::Goto(*target)),
            Instruction::BranchNil(target) => {
                if !self.pop()?.is_truthy() {
                    return Ok(Flow::Goto(*target));
                }
            }
            Instruction::MakeClosure {
                self_name,
                methods,
                captured,
            } => {
                let captured = captured
                    .iter()
                    .filter_map(|name| Some((name.clone(), self.locals.get(name)?.clone())))
                    .collect();
                let closure = Arc::new(Closure {
                    globals: Arc::clone(&self.globals),
                    limits,
                    self_name: self_name.clone(),
                    methods: Arc::clone(methods),
                    captured,
                });
                self.stack.push(closure.value());
            }
            Instruction::RecurTo { bindings, target } => {
                let values = self.pop_many(bindings.len())?;
                for (binding, value) in bindings.iter().zip(values) {
                    self.locals.insert(binding.clone(), value);
                }
                return Ok(Flow::Goto(*target));
            }
            Instruction::PushHandler(target) => self.push_handler(HandlerKind::Catch, *target),
            Instruction::PushFinally(target) => self.push_handler(HandlerKind::Finally, *target),
            Instruction::PopHandler => {
                let _ = self.handlers.pop();
            }
            Instruction::EnterFinally => self.pending.push(None),
            Instruction::EndFinally => {
                if let Some(error) = self.pending.pop().flatten() {
                    return Err(Raised {
                        error,
                        located: true,
                    });
                }
            }
            Instruction::Throw => {
                let value = self.pop()?;
                return Err(VmError::thrown(value).into());
            }
            Instruction::Pop => {
                self.pop()?;
            }
            Instruction::Return => {
                return Ok(Flow::Return(self.stack.pop().unwrap_or(Value::Nil)));
            }
        }
        Ok(Flow::Next)
    }

    /// Resumes at the innermost handler, or gives the error back when there is none.
    fn handle(&mut self, raised: Raised) -> Result<(), VmError> {
        let Raised { mut error, located } = raised;
        let handler = if error.kind == VmErrorKind::ResourceLimit {
            None
        } else {
            self.handlers.pop()
        };
        let Some(handler) = handler else {
            if !located {
                error.record_frame(self);
            }
            return Err(error);
        };
        self.stack.truncate(handler.stack_depth);
        self.pending.truncate(handler.pending_depth);
        match handler.kind {
            HandlerKind::Catch => self.stack.push(error.caught_value()),
            HandlerKind::Finally => {
                if !located {
                    error.record_frame(self);
                }
                self.pending.push(Some(error));
            }
        }
        self.ip = handler.target;
        Ok(())
    }
}

/// Runs a frame and the closures it calls on a heap-allocated frame stack.
fn execute(root: Frame<'_>, limits: VmLimits) -> Result<Value, VmError> {
    let _scope = BudgetScope::enter(limits);
    let (base_depth, max_call_depth) = update_budget(|budget| {
        budget.native_reentry += 1;
        if budget.native_reentry > MAX_NATIVE_REENTRY {
            return Err(VmError::resource_limit(format!(
                "maximum native call nesting ({MAX_NATIVE_REENTRY}) exceeded"
            )));
        }
        Ok((budget.call_depth, budget.max_call_depth))
    })?;
    let mut frames = vec![root];

    loop {
        let depth = base_depth + frames.len();
        let frame = frames.last_mut().expect("the root frame is active");
        let code = frame.code.clone();
        let charged = update_budget(|budget| {
            budget.call_depth = depth;
            if depth > max_call_depth {
                return Err(VmError::resource_limit(format!(
                    "maximum call depth ({max_call_depth}) exceeded"
                )));
            }
            match &mut budget.fuel {
                Some(0) => Err(VmError::resource_limit("execution fuel exhausted")),
                Some(fuel) => {
                    *fuel -= 1;
                    Ok(())
                }
                None => Ok(()),
            }
        });
        let flow = match charged {
            Ok(()) => match code.program().instructions.get(frame.ip) {
                Some(instruction) => frame.step(instruction, limits),
                None => Ok(Flow::Return(Value::Nil)),
            },
            Err(error) => Err(error.into()),
        };
        let raised = match flow {
            Ok(Flow::Next) => {
                frame.ip += 1;
                continue;
            }
            Ok(Flow::Goto(target)) => {
                frame.ip = target;
                continue;
            }
            Ok(Flow::Native(callee, args)) => match callee.invoke(&args) {
                Ok(value) => {
                    frame.stack.push(value);
                    frame.ip += 1;
                    continue;
                }
                Err(error) => VmError::from(error).into(),
            },
            Ok(Flow::Call(closure, args)) => match closure.frame(args) {
                Ok(callee) => {
                    frames.push(callee);
                    continue;
                }
                Err(error) => error.into(),
            },
            Ok(Flow::TailCall(closure, args)) => match closure.frame(args) {
                Ok(callee) => {
                    *frame = callee;
                    continue;
                }
                Err(error) => error.into(),
            },
            Ok(Flow::Return(value)) => {
                frames.pop();
                let Some(caller) = frames.last_mut() else {
                    return Ok(value);
                };
                caller.stack.push(value);
                caller.ip += 1;
                continue;
            }
            Err(raised) => raised,
        };

        let mut unhandled = raised;
        while let Err(error) = frames
            .last_mut()
            .expect("the raising frame is active")
            .handle(unhandled)
        {
            frames.pop();
            if frames.is_empty() {
                return Err(error);
            }
            unhandled = error.into();
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Vm {
    globals: SharedGlobals,
    limits: VmLimits,
}

impl Vm {
    pub fn with_globals(globals: HashMap<Symbol, Value>) -> Self {
        Self::with_shared_globals(Arc::new(Mutex::new(globals)))
    }

    pub fn with_shared_globals(globals: SharedGlobals) -> Self {
        Self {
            globals,
            limits: VmLimits::default(),
        }
    }

    pub fn with_limits(mut self, limits: VmLimits) -> Self {
        self.limits = limits;
        self
    }

    pub fn snapshot_globals(&self) -> HashMap<Symbol, Value> {
        self.globals
            .lock()
            .expect("globals mutex should not be poisoned")
            .clone()
    }

    pub fn run(&mut self, program: &BytecodeProgram) -> Result<Value, VmError> {
        self.run_with_locals(program, HashMap::new())
    }

    pub fn run_with_locals(
        &mut self,
        program: &BytecodeProgram,
        locals: HashMap<String, Value>,
    ) -> Result<Value, VmError> {
        let root = Frame::new(Code::Program(program), Arc::clone(&self.globals), locals);
        execute(root, self.limits)
    }
}

fn closure_methods(
    node: &AstNode,
    enclosing: &BytecodeCompiler,
    self_binding: Option<&(String, String)>,
) -> Vec<ClosureMethod> {
    let method_params = match node.attrs.get("methods") {
        Some(Value::Vector(vector)) => vector
            .items
            .iter()
            .filter_map(|method| match method {
                Value::Vector(params) => Some(
                    params
                        .items
                        .iter()
                        .filter_map(|value| match value {
                            Value::Symbol(symbol) => Some(symbol.symbol.name().to_string()),
                            _ => None,
                        })
                        .collect::<Vec<_>>(),
                ),
                _ => None,
            })
            .collect::<Vec<_>>(),
        _ => Vec::new(),
    };
    let method_rests = match node.attrs.get("rests") {
        Some(Value::Vector(vector)) => vector
            .items
            .iter()
            .map(|value| match value {
                Value::Symbol(symbol) => Some(symbol.symbol.name().to_string()),
                Value::Nil => None,
                _ => None,
            })
            .collect::<Vec<_>>(),
        _ => Vec::new(),
    };

    node.children
        .iter()
        .enumerate()
        .map(|(idx, body)| {
            let mut compiler = BytecodeCompiler {
                local_slots: enclosing.local_slots.clone(),
                next_slot: enclosing.next_slot,
                in_fn: true,
                ..BytecodeCompiler::default()
            };
            if let Some((name, slot)) = self_binding {
                compiler.local_slots.insert(name.clone(), slot.clone());
            }
            let params: Vec<_> = method_params
                .get(idx)
                .into_iter()
                .flatten()
                .map(|name| compiler.bind_local(name.clone()))
                .collect();
            let rest = method_rests
                .get(idx)
                .and_then(Option::as_ref)
                .map(|name| compiler.bind_local(name.clone()));
            let bindings = params.iter().chain(rest.iter()).cloned().collect();
            compiler.recur_target = Some((bindings, 0));
            ClosureMethod {
                params,
                rest,
                body: compiler.emit(body),
            }
        })
        .collect()
}

fn select_method(methods: &[ClosureMethod], argc: usize) -> Option<usize> {
    methods
        .iter()
        .position(|method| method.rest.is_none() && method.params.len() == argc)
        .or_else(|| {
            methods
                .iter()
                .position(|method| method.rest.is_some() && argc >= method.params.len())
        })
}
