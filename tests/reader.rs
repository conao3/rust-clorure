use std::collections::HashMap;
use std::sync::Arc;

use clorure::forms::{FormKind, Symbol};
use clorure::reader::{Reader, ReaderOptions, read_all, read_all_with_options};

#[test]
fn reads_scalars_with_metadata() {
    let forms = read_all("(foo 42 :kw \"bar\")").unwrap();
    let list = &forms[0];
    assert_eq!(list.meta.line, 1);
    assert_eq!(list.meta.column, 1);
    assert_eq!(list.meta.end_line, 1);
    assert_eq!(list.meta.end_column, 18);

    let items = match &list.value {
        FormKind::List(items) => items,
        other => panic!("expected list, got {other:?}"),
    };
    assert_eq!(items.len(), 4);
    assert!(matches!(items[1].value, FormKind::Int(42)));
    assert!(matches!(items[2].value, FormKind::Keyword(_)));
    assert!(matches!(items[3].value, FormKind::String(_)));
}

#[test]
fn incremental_reader_returns_one_form_at_a_time() {
    let mut reader = Reader::new("foo bar");
    let first = reader.read_form().unwrap().unwrap();
    let second = reader.read_form().unwrap().unwrap();
    let end = reader.read_form().unwrap();

    assert!(matches!(first.value, FormKind::Symbol(_)));
    assert!(matches!(second.value, FormKind::Symbol(_)));
    assert!(end.is_none());
}

#[test]
fn reader_conditional_prefers_clorure_then_clj() {
    let forms = read_all("#?(:clj 1 :clorure 2)").unwrap();
    assert_eq!(forms.len(), 1);
    assert!(matches!(forms[0].value, FormKind::Int(2)));

    let fallback = read_all("#?(:clj 7)").unwrap();
    assert!(matches!(fallback[0].value, FormKind::Int(7)));
}

#[test]
fn reader_conditional_splicing_works_inside_collections() {
    let forms = read_all("[1 #?@(:clorure [2 3]) 4]").unwrap();
    let vector = match &forms[0].value {
        FormKind::Vector(items) => items,
        other => panic!("expected vector, got {other:?}"),
    };

    let ints: Vec<i64> = vector
        .iter()
        .map(|form| match form.value {
            FormKind::Int(value) => value,
            ref other => panic!("expected int, got {other:?}"),
        })
        .collect();
    assert_eq!(ints, vec![1, 2, 3, 4]);
}

#[test]
fn syntax_quote_qualifies_symbols_and_expands_gensyms() {
    let options = ReaderOptions {
        current_ns: "demo.core".to_string(),
        ..ReaderOptions::default()
    };
    let forms = read_all_with_options("`(foo bar# ~baz)", options).unwrap();

    let syntax = match &forms[0].value {
        FormKind::SyntaxQuote(inner) => inner,
        other => panic!("expected syntax quote, got {other:?}"),
    };

    let items = match &syntax.value {
        FormKind::List(items) => items,
        other => panic!("expected list inside syntax quote, got {other:?}"),
    };

    match &items[0].value {
        FormKind::Symbol(symbol) => assert_eq!(symbol.to_string(), "demo.core/foo"),
        other => panic!("expected qualified symbol, got {other:?}"),
    }

    match &items[1].value {
        FormKind::Symbol(symbol) => {
            assert_eq!(symbol.namespace(), None);
            assert!(symbol.name().starts_with("bar__gensym__"));
        }
        other => panic!("expected gensym symbol, got {other:?}"),
    }

    match &items[2].value {
        FormKind::Unquote(inner) => match &inner.value {
            FormKind::Symbol(symbol) => assert_eq!(symbol.to_string(), "baz"),
            other => panic!("expected symbol inside unquote, got {other:?}"),
        },
        other => panic!("expected unquote, got {other:?}"),
    }
}

#[test]
fn tagged_literal_registry_can_transform_values() {
    let mut registry = HashMap::new();
    registry.insert(
        "inst".to_string(),
        Arc::new(|value, meta| {
            Ok(clorure::forms::Form::new(
                FormKind::TaggedLiteral {
                    tag: Symbol::parse("tagged/inst"),
                    value: Box::new(value),
                },
                meta,
            ))
        }) as _,
    );
    let options = ReaderOptions {
        tagged_literals: registry,
        ..ReaderOptions::default()
    };

    let forms = read_all_with_options("#inst \"2024-01-01T00:00:00Z\"", options).unwrap();
    match &forms[0].value {
        FormKind::TaggedLiteral { tag, value } => {
            assert_eq!(tag.to_string(), "tagged/inst");
            assert!(matches!(value.value, FormKind::String(_)));
        }
        other => panic!("expected tagged literal, got {other:?}"),
    }
}

