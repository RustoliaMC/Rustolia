use super::legacy::{TranslationPart, flatten, translation_parts};
use super::*;
use crate::chat::TranslationArg;
use std::fmt::Write;

type Translator<'a> = dyn Fn(&str, &str) -> Option<String> + 'a;

/// Locale information travels with the codec invocation and affects encoding only.
pub struct LocaleAwareOps<'a> {
    pub locale: Option<&'a str>,
    pub translate: &'a Translator<'a>,
}

impl LocaleAwareOps<'_> {
    pub fn localize(&self, component: &Component) -> Component {
        let mut result = component.clone();
        let locale = self.locale.unwrap_or("en-US");
        let _ = super::codecs::walk(
            &mut result,
            &mut |part| {
                let ComponentContents::Translatable(text) = &part.contents else {
                    return;
                };
                let Some(translation) = (self.translate)(locale, &text.key) else {
                    return;
                };
                let mut children = Vec::new();
                let mut index = 0;
                for part in translation_parts(&translation) {
                    match part {
                        TranslationPart::Text(text) => children.push(Component::literal(text)),
                        TranslationPart::Placeholder(position) => {
                            let position = position.unwrap_or_else(|| {
                                let current = index;
                                index += 1;
                                current
                            });
                            if let Some(argument) = text.args.get(position) {
                                children.push(match argument {
                                    TranslationArg::Component(component) => component.clone(),
                                    TranslationArg::String(text) => Component::literal(text),
                                    TranslationArg::Utf16(text) => {
                                        Component::literal(text.to_string_lossy())
                                    }
                                    TranslationArg::Number(value) => {
                                        Component::literal(value.to_string())
                                    }
                                    TranslationArg::Boolean(value) => {
                                        Component::literal(value.to_string())
                                    }
                                    TranslationArg::NbtNumber(value) => {
                                        Component::literal(tag_as_json(value).to_string())
                                    }
                                    TranslationArg::Null => Component::literal("null"),
                                });
                            }
                        }
                    }
                }
                children.append(&mut part.siblings);
                part.contents = Component::empty().contents;
                part.siblings = children;
            },
            0,
        );
        result
    }

    pub fn encode_nbt(&self, component: &Component) -> Result<crate::nbt::Tag, AdventureError> {
        if self.locale.is_some() {
            AdventureCodecs::to_nbt(&self.localize(component))
        } else {
            AdventureCodecs::to_nbt(component)
        }
    }
}

pub struct DisplayNames;

impl DisplayNames {
    pub fn legacy(
        display_name: &Component,
        previous_legacy_name: Option<&str>,
    ) -> Result<String, AdventureError> {
        let mut result = LegacyComponentSerializer::SECTION.serialize(display_name)?;
        if let Some(previous) = previous_legacy_name {
            result.push_str(&last_colors(previous));
        }
        Ok(result)
    }

    pub fn for_chat<'a>(
        display_name: &'a Component,
        team_name: &'a Component,
        vanilla_scoreboard_coloring: bool,
    ) -> &'a Component {
        if vanilla_scoreboard_coloring {
            team_name
        } else {
            display_name
        }
    }
}

fn last_colors(input: &str) -> String {
    let mut codes = Vec::new();
    let mut marker = false;
    for ch in input.chars() {
        if marker && let Some(format) = crate::chat::LegacyFormat::from_code(ch) {
            if matches!(
                format,
                crate::chat::LegacyFormat::Color(_) | crate::chat::LegacyFormat::Reset
            ) {
                codes.clear();
            }
            codes.push(ch.to_ascii_lowercase());
        }
        marker = ch == '§';
    }
    codes.into_iter().flat_map(|ch| ['§', ch]).collect()
}

pub struct ComponentLogger;

impl ComponentLogger {
    pub fn ansi(
        component: &Component,
        locale: &LocaleAwareOps<'_>,
    ) -> Result<String, AdventureError> {
        let component = locale.localize(component);
        let mut output = String::new();
        let mut previous = Style::EMPTY;
        flatten(
            &component,
            &Style::EMPTY,
            &|_| None,
            0,
            0,
            &mut |style, text| {
                if text.is_empty() {
                    return;
                }
                if style != &previous {
                    if !previous.is_empty() {
                        output.push_str("\x1b[0m");
                    }
                    if let Some(color) = style.color {
                        let [_, r, g, b] = color.rgb().to_be_bytes();
                        let _ = write!(output, "\x1b[38;2;{r};{g};{b}m");
                    }
                    for (enabled, code) in [
                        (style.bold, 1),
                        (style.italic, 3),
                        (style.underlined, 4),
                        (style.obfuscated, 8),
                        (style.strikethrough, 9),
                    ] {
                        if enabled == Some(true) {
                            let _ = write!(output, "\x1b[{code}m");
                        }
                    }
                    previous = style.clone();
                }
                output.push_str(text);
            },
        )?;
        if !previous.is_empty() {
            output.push_str("\x1b[0m");
        }
        Ok(output)
    }

