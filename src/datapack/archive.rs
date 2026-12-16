//! Audit all names, including entries the resource reader would never expose.

use super::{MAX_ENTRY_BYTES, MAX_RESOURCES, invalid};
use std::{
    collections::BTreeSet,
    fs::File,
    io::{self, BufReader, Read, Seek, SeekFrom},
    path::Path,
};

const MAX_DIRECTORY_BYTES: u64 = 16 * 1024 * 1024;
const END: &[u8] = b"PK\x05\x06";
const ZIP64_LOCATOR: &[u8] = b"PK\x06\x07";
const ZIP64_END: &[u8] = b"PK\x06\x06";
const CENTRAL: &[u8] = b"PK\x01\x02";

pub(super) fn audit(path: &Path) -> io::Result<()> {
    let mut file = File::open(path)?;
    let length = file.metadata()?.len();
    let tail_length = length.min(22 + u64::from(u16::MAX));
    let tail_start = length - tail_length;
    file.seek(SeekFrom::Start(tail_start))?;
    let mut tail = vec![0; tail_length as usize];
    file.read_exact(&mut tail)?;
    let index = (0..tail.len().saturating_sub(21))
        .rev()
        .find(|&i| &tail[i..i + 4] == END && i + 22 + word(&tail, i + 20) == tail.len())
        .ok_or_else(|| invalid("missing ZIP end of central directory"))?;
    let end = &tail[index..];
    if word(end, 4) != 0 || word(end, 6) != 0 || word(end, 8) != word(end, 10) {
        return Err(invalid("multi-disk ZIP archives are unsupported"));
    }
    let end_offset = tail_start + index as u64;
    let (start, size, count, limit) = zip64_directory(&mut file, end_offset)?.unwrap_or((
        u64::from(dword(end, 16)),
        u64::from(dword(end, 12)),
        word(end, 10) as u64,
        end_offset,
    ));
    if size > MAX_DIRECTORY_BYTES
        || count > MAX_RESOURCES as u64
        || count > size / 46
        || start.checked_add(size).is_none_or(|end| end > limit)
    {
        return Err(invalid(
            "ZIP central directory exceeds pack limits or is out of bounds",
        ));
    }

    file.seek(SeekFrom::Start(start))?;
    let mut directory = BufReader::new(file.take(size));
    let mut seen = BTreeSet::new();
    for _ in 0..count {
        let mut header = [0; 46];
        directory.read_exact(&mut header)?;
        if &header[..4] != CENTRAL {
            return Err(invalid("invalid ZIP central directory entry"));
        }
        let mut name = vec![0; word(&header, 28)];
        directory.read_exact(&mut name)?;
        let name = String::from_utf8(name).map_err(|_| invalid("invalid UTF-8 ZIP entry name"))?;
        let path = name.strip_suffix('/').unwrap_or(&name);
        if path.contains(['\\', ':', '\0'])
            || path.split('/').any(|part| matches!(part, "" | "." | ".."))
        {
            return Err(invalid(format!("unsafe ZIP entry path {name:?}")));
        }
        if !seen.insert(name) {
            return Err(invalid("duplicate ZIP entry"));
        }

        let mut extra = vec![0; word(&header, 30)];
        directory.read_exact(&mut extra)?;
        let entry_size = dword(&header, 24);
        let size = if entry_size == u32::MAX {
            zip64_entry_size(&extra)?
        } else {
            u64::from(entry_size)
        };
        if size > MAX_ENTRY_BYTES {
            return Err(invalid("ZIP entry exceeds decompressed size limit"));
        }
        let comment = word(&header, 32) as u64;
        if io::copy(&mut (&mut directory).take(comment), &mut io::sink())? != comment {
            return Err(invalid("truncated ZIP entry comment"));
        }
    }
    Ok(())
}

fn zip64_directory(file: &mut File, end: u64) -> io::Result<Option<(u64, u64, u64, u64)>> {
    let Some(offset) = end.checked_sub(20) else {
        return Ok(None);
    };
    file.seek(SeekFrom::Start(offset))?;
    let mut locator = [0; 20];
    file.read_exact(&mut locator)?;
    if &locator[..4] != ZIP64_LOCATOR {
        return Ok(None);
    }
    let position = qword(&locator, 8);
    if dword(&locator, 4) != 0
        || dword(&locator, 16) != 1
        || position.checked_add(56).is_none_or(|end| end > offset)
    {
        return Err(invalid("invalid ZIP64 directory locator"));
    }
    file.seek(SeekFrom::Start(position))?;
    let mut record = [0; 56];
    file.read_exact(&mut record)?;
    if &record[..4] != ZIP64_END
        || qword(&record, 4) < 44
        || dword(&record, 16) != 0
        || dword(&record, 20) != 0
        || qword(&record, 24) != qword(&record, 32)
    {
        return Err(invalid("invalid ZIP64 central directory"));
    }
    Ok(Some((
        qword(&record, 48),
        qword(&record, 40),
        qword(&record, 32),
        position,
    )))
}

fn zip64_entry_size(mut extra: &[u8]) -> io::Result<u64> {
    while extra.len() >= 4 {
        let length = word(extra, 2);
        let field = extra
            .get(4..4 + length)
            .ok_or_else(|| invalid("truncated ZIP extra field"))?;
        if word(extra, 0) == 1 && field.len() >= 8 {
            return Ok(qword(field, 0));
        }
        extra = &extra[4 + length..];
    }
    Err(invalid("missing ZIP64 entry size"))
}

fn word(bytes: &[u8], offset: usize) -> usize {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap()).into()
}

fn dword(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn qword(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}