#[test]
fn metadata_reader_macro_desugars_into_with_meta_call() {
    let forms = read_all("^:private foo ^String bar ^{:tag :demo} [1 2]").unwrap();

    let private_meta = match &forms[0].value {
        FormKind::List(items) => items,
        other => panic!("expected metadata list, got {other:?}"),
    };
    assert!(matches!(private_meta[0].value, FormKind::Symbol(_)));
    assert!(matches!(private_meta[1].value, FormKind::Symbol(_)));
    match &private_meta[2].value {
        FormKind::Map(entries) => {
            assert_eq!(entries.len(), 1);
            assert!(matches!(entries[0].0.value, FormKind::Keyword(_)));
            assert!(matches!(entries[0].1.value, FormKind::Bool(true)));
        }
        other => panic!("expected metadata map, got {other:?}"),
    }

    let tag_meta = match &forms[1].value {
        FormKind::List(items) => items,
        other => panic!("expected metadata list, got {other:?}"),
    };
    match &tag_meta[2].value {
        FormKind::Map(entries) => {
            assert_eq!(entries.len(), 1);
            assert!(matches!(entries[0].0.value, FormKind::Keyword(_)));
            assert!(matches!(
                &entries[0].1.value,
                FormKind::Quote(tag) if matches!(tag.value, FormKind::Symbol(_))
            ));
        }
        other => panic!("expected metadata map, got {other:?}"),
    }

    let explicit_meta = match &forms[2].value {
        FormKind::List(items) => items,
        other => panic!("expected metadata list, got {other:?}"),
    };
    match &explicit_meta[2].value {
        FormKind::Map(entries) => assert_eq!(entries.len(), 1),
        other => panic!("expected explicit metadata map, got {other:?}"),
    }
}

#[test]
fn discards_forms_between_comments_quotes_and_map_entries() {
    let mut reader = Reader::new("#_ #_ 1 2\n' #_ :skip :keep\n{:a #_ [0] +3 #_ :unused} #_ nil");
    let quoted = reader.read_form().unwrap().unwrap();
    let FormKind::Quote(inner) = quoted.value else {
        panic!("expected quote");
    };
    assert!(matches!(&inner.value, FormKind::Keyword(k) if k.name() == "keep"));
    assert_eq!((quoted.meta.line, quoted.meta.column), (2, 1));

    let map = reader.read_form().unwrap().unwrap();
    let FormKind::Map(entries) = map.value else {
        panic!("expected map");
    };
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].1.value, FormKind::Int(3));
    assert!(reader.read_form().unwrap().is_none());
    let error = read_all("1\n #_ ; no form").unwrap_err();
    assert!(error.message.contains("discard requires a following form"));
    assert_eq!((error.meta.line, error.meta.column), (2, 2));
    assert!(
        read_all("[#_ (1] ]")
            .unwrap_err()
            .message
            .contains("unexpected delimiter")
    );
}

