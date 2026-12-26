use std::sync::Arc;

use clorure::analyzer::analyze;
use clorure::backend::verify::verify_bytecode;
use clorure::backend::{bytecode, rust_backend};
use clorure::bootstrap;
use clorure::env::{AnalysisEnv, CompilerState};
use clorure::forms::{Form, FormKind, Keyword, ReaderMeta, Symbol};
use clorure::reader::read_all;
use clorure::runtime::builtin::BuiltinRegistry;
use clorure::runtime::value::Value;
use clorure::session::Session;

struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn gen_range(&mut self, upper: usize) -> usize {
        (self.next_u64() as usize) % upper
    }

    fn choose<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.gen_range(items.len())]
    }
}

fn gen_source_fragment(rng: &mut SplitMix64) -> String {
    const TOKENS: &[&str] = &[
        "(",
        ")",
        "[",
        "]",
        "{",
        "}",
        " ",
        "\n",
        "\r\n",
        ",",
        ";comment\n",
        ";eof",
        "\"",
        "\"hi\\n\"",
        "\"\\u0041\"",
        "\"\\ud83d\\ude00\"",
        "\"\\ud800\"",
        "'",
        "`",
        "~",
        "~@",
        "^",
        "^:meta ",
        "#_",
        "#?(",
        "#?@(",
        "#{",
        "#(",
        "#tag ",
        "@",
        "\\a",
        "nil",
        "true",
        "false",
        "0",
        "-1",
        "42",
        "-9223372036854775808",
        "9223372036854775808",
        "1.5",
        "123abc",
        "/",
        "//",
        "clrs.core/+",
        "clrs.core//",
        ":kw",
        ":ns/kw",
        ":",
        "::",
        "x",
        "y#",
        "fn",
        "let",
        "if",
        "do",
        "loop",
        "recur",
        "try",
        "catch",
        "finally",
        "throw",
        "def",
        "ns",
    ];

    let pieces = 1 + rng.gen_range(14);
    let mut out = String::new();
    for _ in 0..pieces {
        if rng.gen_range(8) == 0 {
            let code = match rng.gen_range(4) {
                0 => rng.gen_range(0x80) as u32,
                1 => 0x3042 + (rng.gen_range(40) as u32),
                2 => 0x03b1 + (rng.gen_range(20) as u32),
                _ => 0x1f600 + (rng.gen_range(20) as u32),
            };
            if let Some(ch) = char::from_u32(code) {
                out.push(ch);
            }
        } else {
            out.push_str(rng.choose(TOKENS));
        }
    }
    out
}

fn gen_form(rng: &mut SplitMix64, depth: usize) -> Form {
    let meta = ReaderMeta::new(
        1 + rng.gen_range(20),
        1 + rng.gen_range(40),
        1 + rng.gen_range(20),
        1 + rng.gen_range(40),
        Some("pbt.cljc".to_string()),
    );
    if depth == 0 {
        let kind = match rng.gen_range(7) {
            0 => FormKind::Nil,
            1 => FormKind::Bool(rng.gen_range(2) == 0),
            2 => FormKind::Int((rng.next_u64() as i64) % 1024),
            3 => FormKind::String(format!("s{}", rng.gen_range(8))),
            4 => {
                let kw = *rng.choose(&[
                    ":a", ":else", ":ns/else", ":require", ":as", ":refer", ":all",
                ]);
                FormKind::Keyword(Keyword::parse(kw))
            }
            5 => {
                let sym = *rng.choose(&[
                    "x",
                    "y",
                    "&",
                    "/",
                    "+",
                    "inc",
                    "when",
                    "or",
                    "cond",
                    "if",
                    "let",
                    "fn",
                    "do",
                    "loop",
                    "recur",
                    "try",
                    "catch",
                    "finally",
                    "throw",
                    "def",
                    "defmacro",
                    "ns",
                    "quote",
                    "var",
                    "demo.ns/val",
                ]);
                FormKind::Symbol(Symbol::parse(sym))
            }
            _ => FormKind::Vector(Vec::new()),
        };
        return Form::new(kind, meta);
    }

    let kind = match rng.gen_range(10) {
        0..=3 => {
            let head_choices = [
                "if",
                "let",
                "fn",
                "do",
                "loop",
                "recur",
                "try",
                "catch",
                "finally",
                "throw",
                "def",
                "defmacro",
                "defprotocol",
                "extend-type",
                "ns",
                "quote",
                "var",
                "when",
                "or",
                "cond",
                "+",
                "x",
            ];
            let len = rng.gen_range(6);
            let mut items = Vec::with_capacity(len + 1);
            if rng.gen_range(5) != 0 {
                items.push(Form::new(
                    FormKind::Symbol(Symbol::parse(rng.choose(&head_choices))),
                    meta.clone(),
                ));
            }
            for _ in 0..len {
                items.push(gen_form(rng, depth - 1));
            }
            FormKind::List(items)
        }
        4..=5 => {
            let len = rng.gen_range(5);
            let items = (0..len).map(|_| gen_form(rng, depth - 1)).collect();
            FormKind::Vector(items)
        }
        6 => {
            let pairs = rng.gen_range(3);
            let entries = (0..pairs)
                .map(|_| (gen_form(rng, depth - 1), gen_form(rng, depth - 1)))
                .collect();
            FormKind::Map(entries)
        }
        7 => FormKind::Quote(Box::new(gen_form(rng, depth - 1))),
        8 => FormKind::SyntaxQuote(Box::new(gen_form(rng, depth - 1))),
        _ => match rng.gen_range(3) {
            0 => FormKind::Unquote(Box::new(gen_form(rng, depth - 1))),
            1 => FormKind::UnquoteSplicing(Box::new(gen_form(rng, depth - 1))),
            _ => FormKind::TaggedLiteral {
                tag: Symbol::parse("demo/tag"),
                value: Box::new(gen_form(rng, depth - 1)),
            },
        },
    };
    Form::new(kind, meta)
}

