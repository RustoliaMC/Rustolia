use super::{Compound, Tag, TagVisitor};

pub const MAX_COLLECTION_SIZE: usize = 128;
pub const MAX_TEXT_DEPTH: usize = 64;
const INLINE_LIST_THRESHOLD: usize = 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Color {
    Aqua,
    Green,
    Gold,
    Red,
    Gray,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Span {
    pub text: String,
    pub color: Option<Color>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Component(pub Vec<Span>);

impl Component {
    pub fn plain_text(&self) -> String {
        self.0.iter().map(|span| span.text.as_str()).collect()
    }
}

pub struct TextComponentTagVisitor<'a> {
    indentation: &'a str,
    rich: bool,
    sort_keys: bool,
    indent_depth: usize,
    depth: usize,
    output: Component,
}

impl<'a> TextComponentTagVisitor<'a> {
    pub fn new(indentation: &'a str) -> Self {
        Self::styled(indentation, true, false)
    }

    pub fn styled(indentation: &'a str, rich: bool, sort_keys: bool) -> Self {
        Self {
            indentation,
            rich,
            sort_keys,
            indent_depth: 0,
            depth: 0,
            output: Component::default(),
        }
    }

    pub fn visit(mut self, tag: &Tag) -> Component {
        tag.accept(&mut self);
        self.output
    }

    fn append(&mut self, text: impl Into<String>, color: Option<Color>) {
        let text = text.into();
        if !text.is_empty() {
            self.output.0.push(Span {
                text,
                color: if self.rich { color } else { None },
            });
        }
    }

    fn plain(&mut self, text: impl Into<String>) {
        self.append(text, None);
    }

    fn quoted(&mut self, text: &str, color: Color) {
        let quote = match text.chars().find(|c| matches!(c, '"' | '\'')) {
            Some('"') => "'",
            _ => "\"",
        };
        let mut escaped = String::new();
        for ch in text.chars() {
            match ch {
                '\\' => escaped.push_str("\\\\"),
                '\u{8}' => escaped.push_str("\\b"),
                '\t' => escaped.push_str("\\t"),
                '\n' => escaped.push_str("\\n"),
                '\u{c}' => escaped.push_str("\\f"),
                '\r' => escaped.push_str("\\r"),
                ch if ch < ' ' => escaped.push_str(&format!("\\x{:02X}", ch as u32)),
                ch => {
                    if quote.starts_with(ch) {
                        escaped.push('\\');
                    }
                    escaped.push(ch);
                }
            }
        }
        self.plain(quote);
        self.append(escaped, Some(color));
        self.plain(quote);
    }

    fn number(&mut self, value: impl ToString, suffix: &str) {
        self.append(value.to_string(), Some(Color::Gold));
        self.append(suffix, Some(Color::Red));
    }

    fn array<T: std::fmt::Display>(&mut self, values: &[T], prefix: &str, suffix: &str) {
        self.plain("[");
        self.append(prefix, Some(Color::Red));
        self.plain(";");
        for (index, value) in values.iter().take(MAX_COLLECTION_SIZE).enumerate() {
            self.plain(" ");
            self.number(value, suffix);
            if index + 1 < values.len() {
                self.plain(",");
            }
        }
        if values.len() > MAX_COLLECTION_SIZE {
            self.fold();
        }
        self.plain("]");
    }

    fn fold(&mut self) {
        self.append("<...>", Some(Color::Gray));
    }

    fn child(&mut self, tag: &Tag, indent: bool) {
        self.indent_depth += usize::from(indent);
        self.depth += 1;
        tag.accept(self);
        self.depth -= 1;
        self.indent_depth -= usize::from(indent);
    }

    fn start_rows(&mut self) {
        if !self.indentation.is_empty() {
            self.plain("\n");
        }
    }

    fn finish_rows(&mut self) {
        if !self.indentation.is_empty() {
            self.plain("\n");
            self.plain(self.indentation.repeat(self.indent_depth));
        }
    }

    fn row_separator(&mut self) {
        self.plain(",");
        self.plain(if self.indentation.is_empty() {
            " "
        } else {
            "\n"
        });
    }
}

fn decimal(value: impl std::fmt::Display + std::fmt::LowerExp, magnitude: f64) -> String {
    if magnitude.is_infinite() {
        return if value.to_string().starts_with('-') {
            "-Infinity"
        } else {
            "Infinity"
        }
        .into();
    }
    let scientific =
        magnitude != 0.0 && !(0.001..10_000_000.0).contains(&magnitude) && !magnitude.is_nan();
    if scientific {
        let mut text = format!("{value:e}");
        if text.trim_start_matches('-').as_bytes().get(1) == Some(&b'e') {
            text = format!("{value:.1e}");
        }
        if let Some((mantissa, exponent)) = text.split_once('e') {
            let dot = if mantissa.contains('.') { "" } else { ".0" };
            return format!("{mantissa}{dot}E{exponent}");
        }
    }
    let mut text = value.to_string();
    if !magnitude.is_nan() && !text.contains('.') {
        text.push_str(".0");
    }
    text
}

impl TagVisitor for TextComponentTagVisitor<'_> {
    fn visit_end(&mut self) {}
    fn visit_byte(&mut self, value: &i8) {
        self.number(value, "b");
    }
    fn visit_short(&mut self, value: &i16) {
        self.number(value, "s");
    }
    fn visit_int(&mut self, value: &i32) {
        self.number(value, "");
    }
    fn visit_long(&mut self, value: &i64) {
        self.number(value, "L");
    }
    fn visit_float(&mut self, value: &f32) {
        self.number(decimal(value, f64::from(*value).abs()), "f");
    }
    fn visit_double(&mut self, value: &f64) {
        self.number(decimal(value, value.abs()), "d");
    }
    fn visit_string(&mut self, value: &str) {
        self.quoted(value, Color::Green);
    }
    fn visit_byte_array(&mut self, value: &[i8]) {
        self.array(value, "B", "b");
    }
    fn visit_int_array(&mut self, value: &[i32]) {
        self.array(value, "I", "");
    }
    fn visit_long_array(&mut self, value: &[i64]) {
        self.array(value, "L", "L");
    }

    fn visit_list(&mut self, list: &[Tag]) {
        self.plain("[");
        if !list.is_empty() {
            if self.depth >= MAX_TEXT_DEPTH {
                self.fold();
            } else {
                // Canvas prints large lists inline and applies its row limit only to wrapped lists.
                let wrap = list.len() < INLINE_LIST_THRESHOLD
                    && list.iter().any(|tag| {
                        !matches!(
                            tag,
                            Tag::Byte(_)
                                | Tag::Short(_)
                                | Tag::Int(_)
                                | Tag::Long(_)
                                | Tag::Float(_)
                                | Tag::Double(_)
                        )
                    });
                if wrap {
                    self.start_rows();
                }
                let shown = if wrap {
                    list.len().min(MAX_COLLECTION_SIZE)
                } else {
                    list.len()
                };
                for (index, tag) in list.iter().take(shown).enumerate() {
                    if wrap {
                        self.plain(self.indentation.repeat(self.indent_depth + 1));
                    }
                    self.child(tag, wrap);
                    if index + 1 < list.len() {
                        if wrap {
                            self.row_separator();
                        } else {
                            self.plain(", ");
                        }
                    }
                }
                if list.len() > shown {
                    self.plain(self.indentation.repeat(self.indent_depth + 1));
                    self.fold();
                }
                if wrap {
                    self.finish_rows();
                }
            }
        }
        self.plain("]");
    }

    fn visit_compound(&mut self, compound: &Compound) {
        self.plain("{");
        if compound.iter().len() != 0 {
            if self.depth >= MAX_TEXT_DEPTH {
                self.fold();
            } else {
                let mut entries: Vec<_> = compound.iter().collect();
                if self.sort_keys {
                    entries.sort_by(|(a, _), (b, _)| a.encode_utf16().cmp(b.encode_utf16()));
                }
                self.start_rows();
                for (index, (key, tag)) in entries.iter().enumerate() {
                    if index != 0 {
                        self.row_separator();
                    }
                    self.plain(self.indentation.repeat(self.indent_depth + 1));
                    if !key.is_empty()
                        && key.bytes().all(|b| {
                            b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'+' | b'-')
                        })
                    {
                        self.append(*key, Some(Color::Aqua));
                    } else {
                        self.quoted(key, Color::Aqua);
                    }
                    self.plain(": ");
                    self.child(tag, true);
                }
                self.finish_rows();
            }
        }
        self.plain("}");
    }
}
