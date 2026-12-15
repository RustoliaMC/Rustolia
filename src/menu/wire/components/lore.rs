//! ItemLore.STREAM_CODEC is a VarInt length followed by up to 256
//! ComponentSerialization values. Only canonical literal strings are live.
use crate::nbt::{self, Tag};
use crate::protocol::varint;

const MAX_LINES: usize = 256;
// Bound the contribution of one stack to a multi-slot inventory frame.
// This is a local supported subset, independent of ItemLore.MAX_LINES.
const MAX_BYTES: usize = 16 * 1024;

pub(super) fn valid(lines: &[Tag]) -> bool {
    if lines.len() > MAX_LINES {
        return false;
    }
    let mut bytes = lines.len() * 3; // anonymous tag ID and u16 string length
    for line in lines {
        let Tag::String(text) = line else {
            return false;
        };
        for code in char::decode_utf16(text.as_utf16().iter().copied()) {
            // DataOutput.writeUTF encodes supplementary characters as two
            // three-byte surrogates and U+0000 in two bytes.
            bytes += match code {
                Ok('\u{1}'..='\u{7f}') => 1,
                Ok('\0' | '\u{80}'..='\u{7ff}') => 2,
                Ok('\u{800}'..='\u{ffff}') => 3,
                Ok(_) => 6,
                Err(_) => return false,
            };
            if bytes > MAX_BYTES {
                return false;
            }
        }
    }
    true
}

pub(super) fn read(data: &mut &[u8]) -> Option<Vec<Tag>> {
    let count = varint(data, 5).ok()? as usize;
    if count > MAX_LINES || count > data.len() / 3 {
        return None;
    }
    let mut lines = Vec::with_capacity(count);
    let mut budget = MAX_BYTES;
    for _ in 0..count {
        if data.first() != Some(&8) {
            return None;
        }
        let (line, size) =
            nbt::read_network_prefix(&data[..data.len().min(budget)], nbt::Limits::default())
                .ok()?;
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
