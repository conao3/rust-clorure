use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, Weak};

use clorure::ClorureError;
use clorure::backend::bytecode::{BytecodeProgram, SharedGlobals};
use clorure::env::AnalysisEnv;
use clorure::forms::Symbol;
use clorure::runtime::value::{FnValue, Value};
use clorure::session::{Evaluator, FileSystemLoader, Loader, Session, VmEvaluator};

fn eval(session: &mut Session, source: &str) -> Value {
    session
        .eval_str(source, AnalysisEnv::default())
        .unwrap()
        .return_value
        .unwrap()
}

#[test]
fn and_returns_the_first_falsey_operand_once() {
    let mut session = Session::default();
    let calls = Arc::new(Mutex::new(0));
    let counter = Arc::clone(&calls);
    let tick = FnValue::native(None, 1, move |args| {
        *counter.lock().unwrap() += 1;
        Ok(args[0].clone())
    });
    session.bind_global(Symbol::parse("user/tick"), Value::Fn(tick));

    for (source, expected) in [
        ("(and)", Value::Bool(true)),
        ("(and nil)", Value::Nil),
        ("(and nil 1)", Value::Nil),
        ("(and 1 nil)", Value::Nil),
        ("(and 1 nil 2 3)", Value::Nil),
        ("(and false (throw 2))", Value::Bool(false)),
        ("(and 1 false (throw 2) (throw 3))", Value::Bool(false)),
        ("(and 1 2 3)", Value::Int(3)),
        (
            "(loop [n 3] (and 1 2 (if (zero? n) n (recur (dec n)))))",
            Value::Int(0),
        ),
    ] {
        assert_eq!(eval(&mut session, source), expected, "{source}");
    }
    let source = "(and (tick 1) (tick nil) (tick 2))";
    assert_eq!(eval(&mut session, source), Value::Nil);
    assert_eq!(*calls.lock().unwrap(), 2);

    let many = format!("(and {} 7)", "1 ".repeat(100));
    assert_eq!(eval(&mut session, &many), Value::Int(7));
}

#[test]
fn first_of_a_map_is_its_first_entry() {
    let mut session = Session::default();
    let entry = Value::vector(vec![Value::Int(2), Value::Int(3)]);
    assert_eq!(eval(&mut session, "(first {2 3 0 1})"), entry);
    assert_eq!(eval(&mut session, "(first {})"), Value::Nil);
}

#[test]
fn definitions_that_do_not_run_leave_globals_alone() {
    let mut session = Session::default();
    let global = |session: &Session, name| session.global(&Symbol::parse(name));

    assert_eq!(eval(&mut session, "(if false (def x 1) 7)"), Value::Int(7));
    assert_eq!(global(&session, "user/x"), None);
    eval(&mut session, "(def y (if false (def z 1) 2))");
    assert_eq!(global(&session, "user/y"), Some(Value::Int(2)));
    assert_eq!(global(&session, "user/z"), None);
    eval(&mut session, "(if false (def y 9) 7)");
    assert_eq!(global(&session, "user/y"), Some(Value::Int(2)));
    eval(&mut session, "(if true (def x 3) 7)");
    assert_eq!(global(&session, "user/x"), Some(Value::Int(3)));
}

#[test]
fn evaluator_may_return_a_definition_without_storing_it() {
    struct Constant;
    impl Evaluator for Constant {
        fn eval(&self, _: &SharedGlobals, _: &BytecodeProgram) -> Result<Value, ClorureError> {
            Ok(Value::Int(5))
        }
    }
    let loader = Arc::new(FileSystemLoader::with_roots(Vec::new()));
    let mut session = Session::new(loader, Arc::new(Constant));
    eval(&mut session, "(def x 1)");
    assert_eq!(
        session.global(&Symbol::parse("user/x")),
        Some(Value::Int(5))
    );
}

#[test]
fn var_resolves_globals_in_the_current_namespace() {
    let mut session = Session::default();
    assert_eq!(eval(&mut session, "(def x 42) (var x)"), Value::Int(42));
    assert_eq!(eval(&mut session, "(let [x 1] (var x))"), Value::Int(42));
    assert_eq!(eval(&mut session, "(var user/x)"), Value::Int(42));
}

#[test]
fn a_macro_with_a_placeholder_name_does_not_capture_calls() {
    let mut session = Session::default();
    eval(&mut session, "(defmacro __missing__/macro [& xs] 42)");
    assert_eq!(eval(&mut session, "(+ 1 2)"), Value::Int(3));
}

/// Serves `a`, which requires `b`, and counts the loads of each namespace.
struct MapLoader {
    sources: Mutex<HashMap<String, String>>,
    loads: Mutex<Vec<String>>,
}

impl Loader for MapLoader {
    fn load_file(&self, _: &Path) -> Result<String, ClorureError> {
        Err(ClorureError::runtime("unsupported"))
    }

    fn load_ns(&self, ns: &Symbol) -> Result<String, ClorureError> {
        if let Some(source) = clorure::core::embedded_namespace_source(ns) {
            return Ok(source.to_string());
        }
        self.loads.lock().unwrap().push(ns.to_string());
        let sources = self.sources.lock().unwrap();
        Ok(sources[&ns.to_string()].clone())
    }
}

