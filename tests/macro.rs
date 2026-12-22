use std::sync::Arc;

use rust_clorure::clorure::analyzer::analyze;
use rust_clorure::clorure::ast::AstOp;
use rust_clorure::clorure::env::{AnalysisEnv, CompilerState};
use rust_clorure::clorure::forms::{Form, FormKind, ReaderMeta, Symbol};
use rust_clorure::clorure::macro_support::{
    CompileTimeEffect, EvalPolicy, ExpansionBudget, MacroExpander, defmacro, gensym,
};
use rust_clorure::clorure::reader::read_all;
use rust_clorure::clorure::runtime::value::{FnValue, Value};

#[test]
fn macroexpand_invokes_registered_macro_once() {
    let mut state = CompilerState::default();
    defmacro(
        &mut state,
        Symbol::parse("demo.core/when"),
        FnValue {
            name: Some(Symbol::parse("demo.core/when")),
            arity: 2,
            func: Arc::new(|args| {
                let [Value::Form(test), Value::Form(body)] = args else {
                    return Err("when expects two forms".to_string());
                };
                Ok(Value::Form(Box::new(Form::new(
                    FormKind::List(vec![
                        Form::symbol(None, "if", test.meta.clone()),
                        *test.clone(),
                        *body.clone(),
                        Form::new(FormKind::Nil, body.meta.clone()),
                    ]),
                    test.meta.clone(),
                ))))
            }),
            meta: None,
        },
    );

    let forms = read_all("(when true 42)").unwrap();
    let mut expander = MacroExpander::default();
    let expanded = expander
        .macroexpand(
            &forms[0],
            &state,
            &AnalysisEnv::default().with_ns(Symbol::parse("demo.core")),
        )
        .unwrap();

    match expanded.value {
        FormKind::List(items) => {
            assert_eq!(items[0].value, FormKind::Symbol(Symbol::parse("if")));
            assert_eq!(items[2].value, FormKind::Int(42));
        }
        other => panic!("expected expanded list, got {other:?}"),
    }
}

#[test]
fn analyzer_expands_macros_before_building_ast() {
    let mut state = CompilerState::default();
    defmacro(
        &mut state,
        Symbol::parse("demo.core/emit-do"),
        FnValue {
            name: Some(Symbol::parse("demo.core/emit-do")),
            arity: 0,
            func: Arc::new(|_| {
                Ok(Value::Form(Box::new(Form::new(
                    FormKind::List(vec![
                        Form::symbol(None, "do", ReaderMeta::new(1, 1, 1, 1, None)),
                        Form::new(FormKind::Int(1), ReaderMeta::new(1, 1, 1, 1, None)),
                        Form::new(FormKind::Int(2), ReaderMeta::new(1, 1, 1, 1, None)),
                    ]),
                    ReaderMeta::new(1, 1, 1, 1, None),
                ))))
            }),
            meta: None,
        },
    );

    let form = read_all("(emit-do)").unwrap().remove(0);
    let ast = analyze(
        form,
        &mut state,
        AnalysisEnv::default().with_ns(Symbol::parse("demo.core")),
    )
    .unwrap();
    assert_eq!(ast.op, AstOp::Do);
}

#[test]
fn analyzer_builds_defmacro_nodes() {
    let form = read_all("(defmacro emit-one [] 1)").unwrap().remove(0);
    let mut state = CompilerState::default();
    let ast = analyze(
        form,
        &mut state,
        AnalysisEnv::default().with_ns(Symbol::parse("demo.macros$macros")),
    )
    .unwrap();
    assert_eq!(ast.op, AstOp::DefMacro);
    assert_eq!(
        ast.attrs.get("name"),
        Some(&Value::symbol(Symbol::parse("demo.macros$macros/emit-one")))
    );
}

#[test]
fn expansion_budget_and_policy_are_enforced() {
    let mut expander = MacroExpander::new(
        ExpansionBudget {
            max_depth: 1,
            max_expansions: 1,
        },
        EvalPolicy::default(),
    );

    let form = read_all("(unknown-macro)").unwrap().remove(0);
    let state = CompilerState::default();
    let expanded = expander
        .macroexpand(&form, &state, &AnalysisEnv::default())
        .unwrap();
    assert_eq!(expanded, form);

    let err = MacroExpander::new(ExpansionBudget::default(), EvalPolicy::default())
        .ensure_effect_allowed(
            CompileTimeEffect::HostInterop,
            ReaderMeta::new(1, 1, 1, 1, None),
        )
        .unwrap_err();
    assert!(err.message.contains("not allowed"));

    let generated = gensym(Some("tmp"));
    assert!(generated.name().starts_with("tmp__gensym__"));
}

