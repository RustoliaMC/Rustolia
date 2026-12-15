//! WorldConfig.Sleeping uses plain translation keys for "default" and
//! Adventure MiniMessage for overrides. Only interpret text and styling
//! here. Unsupported tags remain literal, never client actions.
use super::{Session, overlay, translation};
use crate::commands::TEAM_COLORS;
use crate::nbt::{Compound, Tag};
use std::io;

pub(super) fn announce(
    session: &mut Session<'_>,
    message: &str,
    key: &str,
    counts: Option<(i32, i32)>,
) -> io::Result<()> {
    if let Some(value) = component(message, key, counts) {
        overlay(session, value)?;
    }
    Ok(())
}

fn component(message: &str, key: &str, counts: Option<(i32, i32)>) -> Option<Tag> {
    // String.isBlank uses Character.isWhitespace, which excludes nonbreaking
    // spaces. Canvas does not trim a nonblank message before checking default.
    if message.chars().all(|c| {
        matches!(c, '\u{1c}'..='\u{1f}')
            || c.is_whitespace() && !matches!(c, '\u{85}' | '\u{a0}' | '\u{2007}' | '\u{202f}')
    }) {
        return None;
    }
    if message.eq_ignore_ascii_case("default") {
        let mut fields = translation(key);
        if let Some((count, total)) = counts {
            fields.insert("with", Tag::List(vec![Tag::Int(count), Tag::Int(total)]));
        }
        return Some(Tag::Compound(fields));
    }
    Some(mini_message(message, counts))
}

// NamedTextColor substitutes an exact palette match for an RGB value.
pub(in crate::play::game) use crate::commands::view::RGB;

fn color(value: &str) -> Option<String> {
    if let Some(hex) = value.strip_prefix('#') {
        let rgb = u32::from_str_radix(hex, 16).ok()?;
        if let Some(index) = RGB.iter().position(|&n| n == rgb) {
            return Some(TEAM_COLORS[index].into());
        }
        return (rgb <= 0xffffff).then(|| format!("#{rgb:06X}"));
    }
    let name = match value {
        "grey" => "gray",
        "dark_grey" => "dark_gray",
        name => name,
    };
    TEAM_COLORS.contains(&name).then(|| name.to_owned())
}

fn style(tag: &str) -> Option<(&'static str, Tag)> {
    let (name, arg) = tag.split_once(':').unwrap_or((tag, ""));
    let arg = arg.trim_matches(['\'', '"']);
    let key = match name.strip_prefix('!').unwrap_or(name) {
        "bold" | "b" => "bold",
        "italic" | "i" | "em" => "italic",
        "underlined" | "u" => "underlined",
        "strikethrough" | "st" => "strikethrough",
        "obfuscated" | "obf" => "obfuscated",
        _ => {
            let value = match name {
                "color" | "colour" | "c" => arg,
                _ => tag,
            };
            return Some(("color", Tag::String(color(value)?.into())));
        }
    };
    let enabled = !name.starts_with('!') && !matches!(arg, "off" | "false");
    Some((key, Tag::Byte(enabled.into())))
}

#[derive(Default)]
struct Frame {
    name: String,
    style: Compound,
    text: String,
    extra: Vec<Tag>,
}

impl Frame {
    fn flush(&mut self, text: &mut String) {
        if self.extra.is_empty() {
            self.text.push_str(text);
            text.clear();
        } else if !text.is_empty() {
            self.extra.push(Tag::String(std::mem::take(text).into()));
        }
    }

    fn finish(mut self) -> Tag {
        // Adventure compacts a sole styled child into its empty parent.
        if self.text.is_empty()
            && self.extra.len() == 1
            && let Some(Tag::Compound(child)) = self.extra.first_mut()
        {
            for (key, value) in self.style.iter() {
                if child.get_utf16(key.as_utf16()).is_none() {
                    child.insert(key.clone(), value.clone());
                }
            }
            return self.extra.pop().unwrap();
        }
        if self.style.is_empty() && self.extra.is_empty() {
            return Tag::String(self.text.into());
        }
        self.style.insert("text", Tag::String(self.text.into()));
        if !self.extra.is_empty() {
            self.style.insert("extra", Tag::List(self.extra));
        }
        Tag::Compound(self.style)
    }
}

fn close(stack: &mut Vec<Frame>, depth: usize) {
    while stack.len() > depth {
        let child = stack.pop().unwrap();
        let parent = stack.last_mut().unwrap();
        parent.extra.push(child.finish());
    }
}