#[test]
fn a_required_namespace_that_failed_to_load_is_loaded_again() {
    let source = |name: &str, text: &str| (name.to_string(), text.to_string());
    let loader = Arc::new(MapLoader {
        sources: Mutex::new(HashMap::from([
            source("a", "(ns a (:require [b :as b])) 17"),
            source("b", "(ns b) (throw 99)"),
        ])),
        loads: Mutex::default(),
    });
    let mut session = Session::new(loader.clone(), Arc::new(VmEvaluator::default()));
    let a = Symbol::parse("a");
    for _ in 0..2 {
        let error = session.load_ns(&a, AnalysisEnv::default()).unwrap_err();
        assert!(error.to_string().contains("uncaught throw: 99"), "{error}");
        assert!(session.source_cache().contains_key("b"));
    }
    let fixed = source("b", "(ns b) 1");
    loader.sources.lock().unwrap().extend([fixed]);
    for _ in 0..2 {
        let outcome = session.load_ns(&a, AnalysisEnv::default()).unwrap();
        assert_eq!(outcome.return_value, Some(Value::Int(17)));
    }
    let expected = ["a", "b", "a", "b", "a", "b", "a"];
    assert_eq!(*loader.loads.lock().unwrap(), expected);
}

/// Runs programs on the VM and keeps a weak handle to the globals.
#[derive(Default)]
struct WatchingEvaluator {
    vm: VmEvaluator,
    globals: Mutex<Weak<Mutex<HashMap<Symbol, Value>>>>,
}

impl WatchingEvaluator {
    fn session(self: &Arc<Self>) -> Session {
        let loader = Arc::new(FileSystemLoader::with_roots(Vec::new()));
        Session::new(loader, Arc::clone(self) as Arc<dyn Evaluator>)
    }

    fn live_owners(&self) -> usize {
        self.globals.lock().unwrap().strong_count()
    }
}

impl Evaluator for WatchingEvaluator {
    fn eval(
        &self,
        globals: &SharedGlobals,
        program: &BytecodeProgram,
    ) -> Result<Value, ClorureError> {
        *self.globals.lock().unwrap() = Arc::downgrade(globals);
        self.vm.eval(globals, program)
    }
}

const CYCLIC_DEFINITIONS: &str = "
    (defn twice [x] (* 2 x))
    (def nested {:fns [twice (fn [x] (twice x))]})
    (def capturing (let [f twice] (fn [x] (f x))))
    (defmacro same [x] x)
    (defprotocol Show (show [this]))
    (extend-type Int Show (show [this] (twice this)))
    (def held show)";

#[test]
fn dropping_a_session_frees_its_globals() {
    let evaluator = Arc::new(WatchingEvaluator::default());
    let mut session = evaluator.session();
    eval(&mut session, CYCLIC_DEFINITIONS);
    // Redefinition replaces the dispatch functions.
    eval(&mut session, CYCLIC_DEFINITIONS);
    let result = eval(&mut session, "(show 21)");
    assert!(evaluator.live_owners() > 0);
    drop(session);
    assert_eq!(result, Value::Int(42));
    assert_eq!(evaluator.live_owners(), 0);
}

/// Picks the function out of an escaped value.
type Extract = fn(&Value) -> Value;

#[test]
fn values_that_outlive_the_session_keep_working() {
    let escapes: [(&str, Extract); 5] = [
        ("twice", Value::clone),
        ("(fn [x] (twice x))", Value::clone),
        ("nested", |value| match value {
            Value::Map(map) => map.entries()[0].1.get(&Value::Int(0)).unwrap(),
            other => panic!("expected a map, got {other}"),
        }),
        ("(with-meta [] {:f twice})", |value| {
            value.meta().unwrap().values().next().unwrap().clone()
        }),
        ("show", Value::clone),
    ];
    for (source, function) in escapes {
        let evaluator = Arc::new(WatchingEvaluator::default());
        let mut session = evaluator.session();
        eval(&mut session, CYCLIC_DEFINITIONS);
        let escaped = eval(&mut session, source);
        drop(session);
        let result = function(&escaped).invoke(&[Value::Int(4)]);
        assert_eq!(result, Ok(Value::Int(8)), "{source}");
    }
}

#[test]
fn globals_held_by_an_evaluator_survive_the_session() {
    #[derive(Default)]
    struct Holding(Mutex<Option<SharedGlobals>>, VmEvaluator);
    impl Evaluator for Holding {
        fn eval(
            &self,
            globals: &SharedGlobals,
            program: &BytecodeProgram,
        ) -> Result<Value, ClorureError> {
            *self.0.lock().unwrap() = Some(Arc::clone(globals));
            self.1.eval(globals, program)
        }
    }
    let evaluator = Arc::new(Holding::default());
    let loader = Arc::new(FileSystemLoader::with_roots(Vec::new()));
    let mut session = Session::new(loader, evaluator.clone());
    eval(&mut session, "(def x 1)");
    drop(session);
    let globals = evaluator.0.lock().unwrap().take().unwrap();
    let globals = globals.lock().unwrap();
    assert_eq!(globals.get(&Symbol::parse("user/x")), Some(&Value::Int(1)));
}
