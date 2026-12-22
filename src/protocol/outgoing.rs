//! Frames can be shared up to the encryption boundary. Only the play worker
//! batches its writes and it drains the buffer before waiting for input.
use super::*;

const BATCH: usize = 32 * 1024;

pub(crate) struct PreparedFrame {
    compression: Option<usize>,
    bytes: Box<[u8]>,
}

pub(crate) fn prepare_frame(
    compression: Option<i32>,
    id: u32,
    payload: &[u8],
) -> io::Result<PreparedFrame> {
    let compression = compression.and_then(|threshold| usize::try_from(threshold).ok());
    let mut bytes = Vec::new();
    append(&mut bytes, compression, id, payload)?;
    Ok(PreparedFrame {
        compression,
        bytes: bytes.into_boxed_slice(),
    })
}

impl PreparedFrame {
    // Cache the complete sequence as one write. Each packet has its own
    // compression and frame limits, and a failed update rejects the entire batch.
    pub(crate) fn chunk(
        compression: Option<i32>,
        packets: &crate::chunk_wire::ChunkPackets,
    ) -> io::Result<Self> {
        let compression = compression.and_then(|n| usize::try_from(n).ok());
        let mut bytes = Vec::new();
        append(&mut bytes, compression, 46, &packets.initial)?;
        for update in &packets.updates {
            append(&mut bytes, compression, sign::BLOCK_ENTITY_DATA, update)?;
        }
        Ok(Self { compression, bytes: bytes.into_boxed_slice() })
    }

    pub(crate) fn byte_len(&self) -> usize {
        self.bytes.len()
    }
}

fn width(value: usize) -> usize {
    (usize::BITS - value.leading_zeros()).div_ceil(7).max(1) as usize
}

// Validate the entire frame before appending anything. A rejected packet
// must not disturb valid frames already waiting for delivery.
fn append(
    bytes: &mut Vec<u8>,
    compression: Option<usize>,
    id: u32,
    payload: &[u8],
) -> io::Result<()> {
    let id = id as usize;
    let size = payload.len() + width(id);
    if size > INFLATED_LIMIT {
        return Err(invalid("packet exceeds protocol limit"));
    }
    let compressed = if compression.is_some_and(|threshold| size >= threshold) {
        let mut raw = Vec::with_capacity(size);
        put_varint(&mut raw, id);
        raw.extend_from_slice(payload);
        Some(Compression::Deflate.encode(&raw)?)
    } else {
        None
    };
    let length = match &compressed {
        Some(body) => width(size) + body.len(),
        None => size + usize::from(compression.is_some()),
    };
    if length > FRAME_LIMIT {
        return Err(invalid("frame exceeds VarInt21 limit"));
    }
    bytes.reserve(width(length) + length);
    put_varint(bytes, length);
    if let Some(body) = compressed {
        put_varint(bytes, size);
        bytes.extend_from_slice(&body);
    } else {
        if compression.is_some() {
            bytes.push(0);
        }
        put_varint(bytes, id);
        bytes.extend_from_slice(payload);
    }
    Ok(())
}

impl<S: Read + Write> Connection<S> {
    pub fn send(&mut self, id: u32, payload: &[u8]) -> io::Result<()> {
        // An admission denial is encoded as a configuration disconnect.
        // Finish the login transition before writing that packet too.
        if self.login.is_some() {
            self.resume_login()?;
        }
        append(&mut self.output, self.compression, id, payload)?;
        if !self.batching || self.output.len() >= BATCH {
            self.flush_packets()?;
        }
        Ok(())
    }

    pub(crate) fn compression(&self) -> Option<i32> {
        self.compression.map(|threshold| threshold as i32)
    }

    pub(crate) fn prepare(&self, id: u32, payload: &[u8]) -> io::Result<PreparedFrame> {
        prepare_frame(self.compression(), id, payload)
    }

    pub(crate) fn send_prepared(&mut self, frame: &PreparedFrame) -> io::Result<()> {
        if frame.compression != self.compression {
            return Err(invalid("prepared frame compression mismatch"));
        }
        if self.batching && self.output.len() + frame.bytes.len() <= BATCH {
            self.output.extend_from_slice(&frame.bytes);
            return Ok(());
        }
        self.flush_packets()?;
        if self.batching && frame.bytes.len() < BATCH {
            self.output.extend_from_slice(&frame.bytes);
            Ok(())
        } else {
            self.stream.write_all(&frame.bytes)
        }
    }

    /// Start after configuration, once encryption and compression are fixed.
    /// Read ahead only on the final transport, after its cipher (if any).
    pub(crate) fn batch_play(&mut self) {
        self.play_input.get_or_insert_with(PlayInput::new);
        self.batching = true;
    }

