use clorure::forms::{Keyword, Symbol};
use clorure::runtime::value::{FnValue, MetaMap, Value};

#[test]
fn runtime_values_support_metadata_and_sequence_access() {
    let mut meta = MetaMap::new();
    meta.insert(Keyword::parse(":doc"), Value::String("vector".to_string()));
    let value = Value::vector(vec![Value::Int(1), Value::Int(2)]).with_meta(meta.clone());

    assert_eq!(value.meta(), Some(&meta));
    assert_eq!(value.seq_items(), Some(vec![Value::Int(1), Value::Int(2)]));
    assert_eq!(Value::Nil.seq_items(), Some(Vec::new()));
    assert_eq!(Value::Int(1).seq_items(), None);
}

#[test]
fn runtime_functions_are_invokable() {
    let function = Value::Fn(FnValue::native(
        Some(Symbol::parse("demo/inc")),
        1,
        |args| match args {
            [Value::Int(value)] => Ok(Value::Int(value + 1)),
            _ => Err(clorure::ClorureError::runtime("bad args")),
        },
    ));

    assert_eq!(function.invoke(&[Value::Int(1)]).unwrap(), Value::Int(2));
}
