use crate::chat::{Component, TextColor, serialization::numeric_text};
use crate::nbt::Tag;

pub(super) fn render(tag: &Tag, plain: bool) -> Component {
    let mut output = Component::empty();
    Renderer {
        output: &mut output,
        plain,
    }
    .tag(tag, 0);
    output
}

struct Renderer<'a> {
    output: &'a mut Component,
    plain: bool,
}

impl Renderer<'_> {
    fn append(&mut self, text: impl Into<String>, color: Option<&str>) {
        let mut part = Component::literal(text);
        if !self.plain {
            part.style.color = color.and_then(TextColor::named);
        }
        self.output.append(part);
    }

    fn token(&mut self, token: &str) {
        self.append(token, None);
    }

    fn quoted(&mut self, text: &str, color: &str) {
        let quote = match text.chars().find(|c| matches!(c, '"' | '\'')) {
            Some('"') => '\'',
            _ => '"',
        };
        let mut escaped = String::new();
        for ch in text.chars() {
            match ch {
                '\\' => escaped.push_str("\\\\"),
                '\u{08}' => escaped.push_str("\\b"),
                '\t' => escaped.push_str("\\t"),
                '\n' => escaped.push_str("\\n"),
                '\u{0c}' => escaped.push_str("\\f"),
                '\r' => escaped.push_str("\\r"),
                c if c == quote => {
                    escaped.push('\\');
                    escaped.push(c);
                }
                c if c < ' ' => escaped.push_str(&format!("\\x{:02X}", c as u32)),
                c => escaped.push(c),
            }
        }
        self.append(quote.to_string(), None);
        self.append(escaped, Some(color));
        self.append(quote.to_string(), None);
    }

    fn array<T: Copy>(
        &mut self,
        values: &[T],
        prefix: &str,
        make: impl Fn(T) -> Tag,
        depth: usize,
    ) {
        self.token("[");
        self.append(prefix, Some("red"));
        self.token(";");
        for (i, &value) in values.iter().take(128).enumerate() {
            self.token(" ");
            self.tag(&make(value), depth + 1);
            if i + 1 < values.len() {
                self.token(",");
            }
        }
        if values.len() > 128 {
            self.append("<...>", Some("gray"));
        }
        self.token("]");
    }

    fn tag(&mut self, tag: &Tag, depth: usize) {
        match tag {
            Tag::End => {}
            Tag::String(text) => self.quoted(&text.to_string_lossy(), "green"),
            Tag::Byte(_)
            | Tag::Short(_)
            | Tag::Int(_)
            | Tag::Long(_)
            | Tag::Float(_)
            | Tag::Double(_) => {
                self.append(numeric_text(tag), Some("gold"));
                let suffix = match tag {
                    Tag::Byte(_) => "b",
                    Tag::Short(_) => "s",
                    Tag::Long(_) => "L",
                    Tag::Float(_) => "f",
                    Tag::Double(_) => "d",
                    _ => return,
                };
                self.append(suffix, Some("red"));
            }
            Tag::ByteArray(values) => self.array(values, "B", |v| Tag::Byte(v as i8), depth),
            Tag::IntArray(values) => self.array(values, "I", Tag::Int, depth),
            Tag::LongArray(values) => self.array(values, "L", Tag::Long, depth),
            Tag::List(values) => {
                self.token("[");
                if !values.is_empty() && depth >= 64 {
                    self.append("<...>", Some("gray"));
                } else {
                    let wrapped =
                        values.len() < 8 && values.iter().any(|tag| !matches!(tag.id(), 1..=6));
                    for (index, value) in values.iter().enumerate() {
                        if index != 0 {
                            self.token(",");
                            self.token(" ");
                        }
                        if wrapped {
                            self.token("");
                        }
                        self.tag(value, depth + 1);
                    }
                }
                self.token("]");
            }
            Tag::Compound(values) => {
                self.token("{");
                if !values.is_empty() && depth >= 64 {
                    self.append("<...>", Some("gray"));
                } else {
                    let wrapped = |text: &str| {
                        !text.is_empty()
                            && text.bytes().all(|b| {
                                b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'+' | b'-')
                            })
                    };
                    for (index, (key, value)) in values.iter().enumerate() {
                        if index != 0 {
                            self.token(",");
                            self.token(" ");
                        }
                        self.token("");
                        let key = key.to_string_lossy();
                        if wrapped(&key) {
                            self.append(key, Some("aqua"));
                        } else {
                            let mut quoted = Component::empty();
                            Renderer {
                                output: &mut quoted,
                                plain: self.plain,
                            }
                            .quoted(&key, "aqua");
                            let mut parts = quoted.siblings.into_iter();
                            if let Some(mut leading) = parts.next() {
                                leading.siblings.extend(parts);
                                self.output.append(leading);
                            }
                        }
                        self.token(":");
                        self.token(" ");
                        self.tag(value, depth + 1);
                    }
                }
                self.token("}");
            }
        }
    }
}
