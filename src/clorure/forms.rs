use std::collections::HashSet;
use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicUsize, Ordering};

static GENSYM_COUNTER: AtomicUsize = AtomicUsize::new(0);

/// Names the analyzer treats as syntax, which syntax-quote leaves unqualified.
pub const SPECIAL_FORMS: &[&str] = &[
    "&",
    "catch",
    "def",
    "defmacro",
    "defprotocol",
    "do",
    "extend-type",
    "finally",
    "fn",
    "if",
    "let",
    "loop",
    "ns",
    "quote",
    "recur",
    "throw",
    "try",
    "var",
];

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Symbol {
    namespace: Option<String>,
    name: String,
}

impl Symbol {
    pub fn new(namespace: Option<String>, name: impl Into<String>) -> Self {
        Self {
            namespace,
            name: name.into(),
        }
    }

    /// Returns a symbol whose name is unique within the process.
    pub fn gensym(prefix: &str) -> Self {
        let id = GENSYM_COUNTER.fetch_add(1, Ordering::Relaxed) + 1;
        Self::new(None, format!("{prefix}__gensym__{id}"))
    }

    pub fn parse(input: &str) -> Self {
        if input == "/" {
            return Self::new(None, "/");
        }
        if let Some((namespace, name)) = input.split_once('/') {
            Self::new(Some(namespace.to_string()), name.to_string())
        } else {
            Self::new(None, input.to_string())
        }
    }

    pub fn namespace(&self) -> Option<&str> {
        self.namespace.as_deref()
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn is_qualified(&self) -> bool {
        self.namespace.is_some()
    }

    pub fn qualify(&self, namespace: impl Into<String>) -> Self {
        if self.is_qualified() {
            self.clone()
        } else {
            Self::new(Some(namespace.into()), self.name.clone())
        }
    }
}

impl fmt::Display for Symbol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.namespace {
            Some(namespace) => write!(f, "{namespace}/{}", self.name),
            None => write!(f, "{}", self.name),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Keyword {
    namespace: Option<String>,
    name: String,
}

impl Keyword {
    pub fn new(namespace: Option<String>, name: impl Into<String>) -> Self {
        Self {
            namespace,
            name: name.into(),
        }
    }

    pub fn parse(input: &str) -> Self {
        let raw = input.strip_prefix(':').unwrap_or(input);
        if let Some((namespace, name)) = raw.split_once('/') {
            Self::new(Some(namespace.to_string()), name.to_string())
        } else {
            Self::new(None, raw.to_string())
        }
    }

    pub fn namespace(&self) -> Option<&str> {
        self.namespace.as_deref()
    }

    pub fn name(&self) -> &str {
        &self.name
    }
}

impl fmt::Display for Keyword {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.namespace {
            Some(namespace) => write!(f, ":{namespace}/{}", self.name),
            None => write!(f, ":{}", self.name),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReaderMeta {
    pub line: usize,
    pub column: usize,
    pub end_line: usize,
    pub end_column: usize,
    pub file: Option<String>,
}

impl ReaderMeta {
    pub fn new(
        line: usize,
        column: usize,
        end_line: usize,
        end_column: usize,
        file: Option<String>,
    ) -> Self {
        Self {
            line,
            column,
            end_line,
            end_column,
            file,
        }
    }
}

impl fmt::Display for ReaderMeta {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(file) = &self.file {
            write!(f, "{file}:")?;
        }
        write!(f, "{}:{}", self.line, self.column)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Form {
    pub value: FormKind,
    pub meta: ReaderMeta,
}

impl Form {
    pub fn new(value: FormKind, meta: ReaderMeta) -> Self {
        Self { value, meta }
    }

    pub fn symbol(namespace: Option<String>, name: impl Into<String>, meta: ReaderMeta) -> Self {
        Self::new(FormKind::Symbol(Symbol::new(namespace, name)), meta)
    }

    pub fn keyword(namespace: Option<String>, name: impl Into<String>, meta: ReaderMeta) -> Self {
        Self::new(FormKind::Keyword(Keyword::new(namespace, name)), meta)
    }

    /// Compares the data two forms denote: spans are ignored, lists and vectors compare as
    /// sequences, and map entries compare regardless of order.
    pub fn data_eq(&self, other: &Self) -> bool {
        DataKey(self) == DataKey(other)
    }

