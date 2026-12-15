use super::{Compound, NbtString, Tag};
use std::fmt::Write;

pub fn serialize(root: &Compound) -> String {
    let mut printer = Printer {
        out: String::new(),
        path: Vec::new(),
    };
    printer.compound(root, 0, true);
    printer.out
}

struct Printer<'a> {
    out: String,
    path: Vec<&'a str>,
}

impl<'a> Printer<'a> {
    fn quote(&mut self, text: &str) {
        let quote = text
            .chars()
            .find(|&ch| matches!(ch, '\'' | '"'))
            .map_or('"', |ch| if ch == '"' { '\'' } else { '"' });
        self.out.push(quote);
        for ch in text.chars() {
            match ch {
                '\u{8}' => self.out.push_str("\\b"),
                '\t' => self.out.push_str("\\t"),
                '\n' => self.out.push_str("\\n"),
                '\u{c}' => self.out.push_str("\\f"),
                '\r' => self.out.push_str("\\r"),
                ch if ch < ' ' => {
                    let _ = write!(self.out, "\\x{:02X}", ch as u32);
                }
                ch => {
                    if ch == quote || ch == '\\' {
                        self.out.push('\\');
                    }
                    self.out.push(ch);
                }
            }
        }
        self.out.push(quote);
    }

    fn quote_nbt(&mut self, value: &NbtString) {
        if let Some(text) = value.as_str() {
            self.quote(text);
            return;
        }
        self.quote_raw(value.units());
    }

    fn quote_raw(&mut self, units: impl Iterator<Item = u16>) {
        self.out.push('"');
        for unit in units {
            let _ = write!(self.out, "\\u{unit:04X}");
        }
        self.out.push('"');
    }

    fn multiline(&self, enabled: bool) -> bool {
        enabled
            && !matches!(
                self.path.as_slice(),
                ["{}", "size", "[]"] | ["{}", "data" | "palette" | "entities", "[]", "{}"]
            )
    }
    fn indent(&mut self, depth: usize) {
        self.out.push('\n');
        for _ in 0..depth {
            self.out.push_str("    ");
        }
    }
    fn separator(&mut self, index: usize, depth: usize, multiline: bool) {
        if index != 0 {
            self.out.push(',');
        }
        if multiline {
            self.indent(depth);
        } else if index != 0 {
            self.out.push(' ');
        }
    }
    fn value(&mut self, value: &'a Tag, depth: usize, multiline: bool) {
        match value {
            Tag::Byte(v) => {
                let _ = write!(self.out, "{v}b");
            }
            Tag::Short(v) => {
                let _ = write!(self.out, "{v}s");
            }
            Tag::Int(v) => {
                let _ = write!(self.out, "{v}");
            }
            Tag::Long(v) => {
                let _ = write!(self.out, "{v}L");
            }
            Tag::Float(v) => {
                let value = f32::from_bits(*v);
                let _ = write!(self.out, "{}f", float_text(value, f64::from(value)));
            }
            Tag::Double(v) => {
                let value = f64::from_bits(*v);
                let _ = write!(self.out, "{}d", float_text(value, value));
            }
            Tag::ByteArray(v) => self.array('B', "B", v.iter().map(|v| *v as i8)),
            Tag::IntArray(v) => self.array('I', "", v.iter()),
            Tag::LongArray(v) => self.array('L', "L", v.iter()),
            Tag::String(v) => self.quote_nbt(v),
            Tag::Compound(v) => self.compound(v, depth, multiline),
            Tag::List(v) => {
                self.path.push("[]");
                let multiline = self.multiline(multiline) && !v.is_empty();
                self.out.push('[');
                for (index, item) in v.iter().enumerate() {
                    self.separator(index, depth + 1, multiline);
                    self.value(item, depth + 1, multiline);
                }
                if multiline {
                    self.indent(depth);
                }
                self.out.push(']');
                self.path.pop();
            }
        }
    }
    fn array(
        &mut self,
        kind: char,
        suffix: &str,
        values: impl IntoIterator<Item = impl std::fmt::Display>,
    ) {
        let _ = write!(self.out, "[{kind};");
        for (index, value) in values.into_iter().enumerate() {
            if index != 0 {
                self.out.push(',');
            }
            let _ = write!(self.out, " {value}{suffix}");
        }
        self.out.push(']');
    }
    fn compound(&mut self, value: &'a Compound, depth: usize, multiline: bool) {
        self.path.push("{}");
        let multiline = self.multiline(multiline) && !value.is_empty();
        let ordered: &[&str] = match self.path.as_slice() {
            ["{}"] => &[
                "DataVersion",
                "author",
                "size",
                "data",
                "entities",
                "palette",
                "palettes",
            ],
            ["{}", "data", "[]", "{}"] => &["pos", "state", "nbt"],
            ["{}", "entities", "[]", "{}"] => &["blockPos", "pos"],
            _ => &[],
        };
        let mut rest: Vec<_> = value
            .iter()
            .filter(|(key, _)| !ordered.contains(&key.as_str()))
            .collect();
        rest.sort_by(|(a, _), (b, _)| a.encode_utf16().cmp(b.encode_utf16()));
        let entries = ordered
            .iter()
            .filter_map(|key| value.get_key_value(key))
            .chain(rest);
        self.out.push('{');
        for (index, (key, tag)) in entries.enumerate() {
            self.separator(index, depth + 1, multiline);
            if !key.is_empty()
                && key
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
            {
                self.out.push_str(key);
            } else {
                self.quote(key);
            }
            self.out.push_str(": ");
            self.path.push(key);
            self.value(tag, depth + 1, multiline);
            self.path.pop();
        }
        for (index, (key, tag)) in value.raw_entries().enumerate() {
            self.separator(value.keys().len() + index, depth + 1, multiline);
            self.quote_raw(key.iter().copied());
            self.out.push_str(": ");
            self.path.push("");
            self.value(tag, depth + 1, multiline);
            self.path.pop();
        }
        if multiline {
            self.indent(depth);
        }
        self.out.push('}');
        self.path.pop();
    }
}

fn float_text(value: impl std::fmt::Display + std::fmt::UpperExp, magnitude: f64) -> String {
    if magnitude.is_nan() {
        return "NaN".into();
    }
    if magnitude.is_infinite() {
        return if magnitude.is_sign_negative() {
            "-Infinity"
        } else {
            "Infinity"
        }
        .into();
    }
    if magnitude != 0.0 && !(0.001..1.0e7).contains(&magnitude.abs()) {
        let exp = format!("{value:E}");
        if let Some((mantissa, exponent)) = exp.split_once('E')
            && !mantissa.contains('.')
        {
            return format!("{mantissa}.0E{exponent}");
        }
        exp
    } else {
        let mut text = value.to_string();
        if !text.contains('.') {
            text.push_str(".0");
        }
        text
    }
}