    pub(crate) fn flush_packets(&mut self) -> io::Result<()> {
        if self.output.is_empty() {
            return Ok(());
        }
        let result = self.stream.write_all(&self.output);
        // Retrying a partial write would duplicate data and desynchronize
        // the encrypted stream. Socket errors end the connection.
        self.output.clear();
        if self.output.capacity() > BATCH * 2 {
            self.output = Vec::new();
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[derive(Default)]
    struct Sink {
        bytes: Vec<u8>,
        writes: usize,
    }
    impl Write for Sink {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.writes += 1;
            self.bytes.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    impl Read for Sink {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Ok(0)
        }
    }

    #[test]
    fn chunk_extras_are_individually_framed_before_batch_finish() {
        let packets = crate::chunk_wire::ChunkPackets {
            initial: vec![1; 1024],
            updates: vec![vec![2; 32], vec![3; 300]],
        };
        for threshold in [-1, 0, 256] {
            let mut out = Connection::new(Sink::default());
            out.set_compression(threshold);
            let frame = PreparedFrame::chunk(out.compression(), &packets).unwrap();
            out.send_prepared(&frame).unwrap();
            out.send(11, &[1]).unwrap();
            let mut reader = Connection::new(Cursor::new(out.into_inner().bytes));
            reader.set_compression(threshold);
            let finish = vec![1];
            for (id, payload) in [
                (46, &packets.initial),
                (6, &packets.updates[0]),
                (6, &packets.updates[1]),
                (11, &finish),
            ] {
                assert_eq!(reader.receive().unwrap(), Packet { id, payload: payload.clone() });
            }
        }
    }

    #[test]
    fn batched_frames_keep_play_order_and_drain_before_input() {
        for threshold in [-1, 0, 256] {
            let mut out = Connection::new(Sink::default());
            out.set_compression(threshold);
            out.batch_play();
            let prepared = out.prepare(46, &[0x24; 1024]).unwrap();
            out.send(12, &[]).unwrap();
            for _ in 0..25 {
                out.send_prepared(&prepared).unwrap();
            }
            out.send(11, &[25]).unwrap();
            assert_eq!(out.stream().writes, 0);
            assert_eq!(
                out.receive().unwrap_err().kind(),
                io::ErrorKind::UnexpectedEof
            );
            let sink = out.into_inner();
            assert_eq!(sink.writes, 1);
            let mut reader = Connection::new(Cursor::new(sink.bytes));
            reader.set_compression(threshold);
            assert_eq!(
                reader.receive().unwrap(),
                Packet {
                    id: 12,
                    payload: Vec::new()
                }
            );
            for _ in 0..25 {
                assert_eq!(
                    reader.receive().unwrap(),
                    Packet {
                        id: 46,
                        payload: vec![0x24; 1024]
                    }
                );
            }
            assert_eq!(
                reader.receive().unwrap(),
                Packet {
                    id: 11,
                    payload: vec![25]
                }
            );
            assert_eq!(
                reader.receive().unwrap_err().kind(),
                io::ErrorKind::UnexpectedEof
            );
        }
    }

    #[test]
    fn compression_mismatch_and_bad_frames_preserve_already_queued_bytes() {
        let mut conn = Connection::new(Sink::default());
        let frame = conn.prepare(57, &[1, 2, 3]).unwrap();
        conn.set_compression(256);
        conn.batch_play();
        conn.send(128, &[1]).unwrap();
        assert!(conn.send_prepared(&frame).is_err());
        assert!(conn.send(1, &vec![0; INFLATED_LIMIT]).is_err());
        conn.flush_packets().unwrap();
        assert_eq!(conn.stream().bytes, [4, 0, 128, 1, 1]);
        assert_eq!(conn.stream().writes, 1);
    }

    #[test]
    fn large_frames_preserve_order_and_do_not_pin_their_allocation() {
        let mut conn = Connection::new(Sink::default());
        conn.batch_play();
        let large = conn.prepare(1, &vec![0; BATCH]).unwrap();
        conn.send(0, &[]).unwrap();
        conn.send_prepared(&large).unwrap();
        assert_eq!(conn.stream().writes, 2);
        conn.send(u32::MAX, &vec![0; FRAME_LIMIT - 5]).unwrap();
        assert_eq!(conn.output.capacity(), 0);
        assert!(conn.send(u32::MAX, &vec![0; FRAME_LIMIT - 4]).is_err());
        conn.send(11, &[2]).unwrap();
        conn.flush_packets().unwrap();
        let mut reader = Connection::new(Cursor::new(conn.into_inner().bytes));
        assert_eq!(reader.receive().unwrap().id, 0);
        assert_eq!(reader.receive().unwrap().payload.len(), BATCH);
        assert_eq!(reader.receive().unwrap().id, u32::MAX);
        assert_eq!(reader.receive().unwrap().payload, [2]);
    }
}
