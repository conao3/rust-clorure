use std::collections::HashMap;
use std::sync::Arc;

use crate::clorure::forms::{Form, FormKind, Keyword, ReaderMeta, SPECIAL_FORMS, Symbol};

type ReaderResult<T> = Result<T, ReaderError>;
type TaggedLiteralHandler = Arc<dyn Fn(Form, ReaderMeta) -> ReaderResult<Form> + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReaderError {
    pub message: String,
    pub meta: ReaderMeta,
}

impl ReaderError {
    fn new(message: impl Into<String>, meta: ReaderMeta) -> Self {
        Self {
            message: message.into(),
            meta,
        }
    }
}

impl std::fmt::Display for ReaderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} at {}", self.message, self.meta)
    }
}

impl std::error::Error for ReaderError {}

#[derive(Clone)]
pub struct ReaderOptions {
    pub file: Option<String>,
    pub current_ns: String,
    pub tagged_literals: HashMap<String, TaggedLiteralHandler>,
    pub max_depth: usize,
}

impl std::fmt::Debug for ReaderOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReaderOptions")
            .field("file", &self.file)
            .field("current_ns", &self.current_ns)
            .field("tagged_literals", &self.tagged_literals.len())
            .field("max_depth", &self.max_depth)
            .finish()
    }
}

