//! Portable resource paths and archive creation.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

pub fn sanitize_name(name: &str) -> String {
    name.chars()
        .map(|ch| match ch {
            '/' | '\n' | '\r' | '\t' | '\0' | '\x0c' | '`' | '?' | '*' | '\\' | '<' | '>' | '|'
            | '"' | ':' | '.' => '_',
            ch => ch,
        })
        .collect()
}

pub fn is_path_part_portable(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    !name.ends_with('.')
        && !matches!(
            stem.as_str(),
            "COM"
                | "CLOCK$"
                | "CON"
                | "PRN"
                | "AUX"
                | "NUL"
                | "COM1"
                | "COM2"
                | "COM3"
                | "COM4"
                | "COM5"
                | "COM6"
                | "COM7"
                | "COM8"
                | "COM9"
                | "LPT1"
                | "LPT2"
                | "LPT3"
                | "LPT4"
                | "LPT5"
                | "LPT6"
                | "LPT7"
                | "LPT8"
                | "LPT9"
        )
}

pub fn is_path_portable(path: &Path) -> bool {
    path.components().all(|part| match part {
        Component::Normal(part) => part.to_str().is_some_and(is_path_part_portable),
        Component::ParentDir | Component::CurDir => false,
        _ => true,
    })
}

pub fn is_valid_path_segment(segment: &str) -> bool {
    !matches!(segment, "" | "." | "..")
        && segment.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_' | b'.')
        })
}

pub fn decompose_path(path: &str) -> Result<Vec<&str>, String> {
    path.split('/')
        .map(|segment| {
            if is_valid_path_segment(segment) {
                Ok(segment)
            } else if !path.contains('/') {
                Err(format!("Invalid path '{path}'"))
            } else {
                Err(format!("Invalid segment '{segment}' in path '{path}'"))
            }
        })
        .collect()
}

pub fn validate_path(segments: &[&str]) -> io::Result<()> {
    if segments.is_empty()
        || !segments
            .iter()
            .all(|segment| is_valid_path_segment(segment))
    {
        return Err(invalid("invalid resource path segments"));
    }
    Ok(())
}

