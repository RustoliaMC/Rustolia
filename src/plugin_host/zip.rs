//! Read only the two root descriptors from a single-disk ZIP32 archive.

use flate2::{Crc, read::DeflateDecoder};
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use super::{JarDescriptors, require_regular_file};
use crate::paper_plugin_lifecycle::metadata::{PAPER_DESCRIPTOR, SPIGOT_DESCRIPTOR};

const DESCRIPTOR_LIMIT: usize = 256 * 1024;
const END_LEN: usize = 22;
const CENTRAL_LEN: usize = 46;
const LOCAL_LEN: usize = 30;

pub(super) fn read(path: &Path, budget: &mut usize) -> io::Result<JarDescriptors> {
    require_regular_file(path)?;
    let mut jar = BufReader::new(File::open(path)?);
    let (start, end, count) = directory(&mut jar)?;
    jar.seek(SeekFrom::Start(start))?;

    let mut descriptors = JarDescriptors::default();
    let mut cursor = start;
    for _ in 0..count {
        if cursor + CENTRAL_LEN as u64 > end {
            return Err(invalid("truncated ZIP central directory"));
        }
        let mut header = [0; CENTRAL_LEN];
        jar.read_exact(&mut header)?;
        if !header.starts_with(b"PK\x01\x02") || u16_at(&header, 34) != 0 {
            return Err(invalid("invalid ZIP central entry"));
        }
        let name_len = u16_at(&header, 28) as usize;
        cursor += CENTRAL_LEN as u64
            + name_len as u64
            + u64::from(u16_at(&header, 30))
            + u64::from(u16_at(&header, 32));
        if cursor > end {
            return Err(invalid("ZIP central entry exceeds directory"));
        }

        if name_len == PAPER_DESCRIPTOR.len() || name_len == SPIGOT_DESCRIPTOR.len() {
            let mut name = [0; PAPER_DESCRIPTOR.len()];
            let name = &mut name[..name_len];
            jar.read_exact(name)?;
            let slot = if name == PAPER_DESCRIPTOR.as_bytes() {
                Some(&mut descriptors.paper)
            } else if name == SPIGOT_DESCRIPTOR.as_bytes() {
                Some(&mut descriptors.bukkit)
            } else {
                None
            };
            if let Some(slot) = slot {
                let descriptor = std::str::from_utf8(name).expect("matched ASCII descriptor name");
                if slot.is_some() {
                    return Err(invalid(format!("duplicate ZIP entry {descriptor}")));
                }
                *slot = Some(read_entry(&mut jar, &header, name, start, budget).map_err(
                    |error| io::Error::new(error.kind(), format!("{descriptor}: {error}")),
                )?);
            }
        }
        jar.seek(SeekFrom::Start(cursor))?;
    }
    if cursor != end {
        return Err(invalid(
            "ZIP central directory size does not match its entries",
        ));
    }
    Ok(descriptors)
}

fn directory(jar: &mut (impl Read + Seek)) -> io::Result<(u64, u64, u16)> {
    let length = jar.seek(SeekFrom::End(0))?;
    let tail_len = length.min((END_LEN + usize::from(u16::MAX)) as u64) as usize;
    let tail_start = length - tail_len as u64;
    let mut tail = vec![0; tail_len];
    jar.seek(SeekFrom::Start(tail_start))?;
    jar.read_exact(&mut tail)?;

    // An archive comment may contain the signature itself.
    let (offset, record) = tail
        .windows(END_LEN)
        .enumerate()
        .rev()
        .find(|(offset, record)| {
            record.starts_with(b"PK\x05\x06")
                && offset + END_LEN + usize::from(u16_at(record, 20)) == tail_len
                && u64::from(u32_at(record, 16)) + u64::from(u32_at(record, 12))
                    == tail_start + *offset as u64
        })
        .ok_or_else(|| invalid("missing or invalid ZIP end record (expected ZIP32)"))?;
    let count = u16_at(record, 10);
    if u16_at(record, 4) != 0 || u16_at(record, 6) != 0 || u16_at(record, 8) != count {
        return Err(invalid("multi-disk ZIP archives are unsupported"));
    }
    Ok((
        u64::from(u32_at(record, 16)),
        tail_start + offset as u64,
        count,
    ))
}

