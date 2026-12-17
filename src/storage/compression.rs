//! The four built-in RegionFileVersion codecs. Java's LZ4BlockOutputStream
//! has its own block protocol, independent of the standard LZ4 frame format.
use super::invalid;
use flate2::read::MultiGzDecoder;
use flate2::write::{GzEncoder, ZlibEncoder};
use flate2::{Decompress, FlushDecompress, Status};
use std::io::{self, Read, Write};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Compression {
    Gzip = 1,
    #[default]
    Deflate = 2,
    None = 3,
    Lz4 = 4,
}

impl TryFrom<u8> for Compression {
    type Error = io::Error;
    fn try_from(value: u8) -> io::Result<Self> {
        match value {
            1 => Ok(Self::Gzip),
            2 => Ok(Self::Deflate),
            3 => Ok(Self::None),
            4 => Ok(Self::Lz4),
            127 => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "custom region compression",
            )),
            _ => Err(invalid("unknown region compression")),
        }
    }
}

impl Compression {
    pub fn encode(self, bytes: &[u8]) -> io::Result<Vec<u8>> {
        match self {
            Self::Gzip => {
                let mut out = GzEncoder::new(Vec::new(), flate2::Compression::default());
                out.write_all(bytes)?;
                out.finish()
            }
            Self::Deflate => {
                let mut out = ZlibEncoder::new(Vec::new(), flate2::Compression::default());
                out.write_all(bytes)?;
                out.finish()
            }
            Self::None => Ok(bytes.to_vec()),
            Self::Lz4 => Ok(encode_blocks(bytes)),
        }
    }

    pub fn decode(self, bytes: &[u8], limit: usize) -> io::Result<Vec<u8>> {
        match self {
            Self::Gzip => {
                let mut output = Vec::new();
                MultiGzDecoder::new(bytes)
                    .take((limit as u64).saturating_add(1))
                    .read_to_end(&mut output)?;
                check_size(output.len(), limit)?;
                Ok(output)
            }
            Self::Deflate => inflate(bytes, limit),
            Self::None => {
                check_size(bytes.len(), limit)?;
                Ok(bytes.to_vec())
            }
            Self::Lz4 => decode_blocks(bytes, limit),
        }
    }
}

fn check_size(length: usize, limit: usize) -> io::Result<()> {
    if length > limit {
        return Err(invalid("chunk exceeds decoded size limit"));
    }
    Ok(())
}

// Require an actual end marker. An EOF on the input alone could hide a
// truncated checksum even when all of the requested bytes were produced.
fn inflate(bytes: &[u8], limit: usize) -> io::Result<Vec<u8>> {
    let mut decoder = Decompress::new(true);
    let mut result = Vec::new();
    let mut buffer = [0; 8192];
    loop {
        let read = decoder.total_in() as usize;
        let status = decoder
            .decompress(&bytes[read..], &mut buffer, FlushDecompress::None)
            .map_err(|_| invalid("invalid zlib stream"))?;
        let end = decoder.total_out() as usize;
        check_size(end, limit)?;
        let n = end - result.len();
        result.extend_from_slice(&buffer[..n]);
        if status == Status::StreamEnd {
            if bytes[decoder.total_in() as usize..]
                .iter()
                .any(|&byte| byte != 0)
            {
                return Err(invalid("trailing bytes after zlib stream"));
            }
            return Ok(result);
        }
        if n == 0 && decoder.total_in() as usize == read {
            return Err(invalid("truncated zlib stream"));
        }
    }
}

const MAGIC: &[u8] = b"LZ4Block";
const RAW: u8 = 0x10;
const LZ4: u8 = 0x20;
const BLOCK_EXPONENT: u8 = 16;
const BLOCK_SIZE: usize = 1 << BLOCK_EXPONENT;

fn checksum(block: &[u8]) -> u32 {
    // lz4-java StreamingXXHash32.asChecksum() retains only the low 28 bits.
    xxhash_rust::xxh32::xxh32(block, 0x9747_b28c) & 0x0fff_ffff
}

fn encode_blocks(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for block in bytes.chunks(BLOCK_SIZE) {
        let compressed = lz4_flex::block::compress(block);
        let (method, data) = if compressed.len() < block.len() {
            (LZ4, compressed.as_slice())
        } else {
            (RAW, block)
        };
        out.extend_from_slice(MAGIC);
        out.push(method | (BLOCK_EXPONENT - 10));
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(block.len() as u32).to_le_bytes());
        out.extend_from_slice(&checksum(block).to_le_bytes());
        out.extend_from_slice(data);
    }
    out.extend_from_slice(MAGIC);
    out.push(RAW | (BLOCK_EXPONENT - 10));
    out.extend_from_slice(&[0; 12]);
    out
}

fn decode_blocks(mut input: &[u8], limit: usize) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let Some((header, rest)) = input.split_at_checked(21) else {
            return Err(invalid("missing LZ4 block header"));
        };
        let method = header[8] & 0xf0;
        if !header.starts_with(MAGIC) || !matches!(method, RAW | LZ4) {
            return Err(invalid("invalid LZ4 block header"));
        }
        let max_length = 1usize << (10 + (header[8] & 15));
        let compressed = u32::from_le_bytes(header[9..13].try_into().unwrap()) as usize;
        let decoded = u32::from_le_bytes(header[13..17].try_into().unwrap()) as usize;
        let expected = u32::from_le_bytes(header[17..21].try_into().unwrap());
        if decoded == 0 && compressed == 0 && expected == 0 && rest.is_empty() {
            return Ok(out);
        }
        if decoded == 0
            || compressed == 0
            || decoded > max_length
            || (method == RAW && compressed != decoded)
        {
            return Err(invalid("invalid LZ4 block length"));
        }
        let Some((block, rest)) = rest.split_at_checked(compressed) else {
            return Err(invalid("truncated LZ4 block"));
        };
        let offset = out.len();
        check_size(offset.saturating_add(decoded), limit)?;
        if method == RAW {
            out.extend_from_slice(block);
        } else {
            out.resize(offset + decoded, 0);
            let written = lz4_flex::block::decompress_into(block, &mut out[offset..])
                .map_err(|_| invalid("invalid LZ4 block"))?;
            if written != decoded {
                return Err(invalid("wrong LZ4 output size"));
            }
        }
        if checksum(&out[offset..]) != expected {
            return Err(invalid("LZ4 checksum mismatch"));
        }
        input = rest;
    }
}
