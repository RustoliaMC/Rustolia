//! Protocol 777 shared framing. A compression threshold takes effect only
//! after Set Compression itself has been sent in the old format.
pub mod boss;
pub(crate) mod chat;
mod configuration;
pub(crate) mod custom;
mod game_bridge;
pub(crate) use game_bridge::put_varint;
pub mod keepalive;
mod login;
mod outgoing;
pub(crate) mod particle;
pub mod proxy;
pub mod sign;
pub(crate) mod sound;
pub mod waypoint;
pub(crate) use outgoing::{PreparedFrame, prepare_frame};
pub mod online;
pub use configuration::{ClientInformation, ConfigurationTasks, configure, configure_with_brand};
pub(crate) use configuration::{ConfigurationRequest, ConfiguredClient, PreparedConfiguration};
pub use login::{LoginSession, Profile};

use crate::storage::Compression;
use std::io::{self, Read, Write};
pub const VERSION: u32 = crate::protocol_game::PROTOCOL_VERSION;
const FRAME_LIMIT: usize = (1 << 21) - 1;
const INFLATED_LIMIT: usize = crate::protocol_game::MAX_PACKET_BODY;
const PLAY_READ_SIZE: usize = 8192;

pub(crate) fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

/// Java UUID.nameUUIDFromBytes, used by both offline profiles and resource packs.
fn name_uuid(name: &[u8]) -> [u8; 16] {
    let mut id = md5::compute(name).0;
    id[6] = id[6] & 15 | 0x30;
    id[8] = id[8] & 63 | 0x80;
    id
}

pub(crate) fn varint(input: &mut impl Read, limit: usize) -> io::Result<u32> {
    let mut value = 0;
    for index in 0..limit {
        let mut byte = [0];
        input.read_exact(&mut byte)?;
        if index == 4 && byte[0] > 0x0f {
            return Err(invalid("VarInt exceeds 32 bits"));
        }
        value |= u32::from(byte[0] & 0x7f) << (7 * index);
        if byte[0] < 0x80 {
            return Ok(value);
        }
    }
    Err(invalid("overlong VarInt"))
}

pub(crate) fn frame(input: &mut impl Read, limit: usize) -> io::Result<Vec<u8>> {
    // Varint21FrameDecoder limits the length prefix to three bytes.
    let length = varint(input, 3)? as usize;
    if length == 0 || length > limit {
        return Err(invalid("invalid packet size"));
    }
    let mut packet = vec![0; length];
    input.read_exact(&mut packet)?;
    Ok(packet)
}

pub(crate) fn put_string(out: &mut Vec<u8>, value: &str) {
    put_varint(out, value.len());
    out.extend_from_slice(value.as_bytes());
}

pub(crate) fn read_string<'a>(data: &mut &'a [u8], max: usize) -> io::Result<&'a str> {
    let length = varint(data, 5)? as usize;
    if length > max * 3 {
        return Err(invalid("string exceeds byte limit"));
    }
    let (value, rest) = data
        .split_at_checked(length)
        .ok_or_else(|| invalid("truncated string"))?;
    let value = std::str::from_utf8(value).map_err(|_| invalid("invalid UTF-8"))?;
    if value.encode_utf16().count() > max {
        return Err(invalid("string exceeds UTF-16 limit"));
    }
    *data = rest;
    Ok(value)
}

pub(crate) fn pack_position([x, y, z]: [i32; 3]) -> i64 {
    ((x as i64 & 0x3ffffff) << 38) | ((z as i64 & 0x3ffffff) << 12) | (y as i64 & 0xfff)
}

pub(crate) fn unpack_position(position: i64) -> [i32; 3] {
    [
        (position >> 38) as i32,
        (position << 52 >> 52) as i32,
        (position << 26 >> 38) as i32,
    ]
}

#[derive(Debug, PartialEq, Eq)]
pub struct Packet {
    pub id: u32,
    pub payload: Vec<u8>,
}

pub struct Connection<S> {
    stream: S,
    login: Option<login::PendingLogin>,
    play_input: Option<PlayInput>,
    output: Vec<u8>,
    batching: bool,
    compression: Option<usize>,
}

struct PlayInput {
    bytes: Box<[u8]>,
    unread: std::ops::Range<usize>,
}

