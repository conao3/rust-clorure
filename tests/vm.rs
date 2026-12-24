use clorure::analyzer::analyze;
use clorure::backend::bytecode::{BytecodeProgram, Instruction, Vm, emit};
use clorure::backend::verify::verify_bytecode;
use clorure::env::{AnalysisEnv, CompilerState};
use clorure::forms::{ReaderMeta, Symbol};
use clorure::runtime::value::{FnValue, Value};

fn compile(source: &str, state: &mut CompilerState) -> clorure::backend::bytecode::BytecodeProgram {
    let form = clorure::reader::read_all(source).unwrap().remove(0);
    let ast = analyze(form, state, AnalysisEnv::default()).unwrap();
    emit(&ast)
}

#[test]
fn bytecode_compiles_and_executes_let_if_and_call() {
    let mut state = CompilerState::default();
    state.register_var(
        Symbol::parse("+"),
        Value::Fn(FnValue::native(
            Some(Symbol::parse("+")),
            2,
            |args| match args {
                [Value::Int(a), Value::Int(b)] => Ok(Value::Int(a + b)),
                _ => Err(clorure::ClorureError::runtime("bad args")),
            },
        )),
    );
    let program = compile("(let [x 1 y 2] (if x (+ x y) 0))", &mut state);

    assert!(
        program
            .instructions
            .iter()
            .any(|ins| matches!(ins, Instruction::BranchNil(_)))
    );
    let mut vm = Vm::with_globals(state.vars.clone());
    let result = vm.run(&program).unwrap();
    assert_eq!(result, Value::Int(3));
}

#[test]
fn bytecode_try_catch_recovers_thrown_values() {
    let mut state = CompilerState::default();
    let program = compile("(try (throw 7) (catch err err))", &mut state);

    let mut vm = Vm::default();
    let result = vm.run(&program).unwrap();
    assert_eq!(result, Value::Int(7));
}

#[test]
fn bytecode_try_finally_preserves_result() {
    let mut state = CompilerState::default();
    let program = compile("(try 7 (finally 8))", &mut state);

    let mut vm = Vm::default();
    let result = vm.run(&program).unwrap();
    assert_eq!(result, Value::Int(7));
}

#[test]
fn bytecode_try_catch_finally_preserves_caught_result() {
    let mut state = CompilerState::default();
    let program = compile("(try (throw 7) (catch err err) (finally 8))", &mut state);

    let mut vm = Vm::default();
    let result = vm.run(&program).unwrap();
    assert_eq!(result, Value::Int(7));
}

#[test]
fn bytecode_named_multi_arity_fn_supports_self_call_and_param_shadowing() {
    let mut state = CompilerState::default();
    state.register_var(
        Symbol::parse("+"),
        Value::Fn(FnValue::native(
            Some(Symbol::parse("+")),
            2,
            |args| match args {
                [Value::Int(a), Value::Int(b)] => Ok(Value::Int(a + b)),
                _ => Err(clorure::ClorureError::runtime("bad args")),
            },
        )),
    );
    let program = compile("((fn add ([x] (add x 10)) ([x y] (+ x y))) 5)", &mut state);
    let mut vm = Vm::with_globals(state.vars.clone());
    assert_eq!(vm.run(&program).unwrap(), Value::Int(15));

    let shadowed = compile("((fn f [f] f) 99)", &mut state);
    assert_eq!(vm.run(&shadowed).unwrap(), Value::Int(99));
}

#[test]
fn verifier_rejects_malformed_programs() {
    let program = |instructions: Vec<Instruction>| BytecodeProgram {
        source_map: vec![ReaderMeta::new(1, 1, 1, 1, None); instructions.len()],
        instructions,
        ..BytecodeProgram::default()
    };
    let nil = || Instruction::Const(Value::Nil);

    assert!(verify_bytecode(&program(vec![nil(), Instruction::Return])).is_ok());
    for (instructions, message) in [
        (vec![], "outside the program"),
        (vec![nil()], "outside the program"),
        (vec![Instruction::Jump(9)], "outside the program"),
        (vec![Instruction::Pop, Instruction::Return], "operand(s)"),
        (vec![nil(), nil(), Instruction::Return], "unfinished state"),
        (
            vec![nil(), Instruction::BranchNil(3), nil(), Instruction::Return],
            "paths disagree",
        ),
        (vec![Instruction::PopHandler], "not installed"),
        (vec![Instruction::EndFinally], "not entered"),
        (
            vec![
                Instruction::PushHandler(3),
                nil(),
                Instruction::TailCall(0),
                Instruction::Return,
            ],
            "tail call",
        ),
    ] {
        let error = verify_bytecode(&program(instructions)).unwrap_err();
        assert!(error.message.contains(message), "{error}");
    }

    let mut missing_span = program(vec![nil(), Instruction::Return]);
    missing_span.source_map.pop();
    assert!(verify_bytecode(&missing_span).is_err());
}

#[test]
fn nested_finally_bodies_compile_to_linear_size() {
    let mut source = "1".to_string();
    for _ in 0..20 {
        source = format!("(try 1 (finally {source}))");
    }
    let program = compile(&source, &mut CompilerState::default());
    assert!(program.instructions.len() < 400);
    assert_eq!(Vm::default().run(&program).unwrap(), Value::Int(1));
}
