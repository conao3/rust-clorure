use std::sync::Arc;

use clorure::error::ClorureError;
use clorure::{
    AnalysisEnv, FileSystemLoader, FnValue, Keyword, Session, Symbol, Value, VmErrorKind,
    VmEvaluator, VmLimits,
};

fn eval(session: &mut Session, source: &str) -> Result<Value, ClorureError> {
    session
        .eval_str(source, AnalysisEnv::default())
        .map(|outcome| outcome.return_value.unwrap_or(Value::Nil))
}

/// Checks that each expression evaluates to true.
fn assert_all_true(sources: &[&str]) {
    let mut session = Session::default();
    for source in sources {
        assert_eq!(
            eval(&mut session, source),
            Ok(Value::Bool(true)),
            "{source}"
        );
    }
}

fn session_with_limits(limits: VmLimits) -> Session {
    Session::new(
        Arc::new(FileSystemLoader::with_roots(Vec::new())),
        Arc::new(VmEvaluator::with_limits(limits)),
    )
}

#[test]
fn equality_follows_clojure_semantics() {
    assert_all_true(&[
        "(= [1 2] '(1 2))",
        "(= {:a 1 :b 2} {:b 2 :a 1})",
        "(= {[1] {:x 1 :y 2}} {'(1) {:y 2 :x 1}})",
        "(= (with-meta [1] {:tag :a}) [1])",
        "(= ''x '(quote x))",
        "(= 1 1 1)",
        "(not (= 1 1 2))",
        "(not (= nil '()))",
        "(not (= {:a 1} {:a 2}))",
        "(let [f (fn [x] x)] (= f f))",
        "(not (= (fn [x] x) (fn [x] x)))",
        "(= inc inc)",
    ]);
}

#[test]
fn set_and_large_map_equality_ignore_order() {
    let forward: Vec<Value> = (0..50).map(Value::Int).collect();
    let backward: Vec<Value> = forward.iter().rev().cloned().collect();
    assert_eq!(
        Value::set(forward.clone()).unwrap(),
        Value::set(backward.clone()).unwrap()
    );
    let pairs = |items: Vec<Value>| {
        Value::map(items.into_iter().map(|item| (item.clone(), item)).collect()).unwrap()
    };
    assert_eq!(pairs(forward.clone()), pairs(backward));
    assert_ne!(pairs(forward), pairs((1..51).map(Value::Int).collect()));
}

#[test]
fn named_functions_with_equal_metadata_are_distinct() {
    let make = || {
        Value::Fn(FnValue::native(Some(Symbol::parse("f")), 0, |_| {
            Ok(Value::Nil)
        }))
    };
    let function = make();
    assert_eq!(function, function.clone());
    assert_ne!(function, make());
}

#[test]
fn duplicate_keys_are_rejected_by_literals_and_constructors() {
    let mut session = Session::default();
    for source in ["{:a 1 :a 2}", "'{[1] 1 (1) 2}", "{(f) 1 (f) 2}"] {
        let error = eval(&mut session, source).unwrap_err();
        assert!(
            matches!(error, ClorureError::Reader(_)),
            "{source}: {error}"
        );
    }
    for source in ["(hash-map :a 1 :a 2)", "(let [x 1 y 1] {x 1 y 2})"] {
        let error = eval(&mut session, source).unwrap_err();
        assert!(
            error.to_string().contains("duplicate key"),
            "{source}: {error}"
        );
    }
    assert!(Value::set(vec![Value::Int(1), Value::Int(1)]).is_err());
    for len in [2i64, 20] {
        let mut entries: Vec<_> = (0..len).map(|key| (Value::Int(key), Value::Nil)).collect();
        entries.push((Value::Int(0), Value::Nil));
        assert!(Value::map(entries).is_err());
    }
}

#[test]
fn core_functions_cover_the_minimal_clojure_set() {
    assert_all_true(&[
        "(= [0 1 6] [(+) (+ 1) (+ 1 2 3)])",
        "(= [-1 4] [(- 1) (- 10 5 1)])",
        "(= [1 24] [(*) (* 2 3 4)])",
        "(= [1 2] [(/ 1) (/ 12 3 2)])",
        "(= [1 nil 9 nil 5] [(get {:a 1} :a) (get {:a 1} :b) (get {} :b 9) (get nil :a) (get [4 5] 1)])",
        "(= [1 nil 7 nil] [(:a {:a 1}) (:b {:a 1}) (:b {:a 1} 7) (:a nil)])",
        "(= nil (:a {:a nil} 7))",
        "(= [1] (apply :a [{:a [1]}]))",
        "(= \"a1:knil[1 \\\"b\\\"]\" (str \"a\" 1 nil :k \"nil\" [1 \"b\"]))",
        "(= [nil '() 0 nil] [(first nil) (rest nil) (count nil) (seq {})])",
        "(= [[:a 1]] (seq {:a 1}))",
        "(= [3 2] [(when true 1 2 3) (when-not nil 1 2)])",
        "(= [nil nil 1 nil] [(when false 1) (when-not 1 1) (if-not nil 1) (if-not 1 1)])",
        "(= 3 (when-let [x 1] x (+ x 2)))",
        "(let [not (fn [x] x)] (= 2 (if-not true 1 2)))",
        "(= 1 (-> {:a {:b 1}} :a :b))",
        "(let [x 1 y :k] (= [1 {:k [2]}] [x {y [(inc x)]}]))",
    ]);
}

