use std::sync::Arc;

use clorure::forms::Symbol;
use clorure::interop::rust::{Capability, HostAdapter, InteropRegistry};
use clorure::runtime::builtin::{BuiltinRegistry, CallContext};
use clorure::runtime::value::Value;
use clorure::{AnalysisEnv, ClorureError, Session};

struct EchoAdapter;

impl HostAdapter for EchoAdapter {
    fn type_name(&self) -> &'static str {
        "EchoAdapter"
    }

    fn invoke_method(
        &self,
        method: &Symbol,
        args: &[Value],
        _context: &CallContext,
    ) -> Result<Value, ClorureError> {
        match method.to_string().as_str() {
            "echo" => Ok(Value::vector(args.to_vec())),
            _ => Err(ClorureError::runtime("unknown method")),
        }
    }

    fn capabilities(&self) -> Vec<Capability> {
        vec![Capability::Clock]
    }
}

#[test]
fn builtin_registry_invokes_registered_function() {
    let mut registry = BuiltinRegistry::new();
    registry.register(
        Symbol::parse("clorure.core/inc"),
        Arc::new(|args, _| match args {
            [Value::Int(value)] => Ok(Value::Int(value + 1)),
            _ => Err(ClorureError::runtime("inc expects one int")),
        }),
    );

    let value = registry
        .invoke(
            &Symbol::parse("clorure.core/inc"),
            &[Value::Int(41)],
            &CallContext::default(),
        )
        .unwrap();
    assert_eq!(value, Value::Int(42));
}

#[test]
fn interop_registry_requires_capabilities() {
    let mut registry = InteropRegistry::new();
    let handle = registry.register_adapter(Arc::new(EchoAdapter));
    let Value::OpaqueHandle(handle) = handle else {
        panic!("expected opaque handle");
    };

    let disabled = registry.invoke(
        handle,
        &Symbol::parse("echo"),
        &[Value::String("hello".to_string())],
        &CallContext::default(),
    );
    assert!(disabled.is_err());

    let enabled = registry
        .invoke(
            handle,
            &Symbol::parse("echo"),
            &[Value::String("hello".to_string())],
            &CallContext {
                capabilities: [Capability::Clock].into(),
                ..CallContext::default()
            },
        )
        .unwrap();
    assert_eq!(
        enabled,
        Value::vector(vec![Value::String("hello".to_string())])
    );
    assert_eq!(
        registry.adapter_capabilities(handle),
        Some(vec![Capability::Clock])
    );
}

#[test]
fn scripts_call_host_adapters_only_with_granted_capabilities() {
    let mut session = Session::default();
    session.bind_host_adapter(Symbol::parse("user/clock"), Arc::new(EchoAdapter));
    let call = "(clorure.host/invoke clock 'echo 1 :a)";
    let eval = |session: &mut Session, source: &str| {
        session
            .eval_str(source, AnalysisEnv::default())
            .map(|outcome| outcome.return_value.unwrap().to_string())
            .map_err(|error| error.to_string())
    };

    session.grant_capability(Capability::Network);
    let denied = eval(&mut session, call).unwrap_err();
    assert!(
        denied.contains("'EchoAdapter' requires the 'clock' capability"),
        "{denied}"
    );

    session.grant_capability(Capability::Clock);
    assert_eq!(eval(&mut session, call).as_deref(), Ok("[1 :a]"));

    let during_expansion = eval(
        &mut session,
        "(defmacro leak [] (clorure.host/invoke clock 'echo 1)) (leak)",
    )
    .unwrap_err();
    assert!(
        during_expansion.contains("not allowed during macro expansion"),
        "{during_expansion}"
    );

    session.revoke_capability(Capability::Clock);
    assert!(eval(&mut session, call).is_err());
}
