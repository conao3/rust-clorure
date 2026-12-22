use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use crate::clorure::ast::{AstNode, AstOp};
use crate::clorure::forms::{ReaderMeta, Symbol};
use crate::clorure::runtime::value::{FnValue, NativeFn, Value};

type WeakNativeFn = Weak<dyn Fn(&[Value]) -> Result<Value, String> + Send + Sync>;
type SelfFnCell = Arc<OnceLock<WeakNativeFn>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosureMethod {
    pub params: Vec<String>,
    pub rest: Option<String>,
    pub body: Box<BytecodeProgram>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Instruction {
    Const(Value),
    Dup,
    LookupVar(Symbol),
    LookupLocal(String),
    SetLocal(String),
    SetGlobal(Symbol),
    Call(usize),
    TailCall(usize),
    Jump(usize),
    BranchNil(usize),
    MakeClosure {
        self_name: Option<String>,
        params: Vec<String>,
        rest: Option<String>,
        body: Box<BytecodeProgram>,
        captured: Vec<String>,
    },
    MakeMultiClosure {
        self_name: Option<String>,
        methods: Vec<ClosureMethod>,
        captured: Vec<String>,
    },
    InvokeRecur(Vec<String>),
    RecurTo {
        bindings: Vec<String>,
        target: usize,
    },
    PushHandler(usize),
    PopHandler,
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
}

impl BytecodeCompiler {
    fn emit(mut self, node: &AstNode) -> BytecodeProgram {
        self.compile_node(node);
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

    fn compile_catch(
        &mut self,
        binding: &Symbol,
        body: &AstNode,
        meta: &ReaderMeta,
        protect: bool,
    ) -> Option<usize> {
        let name = binding.name().to_string();
        let old_slot = self.local_slots.get(&name).cloned();
        let slot = self.bind_local(name.clone());
        self.push(Instruction::SetLocal(slot), meta.clone());
        self.push(Instruction::Pop, meta.clone());
        let handler_idx = protect.then(|| {
            let idx = self.instructions.len();
            self.push(Instruction::PushHandler(usize::MAX), meta.clone());
            idx
        });
        self.compile_node(body);
        if let Some(old_slot) = old_slot {
            self.local_slots.insert(name, old_slot);
        } else {
            self.local_slots.remove(&name);
        }
        handler_idx
    }

    fn push(&mut self, instruction: Instruction, meta: ReaderMeta) {
        self.instructions.push(instruction);
        self.source_map.push(meta);
    }

    fn patch(&mut self, index: usize, instruction: Instruction) {
        self.instructions[index] = instruction;
    }

    fn compile_node(&mut self, node: &AstNode) {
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
                    self.compile_node(child);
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
                if methods.len() <= 1 {
                    let method = methods.into_iter().next().unwrap_or_else(|| ClosureMethod {
                        params: Vec::new(),
                        rest: None,
                        body: Box::new(emit(&node.children.first().cloned().unwrap_or_else(
                            || {
                                AstNode::new(AstOp::Constant, node.env.clone(), node.form.clone())
                                    .with_attr("value", Value::Nil)
                            },
                        ))),
                    });
                    self.push(
                        Instruction::MakeClosure {
                            self_name: self_slot,
                            params: method.params,
                            rest: method.rest,
                            body: method.body,
                            captured: captures,
                        },
                        node.form.meta.clone(),
                    );
                } else {
                    self.push(
                        Instruction::MakeMultiClosure {
                            self_name: self_slot,
                            methods,
                            captured: captures,
                        },
                        node.form.meta.clone(),
                    );
                }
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
                    self.compile_node(child);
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
                    self.compile_node(body);
                } else {
                    self.push(Instruction::Const(Value::Nil), node.form.meta.clone());
                }
                self.recur_target = saved_target;
                self.local_slots = saved_slots;
            }
            AstOp::If => {
                self.compile_node(&node.children[0]);
                let branch_idx = self.instructions.len();
                self.push(Instruction::BranchNil(usize::MAX), node.form.meta.clone());
                self.compile_node(&node.children[1]);
                let jump_idx = self.instructions.len();
                self.push(Instruction::Jump(usize::MAX), node.form.meta.clone());
                let else_idx = self.instructions.len();
                self.compile_node(&node.children[2]);
                let end_idx = self.instructions.len();
                self.patch(branch_idx, Instruction::BranchNil(else_idx));
                self.patch(jump_idx, Instruction::Jump(end_idx));
            }
            AstOp::Do => {
                if node.children.is_empty() {
                    self.push(Instruction::Const(Value::Nil), node.form.meta.clone());
                }
                for (idx, child) in node.children.iter().enumerate() {
                    self.compile_node(child);
                    if idx + 1 != node.children.len() {
                        self.push(Instruction::Pop, child.form.meta.clone());
                    }
                }
            }
            AstOp::Recur => {
                for child in &node.children {
                    self.compile_node(child);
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
                let has_catch = node.attrs.contains_key("catch_binding");
                let has_finally = node.children.len() > if has_catch { 2 } else { 1 };
                if !has_finally && has_catch {
                    let binding = match node.attrs.get("catch_binding") {
                        Some(Value::Symbol(binding)) => binding,
                        _ => unreachable!(),
                    };
                    let handler_idx = self.instructions.len();
                    self.push(Instruction::PushHandler(usize::MAX), node.form.meta.clone());
                    self.compile_node(&node.children[0]);
                    self.push(Instruction::PopHandler, node.form.meta.clone());
                    let jump_idx = self.instructions.len();
                    self.push(Instruction::Jump(usize::MAX), node.form.meta.clone());
                    let catch_start = self.instructions.len();
                    self.compile_catch(&binding.symbol, &node.children[1], &node.form.meta, false);
                    let end_idx = self.instructions.len();
                    self.patch(handler_idx, Instruction::PushHandler(catch_start));
                    self.patch(jump_idx, Instruction::Jump(end_idx));
                } else if !has_finally {
                    self.compile_node(&node.children[0]);
                } else {
                    let result_slot = format!("\0try_result_{}", self.instructions.len());
                    let error_slot = format!("\0try_error_{}", self.instructions.len());
                    let finally_idx = if has_catch { 2 } else { 1 };
                    let finally_node = &node.children[finally_idx];
                    let handler_idx = self.instructions.len();
                    self.push(Instruction::PushHandler(usize::MAX), node.form.meta.clone());
                    self.compile_node(&node.children[0]);
                    self.push(Instruction::PopHandler, node.form.meta.clone());
                    self.push(
                        Instruction::SetLocal(result_slot.clone()),
                        node.form.meta.clone(),
                    );
                    self.push(Instruction::Pop, node.form.meta.clone());
                    self.compile_node(finally_node);
                    self.push(Instruction::Pop, node.form.meta.clone());
                    self.push(
                        Instruction::LookupLocal(result_slot.clone()),
                        node.form.meta.clone(),
                    );
                    let end_jump_idx = self.instructions.len();
                    self.push(Instruction::Jump(usize::MAX), node.form.meta.clone());

                    let catch_start = self.instructions.len();
                    if has_catch {
                        let binding = match node.attrs.get("catch_binding") {
                            Some(Value::Symbol(binding)) => binding,
                            _ => unreachable!(),
                        };
                        let catch_throw_idx = self
                            .compile_catch(
                                &binding.symbol,
                                &node.children[1],
                                &node.form.meta,
                                true,
                            )
                            .expect("protected catch has a handler");
                        self.push(Instruction::PopHandler, node.form.meta.clone());
                        self.push(
                            Instruction::SetLocal(result_slot.clone()),
                            node.form.meta.clone(),
                        );
                        self.push(Instruction::Pop, node.form.meta.clone());
                        self.compile_node(finally_node);
                        self.push(Instruction::Pop, node.form.meta.clone());
                        self.push(
                            Instruction::LookupLocal(result_slot.clone()),
                            node.form.meta.clone(),
                        );
                        let catch_end_jump_idx = self.instructions.len();
                        self.push(Instruction::Jump(usize::MAX), node.form.meta.clone());

                        let finally_rethrow_start = self.instructions.len();
                        self.push(
                            Instruction::SetLocal(error_slot.clone()),
                            node.form.meta.clone(),
                        );
                        self.push(Instruction::Pop, node.form.meta.clone());
                        self.compile_node(finally_node);
                        self.push(Instruction::Pop, node.form.meta.clone());
                        self.push(
                            Instruction::LookupLocal(error_slot.clone()),
                            node.form.meta.clone(),
                        );
                        self.push(Instruction::Throw, node.form.meta.clone());
                        let end_idx = self.instructions.len();

                        self.patch(handler_idx, Instruction::PushHandler(catch_start));
                        self.patch(
                            catch_throw_idx,
                            Instruction::PushHandler(finally_rethrow_start),
                        );
                        self.patch(end_jump_idx, Instruction::Jump(end_idx));
                        self.patch(catch_end_jump_idx, Instruction::Jump(end_idx));
                    } else {
                        self.push(
                            Instruction::SetLocal(error_slot.clone()),
                            node.form.meta.clone(),
                        );
                        self.push(Instruction::Pop, node.form.meta.clone());
                        self.compile_node(finally_node);
                        self.push(Instruction::Pop, node.form.meta.clone());
                        self.push(
                            Instruction::LookupLocal(error_slot.clone()),
                            node.form.meta.clone(),
                        );
                        self.push(Instruction::Throw, node.form.meta.clone());
                        let end_idx = self.instructions.len();
                        self.patch(handler_idx, Instruction::PushHandler(catch_start));
                        self.patch(end_jump_idx, Instruction::Jump(end_idx));
                    }
                }
            }
            AstOp::Throw => {
                if let Some(child) = node.children.first() {
                    self.compile_node(child);
                } else {
                    self.push(Instruction::Const(Value::Nil), node.form.meta.clone());
                }
                self.push(Instruction::Throw, node.form.meta.clone());
            }
            AstOp::Invoke => {
                for child in &node.children {
                    self.compile_node(child);
                }
                let argc = node.children.len().saturating_sub(1);
                self.push(Instruction::Call(argc), node.form.meta.clone());
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackTraceFrame {
    pub ip: usize,
    pub span: ReaderMeta,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VmError {
    pub message: String,
    pub stacktrace: Vec<StackTraceFrame>,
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

thread_local! {
    static PENDING_VM_ERROR: std::cell::RefCell<Option<VmError>> = const { std::cell::RefCell::new(None) };
}

fn record_nested_vm_error(error: VmError) -> String {
    let formatted = error.to_string();
    PENDING_VM_ERROR.with(|cell| {
        *cell.borrow_mut() = Some(error);
    });
    formatted
}

pub type SharedGlobals = Arc<Mutex<HashMap<Symbol, Value>>>;

#[derive(Debug, Clone, Default)]
pub struct Vm {
    globals: SharedGlobals,
    pub debug_mode: bool,
}

impl Vm {
    pub fn with_globals(globals: HashMap<Symbol, Value>) -> Self {
        Self {
            globals: Arc::new(Mutex::new(globals)),
            debug_mode: false,
        }
    }

    pub fn with_shared_globals(globals: SharedGlobals) -> Self {
        Self {
            globals,
            debug_mode: false,
        }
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
        mut locals: HashMap<String, Value>,
    ) -> Result<Value, VmError> {
        let mut stack = Vec::new();
        let mut ip = 0usize;
        let mut handlers = Vec::new();

        loop {
            let Some(instruction) = program.instructions.get(ip).cloned() else {
                return Ok(Value::Nil);
            };
            if self.debug_mode {
                let _ = &instruction;
            }
            match instruction {
                Instruction::Const(value) => stack.push(value),
                Instruction::Dup => {
                    let value = stack
                        .last()
                        .cloned()
                        .ok_or_else(|| self.error(program, ip, "stack underflow".to_string()))?;
                    stack.push(value);
                }
                Instruction::LookupVar(symbol) => {
                    let value = self
                        .globals
                        .lock()
                        .expect("globals mutex should not be poisoned")
                        .get(&symbol)
                        .cloned()
                        .ok_or_else(|| {
                            self.error(program, ip, format!("unknown global '{symbol}'"))
                        })?;
                    stack.push(value);
                }
                Instruction::LookupLocal(name) => {
                    let value = locals.get(&name).cloned().ok_or_else(|| {
                        self.error(program, ip, format!("unknown local '{name}'"))
                    })?;
                    stack.push(value);
                }
                Instruction::SetLocal(name) => {
                    let value = stack
                        .pop()
                        .ok_or_else(|| self.error(program, ip, "stack underflow".to_string()))?;
                    locals.insert(name, value.clone());
                    stack.push(value);
                }
                Instruction::SetGlobal(symbol) => {
                    let value = stack
                        .pop()
                        .ok_or_else(|| self.error(program, ip, "stack underflow".to_string()))?;
                    self.globals
                        .lock()
                        .expect("globals mutex should not be poisoned")
                        .insert(symbol, value.clone());
                    stack.push(value);
                }
                Instruction::Call(argc) | Instruction::TailCall(argc) => {
                    if argc >= stack.len() {
                        return Err(self.error(
                            program,
                            ip,
                            "call requires a callee and arguments".to_string(),
                        ));
                    }
                    let args = stack.split_off(stack.len() - argc);
                    let callee = stack.pop().expect("callee checked before splitting args");
                    PENDING_VM_ERROR.with(|cell| {
                        let _ = cell.borrow_mut().take();
                    });
                    let result = match callee {
                        Value::Fn(function) | Value::Macro(function) => {
                            match (function.func)(&args) {
                                Ok(value) => {
                                    PENDING_VM_ERROR.with(|cell| {
                                        let _ = cell.borrow_mut().take();
                                    });
                                    value
                                }
                                Err(message) => {
                                    return Err(self.call_error(program, ip, message));
                                }
                            }
                        }
                        other => {
                            return Err(self.error(
                                program,
                                ip,
                                format!("cannot call non-function value '{other:?}'"),
                            ));
                        }
                    };
                    stack.push(result);
                }
                Instruction::Jump(target) => {
                    ip = target;
                    continue;
                }
                Instruction::BranchNil(target) => {
                    let value = stack
                        .pop()
                        .ok_or_else(|| self.error(program, ip, "stack underflow".to_string()))?;
                    if matches!(value, Value::Nil | Value::Bool(false)) {
                        ip = target;
                        continue;
                    }
                }
                Instruction::MakeClosure {
                    self_name,
                    params,
                    rest,
                    body,
                    captured,
                } => {
                    let mut captured_locals = HashMap::new();
                    for name in captured {
                        if let Some(value) = locals.get(&name).cloned() {
                            captured_locals.insert(name, value);
                        }
                    }
                    let body = (*body).clone();
                    let shared_globals = Arc::clone(&self.globals);
                    let arity = if rest.is_some() {
                        usize::MAX
                    } else {
                        params.len()
                    };
                    let self_ref: SelfFnCell = Arc::new(OnceLock::new());
                    let self_ref_inner = Arc::clone(&self_ref);
                    let func: NativeFn = Arc::new(move |args: &[Value]| {
                        if rest.is_none() && args.len() != params.len() {
                            return Err(format!(
                                "no matching arity for {} argument(s)",
                                args.len()
                            ));
                        }
                        if rest.is_some() && args.len() < params.len() {
                            return Err(format!(
                                "no matching arity for {} argument(s)",
                                args.len()
                            ));
                        }
                        let mut vm = Vm::with_shared_globals(Arc::clone(&shared_globals));
                        let mut frame = captured_locals.clone();
                        if let Some(slot) = &self_name
                            && let Some(strong) = self_ref_inner.get().and_then(|w| w.upgrade())
                        {
                            frame.insert(
                                slot.clone(),
                                Value::Fn(FnValue {
                                    name: None,
                                    arity,
                                    func: strong,
                                    meta: None,
                                }),
                            );
                        }
                        for (param, value) in params.iter().zip(args.iter()) {
                            frame.insert(param.clone(), value.clone());
                        }
                        if let Some(rest) = &rest {
                            frame.insert(rest.clone(), Value::list(args[params.len()..].to_vec()));
                        }
                        vm.run_with_locals(&body, frame)
                            .map_err(record_nested_vm_error)
                    });
                    let _ = self_ref.set(Arc::downgrade(&func));
                    let closure = FnValue {
                        name: None,
                        arity,
                        func,
                        meta: None,
                    };
                    stack.push(Value::Fn(closure));
                }
                Instruction::MakeMultiClosure {
                    self_name,
                    methods,
                    captured,
                } => {
                    let mut captured_locals = HashMap::new();
                    for name in captured {
                        if let Some(value) = locals.get(&name).cloned() {
                            captured_locals.insert(name, value);
                        }
                    }
                    let shared_globals = Arc::clone(&self.globals);
                    let self_ref: SelfFnCell = Arc::new(OnceLock::new());
                    let self_ref_inner = Arc::clone(&self_ref);
                    let func: NativeFn = Arc::new(move |args: &[Value]| {
                        let Some(method) = select_method(&methods, args.len()) else {
                            return Err(format!(
                                "no matching arity for {} argument(s)",
                                args.len()
                            ));
                        };
                        let mut vm = Vm::with_shared_globals(Arc::clone(&shared_globals));
                        let mut frame = captured_locals.clone();
                        if let Some(slot) = &self_name
                            && let Some(strong) = self_ref_inner.get().and_then(|w| w.upgrade())
                        {
                            frame.insert(
                                slot.clone(),
                                Value::Fn(FnValue {
                                    name: None,
                                    arity: usize::MAX,
                                    func: strong,
                                    meta: None,
                                }),
                            );
                        }
                        for (param, value) in method.params.iter().zip(args.iter()) {
                            frame.insert(param.clone(), value.clone());
                        }
                        if let Some(rest) = &method.rest {
                            frame.insert(
                                rest.clone(),
                                Value::list(args[method.params.len()..].to_vec()),
                            );
                        }
                        vm.run_with_locals(&method.body, frame)
                            .map_err(record_nested_vm_error)
                    });
                    let _ = self_ref.set(Arc::downgrade(&func));
                    let closure = FnValue {
                        name: None,
                        arity: usize::MAX,
                        func,
                        meta: None,
                    };
                    stack.push(Value::Fn(closure));
                }
                instruction @ (Instruction::InvokeRecur(_) | Instruction::RecurTo { .. }) => {
                    let (bindings, target) = match instruction {
                        Instruction::InvokeRecur(bindings) => (bindings, 0),
                        Instruction::RecurTo { bindings, target } => (bindings, target),
                        _ => unreachable!(),
                    };
                    let first_arg = stack.len().checked_sub(bindings.len()).ok_or_else(|| {
                        self.error(
                            program,
                            ip,
                            "recur arguments are missing from the stack".to_string(),
                        )
                    })?;
                    for (binding, value) in bindings.into_iter().zip(stack.drain(first_arg..)) {
                        locals.insert(binding, value);
                    }
                    ip = target;
                    continue;
                }
                Instruction::PushHandler(target) => handlers.push((target, stack.len())),
                Instruction::PopHandler => {
                    let _ = handlers.pop();
                }
                Instruction::Throw => {
                    let value = stack
                        .pop()
                        .ok_or_else(|| self.error(program, ip, "stack underflow".to_string()))?;
                    if let Some((target, stack_depth)) = handlers.pop() {
                        stack.truncate(stack_depth);
                        stack.push(value);
                        ip = target;
                        continue;
                    }
                    return Err(self.error(program, ip, format!("uncaught throw: {value:?}")));
                }
                Instruction::Pop => {
                    let _ = stack.pop();
                }
                Instruction::Return => return Ok(stack.pop().unwrap_or(Value::Nil)),
            }
            ip += 1;
        }
    }

    fn error(&self, program: &BytecodeProgram, ip: usize, message: String) -> VmError {
        let span = program
            .source_map
            .get(ip)
            .cloned()
            .unwrap_or_else(|| ReaderMeta::new(1, 1, 1, 1, None));
        VmError {
            message,
            stacktrace: vec![StackTraceFrame { ip, span }],
        }
    }

    fn call_error(&self, program: &BytecodeProgram, ip: usize, message: String) -> VmError {
        let span = program
            .source_map
            .get(ip)
            .cloned()
            .unwrap_or_else(|| ReaderMeta::new(1, 1, 1, 1, None));
        if let Some(mut inner) = PENDING_VM_ERROR.with(|cell| cell.borrow_mut().take())
            && inner.to_string() == message
        {
            inner.stacktrace.push(StackTraceFrame { ip, span });
            return inner;
        }
        VmError {
            message,
            stacktrace: vec![StackTraceFrame { ip, span }],
        }
    }

    pub fn step(&mut self, program: &BytecodeProgram) -> Vec<Instruction> {
        let mut seen = HashSet::new();
        let mut trace = Vec::new();
        for instruction in &program.instructions {
            if seen.insert(trace.len()) {
                trace.push(instruction.clone());
            }
        }
        trace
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
                body: Box::new(compiler.emit(body)),
            }
        })
        .collect()
}

fn select_method(methods: &[ClosureMethod], argc: usize) -> Option<&ClosureMethod> {
    methods
        .iter()
        .find(|method| method.rest.is_none() && method.params.len() == argc)
        .or_else(|| {
            methods
                .iter()
                .find(|method| method.rest.is_some() && argc >= method.params.len())
        })
}
