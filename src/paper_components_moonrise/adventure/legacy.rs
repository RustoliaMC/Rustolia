use super::*;
use crate::chat::{LegacyFormat, TranslationArg};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HexColors {
    Downsample,
    Standard,
    Bungee,
}

#[derive(Clone, Copy, Debug)]
pub struct LegacyComponentSerializer {
    prefix: char,
    hex: HexColors,
}

impl LegacyComponentSerializer {
    pub const SECTION: Self = Self {
        prefix: '§',
        hex: HexColors::Bungee,
    };
    pub const AMPERSAND: Self = Self {
        prefix: '&',
        hex: HexColors::Bungee,
    };

    pub const fn new(prefix: char, hex: HexColors) -> Self {
        Self { prefix, hex }
    }

    pub fn deserialize(self, input: &str) -> Component {
        let mut codes = Vec::new();
        let mut cursor = 0;
        while let Some(relative) = input[cursor..].find(self.prefix) {
            let start = cursor + relative;
            let after_prefix = start + self.prefix.len_utf8();
            if let Some((format, len)) = decode_format(self.prefix, &input[after_prefix..]) {
                cursor = after_prefix + len;
                codes.push((start, cursor, format));
            } else {
                cursor = after_prefix;
            }
        }
        if codes.is_empty() {
            return Component::literal(input);
        }

        // Adventure parses styles right to left. Older decorations become the
        // parent of later styled segments until a color/reset establishes a boundary.
        let mut end = input.len();
        let mut parts = Vec::new();
        let mut current: Option<Component> = None;
        let mut reset = false;
        for (start, after, format) in codes.into_iter().rev() {
            if after != end {
                let mut segment = Component::literal(&input[after..end]);
                if let Some(child) = current.take() {
                    if reset {
                        parts.push(child);
                        reset = false;
                    } else {
                        segment.append(child);
                    }
                }
                current = Some(segment);
            }
            let current = current.get_or_insert_with(Component::empty);
            if !reset {
                match format {
                    LegacyFormat::Color(color) => {
                        current.style.color.get_or_insert(color);
                        reset = true;
                    }
                    LegacyFormat::Reset => reset = true,
                    flag => current.style = std::mem::take(&mut current.style).apply_format(flag),
                }
            }
            end = start;
        }
        parts.extend(current);
        if end == 0 && parts.len() == 1 {
            return parts.pop().unwrap_or_else(Component::empty);
        }
        let mut result = Component::literal(&input[..end]);
        result.siblings.extend(parts.into_iter().rev());
        result
    }

    pub fn serialize(self, component: &Component) -> Result<String, AdventureError> {
        self.serialize_with_language(component, &|_| None)
    }

    pub fn serialize_with_language(
        self,
        component: &Component,
        language: &impl Fn(&str) -> Option<String>,
    ) -> Result<String, AdventureError> {
        let mut out = String::new();
        let mut color = None;
        let mut decorations = 0u8;
        flatten(
            component,
            &Style::EMPTY,
            language,
            0,
            0,
            &mut |style, text| {
                if text.is_empty() {
                    return;
                }
                let flags = decoration_bits(style);
                if color != style.color || decorations & !flags != 0 {
                    out.push(self.prefix);
                    match style.color {
                        None => out.push('r'),
                        Some(color) => self.write_color(color, &mut out),
                    }
                    decorations = 0;
                    color = style.color;
                }
                for (bit, code) in ['k', 'l', 'm', 'n', 'o'].into_iter().enumerate() {
                    if (flags & !decorations) & (1 << bit) != 0 {
                        out.push(self.prefix);
                        out.push(code);
                    }
                }
                decorations = flags;
                out.push_str(text);
            },
        )?;
        Ok(out)
    }

    fn write_color(self, color: TextColor, out: &mut String) {
        let (legacy, nearest) = nearest_color(color);
        if self.hex == HexColors::Downsample || nearest == color {
            out.push(legacy);
        } else {
            let raw = format!("{:06x}", color.rgb() & 0xff_ffff);
            match self.hex {
                HexColors::Standard => {
                    out.push('#');
                    out.push_str(&raw);
                }
                HexColors::Bungee => {
                    out.push('x');
                    for digit in raw.chars() {
                        out.push(self.prefix);
                        out.push(digit);
                    }
                }
                HexColors::Downsample => {}
            }
        }
    }
}

fn decoration_bits(style: &Style) -> u8 {
    [
        style.obfuscated,
        style.bold,
        style.strikethrough,
        style.underlined,
        style.italic,
    ]
    .into_iter()
    .enumerate()
    .fold(0, |bits, (i, flag)| {
        bits | (u8::from(flag == Some(true)) << i)
    })
}

fn decode_format(prefix: char, input: &str) -> Option<(LegacyFormat, usize)> {
    let first = input.chars().next()?;
    let remaining = &input[first.len_utf8()..];
    if first == '#' {
        let rgb = u32::from_str_radix(remaining.get(..6)?, 16).ok()?;
        return Some((LegacyFormat::Color(TextColor::from_rgb(rgb)), 7));
    }
    if first == 'x' {
        let mut chars = remaining.chars();
        let mut rgb = 0;
        let mut len = 1;
        for _ in 0..6 {
            if chars.next()? != prefix {
                return None;
            }
            let digit = chars.next()?;
            rgb = rgb * 16 + digit.to_digit(16)?;
            len += prefix.len_utf8() + digit.len_utf8();
        }
        return Some((LegacyFormat::Color(TextColor::from_rgb(rgb)), len));
    }
    if first.is_ascii_uppercase() {
        return None;
    }
    LegacyFormat::from_code(first).map(|format| (format, first.len_utf8()))
}