    pub fn log(
        component: &Component,
        locale: &LocaleAwareOps<'_>,
        emit: impl FnOnce(&str),
    ) -> Result<(), AdventureError> {
        emit(&Self::ansi(component, locale)?);
        Ok(())
    }
}

/// The Paper provider disables virtual output. The resolver supplies host-specific tags.
pub struct MiniMessage;

impl MiniMessage {
    pub const EMIT_VIRTUALS: bool = false;

    pub fn deserialize(input: &str) -> Component {
        Self::deserialize_with(input, &|_, _| None)
    }

    pub fn deserialize_with(
        input: &str,
        resolve: &impl Fn(&str, &[&str]) -> Option<Component>,
    ) -> Component {
        let mut stack = vec![(String::new(), Style::EMPTY)];
        let mut root = Component::empty();
        let mut plain = String::new();
        let mut rest = input;
        while let Some(ch) = rest.chars().next() {
            rest = &rest[ch.len_utf8()..];
            if ch == '\\' && rest.starts_with(['<', '\\']) {
                let escaped = rest.chars().next().unwrap_or_default();
                plain.push(escaped);
                rest = &rest[escaped.len_utf8()..];
                continue;
            }
            if ch != '<' {
                plain.push(ch);
                continue;
            }
            let Some(end) = tag_end(rest) else {
                plain.push(ch);
                continue;
            };
            let tag = &rest[..end];
            let (closing, tag_name) = tag
                .strip_prefix('/')
                .map_or((false, tag), |name| (true, name));
            let arguments = tag_arguments(tag_name.trim_end_matches('/'));
            let Some((name, args)) = arguments.split_first() else {
                plain.push(ch);
                continue;
            };
            let name = name.to_ascii_lowercase();
            let active = &stack[stack.len() - 1].1;
            if closing {
                if let Some(index) = stack
                    .iter()
                    .rposition(|(entry, _)| entry == &name && !entry.is_empty())
                {
                    flush(&mut root, &mut plain, active);
                    stack.truncate(index);
                } else {
                    plain.push_str(&format!("<{tag}>"));
                }
            } else if name == "reset" {
                flush(&mut root, &mut plain, active);
                stack.truncate(1);
            } else if let Some(style) = mini_style(&name, args, active) {
                flush(&mut root, &mut plain, active);
                if !tag.ends_with('/') {
                    stack.push((name, style));
                }
            } else {
                let resolved = resolve(&name, args).or_else(|| mini_insert(&name, args));
                if let Some(mut child) = resolved {
                    flush(&mut root, &mut plain, active);
                    child.style = child.style.apply_to(active);
                    root.append(child);
                } else {
                    plain.push_str(&format!("<{tag}>"));
                }
            }
            rest = &rest[end + 1..];
        }
        flush(&mut root, &mut plain, &stack[stack.len() - 1].1);
        root
    }
}

fn tag_end(rest: &str) -> Option<usize> {
    let mut quote = None;
    let mut escaped = false;
    for (index, ch) in rest.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
        } else if let Some(delimiter) = quote {
            if ch == delimiter {
                quote = None;
            }
        } else if matches!(ch, '\'' | '"') {
            quote = Some(ch);
        } else if ch == '>' {
            return Some(index);
        }
    }
    None
}

fn tag_arguments(tag: &str) -> Vec<&str> {
    let mut results = Vec::new();
    let mut quote = None;
    let mut escaped = false;
    let mut start = 0;
    for (index, ch) in tag.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
        } else if let Some(delimiter) = quote {
            if ch == delimiter {
                quote = None;
            }
        } else if matches!(ch, '\'' | '"') {
            quote = Some(ch);
        } else if ch == ':' {
            results.push(unquote(&tag[start..index]));
            start = index + 1;
        }
    }
    results.push(unquote(&tag[start..]));
    results
}

fn unquote(text: &str) -> &str {
    for delimiter in ['\'', '"'] {
        if let Some(body) = text
            .strip_prefix(delimiter)
            .and_then(|body| body.strip_suffix(delimiter))
        {
            return body;
        }
    }
    text
}

