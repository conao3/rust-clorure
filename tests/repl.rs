use std::fs;
use std::sync::Arc;

use rust_clorure::clorure::analyzer::analyze;
use rust_clorure::clorure::aot::{AotManifest, emit_with_manifest};
use rust_clorure::clorure::env::{AnalysisEnv, CompilerState};
use rust_clorure::clorure::forms::Symbol;
use rust_clorure::clorure::repl;
use rust_clorure::clorure::runtime::value::{FnValue, Value};
use rust_clorure::clorure::session::Session;

#[test]
fn repl_eval_and_analyze_return_incremental_results() {
    let mut session = Session::default();
    let analysis =
        repl::analyze_str(&mut session, "(def answer 42)", AnalysisEnv::default()).unwrap();
    assert_eq!(analysis.asts.len(), 1);

    let outcome = repl::eval_str(&mut session, "(def answer 42)", AnalysisEnv::default()).unwrap();
    assert_eq!(outcome.produced_vars, vec![Symbol::parse("user/answer")]);
    assert!(
        session
            .runtime_state
            .contains_key(&Symbol::parse("user/answer"))
    );

    let plus = repl::eval_str(&mut session, "(+ 1 2)", AnalysisEnv::default()).unwrap();
    assert_eq!(
        plus.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(3))
    );

    let qualified =
        repl::eval_str(&mut session, "(clrs.core/+ 3 4)", AnalysisEnv::default()).unwrap();
    assert_eq!(
        qualified.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(7))
    );

    let when = repl::eval_str(&mut session, "(when true 9)", AnalysisEnv::default()).unwrap();
    assert_eq!(
        when.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(9))
    );

    let inc = repl::eval_str(&mut session, "(inc 9)", AnalysisEnv::default()).unwrap();
    assert_eq!(
        inc.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(10))
    );

    let dec = repl::eval_str(&mut session, "(dec 9)", AnalysisEnv::default()).unwrap();
    assert_eq!(
        dec.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(8))
    );

    let empty = repl::eval_str(&mut session, "(empty? (vector))", AnalysisEnv::default()).unwrap();
    assert_eq!(
        empty.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Bool(true))
    );

    let second = repl::eval_str(
        &mut session,
        "(second (vector 1 2 3))",
        AnalysisEnv::default(),
    )
    .unwrap();
    assert_eq!(
        second.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(2))
    );

    let third = repl::eval_str(
        &mut session,
        "(third (vector 1 2 3 4))",
        AnalysisEnv::default(),
    )
    .unwrap();
    assert_eq!(
        third.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(3))
    );

    let zero = repl::eval_str(&mut session, "(zero? 0)", AnalysisEnv::default()).unwrap();
    assert_eq!(
        zero.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Bool(true))
    );

    let conj = repl::eval_str(
        &mut session,
        "(conj (vector 1 2) 3)",
        AnalysisEnv::default(),
    )
    .unwrap();
    assert_eq!(
        conj.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::vector(vec![
            rust_clorure::clorure::runtime::value::Value::Int(1),
            rust_clorure::clorure::runtime::value::Value::Int(2),
            rust_clorure::clorure::runtime::value::Value::Int(3),
        ]))
    );

    let nth = repl::eval_str(
        &mut session,
        "(nth (vector 5 6 7) 1)",
        AnalysisEnv::default(),
    )
    .unwrap();
    assert_eq!(
        nth.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(6))
    );

    let boolean = repl::eval_str(&mut session, "(boolean nil)", AnalysisEnv::default()).unwrap();
    assert_eq!(
        boolean.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Bool(false))
    );

    let some = repl::eval_str(&mut session, "(some? 1)", AnalysisEnv::default()).unwrap();
    assert_eq!(
        some.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Bool(true))
    );

    let seq = repl::eval_str(&mut session, "(seq (vector 4 5))", AnalysisEnv::default()).unwrap();
    assert_eq!(
        seq.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::list(vec![
            rust_clorure::clorure::runtime::value::Value::Int(4),
            rust_clorure::clorure::runtime::value::Value::Int(5),
        ]))
    );

    let empty =
        repl::eval_str(&mut session, "(empty (vector 4 5))", AnalysisEnv::default()).unwrap();
    assert_eq!(
        empty.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::vector(vec![]))
    );

    let apply =
        repl::eval_str(&mut session, "(apply + (list 3 4))", AnalysisEnv::default()).unwrap();
    assert_eq!(
        apply.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(7))
    );

    let concat = repl::eval_str(
        &mut session,
        "(concat (list 1 2) (vector 3 4))",
        AnalysisEnv::default(),
    )
    .unwrap();
    assert_eq!(
        concat.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::list(vec![
            rust_clorure::clorure::runtime::value::Value::Int(1),
            rust_clorure::clorure::runtime::value::Value::Int(2),
            rust_clorure::clorure::runtime::value::Value::Int(3),
            rust_clorure::clorure::runtime::value::Value::Int(4),
        ]))
    );

    let when_not =
        repl::eval_str(&mut session, "(when-not false 12)", AnalysisEnv::default()).unwrap();
    assert_eq!(
        when_not.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(12))
    );

    let if_not =
        repl::eval_str(&mut session, "(if-not false 1 2)", AnalysisEnv::default()).unwrap();
    assert_eq!(
        if_not.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(1))
    );

    let thread_first =
        repl::eval_str(&mut session, "(-> 1 inc inc)", AnalysisEnv::default()).unwrap();
    assert_eq!(
        thread_first.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(3))
    );

    let thread_last =
        repl::eval_str(&mut session, "(->> 1 (+ 2) (+ 3))", AnalysisEnv::default()).unwrap();
    assert_eq!(
        thread_last.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(6))
    );

    let and_value = repl::eval_str(&mut session, "(and true 1 2)", AnalysisEnv::default()).unwrap();
    assert_eq!(
        and_value.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(2))
    );

    let or_value =
        repl::eval_str(&mut session, "(or nil false 9)", AnalysisEnv::default()).unwrap();
    assert_eq!(
        or_value.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(9))
    );

    let cond_value = repl::eval_str(
        &mut session,
        "(cond false 1 nil 2 :else 3)",
        AnalysisEnv::default(),
    )
    .unwrap();
    assert_eq!(
        cond_value.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(3))
    );

    let when_let = repl::eval_str(
        &mut session,
        "(when-let [x 5] (+ x 1))",
        AnalysisEnv::default(),
    )
    .unwrap();
    assert_eq!(
        when_let.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(6))
    );

    let defn_call = repl::eval_str(
        &mut session,
        "(defn add-one [x] (+ x 1)) (add-one 4)",
        AnalysisEnv::default(),
    )
    .unwrap();
    assert_eq!(
        defn_call.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(5))
    );

    let multi_arity_fn = repl::eval_str(
        &mut session,
        "((fn ([x] (+ x 1)) ([x y] (+ x y))) 2 3)",
        AnalysisEnv::default(),
    )
    .unwrap();
    assert_eq!(
        multi_arity_fn.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(5))
    );

    let variadic_fn = repl::eval_str(
        &mut session,
        "((fn [x & more] (count more)) 1 2 3 4)",
        AnalysisEnv::default(),
    )
    .unwrap();
    assert_eq!(
        variadic_fn.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(3))
    );

    let metadata = repl::eval_str(
        &mut session,
        "(meta (with-meta (vector 1 2) {:tag :numbers}))",
        AnalysisEnv::default(),
    )
    .unwrap();
    assert_eq!(
        metadata.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::map(vec![(
            rust_clorure::clorure::runtime::value::Value::Keyword(
                rust_clorure::clorure::forms::Keyword::parse(":tag"),
            ),
            rust_clorure::clorure::runtime::value::Value::Keyword(
                rust_clorure::clorure::forms::Keyword::parse(":numbers"),
            ),
        )]))
    );

    let metadata_reader = repl::eval_str(
        &mut session,
        "(meta ^{:tag :reader} (vector 1 2))",
        AnalysisEnv::default(),
    )
    .unwrap();
    assert_eq!(
        metadata_reader.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::map(vec![(
            rust_clorure::clorure::runtime::value::Value::Keyword(
                rust_clorure::clorure::forms::Keyword::parse(":tag"),
            ),
            rust_clorure::clorure::runtime::value::Value::Keyword(
                rust_clorure::clorure::forms::Keyword::parse(":reader"),
            ),
        )]))
    );

    let caught = repl::eval_str(
        &mut session,
        "(try (throw 99) (catch err err))",
        AnalysisEnv::default(),
    )
    .unwrap();
    assert_eq!(
        caught.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(99))
    );

    let finally_side_effect = repl::eval_str(
        &mut session,
        "(def marker 0) (try 1 (finally (def marker 2))) marker",
        AnalysisEnv::default(),
    )
    .unwrap();
    assert_eq!(
        finally_side_effect.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(2))
    );

    let catch_finally = repl::eval_str(
        &mut session,
        "(try (throw 99) (catch err err) (finally 0))",
        AnalysisEnv::default(),
    )
    .unwrap();
    assert_eq!(
        catch_finally.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(99))
    );

    let protocol = repl::eval_str(
        &mut session,
        "(defprotocol Greeter (greet [this]) (farewell [this name]))",
        AnalysisEnv::default().with_ns(Symbol::parse("demo.core")),
    )
    .unwrap();
    assert_eq!(
        protocol.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Nil)
    );
    assert_eq!(session.compiler_state.protocol_definitions.len(), 1);
    assert_eq!(
        session.compiler_state.protocol_definitions[0].name,
        Symbol::parse("demo.core/Greeter")
    );

    let protocol_dispatch = repl::eval_str(
        &mut session,
        "(defprotocol Sized (size [this])) (extend-type Vector Sized (size [this] (count this))) (size (vector 1 2 3))",
        AnalysisEnv::default().with_ns(Symbol::parse("demo.core")),
    )
    .unwrap();
    assert_eq!(
        protocol_dispatch.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(3))
    );

    let multi_arity_defn = repl::eval_str(
        &mut session,
        "(defn sum ([x] (+ x 1)) ([x y] (+ x y))) (sum 4 5)",
        AnalysisEnv::default(),
    )
    .unwrap();
    assert_eq!(
        multi_arity_defn.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(9))
    );

    let variadic_defn = repl::eval_str(
        &mut session,
        "(defn tail-count [x & more] (count more)) (tail-count 4 5 6)",
        AnalysisEnv::default(),
    )
    .unwrap();
    assert_eq!(
        variadic_defn.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(2))
    );

    let variadic_multi = repl::eval_str(
        &mut session,
        "(defn chooser ([x] x) ([x y & more] (count more))) (chooser 1 2 3 4)",
        AnalysisEnv::default(),
    )
    .unwrap();
    assert_eq!(
        variadic_multi.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(2))
    );

    let exact_over_variadic = repl::eval_str(
        &mut session,
        "(defn chooser2 ([x y] 99) ([x y & more] (count more))) (chooser2 1 2)",
        AnalysisEnv::default(),
    )
    .unwrap();
    assert_eq!(
        exact_over_variadic.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(99))
    );

    let apply_variadic = repl::eval_str(
        &mut session,
        "(apply (fn [x & more] (count more)) 1 (list 2 3 4))",
        AnalysisEnv::default(),
    )
    .unwrap();
    assert_eq!(
        apply_variadic.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(3))
    );

    let complement = repl::eval_str(
        &mut session,
        "((complement nil?) 1)",
        AnalysisEnv::default(),
    )
    .unwrap();
    assert_eq!(
        complement.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Bool(true))
    );

    let partial = repl::eval_str(
        &mut session,
        "((partial (fn [x y & more] (count more)) 1 2) 3 4)",
        AnalysisEnv::default(),
    )
    .unwrap();
    assert_eq!(
        partial.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(2))
    );

    let comp = repl::eval_str(&mut session, "((comp inc inc) 3)", AnalysisEnv::default()).unwrap();
    assert_eq!(
        comp.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(5))
    );

    session.bind_global(
        Symbol::parse("clrs.core/+"),
        Value::Fn(FnValue {
            name: Some(Symbol::parse("clrs.core/+")),
            arity: 2,
            func: Arc::new(|_| Ok(Value::Int(99))),
            meta: None,
        }),
    );
    let rebound = repl::eval_str(&mut session, "(inc 1)", AnalysisEnv::default()).unwrap();
    assert_eq!(rebound.return_value, Some(Value::Int(99)));
}

