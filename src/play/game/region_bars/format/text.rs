use crate::commands::TEAM_COLORS;
use crate::nbt::Tag;
use crate::play::game::beds::announce::{RGB, mini_message};
use std::fmt::Write;

fn rgb(name: &str) -> Option<u32> {
    if let Some(hex) = name.strip_prefix('#') {
        return (hex.len() == 6)
            .then(|| u32::from_str_radix(hex, 16).ok())
            .flatten();
    }
    TEAM_COLORS
        .iter()
        .position(|n| n.eq_ignore_ascii_case(name))
        .map(|i| RGB[i])
}

// Expand the two-stop gradients used in Canvas' labels to per-character
// MiniMessage colors. Preserve a surrounding bold style on the whole run.
fn gradient(colors: &str, content: &str, out: &mut String) -> Option<()> {
    let (a, b) = colors.split_once(':')?;
    let a = rgb(a)?.to_be_bytes();
    let b = rgb(b)?.to_be_bytes();
    let bold = content
        .strip_prefix("<b>")
        .and_then(|s| s.strip_suffix("</b>"))
        .or_else(|| {
            content
                .strip_prefix("<bold>")
                .and_then(|s| s.strip_suffix("</bold>"))
        });
    let text = bold.unwrap_or(content);
    if text.contains(['<', '\\']) {
        return None;
    }
    if bold.is_some() {
        out.push_str("<b>");
    }
    let length = text.chars().count().saturating_sub(1).max(1) as f32;
    for (i, letter) in text.chars().enumerate() {
        let t = i as f32 / length;
        let [r, g, b] = [1, 2, 3].map(|i| {
            let start = f32::from(a[i]);
            (start + t * (f32::from(b[i]) - start)).round() as u8
        });
        write!(
            out,
            "<#{r:02x}{g:02x}{b:02x}>{letter}</#{r:02x}{g:02x}{b:02x}>"
        )
        .unwrap();
    }
    if bold.is_some() {
        out.push_str("</b>");
    }
    Some(())
}

pub(super) fn parse(mut input: &str) -> Tag {
    const PREFIX: &str = "<gradient:";
    if !input.contains(PREFIX) {
        return mini_message(input, None);
    }
    let mut out = String::new();
    while let Some((before, rest)) = input.split_once(PREFIX) {
        out.push_str(before);
        let Some((colors, body)) = rest.split_once('>') else {
            out.push_str(PREFIX);
            input = rest;
            break;
        };
        let Some((content, tail)) = body.split_once("</gradient>") else {
            out.push_str(PREFIX);
            input = rest;
            break;
        };
        if before.ends_with('\\') || gradient(colors, content, &mut out).is_none() {
            out.push_str(PREFIX);
            out.push_str(&rest[..rest.len() - tail.len()]);
        }
        input = tail;
    }
    out.push_str(input);
    mini_message(&out, None)
}
