//! ItemLore.STREAM_CODEC is a VarInt length followed by up to 256
//! ComponentSerialization values.
use crate::nbt::{self, Tag};
use crate::protocol::varint;

const MAX_LINES: usize = 256;
// Bound the contribution of one stack to a multi-slot inventory frame.
// This is a local supported subset, independent of ItemLore.MAX_LINES.
const MAX_BYTES: usize = 16 * 1024;

const LIMITS: nbt::Limits = nbt::Limits {
    max_depth: 32,
    max_tags: MAX_BYTES,
    max_bytes: 2 * 1024 * 1024,
};

// Check saved and plugin-supplied trees before the recursive chat decoder.
// Charge at least one unit per tag and UTF-16 unit before encoding exact bytes.
pub(super) fn bounded(tag: &Tag, depth: usize, remaining: &mut usize) -> Option<()> {
    fn string(text: &nbt::NbtString, remaining: &mut usize) -> Option<()> {
        *remaining = remaining.checked_sub(text.as_utf16().len())?;
        char::decode_utf16(text.as_utf16().iter().copied())
            .all(|c| c.is_ok())
            .then_some(())
    }
    if depth >= LIMITS.max_depth && matches!(tag, Tag::List(_) | Tag::Compound(_)) {
        return None;
    }
    *remaining = remaining.checked_sub(1)?;
    match tag {
        Tag::End => return None,
        Tag::String(text) => string(text, remaining)?,
        Tag::Compound(fields) => {
            for (key, child) in fields.iter() {
                string(key, remaining)?;
                bounded(child, depth + 1, remaining)?;
            }
        }
        Tag::List(children) => {
            for child in children {
                bounded(child, depth + 1, remaining)?;
            }
        }
        Tag::ByteArray(bytes) => *remaining = remaining.checked_sub(bytes.len())?,
        Tag::IntArray(words) => *remaining = remaining.checked_sub(words.len() * 4)?,
        Tag::LongArray(words) => *remaining = remaining.checked_sub(words.len() * 8)?,
        _ => {}
    }
    Some(())
}

fn component_size(tag: &Tag, budget: usize, custom_name: bool) -> Option<usize> {
    if let Tag::String(text) = tag {
        // DataOutput.writeUTF uses two bytes for NUL and encodes a
        // supplementary character as two three-byte surrogates.
        let mut size = 3;
        for code in char::decode_utf16(text.as_utf16().iter().copied()) {
            size += match code.ok()? {
                '\u{1}'..='\u{7f}' => 1,
                '\0' | '\u{80}'..='\u{7ff}' => 2,
                '\u{800}'..='\u{ffff}' => 3,
                _ => 6,
            };
            if size > budget {
                return None;
            }
        }
        return (size <= budget).then_some(size);
    }
    if !matches!(tag, Tag::Compound(_)) {
        return None;
    }
    let mut remaining = budget;
    bounded(tag, 0, &mut remaining)?;
    let size = nbt::write_network(tag).ok()?.len();
    if size > budget {
        return None;
    }
    let component = crate::chat::ComponentSerialization::from_nbt(tag).ok()?;
    if custom_name {
        let units = component.get_utf16_limited(51, &crate::chat::TextEnvironment::default());
        if !crate::anvil::valid_name(&nbt::NbtString::from_utf16(&units)) {
            return None;
        }
    }
    Some(size)
}

pub(super) fn valid_name(tag: &Tag, custom_name: bool) -> bool {
    if custom_name && let Tag::String(text) = tag {
        return crate::anvil::valid_name(text);
    }
    component_size(tag, MAX_BYTES, custom_name).is_some()
}

pub(super) fn read_name(data: &mut &[u8], custom_name: bool) -> Option<Tag> {
    let limit = if custom_name && data.first() == Some(&8) {
        153
    } else {
        MAX_BYTES
    };
    let (tag, size) = nbt::read_network_prefix(&data[..data.len().min(limit)], LIMITS).ok()?;
    if !valid_name(&tag, custom_name) {
        return None;
    }
    *data = &data[size..];
    Some(tag)
}

pub(super) fn valid(lines: &[Tag]) -> bool {
    lines.len() <= MAX_LINES
        && lines
            .iter()
            .try_fold(MAX_BYTES, |budget, line| {
                Some(budget - component_size(line, budget, false)?)
            })
            .is_some()
}

pub(super) fn write(bytes: &mut Vec<u8>, lines: &[Tag]) -> std::io::Result<()> {
    crate::protocol::put_varint(bytes, lines.len());
    for line in lines {
        bytes.extend(
            nbt::write_network(line).map_err(|_| crate::protocol::invalid("invalid lore line"))?,
        );
    }
    Ok(())
}