    /// Returns the first form that denotes the same data as an earlier one.
    pub fn first_duplicate<'a>(forms: impl Iterator<Item = &'a Self>) -> Option<&'a Self> {
        let mut seen = HashSet::new();
        forms.into_iter().find(|form| !seen.insert(DataKey(form)))
    }
}

struct DataKey<'a>(&'a Form);

impl PartialEq for DataKey<'_> {
    fn eq(&self, other: &Self) -> bool {
        let same = |left: &Form, right: &Form| DataKey(left) == DataKey(right);
        match (&self.0.value, &other.0.value) {
            (FormKind::Nil, FormKind::Nil) => true,
            (FormKind::Bool(left), FormKind::Bool(right)) => left == right,
            (FormKind::Int(left), FormKind::Int(right)) => left == right,
            (FormKind::String(left), FormKind::String(right)) => left == right,
            (FormKind::Keyword(left), FormKind::Keyword(right)) => left == right,
            (FormKind::Symbol(left), FormKind::Symbol(right)) => left == right,
            (
                FormKind::List(left) | FormKind::Vector(left),
                FormKind::List(right) | FormKind::Vector(right),
            ) => {
                left.len() == right.len()
                    && left
                        .iter()
                        .zip(right)
                        .all(|(left, right)| same(left, right))
            }
            (FormKind::Map(left), FormKind::Map(right)) => {
                let index: std::collections::HashMap<_, _> = right
                    .iter()
                    .map(|(key, value)| (DataKey(key), value))
                    .collect();
                left.len() == right.len()
                    && left.iter().all(|(key, value)| {
                        index
                            .get(&DataKey(key))
                            .is_some_and(|other| same(value, other))
                    })
            }
            (FormKind::Quote(left), FormKind::Quote(right))
            | (FormKind::SyntaxQuote(left), FormKind::SyntaxQuote(right))
            | (FormKind::Unquote(left), FormKind::Unquote(right))
            | (FormKind::UnquoteSplicing(left), FormKind::UnquoteSplicing(right)) => {
                same(left, right)
            }
            // `'x` denotes the list `(quote x)`.
            (FormKind::Quote(inner), FormKind::List(items) | FormKind::Vector(items))
            | (FormKind::List(items) | FormKind::Vector(items), FormKind::Quote(inner)) => {
                matches!(items.as_slice(), [head, quoted]
                    if is_quote_symbol(head) && same(inner, quoted))
            }
            (
                FormKind::TaggedLiteral { tag, value },
                FormKind::TaggedLiteral {
                    tag: other_tag,
                    value: other_value,
                },
            ) => tag == other_tag && same(value, other_value),
            _ => false,
        }
    }
}

impl Eq for DataKey<'_> {}

impl Hash for DataKey<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match &self.0.value {
            FormKind::Nil => state.write_u8(0),
            FormKind::Bool(value) => (1u8, value).hash(state),
            FormKind::Int(value) => (2u8, value).hash(state),
            FormKind::String(value) => (3u8, value).hash(state),
            FormKind::Keyword(value) => (4u8, value).hash(state),
            FormKind::Symbol(value) => (5u8, value).hash(state),
            FormKind::List(items) | FormKind::Vector(items) => {
                (6u8, items.len()).hash(state);
                for item in items {
                    DataKey(item).hash(state);
                }
            }
            FormKind::Map(entries) => {
                let combined = entries.iter().fold(0u64, |acc, (key, value)| {
                    let mut hasher = DefaultHasher::new();
                    DataKey(key).hash(&mut hasher);
                    DataKey(value).hash(&mut hasher);
                    acc.wrapping_add(hasher.finish())
                });
                (7u8, combined).hash(state);
            }
            FormKind::Quote(inner) => {
                (6u8, 2usize).hash(state);
                (5u8, Symbol::new(None, "quote")).hash(state);
                DataKey(inner).hash(state);
            }
            FormKind::SyntaxQuote(inner) => (8u8, DataKey(inner)).hash(state),
            FormKind::Unquote(inner) => (9u8, DataKey(inner)).hash(state),
            FormKind::UnquoteSplicing(inner) => (10u8, DataKey(inner)).hash(state),
            FormKind::TaggedLiteral { tag, value } => (11u8, tag, DataKey(value)).hash(state),
        }
    }
}

fn is_quote_symbol(form: &Form) -> bool {
    matches!(&form.value, FormKind::Symbol(symbol) if !symbol.is_qualified() && symbol.name() == "quote")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormKind {
    Nil,
    Bool(bool),
    Int(i64),
    String(String),
    Keyword(Keyword),
    Symbol(Symbol),
    List(Vec<Form>),
    Vector(Vec<Form>),
    Map(Vec<(Form, Form)>),
    Quote(Box<Form>),
    SyntaxQuote(Box<Form>),
    Unquote(Box<Form>),
    UnquoteSplicing(Box<Form>),
    TaggedLiteral { tag: Symbol, value: Box<Form> },
}
