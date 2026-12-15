//! Java Properties.load(Reader) and the UTF-8 writer used by Settings.store.

use super::{Entries, invalid};
use std::borrow::Cow;
use std::io;

const SPACE: [char; 3] = [' ', '\t', '\x0c'];

pub(super) fn read(bytes: &[u8]) -> io::Result<Entries> {
    let text = match std::str::from_utf8(bytes) {
        Ok(s) => Cow::Borrowed(s),
        // The decoder retries the entire file, including otherwise valid
        // UTF-8 sequences, as ISO-8859-1 after a malformed byte.
        Err(_) => Cow::Owned(bytes.iter().copied().map(char::from).collect::<String>()),
    };
    let mut entries = Entries::new();
    let mut logical = String::new();
    for line in text.replace("\r\n", "\n").split_terminator(['\r', '\n']) {
        let line = line.trim_start_matches(SPACE);
        if logical.is_empty() && (line.is_empty() || line.starts_with(['#', '!'])) {
            continue;
        }
        logical.push_str(line);
        if line.bytes().rev().take_while(|&c| c == b'\\').count() % 2 != 0 {
            logical.pop();
            continue;
        }
        insert(&mut entries, &logical)?;
        logical.clear();
    }
    if !logical.is_empty() {
        insert(&mut entries, &logical)?;
    }
    Ok(entries)
}

fn insert(entries: &mut Entries, line: &str) -> io::Result<()> {
    let mut escaped = false;
    let mut end = line.len();
    for (i, c) in line.char_indices() {
        if !escaped && (c == '=' || c == ':' || SPACE.contains(&c)) {
            end = i;
            break;
        }
        escaped = !escaped && c == '\\';
    }
    let rest = line[end..].trim_start_matches(SPACE);
    let value = rest
        .strip_prefix(['=', ':'])
        .unwrap_or(rest)
        .trim_start_matches(SPACE);
    entries.insert(decode(&line[..end])?, decode(value)?);
    Ok(())
}

fn decode(text: &str) -> io::Result<String> {
    if !text.contains('\\') {
        return Ok(text.to_owned());
    }
    // Unicode escapes encode one UTF-16 code unit. Decode surrogate pairs
    // together, rejecting isolated halves instead of silently losing data.
    let mut units = Vec::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(mut c) = chars.next() {
        if c == '\\' {
            c = match chars.next() {
                Some('u') => {
                    let mut unit = 0;
                    for _ in 0..4 {
                        let digit = chars
                            .next()
                            .and_then(|c| c.to_digit(16))
                            .ok_or_else(|| invalid("malformed Unicode escape"))?;
                        unit = unit * 16 + digit as u16;
                    }
                    units.push(unit);
                    continue;
                }
                Some('n') => '\n',
                Some('r') => '\r',
                Some('f') => '\x0c',
                Some('t') => '\t',
                Some(other) => other,
                None => break,
            };
        }
        units.extend_from_slice(c.encode_utf16(&mut [0; 2]));
    }
    String::from_utf16(&units).map_err(|_| invalid("unpaired Unicode surrogate"))
}

fn encode(output: &mut String, text: &str, key: bool) {
    for (i, c) in text.char_indices() {
        match c {
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            '\x0c' => output.push_str("\\f"),
            ' ' if key || i == 0 => output.push_str("\\ "),
            '=' | ':' | '#' | '!' | '\\' => {
                output.push('\\');
                output.push(c);
            }
            _ => output.push(c),
        }
    }
}

pub(super) fn write(entries: &Entries) -> Vec<u8> {
    // Match JDK string ordering for supplementary characters. Skip comments
    // like Paper.skipServerPropertiesComments to give stable output.
    let mut sorted: Vec<_> = entries.iter().collect();
    sorted.sort_unstable_by(|(a, _), (b, _)| a.encode_utf16().cmp(b.encode_utf16()));
    let mut output = String::new();
    for (key, value) in sorted {
        encode(&mut output, key, true);
        output.push('=');
        encode(&mut output, value, false);
        output.push('\n');
    }
    output.into_bytes()
}
