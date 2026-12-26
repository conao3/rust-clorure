#![allow(
    clippy::mutable_key_type,
    reason = "functions hash and compare by identity, never by their mutable globals"
)]

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use crate::clorure::backend::bytecode::Closure;
use crate::clorure::error::ClorureError;
use crate::clorure::forms::{Form, FormKind, Keyword, ReaderMeta, Symbol};

pub type MetaMap = BTreeMap<Keyword, Value>;
pub type NativeFn = Arc<dyn Fn(&[Value]) -> Result<Value, ClorureError> + Send + Sync>;

/// Largest collection that is searched linearly instead of through a hash index.
const LINEAR_SEARCH_LIMIT: usize = 8;

#[derive(Debug, Clone)]
pub struct SymbolValue {
    pub symbol: Symbol,
    pub meta: Option<MetaMap>,
}

impl PartialEq for SymbolValue {
    fn eq(&self, other: &Self) -> bool {
        self.symbol == other.symbol
    }
}

impl Eq for SymbolValue {}

#[derive(Debug, Clone, Default)]
pub struct PersistentList {
    pub items: Arc<Vec<Value>>,
    pub meta: Option<MetaMap>,
}

impl PartialEq for PersistentList {
    fn eq(&self, other: &Self) -> bool {
        self.items == other.items
    }
}

impl Eq for PersistentList {}

#[derive(Debug, Clone, Default)]
pub struct PersistentVector {
    pub items: Arc<Vec<Value>>,
    pub meta: Option<MetaMap>,
}

impl PartialEq for PersistentVector {
    fn eq(&self, other: &Self) -> bool {
        self.items == other.items
    }
}

impl Eq for PersistentVector {}

/// Map with unique keys that keeps insertion order for iteration and ignores it for equality.
#[derive(Debug, Clone, Default)]
pub struct PersistentMap {
    pub(super) entries: Arc<Vec<(Value, Value)>>,
    pub meta: Option<MetaMap>,
}

impl PersistentMap {
    /// Builds a map and rejects duplicate keys.
    pub fn new(entries: Vec<(Value, Value)>) -> Result<Self, ClorureError> {
        if let Some(key) = first_duplicate(entries.iter().map(|(key, _)| key)) {
            return Err(ClorureError::runtime(format!("duplicate key: {key}")));
        }
        Ok(Self::from_unique(entries))
    }

    fn from_unique(entries: Vec<(Value, Value)>) -> Self {
        Self {
            entries: Arc::new(entries),
            meta: None,
        }
    }

    pub fn entries(&self) -> &[(Value, Value)] {
        &self.entries
    }

    pub fn get(&self, key: &Value) -> Option<&Value> {
        self.entries
            .iter()
            .find(|(candidate, _)| candidate == key)
            .map(|(_, value)| value)
    }
}

impl PartialEq for PersistentMap {
    fn eq(&self, other: &Self) -> bool {
        if Arc::ptr_eq(&self.entries, &other.entries) {
            return true;
        }
        if self.entries.len() != other.entries.len() {
            return false;
        }
        if self.entries.len() <= LINEAR_SEARCH_LIMIT {
            return self
                .entries
                .iter()
                .all(|(key, value)| other.get(key) == Some(value));
        }
        let index: HashMap<&Value, &Value> = other
            .entries
            .iter()
            .map(|(key, value)| (key, value))
            .collect();
        self.entries
            .iter()
            .all(|(key, value)| index.get(key).is_some_and(|found| *found == value))
    }
}

impl Eq for PersistentMap {}

/// Set with unique elements that keeps insertion order for iteration and ignores it for equality.
#[derive(Debug, Clone, Default)]
pub struct PersistentSet {
    pub(super) entries: Arc<Vec<Value>>,
    pub meta: Option<MetaMap>,
}