/// Reject symlinks in existing descendants as well as lexical traversal.
pub fn resolve_path(root: &Path, segments: &[&str]) -> io::Result<PathBuf> {
    if segments.is_empty() {
        return Ok(root.to_path_buf());
    }
    validate_path(segments)?;
    let mut path = root.to_path_buf();
    for segment in segments {
        path.push(segment);
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.is_symlink() => {
                return Err(invalid("symlink in resource path"));
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(path)
}

pub fn full_resource_path(name: &str) -> &str {
    match name.rfind(['/', '\\']) {
        Some(index) => &name[..=index],
        None if name.as_bytes().get(1) == Some(&b':') => &name[..2],
        None => "",
    }
}

pub fn normalize_resource_path(path: &str) -> Option<String> {
    if path.contains('\0') {
        return None;
    }
    let path = path.replace('\\', "/");
    let bytes = path.as_bytes();
    let drive = bytes.get(1) == Some(&b':');
    if drive && !bytes[0].is_ascii_alphabetic() {
        return None;
    }
    let (prefix, rest) = if drive {
        let end = if bytes.get(2) == Some(&b'/') { 3 } else { 2 };
        path.split_at(end)
    } else if let Some(rest) = path.strip_prefix("//") {
        let (host, tail) = rest.split_once('/')?;
        if host.is_empty() {
            return None;
        }
        (&path[..host.len() + 3], tail)
    } else if path.starts_with('~') {
        let Some((prefix, rest)) = path.split_once('/') else {
            return Some(format!("{path}/"));
        };
        (&path[..prefix.len() + 1], rest)
    } else if let Some(rest) = path.strip_prefix('/') {
        ("/", rest)
    } else {
        ("", path.as_str())
    };
    let trailing = rest.ends_with('/')
        || rest
            .rsplit('/')
            .next()
            .is_some_and(|s| matches!(s, "." | ".."));
    let mut parts = Vec::new();
    for part in rest.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    let suffix = if trailing && !parts.is_empty() {
        "/"
    } else {
        ""
    };
    Some(format!("{prefix}{}{suffix}", parts.join("/")))
}

pub fn create_directories_safe(path: &Path) -> io::Result<()> {
    if path.exists() {
        fs::create_dir_all(path.canonicalize()?)
    } else {
        fs::create_dir_all(path)
    }
}
pub fn is_empty_path(path: &Path) -> bool {
    path.as_os_str().is_empty()
}

fn truncate_filename(value: &str, limit: usize) -> &str {
    let mut utf16 = 0;
    for (index, ch) in value.char_indices() {
        utf16 += ch.len_utf16();
        if utf16 > limit || index + ch.len_utf8() > limit {
            return &value[..index];
        }
    }
    value
}

pub fn find_available_name(directory: &Path, base: &str, suffix: &str) -> io::Result<String> {
    if suffix.len() > 255 || suffix.contains(['/', '\\', '\0', ':']) {
        return Err(invalid("invalid filename suffix"));
    }
    let mut base = sanitize_name(base);
    if !is_path_part_portable(&base) {
        base = format!("_{base}_");
    }
    let mut count = 0u32;
    loop {
        let counter = if count == 0 {
            String::new()
        } else {
            format!(" ({count})")
        };
        let budget = 255usize
            .checked_sub(counter.len() + suffix.len())
            .ok_or_else(|| invalid("filename too long"))?;
        let name = format!("{}{counter}{suffix}", truncate_filename(&base, budget));
        if name.is_empty() || !is_path_part_portable(&name) {
            return Err(invalid("invalid resulting filename"));
        }
        let path = directory.join(&name);
        match fs::create_dir(&path) {
            Ok(()) => {
                fs::remove_dir(&path)?;
                return Ok(name);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                count = count
                    .checked_add(1)
                    .ok_or_else(|| invalid("too many filename collisions"))?;
            }
            Err(error) => return Err(error),
        }
    }
}

/// A path lookup with the same retry shape as a provider-backed Java filesystem.
pub fn safe_get_path(
    uri: &str,
    mut lookup: impl FnMut(&str) -> io::Result<PathBuf>,
    open_filesystem: impl FnOnce(&str) -> io::Result<()>,
) -> io::Result<PathBuf> {
    if let Ok(path) = lookup(uri) {
        return Ok(path);
    }
    match open_filesystem(uri) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error),
    }
    lookup(uri)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DummyFileAttributes {
    Directory,
    File,
}
impl DummyFileAttributes {
    pub fn is_regular_file(self) -> bool {
        self == Self::File
    }
    pub fn is_directory(self) -> bool {
        self == Self::Directory
    }
    pub const fn is_symbolic_link(self) -> bool {
        false
    }
    pub const fn is_other(self) -> bool {
        false
    }
    pub const fn size(self) -> u64 {
        0
    }
    pub const fn timestamp(self) -> SystemTime {
        UNIX_EPOCH
    }
    pub const fn file_key(self) -> Option<()> {
        None
    }
}

struct ZipEntry {
    name: String,
    offset: u32,
    size: u32,
    crc: u32,
}

/// Writes a UTF-8 ZIP archive with stored entries and publishes on `finish`.
pub struct FileZipper {
    output: PathBuf,
    temporary: PathBuf,
    file: Option<File>,
    entries: Vec<ZipEntry>,
    names: HashSet<String>,
    directories: HashSet<String>,
    failed: bool,
}

fn zip_name(path: &Path) -> io::Result<String> {
    let name = path
        .to_str()
        .ok_or_else(|| invalid("ZIP path is not UTF-8"))?;
    if name.len() > u16::MAX as usize
        || name.contains(['\\', ':', '\0'])
        || name.split('/').any(|part| {
            matches!(part, "" | "." | "..") || !is_path_part_portable(part) || part.ends_with(' ')
        })
    {
        return Err(invalid("invalid relative ZIP path"));
    }
    Ok(name.to_owned())
}

fn put16(file: &mut File, value: u16) -> io::Result<()> {
    file.write_all(&value.to_le_bytes())
}
fn put32(file: &mut File, value: u32) -> io::Result<()> {
    file.write_all(&value.to_le_bytes())
}
fn zip_size(value: u64) -> io::Result<u32> {
    u32::try_from(value).map_err(|_| invalid("ZIP32 size exceeded"))
}

impl FileZipper {
    pub fn new(output: impl Into<PathBuf>) -> io::Result<Self> {
        let output = output.into();
        let mut file_name = output
            .file_name()
            .ok_or_else(|| invalid("ZIP output has no filename"))?
            .to_os_string();
        file_name.push("_tmp");
        let temporary = output.with_file_name(file_name);
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        Ok(Self {
            output,
            temporary,
            file: Some(file),
            entries: Vec::new(),
            names: HashSet::new(),
            directories: HashSet::new(),
            failed: false,
        })
    }
    pub fn add_text(&mut self, destination: &Path, content: &str) -> io::Result<()> {
        let name = zip_name(destination)?;
        self.write_entry(name, content.as_bytes(), true)
    }
    pub fn add_file(&mut self, destination: &Path, source: &Path) -> io::Result<()> {
        let name = zip_name(destination)?;
        if !fs::symlink_metadata(source)?.is_file() {
            return Err(invalid("ZIP source must be a regular file"));
        }
        self.write_entry(name, File::open(source)?, false)
    }
    pub fn add(&mut self, source: &Path) -> io::Result<()> {
        let attributes = fs::symlink_metadata(source)?;
        if attributes.is_file() {
            let name = source
                .file_name()
                .ok_or_else(|| invalid("ZIP source has no filename"))?;
            return self.add_file(Path::new(name), source);
        }
        if !attributes.is_dir() {
            return Err(invalid("ZIP source must be a file or directory"));
        }
        let mut pending = vec![source.to_path_buf()];
        while let Some(directory) = pending.pop() {
            let mut children = fs::read_dir(directory)?.collect::<io::Result<Vec<_>>>()?;
            children.sort_unstable_by_key(|entry| entry.file_name());
            for child in children {
                let kind = child.file_type()?;
                let path = child.path();
                if kind.is_dir() {
                    pending.push(path);
                } else if kind.is_file() {
                    let name = path
                        .strip_prefix(source)
                        .map_err(|_| invalid("ZIP source escaped root"))?;
                    self.add_file(name, &path)?;
                }
            }
        }
        Ok(())
    }
    fn write_entry(&mut self, name: String, input: impl Read, replace: bool) -> io::Result<()> {
        if self.failed {
            return Err(invalid("archive has a failed entry"));
        }
        let parents = name.match_indices('/').map(|(index, _)| &name[..index]);
        if self.directories.contains(&name)
            || parents.clone().any(|parent| self.names.contains(parent))
        {
            return Err(invalid("ZIP entry conflicts with a directory"));
        }
        let existing = self.names.contains(&name);
        if existing && !replace {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "duplicate ZIP entry",
            ));
        }
        if !existing && self.entries.len() == usize::from(u16::MAX) {
            return Err(invalid("ZIP32 entry count exceeded"));
        }
        self.failed = true;
        let file = self
            .file
            .as_mut()
            .ok_or_else(|| invalid("archive is closed"))?;
        let entry = Self::store_entry(file, name.clone(), input)?;
        if existing {
            let old = self
                .entries
                .iter_mut()
                .find(|entry| entry.name == name)
                .expect("entry name is indexed");
            *old = entry;
        } else {
            self.names.insert(name.clone());
            self.directories.extend(parents.map(str::to_owned));
            self.entries.push(entry);
        }
        self.failed = false;
        Ok(())
    }
    fn store_entry(file: &mut File, name: String, mut input: impl Read) -> io::Result<ZipEntry> {
        let offset = zip_size(file.stream_position()?)?;
        put32(file, 0x04034b50)?;
        put16(file, 20)?;
        put16(file, 0x0800)?;
        put16(file, 0)?;
        put32(file, 0x00210000)?;
        file.write_all(&[0; 12])?;
        put16(file, name.len() as u16)?;
        put16(file, 0)?;
        file.write_all(name.as_bytes())?;
        let mut buffer = [0; 8192];
        let mut crc = !0u32;
        let mut size = 0u64;
        loop {
            let count = match input.read(&mut buffer) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                result => result?,
            };
            if count == 0 {
                break;
            }
            size += count as u64;
            zip_size(size)?;
            for &byte in &buffer[..count] {
                crc ^= u32::from(byte);
                for _ in 0..8 {
                    crc = (crc >> 1) ^ ((0u32.wrapping_sub(crc & 1)) & 0xedb88320);
                }
            }
            file.write_all(&buffer[..count])?;
        }
        let end = file.stream_position()?;
        let size = zip_size(size)?;
        file.seek(SeekFrom::Start(u64::from(offset) + 14))?;
        put32(file, !crc)?;
        put32(file, size)?;
        put32(file, size)?;
        file.seek(SeekFrom::Start(end))?;
        Ok(ZipEntry {
            name,
            offset,
            size,
            crc: !crc,
        })
    }
    pub fn finish(mut self) -> io::Result<()> {
        if self.failed {
            return Err(invalid("archive has a failed entry"));
        }
        let mut file = self
            .file
            .take()
            .ok_or_else(|| invalid("archive is closed"))?;
        let start = zip_size(file.stream_position()?)?;
        for entry in &self.entries {
            put32(&mut file, 0x02014b50)?;
            put16(&mut file, 20)?;
            put16(&mut file, 20)?;
            put16(&mut file, 0x0800)?;
            put16(&mut file, 0)?;
            put32(&mut file, 0x00210000)?;
            put32(&mut file, entry.crc)?;
            put32(&mut file, entry.size)?;
            put32(&mut file, entry.size)?;
            put16(&mut file, entry.name.len() as u16)?;
            file.write_all(&[0; 12])?;
            put32(&mut file, entry.offset)?;
            file.write_all(entry.name.as_bytes())?;
        }
        let size = zip_size(file.stream_position()?)? - start;
        put32(&mut file, 0x06054b50)?;
        put32(&mut file, 0)?;
        put16(&mut file, self.entries.len() as u16)?;
        put16(&mut file, self.entries.len() as u16)?;
        put32(&mut file, size)?;
        put32(&mut file, start)?;
        put16(&mut file, 0)?;
        file.sync_all()?;
        drop(file);
        fs::hard_link(&self.temporary, &self.output)?;
        fs::remove_file(&self.temporary)?;
        self.temporary.clear();
        Ok(())
    }
}

impl Drop for FileZipper {
    fn drop(&mut self) {
        self.file.take();
        if !self.temporary.as_os_str().is_empty() {
            let _ = fs::remove_file(&self.temporary);
        }
    }
}