#[test]
fn discarded_tagged_literals_do_not_invoke_registered_handlers() {
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let observed = Arc::clone(&calls);
    let options = ReaderOptions {
        tagged_literals: HashMap::from([(
            "demo".to_string(),
            Arc::new(move |form, _meta| {
                observed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Ok(form)
            }) as _,
        )]),
        ..ReaderOptions::default()
    };
    let forms = read_all_with_options("#_ [#demo 1 #?(:cljs #demo 2)] #demo 3", options).unwrap();
    assert_eq!(forms.len(), 1);
    assert_eq!(forms[0].value, FormKind::Int(3));
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[test]
fn string_escapes_decode_unicode_scalars_and_preserve_source_spans() {
    let forms = read_all(
        r#""é\u0061\uD83D\uDE00\b\f\t\n\"\\"
42"#,
    )
    .unwrap();
    assert_eq!(
        forms[0].value,
        FormKind::String("éa😀\u{8}\u{c}\t\n\"\\".into())
    );
    assert_eq!((forms[0].meta.line, forms[0].meta.column), (1, 1));
    assert_eq!(forms[1].meta.line, 2);
    assert_eq!(forms[1].meta.column, 1);
}

#[test]
fn malformed_escapes_report_the_backslash_location() {
    for (source, message) in [
        (r#""x\q""#, "unsupported string escape"),
        (r#""x\u0z00""#, "four hexadecimal digits"),
        (r#""x\u001""#, "four hexadecimal digits"),
        (r#""x\uD800""#, "expected a low surrogate"),
        (r#""x\uD800\u0061""#, "expected a low surrogate"),
        (r#""x\uDC00""#, "invalid Unicode escape"),
        ("\"x\\", "unterminated escape sequence"),
    ] {
        let error = read_all(source).unwrap_err();
        assert!(error.message.contains(message), "{source}: {error}");
        assert_eq!((error.meta.line, error.meta.column), (1, 3), "{source}");
    }
}

#[test]
fn map_splicing_checks_parity_and_does_not_match_qualified_features() {
    let form = read_all("{:x 1 #?@(:compat/clorure [:ignored 7] :clj [:y 2])}")
        .unwrap()
        .remove(0);
    let FormKind::Map(entries) = form.value else {
        panic!("expected map");
    };
    assert_eq!(entries.len(), 2);
    assert!(matches!(&entries[1].0.value, FormKind::Keyword(k) if k.name() == "y"));
    assert_eq!(entries[1].1.value, FormKind::Int(2));
    assert!(
        read_all("{#?@(:clj [:y])}")
            .unwrap_err()
            .message
            .contains("even number")
    );
    assert!(
        read_all("#?@(:clj [1])")
            .unwrap_err()
            .message
            .contains("inside collections")
    );
    assert!(
        read_all("[#?@(:clj 1)]")
            .unwrap_err()
            .message
            .contains("list or vector")
    );
}

#[test]
fn deeply_nested_input_returns_depth_error_instead_of_overflowing_stack() {
    let deep = "[".repeat(100_000);
    let error = read_all(&deep).unwrap_err();
    assert!(
        error.message.contains("maximum reader nesting depth"),
        "{error}"
    );
}

#[test]
fn slash_symbol_is_unqualified_and_invalid_literals_fail() {
    let slash = Symbol::parse("/");
    assert_eq!(slash.namespace(), None);
    assert_eq!(slash.name(), "/");

    let forms = read_all("/ clrs.core//").unwrap();
    assert_eq!(forms[0].value, FormKind::Symbol(Symbol::new(None, "/")));
    assert_eq!(
        forms[1].value,
        FormKind::Symbol(Symbol::new(Some("clrs.core".to_string()), "/"))
    );

    for bad in [
        "#{1 2}", "#(1)", "\\a", "@x", "1.5", "123abc", ":", "::", ":/a", ":a/", "://", "/a", "a/",
        "//", "a/b/c",
    ] {
        assert!(read_all(bad).is_err(), "expected reader error for {bad:?}");
    }
}

#[test]
fn reader_handles_int_bounds_empty_map_nested_discard_splice_crlf_and_trailing_comment() {
    let min_form = read_all("-9223372036854775808").unwrap();
    assert_eq!(min_form[0].value, FormKind::Int(i64::MIN));
    assert!(read_all("9223372036854775808").is_err());

    let empty_map = read_all("{}").unwrap();
    assert_eq!(empty_map[0].value, FormKind::Map(Vec::new()));

    let nested =
        read_all("#_ #_ 10 20 [1 #?@(:clorure [2 #_ 99 #?@(:clorure [3 4])] :clj [0]) 5]").unwrap();
    assert_eq!(nested.len(), 1);
    match &nested[0].value {
        FormKind::Vector(items) => {
            let ints: Vec<_> = items
                .iter()
                .map(|f| match f.value {
                    FormKind::Int(v) => v,
                    ref other => panic!("expected int, got {other:?}"),
                })
                .collect();
            assert_eq!(ints, vec![1, 2, 3, 4, 5]);
        }
        other => panic!("expected vector, got {other:?}"),
    }

    let crlf_forms = read_all("alpha\r\n  beta\r\n:gamma").unwrap();
    assert_eq!((crlf_forms[0].meta.line, crlf_forms[0].meta.column), (1, 1));
    assert_eq!((crlf_forms[1].meta.line, crlf_forms[1].meta.column), (2, 3));
    assert_eq!((crlf_forms[2].meta.line, crlf_forms[2].meta.column), (3, 1));

    let trailing_comment = read_all("42 ; comment right until EOF").unwrap();
    assert_eq!(trailing_comment.len(), 1);
    assert_eq!(trailing_comment[0].value, FormKind::Int(42));
}