impl PersistentSet {
    /// Builds a set and rejects duplicate elements.
    pub fn new(entries: Vec<Value>) -> Result<Self, ClorureError> {
        if let Some(key) = first_duplicate(entries.iter()) {
            return Err(ClorureError::runtime(format!("duplicate key: {key}")));
        }
        Ok(Self {
            entries: Arc::new(entries),
            meta: None,
        })
    }

    pub fn entries(&self) -> &[Value] {
        &self.entries
    }

    pub fn contains(&self, value: &Value) -> bool {
        self.entries.contains(value)
    }
}

impl PartialEq for PersistentSet {
    fn eq(&self, other: &Self) -> bool {
        if Arc::ptr_eq(&self.entries, &other.entries) {
            return true;
        }
        if self.entries.len() != other.entries.len() {
            return false;
        }
        if self.entries.len() <= LINEAR_SEARCH_LIMIT {
            return self.entries.iter().all(|value| other.contains(value));
        }
        let index: HashSet<&Value> = other.entries.iter().collect();
        self.entries.iter().all(|value| index.contains(value))
    }
}

impl Eq for PersistentSet {}

fn first_duplicate<'a>(keys: impl ExactSizeIterator<Item = &'a Value>) -> Option<&'a Value> {
    if keys.len() <= LINEAR_SEARCH_LIMIT {
        let mut seen: Vec<&Value> = Vec::with_capacity(keys.len());
        for key in keys {
            if seen.contains(&key) {
                return Some(key);
            }
            seen.push(key);
        }
        return None;
    }
    let mut seen = HashSet::with_capacity(keys.len());
    keys.into_iter().find(|key| !seen.insert(*key))
}

/// Implementation behind a [`FnValue`].
#[derive(Clone)]
pub enum FnBody {
    /// Rust callback supplied by the core library or the host.
    Native(NativeFn),
    /// Closure compiled from source and executed on the VM frame stack.
    Closure(Arc<Closure>),
}

/// Function value whose equality is the identity of its implementation.
#[derive(Clone)]
pub struct FnValue {
    pub name: Option<Symbol>,
    /// Number of arguments, or `usize::MAX` for variadic and multi-arity functions.
    pub arity: usize,
    pub body: FnBody,
    pub meta: Option<MetaMap>,
}

impl FnValue {
    pub fn native(
        name: Option<Symbol>,
        arity: usize,
        func: impl Fn(&[Value]) -> Result<Value, ClorureError> + Send + Sync + 'static,
    ) -> Self {
        Self {
            name,
            arity,
            body: FnBody::Native(Arc::new(func)),
            meta: None,
        }
    }

    pub fn call(&self, args: &[Value]) -> Result<Value, ClorureError> {
        match &self.body {
            FnBody::Native(func) => func(args),
            FnBody::Closure(closure) => closure.call(args),
        }
    }

    fn identity(&self) -> usize {
        match &self.body {
            FnBody::Native(func) => Arc::as_ptr(func).cast::<()>() as usize,
            FnBody::Closure(closure) => Arc::as_ptr(closure).cast::<()>() as usize,
        }
    }
}

impl std::fmt::Debug for FnValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FnValue")
            .field("name", &self.name)
            .field("arity", &self.arity)
            .field("meta", &self.meta)
            .finish()
    }
}

impl PartialEq for FnValue {
    fn eq(&self, other: &Self) -> bool {
        match (&self.body, &other.body) {
            (FnBody::Native(left), FnBody::Native(right)) => Arc::ptr_eq(left, right),
            (FnBody::Closure(left), FnBody::Closure(right)) => Arc::ptr_eq(left, right),
            _ => false,
        }
    }
}

impl Eq for FnValue {}