#[test]
fn random_strings_compile_to_verified_bytecode() {
    let mut rng = SplitMix64::new(0x517c_c1b7_2722_0a95);
    let base_state = bootstrap::empty_state();

    let mut verified = 0;
    for _ in 0..1_200 {
        let input = gen_source_fragment(&mut rng);
        if let Ok(forms) = read_all(&input) {
            let mut state = base_state.clone();
            for form in forms {
                if let Ok(ast) = analyze(form, &mut state, AnalysisEnv::default()) {
                    verify_bytecode(&bytecode::emit(&ast)).unwrap();
                    verified += 1;
                    let _ = rust_backend::emit(&ast);
                }
            }
        }
    }
    assert!(verified > 0, "no generated source reached the verifier");
}

#[test]
fn random_structured_forms_compile_to_verified_bytecode() {
    let mut rng = SplitMix64::new(0x9e37_79b9_7f4a_7c15);
    let base_state = bootstrap::empty_state();

    let mut verified = 0;
    for case_idx in 0..1_200 {
        let form = gen_form(&mut rng, 1 + (case_idx % 4));
        let mut state: CompilerState = base_state.clone();
        if let Ok(ast) = analyze(form, &mut state, AnalysisEnv::default()) {
            verify_bytecode(&bytecode::emit(&ast)).unwrap();
            verified += 1;
            let _ = rust_backend::emit(&ast);
        }
    }
    assert!(verified > 0, "no generated form reached the verifier");
}

#[test]
fn independent_sessions_produce_deterministic_publics_and_asts() {
    let mut s1 = Session::default();
    let mut s2 = Session::default();

    let mut ns_keys_1: Vec<_> = s1.compiler_state().namespaces.keys().cloned().collect();
    let mut ns_keys_2: Vec<_> = s2.compiler_state().namespaces.keys().cloned().collect();
    ns_keys_1.sort();
    ns_keys_2.sort();
    assert_eq!(ns_keys_1, ns_keys_2);

    for ns in &ns_keys_1 {
        let a1 = s1.compiler_state().namespace_analysis(ns).unwrap();
        let a2 = s2.compiler_state().namespace_analysis(ns).unwrap();
        assert_eq!(a1.publics, a2.publics, "publics differed for {ns}");
    }

    let names = ["a/one", "a/two", "b/one", "c/four", "c/three", "d/five"].map(Symbol::parse);
    let exported = |order: &mut dyn Iterator<Item = &Symbol>| {
        let mut registry = BuiltinRegistry::new();
        for name in order {
            registry.register(name.clone(), Arc::new(|_, _| Ok(Value::Nil)));
        }
        let values = registry.exported_values().into_iter();
        values.map(|(symbol, _)| symbol).collect::<Vec<_>>()
    };
    assert_eq!(exported(&mut names.iter()), names);
    assert_eq!(exported(&mut names.iter().rev()), names);

    let sample = "(ns det.check)
                  (defn tri [n]
                    (loop [i n acc 0]
                      (if (zero? i) acc (recur (dec i) (+ acc i)))))
                  (tri 10)";
    let out1 = s1.analyze_str(sample, AnalysisEnv::default()).unwrap();
    let out2 = s2.analyze_str(sample, AnalysisEnv::default()).unwrap();
    assert_eq!(out1, out2);
}
