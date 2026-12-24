use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::clorure::error::ClorureError;
use crate::clorure::forms::Symbol;
use crate::clorure::interop::rust::Capability;
use crate::clorure::runtime::value::{FnValue, Value};

pub type BuiltinFn =
    Arc<dyn Fn(&[Value], &CallContext) -> Result<Value, ClorureError> + Send + Sync>;

/// Execution context handed to core functions and host adapters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallContext {
    pub current_ns: Symbol,
    pub file: Option<String>,
    /// Capabilities the host granted to the running script.
    pub capabilities: HashSet<Capability>,
}

impl Default for CallContext {
    fn default() -> Self {
        Self {
            current_ns: Symbol::parse("user"),
            file: None,
            capabilities: HashSet::new(),
        }
    }
}

#[derive(Default)]
pub struct BuiltinRegistry {
    functions: HashMap<Symbol, BuiltinFn>,
}

impl BuiltinRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, symbol: Symbol, function: BuiltinFn) {
        self.functions.insert(symbol, function);
    }

    pub fn invoke(
        &self,
        symbol: &Symbol,
        args: &[Value],
        context: &CallContext,
    ) -> Result<Value, ClorureError> {
        let function = self
            .functions
            .get(symbol)
            .ok_or_else(|| ClorureError::runtime(format!("unknown builtin '{symbol}'")))?;
        function(args, context)
    }

    pub fn exported_values(&self) -> Vec<(Symbol, Value)> {
        let mut values = self
            .functions
            .iter()
            .map(|(symbol, function)| {
                let context = CallContext {
                    current_ns: Symbol::parse(symbol.namespace().unwrap_or("user")),
                    ..CallContext::default()
                };
                let function = Arc::clone(function);
                (
                    symbol.clone(),
                    Value::Fn(FnValue::native(
                        Some(symbol.clone()),
                        usize::MAX,
                        move |args| function(args, &context),
                    )),
                )
            })
            .collect::<Vec<_>>();
        values.sort_by_key(|(a, _)| a.to_string());
        values
    }
}