/// Runtime value.
///
/// Equality follows Clojure: lists and vectors compare as sequences, maps and sets ignore
/// order, metadata and source spans are ignored, and functions compare by identity.
#[derive(Debug, Clone)]
pub enum Value {
    Nil,
    Bool(bool),
    Int(i64),
    String(String),
    Keyword(Keyword),
    Symbol(SymbolValue),
    List(PersistentList),
    Vector(PersistentVector),
    Map(PersistentMap),
    Set(PersistentSet),
    /// Source form that keeps its span, as passed to macros.
    Form(Box<Form>),
    Fn(FnValue),
    Macro(FnValue),
    OpaqueHandle(u64),
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Nil, Self::Nil) => true,
            (Self::Bool(left), Self::Bool(right)) => left == right,
            (Self::Int(left), Self::Int(right)) => left == right,
            (Self::String(left), Self::String(right)) => left == right,
            (Self::Keyword(left), Self::Keyword(right)) => left == right,
            (Self::Symbol(left), Self::Symbol(right)) => left == right,
            (
                Self::List(PersistentList { items: left, .. })
                | Self::Vector(PersistentVector { items: left, .. }),
                Self::List(PersistentList { items: right, .. })
                | Self::Vector(PersistentVector { items: right, .. }),
            ) => left == right,
            (Self::Map(left), Self::Map(right)) => left == right,
            (Self::Set(left), Self::Set(right)) => left == right,
            (Self::Fn(left), Self::Fn(right)) | (Self::Macro(left), Self::Macro(right)) => {
                left == right
            }
            (Self::OpaqueHandle(left), Self::OpaqueHandle(right)) => left == right,
            (Self::Form(left), Self::Form(right)) => left.data_eq(right),
            (Self::Form(form), value) | (value, Self::Form(form)) => {
                match Self::unchecked_from_form(form) {
                    Self::Form(_) => false,
                    data => data == *value,
                }
            }
            _ => false,
        }
    }
}

impl Eq for Value {}

impl Hash for Value {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::Nil => state.write_u8(0),
            Self::Bool(value) => {
                state.write_u8(1);
                value.hash(state);
            }
            Self::Int(value) => {
                state.write_u8(2);
                value.hash(state);
            }
            Self::String(value) => {
                state.write_u8(3);
                value.hash(state);
            }
            Self::Keyword(value) => {
                state.write_u8(4);
                value.hash(state);
            }
            Self::Symbol(value) => {
                state.write_u8(5);
                value.symbol.hash(state);
            }
            Self::List(PersistentList { items, .. })
            | Self::Vector(PersistentVector { items, .. }) => {
                state.write_u8(6);
                items.hash(state);
            }
            Self::Map(map) => {
                state.write_u8(7);
                state.write_u64(unordered_hash(map.entries.iter()));
            }
            Self::Set(set) => {
                state.write_u8(8);
                state.write_u64(unordered_hash(set.entries.iter()));
            }
            Self::Fn(function) => {
                state.write_u8(9);
                state.write_usize(function.identity());
            }
            Self::Macro(function) => {
                state.write_u8(10);
                state.write_usize(function.identity());
            }
            Self::OpaqueHandle(handle) => {
                state.write_u8(11);
                handle.hash(state);
            }
            Self::Form(form) => match Self::unchecked_from_form(form) {
                Self::Form(_) => state.write_u8(12),
                data => data.hash(state),
            },
        }
    }
}

fn unordered_hash<T: Hash>(items: impl Iterator<Item = T>) -> u64 {
    items.fold(0u64, |acc, item| {
        let mut hasher = DefaultHasher::new();
        item.hash(&mut hasher);
        acc.wrapping_add(hasher.finish())
    })
}

