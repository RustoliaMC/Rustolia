//! ClientboundSoundPacket and ClientboundStopSoundPacket.
use super::{put_string, put_varint};
pub(crate) const STOP_SOUND: u32 = 121;

pub const SOUND: u32 = 119;
pub(crate) const BLOCKS: u8 = 4;
pub(crate) const PLAYERS: u8 = 7;

pub(crate) fn packet(
    sound: u32,
    category: u8,
    position: [f64; 3],
    volume: f32,
    pitch: f32,
    seed: i64,
) -> Vec<u8> {
    let mut body = Vec::with_capacity(32);
    put_varint(&mut body, sound as usize + 1);
    tail(body, category, position, volume, pitch, seed)
}

/// A direct holder allows commands to play resource-pack sounds that do
/// not have a registry id. Variable-range sound events have no fixed range.
pub(crate) fn direct(
    name: &str,
    category: u8,
    position: [f64; 3],
    volume: f32,
    pitch: f32,
    seed: i64,
) -> Vec<u8> {
    let mut body = vec![0];
    put_string(&mut body, name);
    body.push(0);
    tail(body, category, position, volume, pitch, seed)
}

pub(crate) fn stop(name: Option<&str>, source: Option<u8>) -> Vec<u8> {
    let mut body = vec![u8::from(source.is_some()) | (u8::from(name.is_some()) << 1)];
    if let Some(source) = source {
        body.push(source);
    }
    if let Some(name) = name {
        put_string(&mut body, name);
    }
    body
}

fn tail(
    mut body: Vec<u8>,
    category: u8,
    position: [f64; 3],
    volume: f32,
    pitch: f32,
    seed: i64,
) -> Vec<u8> {
    body.push(category);
    for coord in position {
        body.extend(((coord * 8.) as i32).to_be_bytes());
    }
    body.extend(volume.to_be_bytes());
    body.extend(pitch.to_be_bytes());
    body.extend(seed.to_be_bytes());
    body
}