struct UniqueTempDir(std::path::PathBuf);

impl UniqueTempDir {
    fn new(prefix: &str) -> Self {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "rust-clorure-{prefix}-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for UniqueTempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn session_loads_files_and_namespaces() {
    use rust_clorure::clorure::session::{FileSystemLoader, VmEvaluator};

    let temp_dir = UniqueTempDir::new("ns");
    let temp_root = temp_dir.path().to_path_buf();
    let mut session = Session::new(
        Arc::new(FileSystemLoader::with_roots(vec![temp_root.clone()])),
        Arc::new(VmEvaluator),
    );
    fs::create_dir_all(temp_root.join("demo")).unwrap();
    let file_path = temp_root.join("example.clj");
    fs::write(&file_path, "(def file-value 7)").unwrap();

    fs::write(temp_root.join("demo/core.clj"), "(def ns-value 8)").unwrap();
    fs::write(
        temp_root.join("demo/lib.cljs"),
        "(ns demo.lib) (def value 13) (def ping 21)",
    )
    .unwrap();
    fs::write(
        temp_root.join("demo/macros.cljc"),
        "(ns demo.macros$macros) (def when-demo clorure.bootstrap.primitives/when) (defmacro emit-constant [] 55)",
    )
    .unwrap();
    fs::write(
        temp_root.join("demo/app.cljs"),
        "(ns demo.app (:require [demo.lib :as lib :refer [ping]] [demo.macros :as m :refer-macros [when-demo emit-constant]])) (def via-alias lib/value) (def via-refer ping) (def via-macro (when-demo true 34)) (def via-source-macro (emit-constant))",
    )
    .unwrap();
    fs::write(
        temp_root.join("demo/rename-app.cljs"),
        "(ns demo.rename-app (:require [demo.lib :refer [ping] :rename {ping pong}] [demo.macros :refer-macros [when-demo] :rename-macros {when-demo unless-demo}])) (def via-rename pong) (def via-rename-macro (unless-demo true 89))",
    )
    .unwrap();
    fs::write(
        temp_root.join("demo/all.cljs"),
        "(ns demo.all (:require [demo.lib :refer :all] [demo.macros :include-macros true :refer-macros :all])) (def via-all value) (def via-all-macro (emit-constant))",
    )
    .unwrap();
    fs::write(
        temp_root.join("demo/fnapp.cljs"),
        "(ns demo.fnapp) (defn plus-two ([x] (+ x 2)) ([x y] (+ x y)) ([x y & more] (count more))) (def via-defn (plus-two 5)) (def via-defn-arity2 (plus-two 5 6)) (def via-defn-rest (plus-two 5 6 7 8))",
    )
    .unwrap();

    let file_outcome = session
        .load_file(&file_path, AnalysisEnv::default())
        .unwrap();
    assert_eq!(
        file_outcome.produced_vars,
        vec![Symbol::parse("user/file-value")]
    );

    let ns_outcome = session
        .load_ns(&Symbol::parse("demo.core"), AnalysisEnv::default())
        .unwrap();
    assert_eq!(
        ns_outcome.produced_vars,
        vec![Symbol::parse("demo.core/ns-value")]
    );

    let core_outcome = session
        .load_ns(&Symbol::parse("clrs.core"), AnalysisEnv::default())
        .unwrap();
    assert!(
        core_outcome
            .produced_vars
            .contains(&Symbol::parse("clrs.core/+"))
    );

    let macros_outcome = session
        .load_ns(&Symbol::parse("clrs.core$macros"), AnalysisEnv::default())
        .unwrap();
    assert!(
        macros_outcome
            .produced_vars
            .contains(&Symbol::parse("clrs.core$macros/when"))
    );

    fs::write(
        temp_root.join("demo/helpers.cljc"),
        "(ns demo.helpers$macros)\n(def helper-when clorure.bootstrap.primitives/when)",
    )
    .unwrap();
    let helper_macros = session
        .load_ns(
            &Symbol::parse("demo.helpers$macros"),
            AnalysisEnv::default(),
        )
        .unwrap();
    assert!(
        helper_macros
            .produced_vars
            .contains(&Symbol::parse("demo.helpers$macros/helper-when"))
    );
    let helper_eval = repl::eval_str(
        &mut session,
        "(demo.helpers/helper-when true 11)",
        AnalysisEnv::default(),
    )
    .unwrap();
    assert_eq!(
        helper_eval.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(11))
    );
    let app_outcome = session
        .load_ns(&Symbol::parse("demo.app"), AnalysisEnv::default())
        .unwrap();
    assert!(
        app_outcome
            .produced_vars
            .contains(&Symbol::parse("demo.app/via-alias"))
    );
    assert_eq!(
        session
            .runtime_state
            .get(&Symbol::parse("demo.app/via-alias")),
        Some(&rust_clorure::clorure::runtime::value::Value::Int(13))
    );
    assert_eq!(
        session
            .runtime_state
            .get(&Symbol::parse("demo.app/via-refer")),
        Some(&rust_clorure::clorure::runtime::value::Value::Int(21))
    );
    assert_eq!(
        session
            .runtime_state
            .get(&Symbol::parse("demo.app/via-macro")),
        Some(&rust_clorure::clorure::runtime::value::Value::Int(34))
    );
    assert_eq!(
        session
            .runtime_state
            .get(&Symbol::parse("demo.app/via-source-macro")),
        Some(&rust_clorure::clorure::runtime::value::Value::Int(55))
    );
    let helper_alias_eval = repl::eval_str(
        &mut session,
        "(m/when-demo true 15)",
        AnalysisEnv::default().with_ns(Symbol::parse("demo.app")),
    )
    .unwrap();
    assert_eq!(
        helper_alias_eval.return_value,
        Some(rust_clorure::clorure::runtime::value::Value::Int(15))
    );
    let rename_outcome = session
        .load_ns(&Symbol::parse("demo.rename-app"), AnalysisEnv::default())
        .unwrap();
    assert!(
        rename_outcome
            .produced_vars
            .contains(&Symbol::parse("demo.rename-app/via-rename"))
    );
    assert_eq!(
        session
            .runtime_state
            .get(&Symbol::parse("demo.rename-app/via-rename")),
        Some(&rust_clorure::clorure::runtime::value::Value::Int(21))
    );
    assert_eq!(
        session
            .runtime_state
            .get(&Symbol::parse("demo.rename-app/via-rename-macro")),
        Some(&rust_clorure::clorure::runtime::value::Value::Int(89))
    );
    let all_outcome = session
        .load_ns(&Symbol::parse("demo.all"), AnalysisEnv::default())
        .unwrap();
    assert!(
        all_outcome
            .produced_vars
            .contains(&Symbol::parse("demo.all/via-all"))
    );
    assert_eq!(
        session
            .runtime_state
            .get(&Symbol::parse("demo.all/via-all")),
        Some(&rust_clorure::clorure::runtime::value::Value::Int(13))
    );
    assert_eq!(
        session
            .runtime_state
            .get(&Symbol::parse("demo.all/via-all-macro")),
        Some(&rust_clorure::clorure::runtime::value::Value::Int(55))
    );
    let fnapp_outcome = session
        .load_ns(&Symbol::parse("demo.fnapp"), AnalysisEnv::default())
        .unwrap();
    assert!(
        fnapp_outcome
            .produced_vars
            .contains(&Symbol::parse("demo.fnapp/via-defn"))
    );
    assert_eq!(
        session
            .runtime_state
            .get(&Symbol::parse("demo.fnapp/via-defn")),
        Some(&rust_clorure::clorure::runtime::value::Value::Int(7))
    );
    assert_eq!(
        session
            .runtime_state
            .get(&Symbol::parse("demo.fnapp/via-defn-arity2")),
        Some(&rust_clorure::clorure::runtime::value::Value::Int(11))
    );
    assert_eq!(
        session
            .runtime_state
            .get(&Symbol::parse("demo.fnapp/via-defn-rest")),
        Some(&rust_clorure::clorure::runtime::value::Value::Int(2))
    );
}