impl PlayInput {
    fn new() -> Self {
        Self {
            bytes: vec![0; PLAY_READ_SIZE].into_boxed_slice(),
            unread: 0..0,
        }
    }

    // Invalid prefixes are ready for decoding too, so they fail without a
    // socket read. A partial prefix or body needs the frame completion timeout.
    fn has_frame(&self) -> bool {
        let mut data = &self.bytes[self.unread.clone()];
        match varint(&mut data, 3) {
            Ok(length) => data.len() >= length as usize,
            Err(error) => error.kind() != io::ErrorKind::UnexpectedEof,
        }
    }
}

impl<S: Read + Write> Connection<S> {
    pub fn new(stream: S) -> Self {
        Self {
            stream,
            login: None,
            play_input: None,
            output: Vec::new(),
            batching: false,
            compression: None,
        }
    }

    pub fn stream(&self) -> &S {
        &self.stream
    }
    pub(crate) fn map_stream<T>(self, map: impl FnOnce(S) -> T) -> Connection<T> {
        Connection {
            stream: map(self.stream),
            login: self.login,
            play_input: self.play_input,
            output: self.output,
            batching: self.batching,
            compression: self.compression,
        }
    }

    pub fn into_inner(self) -> S {
        self.stream
    }

    pub fn set_compression(&mut self, threshold: i32) {
        self.compression = usize::try_from(threshold).ok();
    }