pub(super) fn nearest_color(color: TextColor) -> (char, TextColor) {
    fn hsv(color: TextColor) -> [f32; 3] {
        let [_, r, g, b] = color.rgb().to_be_bytes();
        let [r, g, b] = [r, g, b].map(|value| f32::from(value) / 255.0);
        let value = r.max(g).max(b);
        let min = r.min(g).min(b);
        let delta = value - min;
        let saturation = if value == 0.0 { 0.0 } else { delta / value };
        let hue = if delta == 0.0 {
            0.0
        } else {
            let angle = if value == r {
                (g - b) / delta
            } else if value == g {
                2.0 + (b - r) / delta
            } else {
                4.0 + (r - g) / delta
            };
            (angle / 6.0).rem_euclid(1.0)
        };
        [hue, saturation, value]
    }
    let [h, s, v] = hsv(color);
    let mut best = ('0', TextColor::from_rgb(0));
    let mut distance = f32::INFINITY;
    for code in "0123456789abcdef".chars() {
        if let Some(LegacyFormat::Color(named)) = LegacyFormat::from_code(code) {
            let [nh, ns, nv] = hsv(named);
            let hue = (h - nh).abs();
            let hue = 3.0 * hue.min(1.0 - hue);
            let saturation = s - ns;
            let brightness = v - nv;
            let candidate = hue * hue + saturation * saturation + brightness * brightness;
            if candidate < distance {
                distance = candidate;
                best = (code, named);
            }
        }
    }
    best
}

pub struct PlainTextComponentSerializer;

impl PlainTextComponentSerializer {
    pub fn serialize(component: &Component) -> Result<String, AdventureError> {
        Self::serialize_with_language(component, &|_| None)
    }

    pub fn serialize_with_language(
        component: &Component,
        language: &impl Fn(&str) -> Option<String>,
    ) -> Result<String, AdventureError> {
        let mut out = String::new();
        flatten(component, &Style::EMPTY, language, 0, 0, &mut |_, text| {
            out.push_str(text)
        })?;
        Ok(out)
    }

    pub fn deserialize(text: &str) -> Component {
        Component::literal(text)
    }
}

pub(super) fn flatten(
    component: &Component,
    parent: &Style,
    language: &impl Fn(&str) -> Option<String>,
    depth: usize,
    mapped_depth: usize,
    emit: &mut impl FnMut(&Style, &str),
) -> Result<(), AdventureError> {
    if depth > crate::nbt::MAX_DEPTH || mapped_depth > DEFAULT_FLATTENER_NESTING_LIMIT {
        return Err(AdventureError(
            "component exceeds its flattener nesting limit".into(),
        ));
    }
    let style = component.style.apply_to(parent);
    match &component.contents {
        ComponentContents::Plain(text) => emit(&style, text.text()),
        ComponentContents::Keybind(key) => emit(&style, &key.name),
        ComponentContents::Selector(selector) => emit(&style, &selector.selector),
        ComponentContents::Translatable(text) => {
            let translation = language(&text.key)
                .unwrap_or_else(|| text.fallback.clone().unwrap_or_else(|| text.key.clone()));
            let mut position = 0;
            for part in translation_parts(&translation) {
                match part {
                    TranslationPart::Text(value) => emit(&style, value),
                    TranslationPart::Placeholder(index) => {
                        let index = if let Some(index) = index {
                            index
                        } else {
                            let implicit = position;
                            position += 1;
                            implicit
                        };
                        if let Some(argument) = text.args.get(index) {
                            match argument {
                                TranslationArg::Component(component) => flatten(
                                    component,
                                    &style,
                                    language,
                                    depth + 1,
                                    mapped_depth + 1,
                                    emit,
                                )?,
                                TranslationArg::String(text) => emit(&style, text),
                                TranslationArg::Utf16(text) => {
                                    emit(&style, &text.to_string_lossy())
                                }
                                TranslationArg::Boolean(value) => {
                                    emit(&style, if *value { "true" } else { "false" })
                                }
                                TranslationArg::Number(value) => emit(&style, &value.to_string()),
                                TranslationArg::NbtNumber(value) => {
                                    emit(&style, &tag_as_json(value).to_string())
                                }
                                TranslationArg::Null => emit(&style, "null"),
                            }
                        }
                    }
                }
            }
        }
        ComponentContents::Object(object) => emit(&style, &object.info.default_fallback()),
        ComponentContents::Score(_) | ComponentContents::Nbt(_) => {}
    }
    for child in &component.siblings {
        flatten(child, &style, language, depth + 1, mapped_depth, emit)?;
    }
    Ok(())
}

pub(super) enum TranslationPart<'a> {
    Text(&'a str),
    Placeholder(Option<usize>),
}

pub(super) fn translation_parts(template: &str) -> Vec<TranslationPart<'_>> {
    let mut parts = Vec::new();
    let mut previous = 0;
    for (index, _) in template.match_indices('%') {
        if index < previous {
            continue;
        }
        let rest = &template[index + 1..];
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let (end, position) = if rest.starts_with('s') {
            (index + 2, None)
        } else if digits > 0 && rest[digits..].starts_with("$s") {
            let position = rest[..digits]
                .parse::<i32>()
                .ok()
                .and_then(|value| usize::try_from(value - 1).ok());
            (index + digits + 3, Some(position.unwrap_or(usize::MAX)))
        } else {
            continue;
        };
        if previous < index {
            parts.push(TranslationPart::Text(&template[previous..index]));
        }
        parts.push(TranslationPart::Placeholder(position));
        previous = end;
    }
    if previous < template.len() {
        parts.push(TranslationPart::Text(&template[previous..]));
    }
    parts
}