#[test]
fn self_recursive_macro_hits_max_depth() {
    let mut state = CompilerState::default();
    defmacro(
        &mut state,
        Symbol::parse("demo.core/spin"),
        FnValue {
            name: Some(Symbol::parse("demo.core/spin")),
            arity: 0,
            func: Arc::new(|_| {
                let meta = ReaderMeta::new(1, 1, 1, 1, None);
                Ok(Value::Form(Box::new(Form::new(
                    FormKind::List(vec![Form::symbol(None, "spin", meta.clone())]),
                    meta,
                ))))
            }),
            meta: None,
        },
    );

    let form = read_all("(spin)").unwrap().remove(0);
    let err = analyze(
        form,
        &mut state,
        AnalysisEnv::default().with_ns(Symbol::parse("demo.core")),
    )
    .unwrap_err();
    assert!(
        err.message.contains("macro expansion depth exceeded"),
        "{err}"
    );
}

#[test]
fn binary_macro_hits_max_expansions_across_analyze_tree() {
    let mut state = CompilerState::default();
    defmacro(
        &mut state,
        Symbol::parse("demo.core/branch"),
        FnValue {
            name: Some(Symbol::parse("demo.core/branch")),
            arity: 1,
            func: Arc::new(|args| {
                let [Value::Form(level)] = args else {
                    return Err("branch expects one level".to_string());
                };
                let meta = level.meta.clone();
                let FormKind::Int(n) = level.value else {
                    return Err("expected int".to_string());
                };
                if n <= 0 {
                    return Ok(Value::Form(Box::new(Form::new(FormKind::Int(1), meta))));
                }
                let child = Form::new(
                    FormKind::List(vec![
                        Form::symbol(None, "branch", meta.clone()),
                        Form::new(FormKind::Int(n - 1), meta.clone()),
                    ]),
                    meta.clone(),
                );
                Ok(Value::Form(Box::new(Form::new(
                    FormKind::List(vec![
                        Form::symbol(None, "do", meta.clone()),
                        child.clone(),
                        child,
                    ]),
                    meta,
                ))))
            }),
            meta: None,
        },
    );

    let form = read_all("(branch 8)").unwrap().remove(0);
    let err = analyze(
        form,
        &mut state,
        AnalysisEnv::default().with_ns(Symbol::parse("demo.core")),
    )
    .unwrap_err();
    assert!(
        err.message.contains("macro expansion count exceeded"),
        "{err}"
    );
}

#[test]
fn analyzer_enforces_eval_policy_for_ns_and_defmacro() {
    let mut state = CompilerState::default();
    let policy = EvalPolicy {
        allow_namespace_definitions: false,
        allow_macro_definitions: false,
        ..EvalPolicy::default()
    };
    let mut expander = MacroExpander::new(ExpansionBudget::default(), policy);

    let ns_form = read_all("(ns blocked.core)").unwrap().remove(0);
    let ns_err = rust_clorure::clorure::analyzer::analyze_with_expander(
        ns_form,
        &mut state,
        AnalysisEnv::default(),
        &mut expander,
    )
    .unwrap_err();
    assert!(ns_err.message.contains("not allowed"), "{ns_err}");

    let macro_form = read_all("(defmacro blocked [] 1)").unwrap().remove(0);
    let macro_err = rust_clorure::clorure::analyzer::analyze_with_expander(
        macro_form,
        &mut state,
        AnalysisEnv::default(),
        &mut expander,
    )
    .unwrap_err();
    assert!(macro_err.message.contains("not allowed"), "{macro_err}");
}

#[test]
fn macro_error_display_includes_file_when_present() {
    use rust_clorure::clorure::reader::{ReaderOptions, read_all_with_options};

    let mut state = CompilerState::default();
    defmacro(
        &mut state,
        Symbol::parse("demo.core/boom"),
        FnValue {
            name: Some(Symbol::parse("demo.core/boom")),
            arity: 0,
            func: Arc::new(|_| Err("macro exploded".to_string())),
            meta: None,
        },
    );

    let form = read_all_with_options(
        "(boom)",
        ReaderOptions {
            file: Some("macro_test.cljs".to_string()),
            ..ReaderOptions::default()
        },
    )
    .unwrap()
    .remove(0);
    let mut expander = MacroExpander::default();
    let err = expander
        .macroexpand(
            &form,
            &state,
            &AnalysisEnv::default().with_ns(Symbol::parse("demo.core")),
        )
        .unwrap_err();
    assert_eq!(err.to_string(), "macro exploded at macro_test.cljs:1:1");
}