    pub fn receive(&mut self) -> io::Result<Packet> {
        self.flush_packets()?;
        if self.play_input.is_some() {
            if !self.poll_play_input()? {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            return self.receive_play();
        }
        let encoded = frame(&mut self.stream, FRAME_LIMIT)?;
        self.decode_frame(&encoded)
    }

    pub(crate) fn has_buffered_input(&self) -> bool {
        self.play_input
            .as_ref()
            .is_some_and(|input| !input.unread.is_empty())
    }

    pub(crate) fn has_buffered_frame(&self) -> bool {
        self.play_input.as_ref().is_some_and(PlayInput::has_frame)
    }

    /// Wait for bytes at a frame boundary. A zero-byte read here is idle EOF.
    pub(crate) fn poll_play_input(&mut self) -> io::Result<bool> {
        let input = self.play_input.as_mut().expect("play input enabled");
        if input.unread.is_empty() {
            loop {
                match self.stream.read(&mut input.bytes) {
                    Ok(count) => {
                        input.unread = 0..count;
                        break;
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => (),
                    Err(error) => return Err(error),
                }
            }
        }
        Ok(!input.unread.is_empty())
    }

    pub(crate) fn receive_play(&mut self) -> io::Result<Packet> {
        let input = self.play_input.as_mut().expect("play input enabled");
        let bytes = &input.bytes[input.unread.clone()];
        let mut data = bytes;
        match varint(&mut data, 3) {
            Ok(0) => Err(invalid("invalid packet size")),
            Ok(length) if data.len() >= length as usize => {
                let length = length as usize;
                input.unread.start += bytes.len() - data.len() + length;
                Self::decode_frame_with(self.compression, &data[..length])
            }
            Err(error) if error.kind() != io::ErrorKind::UnexpectedEof => Err(error),
            _ => {
                // The prefix/body straddles reads or the frame exceeds the
                // read buffer. Consume the buffered bytes before the stream.
                input.unread = 0..0;
                let encoded = frame(&mut bytes.chain(&mut self.stream), FRAME_LIMIT)?;
                self.decode_frame(&encoded)
            }
        }
    }

    fn decode_frame(&self, encoded: &[u8]) -> io::Result<Packet> {
        Self::decode_frame_with(self.compression, encoded)
    }

    fn decode_frame_with(compression: Option<usize>, encoded: &[u8]) -> io::Result<Packet> {
        let inflated;
        let mut data = encoded;
        if let Some(threshold) = compression {
            let length = varint(&mut data, 5)? as usize;
            if length != 0 {
                if length < threshold || length > INFLATED_LIMIT {
                    return Err(invalid("invalid declared decompressed size"));
                }
                inflated = Compression::Deflate.decode(data, length)?;
                if inflated.len() != length {
                    return Err(invalid("decompressed length mismatch"));
                }
                data = &inflated;
            }
        }
        let id = varint(&mut data, 5)?;
        Ok(Packet {
            id,
            payload: data.to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn play_input_drains_compressed_and_uncompressed_frames_from_one_read() {
        let mut writer = Connection::new(Cursor::new(Vec::new()));
        writer.send(3, &[]).unwrap(); // Login handoff precedes play buffering.
        writer.set_compression(4);
        writer.send(1, &[1]).unwrap();
        writer.send(128, &[2; 128]).unwrap();
        let bytes = writer.into_inner().into_inner();
        let length = bytes.len() as u64;
        let mut reader = Connection::new(Cursor::new(bytes));
        assert_eq!(reader.receive().unwrap().id, 3);
        assert_eq!(reader.stream().position(), 2);
        reader.set_compression(4);
        reader.batch_play();
        assert!(reader.poll_play_input().unwrap());
        assert_eq!(reader.stream().position(), length);
        assert_eq!(reader.receive_play().unwrap().payload, [1]);
        assert!(reader.has_buffered_frame());
        assert_eq!(reader.receive_play().unwrap().payload, [2; 128]);
        assert!(!reader.has_buffered_input());
        assert!(!reader.poll_play_input().unwrap());
    }

    #[test]
    fn play_input_handles_split_prefixes_and_preserves_truncated_eof() {
        let mut writer = Connection::new(Cursor::new(Vec::new()));
        writer.send(1, &vec![0; PLAY_READ_SIZE - 4]).unwrap();
        writer.send(2, &[7; 128]).unwrap();
        let bytes = writer.into_inner().into_inner();
        for end in [PLAY_READ_SIZE, bytes.len() - 1, bytes.len()] {
            let mut reader = Connection::new(Cursor::new(bytes[..end].to_vec()));
            reader.batch_play();
            assert!(reader.poll_play_input().unwrap());
            assert_eq!(reader.receive_play().unwrap().id, 1);
            assert!(reader.has_buffered_input());
            assert!(!reader.has_buffered_frame());
            let packet = reader.receive_play();
            if end == bytes.len() {
                assert_eq!(packet.unwrap().payload, [7; 128]);
                assert!(!reader.poll_play_input().unwrap());
            } else {
                assert_eq!(packet.unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
            }
        }
    }

    #[test]
    fn compression_changes_at_the_packet_id_inclusive_threshold() {
        let mut io = Connection::new(Cursor::new(Vec::new()));
        io.send(3, &[4]).unwrap();
        io.set_compression(4);
        io.send(1, &[1, 2]).unwrap();
        io.send(128, &[3, 4]).unwrap();
        let bytes = io.into_inner().into_inner();
        assert_eq!(&bytes[..8], &[2, 3, 4, 4, 0, 1, 1, 2]);
        assert_eq!(bytes[9], 4);
        let mut io = Connection::new(Cursor::new(bytes));
        assert_eq!(
            io.receive().unwrap(),
            Packet {
                id: 3,
                payload: vec![4]
            }
        );
        io.set_compression(4);
        assert_eq!(
            io.receive().unwrap(),
            Packet {
                id: 1,
                payload: vec![1, 2]
            }
        );
        assert_eq!(
            io.receive().unwrap(),
            Packet {
                id: 128,
                payload: vec![3, 4]
            }
        );
    }

    #[test]
    fn malformed_compression_and_lengths_fail_before_dispatch() {
        for packet in [
            vec![0],
            vec![1, 0],
            vec![2, 1, 0],
            vec![4, 10, 0, 1, 2],
            vec![0xff, 0xff, 0xff, 0],
            vec![4, 0x81, 0x80, 0x80, 4],
        ] {
            let mut reader = Connection::new(Cursor::new(packet));
            reader.set_compression(8);
            assert!(reader.receive().is_err());
        }
        let mut writer = Connection::new(Cursor::new(Vec::new()));
        writer.set_compression(1);
        writer.send(20, &[4; 32]).unwrap();
        let mut bytes = writer.into_inner().into_inner();
        bytes[1] += 1;
        let mut reader = Connection::new(Cursor::new(bytes));
        reader.set_compression(1);
        assert!(reader.receive().is_err());
    }
}
