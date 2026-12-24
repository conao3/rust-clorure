mod common;

use std::fs;
use std::sync::Arc;

use clorure::{AnalysisEnv, FileSystemLoader, Session, Symbol, Value, VmEvaluator};
use common::UniqueTempDir;

fn eval(session: &mut Session, source: &str) -> Value {
    session
        .eval_str(source, AnalysisEnv::default())
        .unwrap_or_else(|error| panic!("{source}: {error}"))
        .return_value
        .unwrap()
}

#[test]
fn unquote_and_splicing_evaluate_at_runtime() {
    let mut session = Session::default();
    for source in [
        "(let [x 5 xs [1 2]] (= '(user/a 5 1 2 nil) `(a ~x ~@xs nil)))",
        "(let [x 5 xs [1 2]] (= [[5 1 2] 3] `[[~x ~@xs] ~(+ 1 2)]))",
        "(let [k :b] (= {:a 1 :b [2]} `{:a 1 ~k [~(inc 1)]}))",
        "(= [1 2] `[~@[1] ~@nil ~@'(2)])",
        "(= '(if clrs.core/+ clrs.core/when user/unknown other/x) `(if + when unknown other/x))",
        "(let [x 1] (= '(quote 1) `'~x))",
        "(let [x 'y] (= '(user/a y) (first [`(a ~x)])))",
        "(= 7 `~(+ 3 4))",
        "(= `(a#) `(a#))",
    ] {
        let expected = Value::Bool(source != "(= `(a#) `(a#))");
        assert_eq!(eval(&mut session, source), expected, "{source}");
    }
}

#[test]
fn nested_syntax_quotes_unquote_one_level_at_a_time() {
    let mut session = Session::default();
    let source = "(def x 3)
                  (defmacro inner [] ``(+ ~~x 1))
                  (inner)";
    assert_eq!(eval(&mut session, source).to_string(), "(clrs.core/+ 3 1)");
    let error = session
        .eval_str("````````x", AnalysisEnv::default())
        .unwrap_err();
    assert!(
        error.to_string().contains("syntax-quote nesting"),
        "{error}"
    );
}

#[test]
fn misplaced_unquotes_are_rejected() {
    let mut session = Session::default();
    for source in ["~x", "`~@[1]", "`#tag [~x]"] {
        assert!(
            session.eval_str(source, AnalysisEnv::default()).is_err(),
            "{source}"
        );
    }
}

#[test]
fn source_macros_work_across_namespaces() {
    let dir = UniqueTempDir::new("macros");
    fs::create_dir_all(dir.path().join("demo")).unwrap();
    fs::write(
        dir.path().join("demo/macros.cljc"),
        "(ns demo.macros$macros)
         (defn twice [form] `(do ~form ~form))
         (defmacro unless [test & body] `(if ~test nil (do ~@body)))
         (defmacro add-all [init & xs]
           `(let [acc# ~init] (+ acc# ~@xs)))
         (defmacro repeat-form [form] (twice form))
         (defmacro scale [n form] `(* ~(+ n 1) ~form))
         (defmacro bind [binding & body] `(let [~@binding] ~@body))
         (defmacro swap-args [call] `(~(first call) ~@(rest (rest call)) ~(second call)))",
    )
    .unwrap();
    fs::write(
        dir.path().join("demo/app.cljs"),
        "(ns demo.app
           (:require [demo.macros :as m
                      :refer-macros [unless add-all repeat-form scale bind swap-args]]))
         (def hits 0)
         (def results
           [(unless false 1 2)
            (m/unless true 1)
            (let [acc 10] (add-all 1 acc (add-all 2 acc)))
            (repeat-form (def hits (inc hits)))
            (scale 2 7)
            (bind [a 1 b (inc a)] (+ a b))
            (swap-args (- 1 10))])",
    )
    .unwrap();
    let mut session = Session::new(
        Arc::new(FileSystemLoader::with_roots(vec![dir.path().into()])),
        Arc::new(VmEvaluator::default()),
    );
    session
        .load_ns(&Symbol::parse("demo.app"), AnalysisEnv::default())
        .unwrap();
    assert_eq!(
        session
            .global(&Symbol::parse("demo.app/results"))
            .unwrap()
            .to_string(),
        "[2 nil 23 2 21 3 9]"
    );
}

#[test]
fn macros_do_not_capture_symbols_of_other_expansions() {
    let mut session = Session::default();
    assert_eq!(
        eval(
            &mut session,
            "(defmacro inner [form] `(let [x# 5] (+ x# ~form)))
             (defmacro outer [] `(let [x# 1] (inner x#)))
             (outer)"
        ),
        Value::Int(6)
    );
}