fn mini_insert(name: &str, args: &[&str]) -> Option<Component> {
    match (name, args) {
        ("newline" | "br", []) => Some(Component::literal("\n")),
        ("key" | "keybind", [key]) => Some(Component::keybind(*key)),
        ("lang" | "translate" | "tr", [key, arguments @ ..]) => Some(Component::translatable(
            *key,
            arguments
                .iter()
                .map(|argument| TranslationArg::Component(MiniMessage::deserialize(argument)))
                .collect(),
        )),
        ("selector" | "sel", [pattern]) => Some(Component::selector(*pattern, None)),
        ("score", [name, objective]) => Some(Component::score(*name, *objective)),
        _ => None,
    }
}

fn mini_style(name: &str, args: &[&str], parent: &Style) -> Option<Style> {
    let mut style = parent.clone();
    let (name, invert) = name
        .strip_prefix('!')
        .map_or((name, false), |name| (name, true));
    let enabled = Some(!invert && args.first() != Some(&"false"));
    match name {
        "bold" | "b" => style.bold = enabled,
        "italic" | "i" | "em" => style.italic = enabled,
        "underlined" | "u" => style.underlined = enabled,
        "strikethrough" | "st" => style.strikethrough = enabled,
        "obfuscated" | "obf" => style.obfuscated = enabled,
        "font" => {
            style.font = Some(crate::chat::FontDescription::Resource(
                Key::parse(args.first()?).ok()?.to_string(),
            ))
        }
        "insert" | "insertion" => style.insertion = Some(args.first()?.to_string()),
        "hover" if args.first() == Some(&"show_text") => {
            style.hover_event = Some(Box::new(HoverEvent::ShowText(Component::literal(
                *args.get(1)?,
            ))));
        }
        "click" => {
            let argument = args.get(1)?.to_string();
            style.click_event = Some(match *args.first()? {
                "open_url" => ClickEvent::OpenUrl(argument),
                "run_command" => ClickEvent::RunCommand(argument),
                "suggest_command" => ClickEvent::SuggestCommand(argument),
                "copy_to_clipboard" => ClickEvent::CopyToClipboard(argument),
                "change_page" => ClickEvent::ChangePage(argument.parse().ok()?),
                _ => return None,
            });
        }
        "color" | "colour" | "c" => style.color = Some(args.first()?.parse().ok()?),
        _ => style.color = Some(name.parse().ok()?),
    }
    Some(style)
}

fn flush(root: &mut Component, plain: &mut String, style: &Style) {
    if !plain.is_empty() {
        root.append(Component::literal(std::mem::take(plain)).with_style(style.clone()));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundSource {
    Master,
    Music,
    Record,
    Weather,
    Block,
    Hostile,
    Neutral,
    Player,
    Ambient,
    Voice,
    Ui,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VanillaSoundSource {
    Master,
    Music,
    Records,
    Weather,
    Blocks,
    Hostile,
    Neutral,
    Players,
    Ambient,
    Voice,
    Ui,
}

impl From<SoundSource> for VanillaSoundSource {
    fn from(source: SoundSource) -> Self {
        match source {
            SoundSource::Master => Self::Master,
            SoundSource::Music => Self::Music,
            SoundSource::Record => Self::Records,
            SoundSource::Weather => Self::Weather,
            SoundSource::Block => Self::Blocks,
            SoundSource::Hostile => Self::Hostile,
            SoundSource::Neutral => Self::Neutral,
            SoundSource::Player => Self::Players,
            SoundSource::Ambient => Self::Ambient,
            SoundSource::Voice => Self::Voice,
            SoundSource::Ui => Self::Ui,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AdventureSound {
    pub name: Key,
    pub source: SoundSource,
    pub volume: f32,
    pub pitch: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SoundEmitter {
    Position([f64; 3]),
    Entity(i32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct SoundPacket {
    pub sound: Sound,
    pub source: VanillaSoundSource,
    pub emitter: SoundEmitter,
    pub volume: f32,
    pub pitch: f32,
    pub seed: i64,
}

impl AdventureSound {
    pub fn packet(
        &self,
        emitter: SoundEmitter,
        seed: i64,
        registry: impl FnOnce(&Key) -> Option<Option<f32>>,
    ) -> (SoundPacket, f32) {
        let registered = registry(&self.name);
        let range = registered.flatten().unwrap_or({
            if self.volume > 1.0 {
                16.0 * self.volume
            } else {
                16.0
            }
        });
        let sound = resolve_sound(self.name.clone(), |_| registered.is_some());
        (
            SoundPacket {
                sound,
                source: self.source.into(),
                emitter,
                volume: self.volume,
                pitch: self.pitch,
                seed,
            },
            range,
        )
    }
}