fn read_entry(
    jar: &mut (impl Read + Seek),
    central: &[u8; CENTRAL_LEN],
    name: &[u8],
    directory_start: u64,
    budget: &mut usize,
) -> io::Result<String> {
    let flags = u16_at(central, 8);
    let method = u16_at(central, 10);
    let compressed = u64::from(u32_at(central, 20));
    let size = u32_at(central, 24) as usize;
    let local_offset = u64::from(u32_at(central, 42));
    if size > DESCRIPTOR_LIMIT {
        return Err(invalid("descriptor exceeds the 256 KiB size limit"));
    }
    if size > *budget {
        return Err(invalid(
            "plugin descriptors exceed the 4 MiB batch size limit",
        ));
    }
    // Accept deflate options, a trailing data descriptor and the UTF-8 flag.
    if flags & !0x080e != 0 || !matches!(method, 0 | 8) {
        return Err(invalid(
            "unsupported ZIP descriptor flags or compression method",
        ));
    }
    if local_offset + LOCAL_LEN as u64 + name.len() as u64 > directory_start {
        return Err(invalid("ZIP local header overlaps the central directory"));
    }

    jar.seek(SeekFrom::Start(local_offset))?;
    let mut local = [0; LOCAL_LEN];
    jar.read_exact(&mut local)?;
    if !local.starts_with(b"PK\x03\x04")
        || u16_at(&local, 6) != flags
        || u16_at(&local, 8) != method
        || usize::from(u16_at(&local, 26)) != name.len()
        || (flags & 8 == 0 && local[14..26] != central[16..28])
    {
        return Err(invalid("ZIP local header does not match descriptor entry"));
    }
    let mut local_name = [0; PAPER_DESCRIPTOR.len()];
    jar.read_exact(&mut local_name[..name.len()])?;
    if local_name[..name.len()] != *name {
        return Err(invalid(
            "ZIP local filename does not match descriptor entry",
        ));
    }
    let data_offset = jar.stream_position()? + u64::from(u16_at(&local, 28));
    if data_offset + compressed > directory_start {
        return Err(invalid(
            "ZIP descriptor data overlaps the central directory",
        ));
    }
    jar.seek(SeekFrom::Start(data_offset))?;

    let mut bytes = Vec::with_capacity(size + 1);
    let mut data = jar.take(compressed);
    if method == 0 {
        if compressed != size as u64 {
            return Err(invalid("stored ZIP descriptor has inconsistent sizes"));
        }
        data.read_to_end(&mut bytes)?;
    } else {
        let mut decoder = DeflateDecoder::new(data);
        // Even if the archive lies about its size, inflate at most one extra byte.
        (&mut decoder)
            .take(size as u64 + 1)
            .read_to_end(&mut bytes)?;
        if decoder.total_in() != compressed {
            return Err(invalid("ZIP descriptor compressed size mismatch"));
        }
    }
    if bytes.len() != size {
        return Err(invalid("ZIP descriptor decompressed size mismatch"));
    }
    let mut crc = Crc::new();
    crc.update(&bytes);
    if crc.sum() != u32_at(central, 16) {
        return Err(invalid("ZIP descriptor CRC mismatch"));
    }
    *budget -= size;
    String::from_utf8(bytes).map_err(|_| invalid("ZIP descriptor must be UTF-8"))
}

fn u16_at(bytes: &[u8], index: usize) -> u16 {
    u16::from_le_bytes(bytes[index..][..2].try_into().unwrap())
}

fn u32_at(bytes: &[u8], index: usize) -> u32 {
    u32::from_le_bytes(bytes[index..][..4].try_into().unwrap())
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}
