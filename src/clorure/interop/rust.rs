use std::collections::HashMap;
use std::sync::Arc;

use crate::clorure::error::ClorureError;
use crate::clorure::forms::Symbol;
use crate::clorure::macro_support::host_interop_denied;
use crate::clorure::runtime::builtin::CallContext;
use crate::clorure::runtime::value::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Capability {
    FileIo,
    Clock,
    Process,
    Network,
}

impl std::fmt::Display for Capability {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::FileIo => "file-io",
            Self::Clock => "clock",
            Self::Process => "process",
            Self::Network => "network",
        })
    }
}

/// Host object that scripts reach through an opaque handle.
pub trait HostAdapter: Send + Sync {
    fn type_name(&self) -> &'static str;
    fn invoke_method(
        &self,
        method: &Symbol,
        args: &[Value],
        context: &CallContext,
    ) -> Result<Value, ClorureError>;
    /// Capabilities that a script needs before it may call any method of this adapter.
    fn capabilities(&self) -> Vec<Capability> {
        Vec::new()
    }
}

#[derive(Default)]
pub struct InteropRegistry {
    next_handle: u64,
    adapters: HashMap<u64, Arc<dyn HostAdapter>>,
}

impl InteropRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_adapter(&mut self, adapter: Arc<dyn HostAdapter>) -> Value {
        let handle = self.next_handle;
        self.next_handle += 1;
        self.adapters.insert(handle, adapter);
        Value::OpaqueHandle(handle)
    }

    /// Returns the adapter behind a handle after checking that the context grants every
    /// capability it needs.
    pub fn authorize(
        &self,
        handle: u64,
        context: &CallContext,
    ) -> Result<Arc<dyn HostAdapter>, ClorureError> {
        if host_interop_denied() {
            return Err(ClorureError::runtime(
                "host interop is not allowed during macro expansion",
            ));
        }
        let adapter = self
            .adapters
            .get(&handle)
            .ok_or_else(|| ClorureError::runtime("unknown host handle"))?;
        if let Some(missing) = adapter
            .capabilities()
            .into_iter()
            .find(|capability| !context.capabilities.contains(capability))
        {
            return Err(ClorureError::runtime(format!(
                "host adapter '{}' requires the '{missing}' capability",
                adapter.type_name()
            )));
        }
        Ok(Arc::clone(adapter))
    }

    pub fn invoke(
        &self,
        handle: u64,
        method: &Symbol,
        args: &[Value],
        context: &CallContext,
    ) -> Result<Value, ClorureError> {
        self.authorize(handle, context)?
            .invoke_method(method, args, context)
    }

    pub fn adapter_capabilities(&self, handle: u64) -> Option<Vec<Capability>> {
        self.adapters
            .get(&handle)
            .map(|adapter| adapter.capabilities())
    }
}