impl std::fmt::Display for Value {
    /// Prints the value the way source text spells it, with strings quoted and escaped.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Nil => f.write_str("nil"),
            Self::Bool(value) => write!(f, "{value}"),
            Self::Int(value) => write!(f, "{value}"),
            Self::String(value) => write_string_literal(f, value),
            Self::Keyword(value) => write!(f, "{value}"),
            Self::Symbol(value) => write!(f, "{}", value.symbol),
            Self::List(list) => write_items(f, "(", &list.items, ")"),
            Self::Vector(vector) => write_items(f, "[", &vector.items, "]"),
            Self::Map(map) => {
                f.write_str("{")?;
                for (idx, (key, value)) in map.entries.iter().enumerate() {
                    if idx > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{key} {value}")?;
                }
                f.write_str("}")
            }
            Self::Set(set) => write_items(f, "#{", &set.entries, "}"),
            Self::Form(form) => match &form.value {
                FormKind::TaggedLiteral { tag, value } => {
                    write!(f, "#{tag} {}", Self::unchecked_from_form(value))
                }
                FormKind::SyntaxQuote(inner) => {
                    write!(f, "`{}", Self::unchecked_from_form(inner))
                }
                FormKind::Unquote(inner) => write!(f, "~{}", Self::unchecked_from_form(inner)),
                FormKind::UnquoteSplicing(inner) => {
                    write!(f, "~@{}", Self::unchecked_from_form(inner))
                }
                _ => Self::unchecked_from_form(form).fmt(f),
            },
            Self::Fn(function) => write_function(f, "fn", function),
            Self::Macro(function) => write_function(f, "macro", function),
            Self::OpaqueHandle(handle) => write!(f, "#<handle {handle}>"),
        }
    }
}

fn write_items(
    f: &mut std::fmt::Formatter<'_>,
    open: &str,
    items: &[Value],
    close: &str,
) -> std::fmt::Result {
    f.write_str(open)?;
    for (idx, item) in items.iter().enumerate() {
        if idx > 0 {
            f.write_str(" ")?;
        }
        write!(f, "{item}")?;
    }
    f.write_str(close)
}

fn write_function(
    f: &mut std::fmt::Formatter<'_>,
    kind: &str,
    function: &FnValue,
) -> std::fmt::Result {
    match &function.name {
        Some(name) => write!(f, "#<{kind} {name}>"),
        None => write!(f, "#<{kind}>"),
    }
}

fn write_string_literal(f: &mut std::fmt::Formatter<'_>, value: &str) -> std::fmt::Result {
    f.write_str("\"")?;
    for ch in value.chars() {
        match ch {
            '"' => f.write_str("\\\"")?,
            '\\' => f.write_str("\\\\")?,
            '\n' => f.write_str("\\n")?,
            '\r' => f.write_str("\\r")?,
            '\t' => f.write_str("\\t")?,
            '\u{0008}' => f.write_str("\\b")?,
            '\u{000C}' => f.write_str("\\f")?,
            ch if ch.is_ascii_control() => write!(f, "\\u{:04x}", u32::from(ch))?,
            ch => write!(f, "{ch}")?,
        }
    }
    f.write_str("\"")
}

impl Value {
    pub fn symbol(symbol: Symbol) -> Self {
        Self::Symbol(SymbolValue { symbol, meta: None })
    }

    pub fn list(items: Vec<Value>) -> Self {
        Self::List(PersistentList {
            items: Arc::new(items),
            meta: None,
        })
    }

    pub fn vector(items: Vec<Value>) -> Self {
        Self::Vector(PersistentVector {
            items: Arc::new(items),
            meta: None,
        })
    }

    /// Builds a map and rejects duplicate keys.
    pub fn map(entries: Vec<(Value, Value)>) -> Result<Self, ClorureError> {
        PersistentMap::new(entries).map(Self::Map)
    }

    /// Builds a set and rejects duplicate elements.
    pub fn set(entries: Vec<Value>) -> Result<Self, ClorureError> {
        PersistentSet::new(entries).map(Self::Set)
    }

    /// Returns false for `nil` and `false`, and true for every other value.
    pub fn is_truthy(&self) -> bool {
        match self {
            Self::Nil | Self::Bool(false) => false,
            Self::Form(form) => !matches!(form.value, FormKind::Nil | FormKind::Bool(false)),
            _ => true,
        }
    }