impl Default for ReaderOptions {
    fn default() -> Self {
        Self {
            file: None,
            current_ns: "user".to_string(),
            tagged_literals: HashMap::new(),
            max_depth: 128,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Cursor {
    offset: usize,
    line: usize,
    column: usize,
}

#[derive(Debug)]
enum ParsedItem {
    Form(Form),
    Splice(Vec<Form>),
}

pub struct Reader {
    chars: Vec<char>,
    index: usize,
    cursor: Cursor,
    last_consumed: Option<Cursor>,
    suppress_tagged_literals: bool,
    depth: usize,
    options: ReaderOptions,
}

impl Reader {
    pub fn new(input: &str) -> Self {
        Self::with_options(input, ReaderOptions::default())
    }

    pub fn with_options(input: &str, options: ReaderOptions) -> Self {
        Self {
            chars: input.chars().collect(),
            index: 0,
            cursor: Cursor {
                offset: 0,
                line: 1,
                column: 1,
            },
            last_consumed: None,
            suppress_tagged_literals: false,
            depth: 0,
            options,
        }
    }

    pub(crate) fn set_current_ns(&mut self, ns: String) {
        self.options.current_ns = ns;
    }

    pub fn read_form(&mut self) -> ReaderResult<Option<Form>> {
        self.skip_ignored()?;
        if self.eof() {
            return Ok(None);
        }

        match self.read_item(false)? {
            ParsedItem::Form(form) => Ok(Some(form)),
            ParsedItem::Splice(_) => {
                Err(self.error_here("reader conditional splicing is only valid inside collections"))
            }
        }
    }

    fn read_item(&mut self, in_collection: bool) -> ReaderResult<ParsedItem> {
        self.depth += 1;
        if self.depth > self.options.max_depth {
            self.depth -= 1;
            return Err(self.error_here(format!(
                "maximum reader nesting depth ({}) exceeded",
                self.options.max_depth
            )));
        }
        let result = (|| {
            self.skip_ignored()?;
            if self.eof() {
                return Err(self.error_here("unexpected end of input"));
            }

            let start = self.cursor;
            let ch = self
                .peek()
                .ok_or_else(|| self.error_here("unexpected end of input"))?;
            match ch {
                '^' => self.read_metadata(),
                '\'' => {
                    self.bump();
                    let item = self.read_item(false)?;
                    let inner = self.expect_form(item)?;
                    Ok(ParsedItem::Form(
                        self.wrap_form(FormKind::Quote(Box::new(inner)), start),
                    ))
                }
                '`' => {
                    self.bump();
                    let item = self.read_item(false)?;
                    let inner = self.expect_form(item)?;
                    let expanded = self.expand_syntax_quote(inner)?;
                    Ok(ParsedItem::Form(self.wrap_form(
                        FormKind::SyntaxQuote(Box::new(expanded)),
                        start,
                    )))
                }
                '~' => {
                    self.bump();
                    let value = if self.peek() == Some('@') {
                        self.bump();
                        let item = self.read_item(false)?;
                        let inner = self.expect_form(item)?;
                        FormKind::UnquoteSplicing(Box::new(inner))
                    } else {
                        let item = self.read_item(false)?;
                        let inner = self.expect_form(item)?;
                        FormKind::Unquote(Box::new(inner))
                    };
                    Ok(ParsedItem::Form(self.wrap_form(value, start)))
                }
                '(' => self.read_list(),
                '[' => self.read_vector(),
                '{' => self.read_map(),
                '"' => self.read_string(),
                ')' | ']' | '}' => Err(self.error_here(format!("unexpected delimiter '{ch}'"))),
                '@' => Err(self.error_here("deref reader macro '@' is not supported")),
                '\\' => Err(self.error_here("character literals are not supported")),
                '#' => self.read_dispatch(in_collection),
                _ => self.read_atom(),
            }
        })();
        self.depth -= 1;
        result
    }

    fn read_metadata(&mut self) -> ReaderResult<ParsedItem> {
        let start = self.cursor;
        self.expect_char('^')?;
        let metadata_item = self.read_item(false)?;
        let metadata_form = self.expect_form(metadata_item)?;
        let target_item = self.read_item(false)?;
        let target_form = self.expect_form(target_item)?;
        let normalized_meta = self.normalize_metadata_form(metadata_form)?;

        Ok(ParsedItem::Form(Form::new(
            FormKind::List(vec![
                Form::symbol(None, "with-meta", self.meta_from(start)),
                target_form,
                normalized_meta,
            ]),
            self.meta_from(start),
        )))
    }

    fn read_list(&mut self) -> ReaderResult<ParsedItem> {
        let start = self.cursor;
        self.expect_char('(')?;
        let items = self.read_collection_items(')')?;
        Ok(ParsedItem::Form(
            self.wrap_form(FormKind::List(items), start),
        ))
    }

    fn read_vector(&mut self) -> ReaderResult<ParsedItem> {
        let start = self.cursor;
        self.expect_char('[')?;
        let items = self.read_collection_items(']')?;
        Ok(ParsedItem::Form(
            self.wrap_form(FormKind::Vector(items), start),
        ))
    }

    fn read_map(&mut self) -> ReaderResult<ParsedItem> {
        let start = self.cursor;
        self.expect_char('{')?;
        let items = self.read_collection_items('}')?;
        if !items.len().is_multiple_of(2) {
            return Err(self.error_from(start, "map literal requires an even number of forms"));
        }
        let mut items = items.into_iter();
        let mut entries = Vec::with_capacity(items.len() / 2);
        while let (Some(key), Some(value)) = (items.next(), items.next()) {
            entries.push((key, value));
        }
        if let Some(duplicate) = Form::first_duplicate(entries.iter().map(|(key, _)| key)) {
            return Err(ReaderError::new(
                "map literal contains a duplicate key",
                duplicate.meta.clone(),
            ));
        }

        Ok(ParsedItem::Form(
            self.wrap_form(FormKind::Map(entries), start),
        ))
    }

    fn read_collection_items(&mut self, end: char) -> ReaderResult<Vec<Form>> {
        let mut items = Vec::new();
        loop {
            self.skip_ignored()?;
            match self.peek() {
                Some(ch) if ch == end => {
                    self.bump();
                    break;
                }
                None => {
                    return Err(
                        self.error_here(format!("unterminated collection, expected '{end}'"))
                    );
                }
                _ => match self.read_item(true)? {
                    ParsedItem::Form(form) => items.push(form),
                    ParsedItem::Splice(mut forms) => items.append(&mut forms),
                },
            }
        }
        Ok(items)
    }

    fn read_string(&mut self) -> ReaderResult<ParsedItem> {
        let start = self.cursor;
        self.expect_char('"')?;
        let mut value = String::new();

        while let Some(ch) = self.peek() {
            let ch_start = self.cursor;
            self.bump();
            match ch {
                '"' => {
                    return Ok(ParsedItem::Form(
                        self.wrap_form(FormKind::String(value), start),
                    ));
                }
                '\\' => {
                    let escaped = self
                        .bump()
                        .ok_or_else(|| self.error_from(ch_start, "unterminated escape sequence"))?;
                    let resolved = match escaped {
                        'n' => '\n',
                        'r' => '\r',
                        't' => '\t',
                        'b' => '\u{0008}',
                        'f' => '\u{000C}',
                        '\\' => '\\',
                        '"' => '"',
                        'u' => self.read_unicode_escape(ch_start)?,
                        other => {
                            return Err(self.error_from(
                                ch_start,
                                format!("unsupported string escape '\\{other}'"),
                            ));
                        }
                    };
                    value.push(resolved);
                }
                other => value.push(other),
            }
        }

        Err(self.error_from(start, "unterminated string"))
    }

    fn read_unicode_escape(&mut self, start: Cursor) -> ReaderResult<char> {
        let first = self.read_hex_code_unit(start)?;
        let code = if (0xd800..=0xdbff).contains(&first) {
            if self.peek() != Some('\\') || self.chars.get(self.index + 1) != Some(&'u') {
                return Err(self.error_from(start, "expected a low surrogate after Unicode escape"));
            }
            self.bump();
            self.bump();
            let second = self.read_hex_code_unit(start)?;
            if !(0xdc00..=0xdfff).contains(&second) {
                return Err(self.error_from(start, "expected a low surrogate after Unicode escape"));
            }
            0x10000 + ((first - 0xd800) << 10) + (second - 0xdc00)
        } else {
            first
        };
        char::from_u32(code).ok_or_else(|| self.error_from(start, "invalid Unicode escape"))
    }

    fn read_hex_code_unit(&mut self, start: Cursor) -> ReaderResult<u32> {
        let mut value = 0;
        for _ in 0..4 {
            let digit = self.peek().and_then(|ch| ch.to_digit(16)).ok_or_else(|| {
                self.error_from(start, "Unicode escape requires four hexadecimal digits")
            })?;
            self.bump();
            value = (value << 4) | digit;
        }
        Ok(value)
    }

    fn read_dispatch(&mut self, in_collection: bool) -> ReaderResult<ParsedItem> {
        let start = self.cursor;
        self.expect_char('#')?;

        match self.peek() {
            Some('{') => Err(self.error_from(start, "set literals '#{' are not supported")),
            Some('(') => {
                Err(self.error_from(start, "anonymous fn literals '#(' are not supported"))
            }
            Some('?') => {
                self.bump();
                let splicing = if self.peek() == Some('@') {
                    self.bump();
                    true
                } else {
                    false
                };
                let selected = self.read_reader_conditional(start)?;
                if splicing {
                    if !in_collection {
                        return Err(self.error_from(
                            start,
                            "reader conditional splicing is only valid inside collections",
                        ));
                    }
                    let forms = match selected.value {
                        FormKind::List(items) | FormKind::Vector(items) => items,
                        _ => {
                            return Err(ReaderError::new(
                                "reader conditional splicing requires a list or vector result",
                                selected.meta,
                            ));
                        }
                    };
                    Ok(ParsedItem::Splice(forms))
                } else {
                    Ok(ParsedItem::Form(selected))
                }
            }
            Some(_) => {
                let tag = self.read_tag_symbol()?;
                let item = self.read_item(false)?;
                let value = self.expect_form(item)?;
                let meta = self.meta_from(start);
                if !self.suppress_tagged_literals
                    && let Some(handler) = self.options.tagged_literals.get(&tag.to_string())
                {
                    let mut transformed = handler(value, meta.clone())?;
                    transformed.meta = meta;
                    Ok(ParsedItem::Form(transformed))
                } else {
                    Ok(ParsedItem::Form(Form::new(
                        FormKind::TaggedLiteral {
                            tag,
                            value: Box::new(value),
                        },
                        meta,
                    )))
                }
            }
            None => Err(self.error_from(start, "unterminated dispatch macro")),
        }
    }

    fn read_reader_conditional(&mut self, start: Cursor) -> ReaderResult<Form> {
        self.skip_ignored()?;
        self.expect_char('(')?;
        let mut branches = Vec::new();

        loop {
            self.skip_ignored()?;
            if self.peek() == Some(')') {
                self.bump();
                break;
            }
            if self.eof() {
                return Err(self.error_from(start, "unterminated reader conditional"));
            }

            let feature_item = self.read_item(false)?;
            let feature_form = self.expect_form(feature_item)?;
            let feature = self.expect_keyword(feature_form)?;
            let form_item = self.read_item(false)?;
            let form = self.expect_form(form_item)?;
            branches.push((feature, form));
        }

        for feature in ["clorure", "clj"] {
            if let Some((_, form)) = branches
                .iter()
                .find(|(keyword, _)| keyword.namespace().is_none() && keyword.name() == feature)
            {
                return Ok(form.clone());
            }
        }

        if self.suppress_tagged_literals {
            return Ok(self.wrap_form(FormKind::List(Vec::new()), start));
        }
        Err(self.error_from(start, "reader conditional requires :clorure or :clj branch"))
    }

    fn read_tag_symbol(&mut self) -> ReaderResult<Symbol> {
        let token = self.read_token();
        if token.is_empty() {
            return Err(self.error_here("expected tagged literal name"));
        }
        Ok(Symbol::parse(&token))
    }

    fn read_atom(&mut self) -> ReaderResult<ParsedItem> {
        let start = self.cursor;
        let token = self.read_token();
        if token.is_empty() {
            return Err(self.error_here("expected form"));
        }

        let value = match token.as_str() {
            "nil" => FormKind::Nil,
            "true" => FormKind::Bool(true),
            "false" => FormKind::Bool(false),
            _ if token.starts_with(':') => {
                let raw = token.strip_prefix(':').unwrap_or(&token);
                if raw.is_empty() || raw.starts_with(':') {
                    return Err(
                        self.error_from(start, format!("invalid keyword literal '{token}'"))
                    );
                }
                if let Some((ns, name)) = raw.split_once('/')
                    && (ns.is_empty() || name.is_empty() || (name != "/" && name.contains('/')))
                {
                    return Err(
                        self.error_from(start, format!("invalid keyword literal '{token}'"))
                    );
                }
                FormKind::Keyword(Keyword::parse(&token))
            }
            _ if is_integer_literal(&token) => {
                let value = token.parse::<i64>().map_err(|_| {
                    self.error_from(start, format!("invalid integer literal '{token}'"))
                })?;
                FormKind::Int(value)
            }
            _ if starts_like_number(&token) => {
                return Err(self.error_from(start, format!("invalid number literal '{token}'")));
            }
            _ => {
                if token != "/"
                    && let Some((ns, name)) = token.split_once('/')
                    && (ns.is_empty() || name.is_empty() || (name != "/" && name.contains('/')))
                {
                    return Err(self.error_from(start, format!("invalid symbol '{token}'")));
                }
                FormKind::Symbol(Symbol::parse(&token))
            }
        };

        Ok(ParsedItem::Form(self.wrap_form(value, start)))
    }

    fn expand_syntax_quote(&self, form: Form) -> ReaderResult<Form> {
        let mut gensyms = HashMap::new();
        self.expand_syntax_quote_inner(form, &mut gensyms)
    }

    fn expand_syntax_quote_inner(
        &self,
        form: Form,
        gensyms: &mut HashMap<String, Symbol>,
    ) -> ReaderResult<Form> {
        let meta = form.meta.clone();
        let value = match form.value {
            FormKind::Symbol(symbol) => {
                if !symbol.is_qualified() && symbol.name().ends_with('#') {
                    let gensym = gensyms
                        .entry(symbol.name().to_string())
                        .or_insert_with(|| Symbol::gensym(symbol.name().trim_end_matches('#')))
                        .clone();
                    FormKind::Symbol(gensym)
                } else if !symbol.is_qualified() && !SPECIAL_FORMS.contains(&symbol.name()) {
                    FormKind::Symbol(symbol.qualify(self.options.current_ns.clone()))
                } else {
                    FormKind::Symbol(symbol)
                }
            }
            FormKind::List(items) => {
                let mut expanded = Vec::with_capacity(items.len());
                for item in items {
                    expanded.push(self.expand_syntax_quote_inner(item, gensyms)?);
                }
                FormKind::List(expanded)
            }
            FormKind::Vector(items) => {
                let mut expanded = Vec::with_capacity(items.len());
                for item in items {
                    expanded.push(self.expand_syntax_quote_inner(item, gensyms)?);
                }
                FormKind::Vector(expanded)
            }
            FormKind::Map(entries) => {
                let mut expanded = Vec::with_capacity(entries.len());
                for (key, value) in entries {
                    expanded.push((
                        self.expand_syntax_quote_inner(key, gensyms)?,
                        self.expand_syntax_quote_inner(value, gensyms)?,
                    ));
                }
                FormKind::Map(expanded)
            }
            FormKind::Quote(inner) => {
                FormKind::Quote(Box::new(self.expand_syntax_quote_inner(*inner, gensyms)?))
            }
            FormKind::SyntaxQuote(inner) => {
                FormKind::SyntaxQuote(Box::new(self.expand_syntax_quote_inner(*inner, gensyms)?))
            }
            FormKind::Unquote(inner) => FormKind::Unquote(inner),
            FormKind::UnquoteSplicing(inner) => FormKind::UnquoteSplicing(inner),
            FormKind::TaggedLiteral { tag, value } => FormKind::TaggedLiteral {
                tag,
                value: Box::new(self.expand_syntax_quote_inner(*value, gensyms)?),
            },
            other => other,
        };
        Ok(Form::new(value, meta))
    }

    fn expect_form(&self, item: ParsedItem) -> ReaderResult<Form> {
        match item {
            ParsedItem::Form(form) => Ok(form),
            ParsedItem::Splice(_) => Err(ReaderError::new(
                "reader conditional splicing is only valid inside collections",
                self.meta_here(),
            )),
        }
    }

    fn expect_keyword(&self, form: Form) -> ReaderResult<Keyword> {
        match form.value {
            FormKind::Keyword(keyword) => Ok(keyword),
            _ => Err(ReaderError::new(
                "reader conditional keys must be keywords",
                form.meta,
            )),
        }
    }

    fn normalize_metadata_form(&self, form: Form) -> ReaderResult<Form> {
        let meta = form.meta.clone();
        match form.value {
            FormKind::Map(_) => Ok(form),
            FormKind::Keyword(keyword) => Ok(Form::new(
                FormKind::Map(vec![(
                    Form::new(FormKind::Keyword(keyword), meta.clone()),
                    Form::new(FormKind::Bool(true), meta.clone()),
                )]),
                meta,
            )),
            FormKind::Symbol(symbol) => Ok(Form::new(
                FormKind::Map(vec![(
                    Form::keyword(None, "tag", meta.clone()),
                    Form::new(
                        FormKind::Quote(Box::new(Form::new(
                            FormKind::Symbol(symbol),
                            meta.clone(),
                        ))),
                        meta.clone(),
                    ),
                )]),
                meta,
            )),
            FormKind::String(value) => Ok(Form::new(
                FormKind::Map(vec![(
                    Form::keyword(None, "tag", meta.clone()),
                    Form::new(FormKind::String(value), meta.clone()),
                )]),
                meta,
            )),
            _ => Err(ReaderError::new(
                "metadata must be a map, keyword, symbol, or string",
                meta,
            )),
        }
    }

    fn expect_char(&mut self, expected: char) -> ReaderResult<()> {
        if self.peek() != Some(expected) {
            return Err(self.error_here(format!("expected '{expected}'")));
        }
        self.bump();
        Ok(())
    }

    fn read_token(&mut self) -> String {
        let mut token = String::new();
        while let Some(ch) = self.peek() {
            if is_delimiter(ch) || ch.is_whitespace() || ch == ',' {
                break;
            }
            token.push(ch);
            self.bump();
        }
        token
    }

    fn skip_ignored(&mut self) -> ReaderResult<()> {
        loop {
            while let Some(ch) = self.peek() {
                if ch.is_whitespace() || ch == ',' {
                    self.bump();
                } else {
                    break;
                }
            }

            if self.peek() == Some(';') {
                while let Some(ch) = self.bump() {
                    if ch == '\n' {
                        break;
                    }
                }
                continue;
            }

            if self.peek() == Some('#') && self.chars.get(self.index + 1) == Some(&'_') {
                let start = self.cursor;
                self.bump();
                self.bump();
                // Discarded syntax is still checked, but host literal handlers must not run.
                let was_suppressed = std::mem::replace(&mut self.suppress_tagged_literals, true);
                let discarded = (|| {
                    self.skip_ignored()?;
                    if self.eof() {
                        return Err(self.error_from(start, "discard requires a following form"));
                    }
                    self.read_item(false)
                })();
                self.suppress_tagged_literals = was_suppressed;
                discarded?;
                continue;
            }

            return Ok(());
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.index).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.peek()?;
        let current = self.cursor;
        self.last_consumed = Some(current);
        self.index += 1;
        self.cursor.offset += 1;
        if ch == '\n' {
            self.cursor.line += 1;
            self.cursor.column = 1;
        } else {
            self.cursor.column += 1;
        }
        Some(ch)
    }

    fn eof(&self) -> bool {
        self.index >= self.chars.len()
    }

    fn wrap_form(&self, value: FormKind, start: Cursor) -> Form {
        Form::new(value, self.meta_from(start))
    }

    fn meta_from(&self, start: Cursor) -> ReaderMeta {
        let end = self.last_consumed.unwrap_or(start);
        ReaderMeta::new(
            start.line,
            start.column,
            end.line,
            end.column,
            self.options.file.clone(),
        )
    }

    fn meta_here(&self) -> ReaderMeta {
        ReaderMeta::new(
            self.cursor.line,
            self.cursor.column,
            self.cursor.line,
            self.cursor.column,
            self.options.file.clone(),
        )
    }

    fn error_here(&self, message: impl Into<String>) -> ReaderError {
        ReaderError::new(message, self.meta_here())
    }

    fn error_from(&self, start: Cursor, message: impl Into<String>) -> ReaderError {
        ReaderError::new(message, self.meta_from(start))
    }
}

pub fn read_all(input: &str) -> ReaderResult<Vec<Form>> {
    read_all_with_options(input, ReaderOptions::default())
}

pub fn read_all_with_options(input: &str, options: ReaderOptions) -> ReaderResult<Vec<Form>> {
    let mut reader = Reader::with_options(input, options);
    let mut forms = Vec::new();

    while let Some(form) = reader.read_form()? {
        forms.push(form);
    }

    Ok(forms)
}

fn is_delimiter(ch: char) -> bool {
    matches!(
        ch,
        '(' | ')' | '[' | ']' | '{' | '}' | '"' | '\'' | '`' | '~' | ';'
    )
}

fn is_integer_literal(token: &str) -> bool {
    let digits = token.strip_prefix(['-', '+']).unwrap_or(token);
    !digits.is_empty() && digits.chars().all(|ch| ch.is_ascii_digit())
}

fn starts_like_number(token: &str) -> bool {
    let rest = token.strip_prefix(['-', '+']).unwrap_or(token);
    rest.starts_with(|ch: char| ch.is_ascii_digit())
}