#[test]
fn arithmetic_reports_unrepresentable_results() {
    let mut session = Session::default();
    for (source, message) in [
        ("(/ 1 0)", "divide by zero"),
        ("(/ 1 2)", "cannot represent the ratio 1/2"),
        ("(/ -9223372036854775808 -1)", "integer overflow in /"),
        ("(* 9223372036854775807 2)", "integer overflow in *"),
        ("(- -9223372036854775808)", "integer overflow in -"),
        ("(+ 1 :a)", "+ expects integers, got :a"),
    ] {
        let error = eval(&mut session, source).unwrap_err().to_string();
        assert!(error.contains(message), "{source}: {error}");
    }
}

#[test]
fn errors_identify_the_failing_stage() {
    let mut session = Session::default();
    let mut fail = |source: &str| eval(&mut session, source).unwrap_err();
    assert!(matches!(fail("(1"), ClorureError::Reader(_)));
    assert!(matches!(fail("(if)"), ClorureError::Analyzer(_)));
    assert!(matches!(fail("(cond 1)"), ClorureError::Macro(_)));

    let thrown = fail("(throw {:code 7})");
    let error = thrown.as_vm().unwrap();
    assert_eq!(error.kind, VmErrorKind::Thrown);
    assert_eq!(
        error
            .thrown
            .as_deref()
            .unwrap()
            .get(&Value::Keyword(Keyword::parse("code"))),
        Some(Value::Int(7))
    );
    assert_eq!(thrown.to_string(), "uncaught throw: {:code 7} at 1:1");

    let missing = session
        .load_ns(&Symbol::parse("missing.ns"), AnalysisEnv::default())
        .unwrap_err();
    assert!(matches!(missing, ClorureError::Load(_)));
}

#[test]
fn catch_crosses_calls_and_receives_runtime_errors() {
    assert_all_true(&[
        "(defn fail [x] (throw {:code x}))
         (defn outer [x] (+ 1 (fail x)))
         (= 7 (:code (try (outer 7) (catch e e))))",
        "(= 8 (:code (try (apply outer [8]) (catch e e))))",
        "(= \"divide by zero\" (:message (try (outer (/ 1 0)) (catch e e))))",
        "(= \"unknown global 'nope'\" (:message (try (nope) (catch e e))))",
        "(= nil (try (throw nil) (catch e e)))",
        "(def cleaned 0)
         (= [:done 1]
            [(try (try (outer 1) (finally (def cleaned (inc cleaned)))) (catch e :done))
             cleaned])",
    ]);
}

#[test]
fn finally_preserves_the_original_error() {
    let mut session = Session::default();
    let error = eval(
        &mut session,
        "(defn fail [] (/ 1 0))\n(defn guarded []\n  (try\n    (inc (fail))\n    (finally 1)))\n(inc (guarded))",
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "divide by zero at 1:15, called from 4:10, called from 6:6"
    );
}

#[test]
fn unbounded_recursion_returns_an_error() {
    let mut session = Session::default();
    for source in [
        "(defn down [n] (+ 1 (down n))) (down 1)",
        "(defn via-apply [n] (+ 1 (apply via-apply [n]))) (via-apply 1)",
        "(defn caught [n] (try (caught n) (catch e (caught n)) (finally (caught n)))) (caught 1)",
        "(defprotocol P (spin [x])) (extend-type Int P (spin [x] (+ 1 (spin x)))) (spin 1)",
    ] {
        let error = eval(&mut session, source).unwrap_err();
        let error = error.as_vm().unwrap();
        assert_eq!(error.kind, VmErrorKind::ResourceLimit, "{source}: {error}");
        assert!(error.stacktrace.len() <= 64);
    }
    assert_eq!(eval(&mut session, "(inc 1)"), Ok(Value::Int(2)));
}