#[test]
fn aot_backend_emits_registration_scaffold() {
    let mut state = CompilerState::default();
    let form = rust_clorure::clorure::reader::read_all("(def answer \"42 \\\"ok\\\"\")")
        .unwrap()
        .remove(0);
    let ast = analyze(form, &mut state, AnalysisEnv::default()).unwrap();
    let source = emit_with_manifest(
        &ast,
        &AotManifest {
            ns: "demo.core".to_string(),
            entrypoints: vec!["demo.core/answer".to_string()],
        },
    );

    assert!(source.contains("register_generated_ns"));
    assert!(source.contains("ConstTable"));
    assert!(source.contains("demo.core"));
    assert!(source.contains("_entrypoints: &[&str]"));

    let empty_manifest_source = emit_with_manifest(&ast, &AotManifest::default());

    let temp_dir = UniqueTempDir::new("aot");
    let dir = temp_dir.path();

    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    for (idx, code) in [&source, &empty_manifest_source].into_iter().enumerate() {
        let src_path = dir.join(format!("gen_{idx}.rs"));
        let out_path = dir.join(format!("libgen_{idx}.rmeta"));
        fs::write(&src_path, code).unwrap();
        let output = std::process::Command::new(&rustc)
            .args([
                "--edition=2024",
                "--crate-type",
                "lib",
                "--emit=metadata",
                "-D",
                "warnings",
                "-o",
            ])
            .arg(&out_path)
            .arg(&src_path)
            .output()
            .expect("rustc should run");
        assert!(
            output.status.success(),
            "generated AOT Rust failed to compile:\n{code}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

fn eval_value(session: &mut Session, source: &str) -> Value {
    repl::eval_str(session, source, AnalysisEnv::default())
        .unwrap()
        .return_value
        .unwrap()
}

#[test]
fn repl_loop_recur_evaluates_initializers_once_and_rebinds_in_parallel() {
    let mut session = Session::default();
    let result = eval_value(
        &mut session,
        "(def counter 0)
         (let [offset 4]
           (loop [n (def counter (inc counter)) a offset b (inc a)]
             (if (zero? n)
               (vector counter a b)
               (let [a 6] (recur (dec n) b a)))))",
    );
    assert_eq!(
        result,
        Value::vector(vec![Value::Int(1), Value::Int(5), Value::Int(6)])
    );
}

#[test]
fn repl_nested_loop_and_variadic_method_recur_target_their_own_frames() {
    let mut session = Session::default();
    let result = eval_value(
        &mut session,
        "(vector
           (loop [outer 3 sum 0]
             (if (zero? outer) sum
               (let [inner (loop [x 2] (if (zero? x) outer (recur (dec x))))]
                 (recur (dec outer) (+ sum inner)))))
           ((fn ([n] (if (zero? n) 7 (recur (dec n))))
                ([n x & more]
                  (if (zero? n) (first more) (recur (dec n) x (rest more)))))
            10000)
           ((fn ([n] n)
                ([n x & more]
                  (if (zero? n) (first more) (recur (dec n) x (rest more)))))
            1 4 5 6))",
    );
    assert_eq!(
        result,
        Value::vector(vec![Value::Int(6), Value::Int(7), Value::Int(6)])
    );
}

#[test]
fn repl_closures_and_catch_bindings_keep_lexical_locals_separate() {
    let mut session = Session::default();
    let result = eval_value(
        &mut session,
        "(def x 8)
         (let [x 1
               before (fn [] x)
               shadow (fn [x] (let [x (inc x)] x))]
           (vector (let [x 2] x) x (before) (shadow 4) user/x
                   (try (throw 3) (catch x x) (finally (def seen x)))
                   seen x))",
    );
    assert_eq!(
        result,
        Value::vector(
            [2, 1, 1, 5, 8, 3, 1, 1]
                .into_iter()
                .map(Value::Int)
                .collect()
        )
    );
}

#[test]
fn repl_unwinds_partial_calls_and_runs_finally_on_rethrow() {
    let mut session = Session::default();
    let result = eval_value(
        &mut session,
        "(def cleaned 0)
         (vector 1
           (try
             (try
               (vector 2 (try (throw 3)))
               (catch err (vector 4 (throw err)))
               (finally (def cleaned (inc cleaned))))
             (catch outer outer))
           cleaned)",
    );
    assert_eq!(
        result,
        Value::vector(vec![Value::Int(1), Value::Int(3), Value::Int(1)])
    );
}

#[test]
fn repl_errors_include_source_locations_without_panicking_on_integer_overflow() {
    let mut session = Session::default();
    let env = AnalysisEnv {
        file: Some("example.clj".into()),
        ..AnalysisEnv::default()
    };
    let overflow =
        repl::eval_str(&mut session, "(inc 9223372036854775807)", env.clone()).unwrap_err();
    assert!(overflow.contains("integer overflow in +"), "{overflow}");
    assert!(overflow.contains("clrs/core.cljs:"), "{overflow}");
    assert!(
        overflow.contains("called from example.clj:1:1"),
        "{overflow}"
    );
    assert_eq!(
        overflow.matches(" at ").count(),
        1,
        "expected single ' at ' location clause, got: {overflow}"
    );
    let bad_escape = repl::eval_str(&mut session, "\n\"x\\q\"", env.clone()).unwrap_err();
    assert!(bad_escape.contains("example.clj:2:3"), "{bad_escape}");
    let bad_recur = repl::eval_str(&mut session, "(loop [x 1]\n  (recur))", env).unwrap_err();
    assert!(bad_recur.contains("example.clj:2:3"), "{bad_recur}");
}

#[test]
fn filesystem_loader_rejects_path_traversal_namespaces() {
    use rust_clorure::clorure::session::{FileSystemLoader, Loader};

    let loader = FileSystemLoader::with_roots(vec![std::env::temp_dir()]);
    for bad in [
        "/tmp/pwn",
        "foo..bar",
        "../outside",
        "a/b",
        "a\\b",
        ".hidden",
        "trailing.",
        "$macros",
    ] {
        let err = loader.load_ns(&Symbol::parse(bad)).unwrap_err();
        assert!(
            err.contains("invalid namespace name"),
            "expected invalid namespace error for {bad:?}, got {err}"
        );
    }

    let mut session = Session::default();
    let deep_err =
        repl::eval_str(&mut session, &"[".repeat(100_000), AnalysisEnv::default()).unwrap_err();
    assert!(
        deep_err.contains("maximum reader nesting depth"),
        "{deep_err}"
    );
}

#[test]
fn session_new_bootstraps_core_once_and_propagates_ns_and_detects_cycles() {
    use rust_clorure::clorure::session::{Loader, VmEvaluator};
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct CountingLoader {
        core_loads: Arc<AtomicUsize>,
    }

    impl Loader for CountingLoader {
        fn load_file(&self, _path: &Path) -> Result<String, String> {
            Err("unsupported".to_string())
        }

        fn load_ns(&self, ns: &Symbol) -> Result<String, String> {
            if ns.to_string() == "clrs.core" {
                self.core_loads.fetch_add(1, Ordering::SeqCst);
            }
            if let Some(source) = rust_clorure::clorure::core::embedded_namespace_source(ns) {
                return Ok(source.to_string());
            }
            match ns.to_string().as_str() {
                "cycle.a" => Ok("(ns cycle.a (:require [cycle.b]))".to_string()),
                "cycle.b" => Ok("(ns cycle.b (:require [cycle.a]))".to_string()),
                other => Err(format!("missing namespace {other}")),
            }
        }
    }

    let core_loads = Arc::new(AtomicUsize::new(0));
    let mut session = Session::new(
        Arc::new(CountingLoader {
            core_loads: Arc::clone(&core_loads),
        }),
        Arc::new(VmEvaluator),
    );
    assert_eq!(core_loads.load(Ordering::SeqCst), 1);

    let ns_eval = repl::eval_str(
        &mut session,
        "(ns alpha.core) (def v 10) `v",
        AnalysisEnv::default(),
    )
    .unwrap();
    assert_eq!(ns_eval.produced_vars, vec![Symbol::parse("alpha.core/v")]);
    assert_eq!(
        session.runtime_state.get(&Symbol::parse("alpha.core/v")),
        Some(&Value::Int(10))
    );
    match ns_eval.return_value {
        Some(Value::Form(form)) => {
            assert_eq!(
                form.value,
                rust_clorure::clorure::forms::FormKind::Symbol(Symbol::parse("alpha.core/v"))
            );
        }
        other => panic!("expected quoted symbol form, got {other:?}"),
    }

    let cycle_err = session
        .load_ns(&Symbol::parse("cycle.a"), AnalysisEnv::default())
        .unwrap_err();
    assert!(
        cycle_err.contains("circular namespace require"),
        "{cycle_err}"
    );

    repl::eval_str(
        &mut session,
        "(ns dup.core) (def x 1) (def x 2) (def x 3)",
        AnalysisEnv::default(),
    )
    .unwrap();
    let publics = &session
        .compiler_state
        .namespace_analysis(&Symbol::parse("dup.core"))
        .unwrap()
        .publics;
    let count = publics
        .iter()
        .filter(|sym| **sym == Symbol::parse("dup.core/x"))
        .count();
    assert_eq!(count, 1);
}

#[test]
fn semantics_fixes_cover_or_shadowing_self_fn_extend_type_and_nth() {
    let mut session = Session::default();

    let or_once = eval_value(
        &mut session,
        "(def hits 0)
         (vector (or (def hits (inc hits)) 99) hits)",
    );
    assert_eq!(or_once, Value::vector(vec![Value::Int(1), Value::Int(1)]));

    let shadowed = eval_value(&mut session, "(let [when (fn [x] x)] (when 42))");
    assert_eq!(shadowed, Value::Int(42));

    let self_rec = eval_value(
        &mut session,
        "((fn sum-to [n] (if (zero? n) 0 (+ n (sum-to (dec n))))) 5)",
    );
    assert_eq!(self_rec, Value::Int(15));

    repl::eval_str(
        &mut session,
        "(ns proto.def) (defprotocol Measurable (measure [this]))",
        AnalysisEnv::default(),
    )
    .unwrap();
    let cross_proto = eval_value(
        &mut session,
        "(ns proto.impl (:require [proto.def :refer [Measurable measure]]))
         (extend-type Vector Measurable (measure [this] (count this)))
         (measure (vector 1 2 3 4))",
    );
    assert_eq!(cross_proto, Value::Int(4));

    for bad_idx in ["-1", "-9223372036854775808", "-4294967295"] {
        let err = repl::eval_str(
            &mut session,
            &format!("(nth (vector 1 2 3) {bad_idx})"),
            AnalysisEnv::default(),
        )
        .unwrap_err();
        assert!(err.contains("out of bounds"), "{bad_idx}: {err}");
    }
}

#[test]
fn boundary_forms_finally_throw_and_multistage_closure_shadowing() {
    let mut session = Session::default();

    assert_eq!(
        eval_value(&mut session, "-9223372036854775808"),
        Value::Int(i64::MIN)
    );
    let max_plus_one =
        repl::eval_str(&mut session, "9223372036854775808", AnalysisEnv::default()).unwrap_err();
    assert!(
        max_plus_one.contains("invalid integer literal"),
        "{max_plus_one}"
    );

    let empties = eval_value(
        &mut session,
        "(vector (count {}) (do) ((fn [])) (let [x 1]))",
    );
    assert_eq!(
        empties,
        Value::vector(vec![Value::Int(0), Value::Nil, Value::Nil, Value::Nil])
    );

    let finally_throw = eval_value(
        &mut session,
        "(vector
           (try
             (try 10 (finally (throw 77)))
             (catch e e))
           (try
             (try (throw 10) (catch e 20) (finally (throw 88)))
             (catch e e)))",
    );
    assert_eq!(
        finally_throw,
        Value::vector(vec![Value::Int(77), Value::Int(88)])
    );

    let shadowed_closures = eval_value(
        &mut session,
        "(let [x 1
               f1 (fn [y]
                    (let [x (+ x y)
                          f2 (fn [x]
                               (let [f3 (fn [] x)]
                                 (vector (f3) ((fn [x] x) 99))))]
                      (vector x (f2 42))))]
           (vector x (f1 10)))",
    );
    assert_eq!(
        shadowed_closures,
        Value::vector(vec![
            Value::Int(1),
            Value::vector(vec![
                Value::Int(11),
                Value::vector(vec![Value::Int(42), Value::Int(99)]),
            ]),
        ])
    );
}