pub(in crate::play::game) fn mini_message(mut input: &str, counts: Option<(i32, i32)>) -> Tag {
    let mut stack = vec![Frame::default()];
    let mut text = String::new();
    while let Some(index) = input.find(['<', '\\']) {
        text.push_str(&input[..index]);
        input = &input[index..];
        if let Some(rest) = input.strip_prefix('\\') {
            if rest.starts_with(['<', '\\']) {
                text.push_str(&rest[..1]);
                input = &rest[1..];
            } else {
                text.push('\\');
                input = rest;
            }
            continue;
        }
        let Some(end) = input[1..].find(['<', '>']) else {
            break;
        };
        if input.as_bytes()[end + 1] != b'>' {
            text.push('<');
            input = &input[1..];
            continue;
        }
        let (raw, rest) = input.split_at(end + 2);
        input = rest;
        let tag = raw[1..raw.len() - 1].to_ascii_lowercase();
        if let Some((count, total)) = counts
            && matches!(tag.as_str(), "count" | "total")
        {
            let value = if tag == "count" { count } else { total };
            text.push_str(&value.to_string());
        } else if matches!(tag.as_str(), "br" | "newline") {
            text.push('\n');
        } else if tag == "reset" {
            stack.last_mut().unwrap().flush(&mut text);
            close(&mut stack, 1);
        } else if let Some(name) = tag.strip_prefix('/')
            && !name.is_empty()
            && let Some(depth) = stack.iter().rposition(|f| f.name == name)
        {
            stack.last_mut().unwrap().flush(&mut text);
            close(&mut stack, depth);
        } else if stack.len() < crate::nbt::MAX_DEPTH / 2
            && let Some((key, value)) = style(&tag)
        {
            // Each level can add both a compound and an extra list.
            stack.last_mut().unwrap().flush(&mut text);
            stack.push(Frame {
                name: tag.split(':').next().unwrap().to_owned(),
                style: [(key, value)].into_iter().collect(),
                ..Frame::default()
            });
        } else {
            text.push_str(raw);
        }
    }
    text.push_str(input);
    stack.last_mut().unwrap().flush(&mut text);
    close(&mut stack, 1);
    stack.pop().unwrap().finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleep_announcements_default_disabled_and_literal() {
        for key in [
            "sleep.skipping_night",
            "sleep.not_possible",
            "sleep.players_sleeping",
        ] {
            let counts = (key == "sleep.players_sleeping").then_some((2, 7));
            assert_eq!(component(" \t\n", key, counts), None);
            let mut expected = translation(key);
            if counts.is_some() {
                expected.insert("with", Tag::List(vec![Tag::Int(2), Tag::Int(7)]));
            }
            assert_eq!(
                component("DeFaUlT", key, counts),
                Some(Tag::Compound(expected))
            );
            assert_eq!(
                component(" default ", key, counts),
                Some(Tag::String(" default ".into()))
            );
        }
        assert_eq!(
            mini_message("<count>/<total>", None),
            Tag::String("<count>/<total>".into())
        );
        assert_eq!(
            mini_message(r"\<count> <COUNT>/<total><br><unknown>", Some((2, 7))),
            Tag::String("<count> 2/7\n<unknown>".into())
        );
    }

    #[test]
    fn sleep_announcements_style_counts_and_reset() {
        let tag = mini_message(
            "<gold>Sleeping <bold><count></bold>/<total><reset> <#a1b2c3>✔",
            Some((2, 7)),
        );
        let styled = |text: &str, key: &str, value| {
            Tag::Compound(
                [("text", Tag::String(text.into())), (key, value)]
                    .into_iter()
                    .collect(),
            )
        };
        let mut gold = Compound::new();
        gold.insert("text", Tag::String("Sleeping ".into()));
        gold.insert("color", Tag::String("gold".into()));
        gold.insert(
            "extra",
            Tag::List(vec![
                styled("2", "bold", Tag::Byte(1)),
                Tag::String("/7".into()),
            ]),
        );
        let mut root = Compound::new();
        root.insert("text", Tag::String("".into()));
        root.insert(
            "extra",
            Tag::List(vec![
                Tag::Compound(gold),
                Tag::String(" ".into()),
                styled("✔", "color", Tag::String("#A1B2C3".into())),
            ]),
        );
        assert_eq!(tag, Tag::Compound(root));
        assert_eq!(
            mini_message("<color:#ff5555>Bed</color>", None),
            styled("Bed", "color", Tag::String("red".into()))
        );
        assert_eq!(
            mini_message("<!italic>Sleep", None),
            styled("Sleep", "italic", Tag::Byte(0))
        );
    }
}