#[test]
fn deep_recursion_within_the_limit_succeeds() {
    let mut session = Session::default();
    assert_eq!(
        eval(
            &mut session,
            "(defn sum [n] (if (zero? n) 0 (+ n (sum (dec n))))) (sum 5000)"
        ),
        Ok(Value::Int(12_502_500))
    );

    let mut shallow = session_with_limits(VmLimits {
        max_call_depth: 50,
        ..VmLimits::default()
    });
    let define = "(defn sum [n] (if (zero? n) 0 (+ n (sum (dec n)))))";
    eval(&mut shallow, define).unwrap();
    assert!(eval(&mut shallow, "(sum 40)").is_ok());
    let error = eval(&mut shallow, "(sum 60)").unwrap_err().to_string();
    assert!(
        error.contains("maximum call depth (50) exceeded"),
        "{error}"
    );
}

#[test]
fn definitions_can_refer_to_themselves_and_failed_ones_leave_no_trace() {
    let mut session = Session::default();
    assert_eq!(
        eval(
            &mut session,
            "(defn fact [n] (if (zero? n) 1 (* n (fact (dec n))))) (fact 10)"
        ),
        Ok(Value::Int(3_628_800))
    );
    assert!(eval(&mut session, "(def inc (recur))").is_err());
    assert_eq!(eval(&mut session, "(inc 1)"), Ok(Value::Int(2)));
}

#[test]
fn tail_calls_reuse_the_frame() {
    let mut session = session_with_limits(VmLimits {
        max_call_depth: 8,
        ..VmLimits::default()
    });
    assert_eq!(
        eval(
            &mut session,
            "(def even-steps? nil)
             (defn odd-steps? [n] (if (zero? n) false (even-steps? (dec n))))
             (defn even-steps? [n] (let [m n] (if (zero? m) true (do 0 (odd-steps? (dec m))))))
             (even-steps? 100000)"
        ),
        Ok(Value::Bool(true))
    );
}

#[test]
fn fuel_bounds_a_whole_evaluation() {
    let mut session = session_with_limits(VmLimits {
        fuel: Some(2_000),
        ..VmLimits::default()
    });
    assert_eq!(eval(&mut session, "(+ 1 2)"), Ok(Value::Int(3)));
    for source in [
        "(loop [] (recur))",
        "(try (loop [] (recur)) (catch e 1) (finally 2))",
        "(defmacro spin [] (loop [] (recur))) (spin)",
        "(def spin (fn [] (loop [] (recur)))) (apply spin [])",
    ] {
        let error = eval(&mut session, source).unwrap_err().to_string();
        assert!(
            error.contains("execution fuel exhausted"),
            "{source}: {error}"
        );
    }
    // Forms that are cheap on their own share one budget.
    let error = eval(&mut session, &"(inc 1) ".repeat(1_000)).unwrap_err();
    assert_eq!(error.as_vm().unwrap().kind, VmErrorKind::ResourceLimit);
    assert_eq!(eval(&mut session, "(inc 1)"), Ok(Value::Int(2)));
}

#[test]
fn returned_closures_keep_their_limits() {
    let mut session = session_with_limits(VmLimits {
        fuel: Some(500),
        ..VmLimits::default()
    });
    let spin = eval(&mut session, "(fn [] (loop [] (recur)))").unwrap();
    let error = spin.invoke(&[]).unwrap_err();
    assert_eq!(error.as_vm().unwrap().kind, VmErrorKind::ResourceLimit);
}

/// Runs every nesting depth around the analysis limit, with a macro at the bottom that recurses
/// through native calls, on a stack as large as a typical main thread's.
#[test]
fn deepest_analysis_and_native_nesting_fit_the_main_thread_stack() {
    let check = || {
        let mut session = Session::default();
        eval(
            &mut session,
            "(defn climb [n] (+ 1 (apply climb [n]))) (defmacro climb-now [] (climb 1))",
        )
        .unwrap();
        for (open, close) in [
            ("(vector ", ")"),
            ("[inc ", "]"),
            ("(let [x 1] ", ")"),
            ("(fn [] ", ")"),
            ("(try ", " (finally 1))"),
            ("`(a ~", ")"),
        ] {
            for depth in [20, 100, 110, 115, 120, 125, 130] {
                let source = format!("{}(climb-now){}", open.repeat(depth), close.repeat(depth));
                let error = eval(&mut session, &source).unwrap_err().to_string();
                assert!(
                    error.contains("maximum") && error.contains("exceeded"),
                    "{error}"
                );
            }
        }
    };
    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(check)
        .unwrap()
        .join()
        .unwrap();
}