    pub fn with_meta(self, meta: MetaMap) -> Self {
        let meta = Some(meta);
        match self {
            Self::Symbol(symbol) => Self::Symbol(SymbolValue { meta, ..symbol }),
            Self::List(list) => Self::List(PersistentList { meta, ..list }),
            Self::Vector(vector) => Self::Vector(PersistentVector { meta, ..vector }),
            Self::Map(map) => Self::Map(PersistentMap { meta, ..map }),
            Self::Set(set) => Self::Set(PersistentSet { meta, ..set }),
            Self::Fn(function) => Self::Fn(FnValue { meta, ..function }),
            Self::Macro(function) => Self::Macro(FnValue { meta, ..function }),
            other => other,
        }
    }

    pub fn meta(&self) -> Option<&MetaMap> {
        match self {
            Self::Symbol(symbol) => symbol.meta.as_ref(),
            Self::List(list) => list.meta.as_ref(),
            Self::Vector(vector) => vector.meta.as_ref(),
            Self::Map(map) => map.meta.as_ref(),
            Self::Set(set) => set.meta.as_ref(),
            Self::Fn(function) | Self::Macro(function) => function.meta.as_ref(),
            _ => None,
        }
    }

    /// Calls a function, or looks a keyword up in its first argument.
    pub fn invoke(&self, args: &[Value]) -> Result<Value, ClorureError> {
        match self {
            Self::Fn(function) | Self::Macro(function) => function.call(args),
            Self::Keyword(keyword) => match args {
                [collection] => Ok(collection.get(self).unwrap_or(Self::Nil)),
                [collection, default] => {
                    Ok(collection.get(self).unwrap_or_else(|| default.clone()))
                }
                _ => Err(ClorureError::runtime(format!(
                    "keyword '{keyword}' expects a collection and an optional default"
                ))),
            },
            other => Err(ClorureError::runtime(format!(
                "cannot call non-function value '{other}'"
            ))),
        }
    }

    /// Looks up a map key, a set element, or a vector index.
    pub fn get(&self, key: &Value) -> Option<Value> {
        match self.opened().as_ref() {
            Self::Map(map) => map.get(key).cloned(),
            Self::Set(set) => set.entries.iter().find(|entry| *entry == key).cloned(),
            Self::Vector(vector) => {
                let Self::Int(index) = key else {
                    return None;
                };
                vector.items.get(usize::try_from(*index).ok()?).cloned()
            }
            _ => None,
        }
    }

    /// Returns the elements of a seqable value, with `nil` as the empty sequence.
    pub fn seq_items(&self) -> Option<Vec<Value>> {
        match self.opened().as_ref() {
            Self::Nil => Some(Vec::new()),
            Self::List(PersistentList { items, .. })
            | Self::Vector(PersistentVector { items, .. }) => Some(items.as_ref().clone()),
            Self::Map(map) => Some(
                map.entries
                    .iter()
                    .map(|(key, value)| Self::vector(vec![key.clone(), value.clone()]))
                    .collect(),
            ),
            Self::Set(set) => Some(set.entries.as_ref().clone()),
            _ => None,
        }
    }