pub(super) fn read(data: &mut &[u8]) -> Option<Vec<Tag>> {
    let count = varint(data, 5).ok()? as usize;
    if count > MAX_LINES || count > data.len() / 3 {
        return None;
    }
    let mut lines = Vec::with_capacity(count);
    let mut budget = MAX_BYTES;
    for _ in 0..count {
        if !matches!(data.first(), Some(8 | 10)) {
            return None;
        }
        let (line, size) =
            nbt::read_network_prefix(&data[..data.len().min(budget)], LIMITS).ok()?;
        budget -= size;
        lines.push(line);
        *data = &data[size..];
    }
    valid(&lines).then_some(lines)
}

#[test]
fn literal_lore_respects_line_count_encoding_and_patch_boundaries() {
    let line = Tag::String("".into());
    assert!(valid(&vec![line.clone(); MAX_LINES]));
    assert!(!valid(&vec![line; MAX_LINES + 1]));
    assert!(!valid(&[Tag::String(crate::nbt::NbtString::from_utf16(
        &[0xd800]
    ))]));
    // Each supplementary character consumes two modified UTF-8 surrogates.
    let mut text = "🍃".repeat((MAX_BYTES - 3) / 6);
    text.push('x');
    assert!(valid(&[Tag::String(text.clone().into())]));
    text.push('x');
    assert!(!valid(&[Tag::String(text.into())]));
    for mut body in [&[1, 10, 0, 0][..], &[1, 8, 0, 2, 65], &[0x81, 2]] {
        assert!(read(&mut body).is_none());
    }
    let mut data = &[1, 8, 0, 0, 42][..];
    assert_eq!(read(&mut data).unwrap(), [Tag::String("".into())]);
    assert_eq!(data, [42]);
}

#[cfg(test)]
fn styled(text: &str) -> Tag {
    Tag::Compound(
        [
            ("text", Tag::String(text.into())),
            ("color", Tag::String("gold".into())),
            ("bold", Tag::Byte(1)),
            (
                "extra",
                Tag::List(vec![Tag::Compound(
                    [("text", Tag::String("!".into())), ("italic", Tag::Byte(1))]
                        .into_iter()
                        .collect(),
                )]),
            ),
        ]
        .into_iter()
        .collect(),
    )
}

#[test]
fn styled_names_and_mixed_lore_survive_save_and_wire_boundaries() {
    use super::{CUSTOM_NAME, Item, component_hash, supported};
    let name = styled("Stone");
    let lines = vec![Tag::String("Plain".into()), styled("Rare")];
    let mut item = Item::new("stone", 1).unwrap();
    for key in [CUSTOM_NAME, Item::PATROL_NAME] {
        item.add_text_name(key, name.clone()).unwrap();
        let mut bytes = nbt::write_network(&name).unwrap();
        bytes.push(42);
        let mut body = bytes.as_slice();
        assert_eq!(
            read_name(&mut body, key == CUSTOM_NAME).as_ref(),
            Some(&name)
        );
        assert_eq!(body, [42]);
    }
    item.add_lore(lines.clone(), false).unwrap();
    assert!(supported(&item));
    assert!(component_hash(CUSTOM_NAME, &name).is_some());
    let Tag::Compound(saved) = item.compound(None) else {
        unreachable!()
    };
    let bytes = nbt::write_file(&saved).unwrap();
    let loaded = nbt::read_file(&bytes, nbt::Limits::default()).unwrap();
    assert_eq!(Item::parse(&loaded).unwrap(), item);

    let mut bytes = Vec::new();
    write(&mut bytes, &lines).unwrap();
    bytes.push(42);
    let mut body = bytes.as_slice();
    assert_eq!(read(&mut body).unwrap(), lines);
    assert_eq!(body, [42]);
}

#[test]
fn malformed_deep_and_oversized_text_is_rejected() {
    let mut deep = styled("deep");
    for _ in 0..=LIMITS.max_depth / 2 {
        deep = Tag::Compound(
            [
                ("text", Tag::String("".into())),
                ("extra", Tag::List(vec![deep])),
            ]
            .into_iter()
            .collect(),
        );
    }
    for tag in [
        Tag::Compound([("text", Tag::Int(1))].into_iter().collect()),
        Tag::Compound(
            [("text", Tag::String("x".into())), ("extra", Tag::Int(1))]
                .into_iter()
                .collect(),
        ),
        styled(&"x".repeat(MAX_BYTES)),
        deep,
    ] {
        assert!(!valid_name(&tag, true));
        assert!(!valid_name(&tag, false));
        assert!(!valid(std::slice::from_ref(&tag)));
        let mut bytes = vec![1];
        bytes.extend(nbt::write_network(&tag).unwrap());
        assert!(read(&mut bytes.as_slice()).is_none());
    }
    assert!(!valid_name(&styled(&"x".repeat(50)), true));
    assert!(!valid(&[
        styled(&"x".repeat(MAX_BYTES / 2)),
        styled(&"y".repeat(MAX_BYTES / 2))
    ]));
}
