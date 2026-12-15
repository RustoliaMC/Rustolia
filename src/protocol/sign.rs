//! Protocol 777 sign packet bodies, excluding frame and packet ID.
use super::{invalid, pack_position, put_varint, read_string, unpack_position, varint};
use crate::chunk::{HANGING_SIGN, SIGN, Sign};
use crate::chunk_wire::ChunkIds;
use crate::nbt::{Tag, write_network};
use crate::registry::RegistrySnapshot;
use std::io;

pub const BLOCK_ENTITY_DATA: u32 = 6;
pub const OPEN_EDITOR: u32 = 61;
pub const SIGN_UPDATE: u32 = 62;

#[derive(Debug, PartialEq, Eq)]
pub struct Update {
    pub pos: [i32; 3],
    pub front: bool,
    pub lines: [String; 4],
}

pub fn open_editor(pos: [i32; 3], front: bool) -> Vec<u8> {
    let mut data = pack_position(pos).to_be_bytes().to_vec();
    put_varint(&mut data, usize::from(front));
    data
}

/// Both LevelChunkPacketData and BlockEntityData use the same public
/// SignBlockEntity update tag, reconstructed without disk-only fields.
pub(crate) fn encoded_tag(sign: &Sign) -> io::Result<Vec<u8>> {
    write_network(&Tag::Compound(sign.update_tag()?))
        .map_err(|_| invalid("invalid sign update tag"))
}

pub fn block_entity(
    registry: &RegistrySnapshot,
    pos: [i32; 3],
    sign: &Sign,
) -> io::Result<Vec<u8>> {
    block_entity_for(registry, pos, sign, SIGN)
}

/// HangingSignBlockEntity inherits the ordinary update tag but has its
/// own registry entry. Resolve the kind from the block via Sign::entity_id.
pub fn block_entity_for(
    registry: &RegistrySnapshot,
    pos: [i32; 3],
    sign: &Sign,
    kind: &str,
) -> io::Result<Vec<u8>> {
    if !matches!(kind, SIGN | HANGING_SIGN) {
        return Err(invalid("invalid sign block entity"));
    }
    let kind = registry
        .block_entity_id(kind)
        .ok_or_else(|| invalid("missing sign block entity"))?;
    let mut data = pack_position(pos).to_be_bytes().to_vec();
    put_varint(&mut data, kind as usize);
    data.extend(encoded_tag(sign)?);
    Ok(data)
}

/// ServerGamePacketListenerImpl applies Paper.maxSignLength (default 80
/// code points) before ChatFormatting.stripFormatting, on each line.
fn listener_line(value: &str) -> String {
    let mut chars = value.chars().take(80).peekable();
    let mut line = String::new();
    while let Some(ch) = chars.next() {
        if ch == '§'
            && chars
                .next_if(|code| matches!(code.to_ascii_lowercase(), '0'..='9' | 'a'..='f' | 'k'..='o' | 'r'))
                .is_some()
        {
            continue;
        }
        line.push(ch);
    }
    line
}

/// ServerboundSignUpdatePacket uses a fixed-size list with no count.
/// Validate the full wire strings before applying the listener's limit.
pub fn read(data: &[u8]) -> io::Result<Update> {
    let (packed, mut data) = data
        .split_first_chunk()
        .ok_or_else(|| invalid("missing sign position"))?;
    let pos = unpack_position(i64::from_be_bytes(*packed));
    let mut lines = [const { String::new() }; 4];
    for line in &mut lines {
        *line = listener_line(read_string(&mut data, 384)?);
    }
    // SignTextSlot uses ByIdMap.ZERO, so unknown IDs select BACK.
    let front = varint(&mut data, 5)? == 1;
    if !data.is_empty() {
        return Err(invalid("trailing sign data"));
    }
    Ok(Update { pos, front, lines })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::put_string;

    const POS: [i32; 3] = [-30_000_000, -61, 29_999_999];

    fn body(lines: [&str; 4], side: usize) -> Vec<u8> {
        let mut data = pack_position(POS).to_be_bytes().to_vec();
        for line in lines {
            put_string(&mut data, line);
        }
        put_varint(&mut data, side);
        data
    }

    #[test]
    fn sign_update_limits_code_points_before_stripping_codes() {
        let edge = "🌲".repeat(79);
        let cut = format!("{edge}§r");
        let full = "🌲".repeat(192);
        let data = body([&cut, &full, " §KHello§r§x ", "a\tb"], 1);
        let update = read(&data).unwrap();
        assert_eq!(update.pos, POS);
        assert!(update.front);
        assert_eq!(update.lines[0], format!("{edge}§"));
        assert_eq!(update.lines[1], "🌲".repeat(80));
        assert_eq!(update.lines[2], " Hello§x ");
        assert_eq!(update.lines[3], "a\tb");
        assert!(!read(&body([""; 4], 128)).unwrap().front);
        assert!(read(&body(["", "", "", &format!("{full}a")], 0)).is_err());
    }

    #[test]
    fn sign_update_consumes_exactly_four_utf8_lines_and_side() {
        let mut data = body(["a", "b", "c", "d"], 0);
        for end in 0..data.len() {
            assert!(read(&data[..end]).is_err());
        }
        assert!(!read(&data).unwrap().front);
        data.push(0);
        assert!(read(&data).is_err());
        data.pop();
        data[9] = 0xff;
        assert!(read(&data).is_err());
    }
}