    /// Exposes the outermost level of a source form as a value and keeps spans on nested forms.
    pub fn opened(&self) -> Cow<'_, Value> {
        let Self::Form(form) = self else {
            return Cow::Borrowed(self);
        };
        let items = |items: &[Form]| items.iter().map(Self::macro_argument).collect::<Vec<_>>();
        Cow::Owned(match &form.value {
            FormKind::List(forms) => Self::list(items(forms)),
            FormKind::Vector(forms) => Self::vector(items(forms)),
            FormKind::Map(entries) => Self::Map(PersistentMap::from_unique(
                entries
                    .iter()
                    .map(|(key, value)| (Self::macro_argument(key), Self::macro_argument(value)))
                    .collect(),
            )),
            FormKind::Quote(inner) => Self::list(vec![
                Self::symbol(Symbol::new(None, "quote")),
                Self::macro_argument(inner),
            ]),
            FormKind::TaggedLiteral { .. }
            | FormKind::SyntaxQuote(_)
            | FormKind::Unquote(_)
            | FormKind::UnquoteSplicing(_) => return Cow::Borrowed(self),
            _ => Self::unchecked_from_form(form),
        })
    }

    /// Converts a form into the argument a source-defined macro receives: literals become plain
    /// values, while symbols and compound forms keep their spans.
    pub fn macro_argument(form: &Form) -> Self {
        match form.value {
            FormKind::Nil
            | FormKind::Bool(_)
            | FormKind::Int(_)
            | FormKind::String(_)
            | FormKind::Keyword(_) => Self::unchecked_from_form(form),
            _ => Self::Form(Box::new(form.clone())),
        }
    }

    /// Converts a form into the data that quoting it yields, and rejects duplicate map keys.
    pub fn from_form(form: &Form) -> Result<Self, ClorureError> {
        Self::convert_form(form, &PersistentMap::new)
    }

    fn unchecked_from_form(form: &Form) -> Self {
        Self::convert_form(form, &|entries| Ok(PersistentMap::from_unique(entries)))
            .expect("unchecked map construction cannot fail")
    }

    fn convert_form(
        form: &Form,
        make_map: &dyn Fn(Vec<(Value, Value)>) -> Result<PersistentMap, ClorureError>,
    ) -> Result<Self, ClorureError> {
        let convert = |form: &Form| Self::convert_form(form, make_map);
        Ok(match &form.value {
            FormKind::Nil => Self::Nil,
            FormKind::Bool(value) => Self::Bool(*value),
            FormKind::Int(value) => Self::Int(*value),
            FormKind::String(value) => Self::String(value.clone()),
            FormKind::Keyword(value) => Self::Keyword(value.clone()),
            FormKind::Symbol(value) => Self::symbol(value.clone()),
            FormKind::List(items) => {
                Self::list(items.iter().map(convert).collect::<Result<_, _>>()?)
            }
            FormKind::Vector(items) => {
                Self::vector(items.iter().map(convert).collect::<Result<_, _>>()?)
            }
            FormKind::Map(entries) => Self::Map(make_map(
                entries
                    .iter()
                    .map(|(key, value)| Ok((convert(key)?, convert(value)?)))
                    .collect::<Result<_, ClorureError>>()?,
            )?),
            FormKind::Quote(inner) => Self::list(vec![
                Self::symbol(Symbol::new(None, "quote")),
                convert(inner)?,
            ]),
            FormKind::SyntaxQuote(_)
            | FormKind::Unquote(_)
            | FormKind::UnquoteSplicing(_)
            | FormKind::TaggedLiteral { .. } => Self::Form(Box::new(form.clone())),
        })
    }

    pub fn into_form(self, meta: ReaderMeta) -> Result<Form, ClorureError> {
        let convert = |items: &[Value]| {
            items
                .iter()
                .map(|item| item.clone().into_form(meta.clone()))
                .collect::<Result<Vec<_>, _>>()
        };
        let kind = match self {
            Self::Nil => FormKind::Nil,
            Self::Bool(value) => FormKind::Bool(value),
            Self::Int(value) => FormKind::Int(value),
            Self::String(value) => FormKind::String(value),
            Self::Keyword(value) => FormKind::Keyword(value),
            Self::Symbol(value) => FormKind::Symbol(value.symbol),
            Self::List(value) => FormKind::List(convert(&value.items)?),
            Self::Vector(value) => FormKind::Vector(convert(&value.items)?),
            Self::Map(value) => FormKind::Map(
                value
                    .entries
                    .iter()
                    .cloned()
                    .map(|(key, value)| {
                        Ok((key.into_form(meta.clone())?, value.into_form(meta.clone())?))
                    })
                    .collect::<Result<_, ClorureError>>()?,
            ),
            Self::Form(form) => return Ok(*form),
            Self::Set(_) | Self::Fn(_) | Self::Macro(_) | Self::OpaqueHandle(_) => {
                return Err(ClorureError::runtime(
                    "value cannot be converted into a reader form",
                ));
            }
        };
        Ok(Form::new(kind, meta))
    }
}
