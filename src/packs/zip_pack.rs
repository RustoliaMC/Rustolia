//! ZIP pack access through the central directory and bounded entry streams.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{self, BufReader, Read, Seek, SeekFrom, Take},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use flate2::read::DeflateDecoder;

use super::{
    AbstractPackMetadataResources, PackHandle, PackLocationInfo, PackMetadataResources,
    PackResources, PackType, ResourceId, ResourceOutput, invalid,
    metadata::valid_overlay_directory,
    overlay::with_overlays,
    repository::{PackMetadata, ResourcesSupplier},
    resources::{IoSupplier, ResourceMetadata},
    valid_namespace, valid_path, valid_segment,
};

const CENTRAL: u32 = 0x0201_4b50;
const LOCAL: u32 = 0x0403_4b50;
const END: u32 = 0x0605_4b50;
const ZIP64_END: u32 = 0x0606_4b50;
const ZIP64_LOCATOR: u32 = 0x0706_4b50;

fn u16_at(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(
        bytes[offset..offset + 2]
            .try_into()
            .expect("ZIP field width"),
    )
}
fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(
        bytes[offset..offset + 4]
            .try_into()
            .expect("ZIP field width"),
    )
}
fn u64_at(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(
        bytes[offset..offset + 8]
            .try_into()
            .expect("ZIP field width"),
    )
}

struct SharedZipFileAccess {
    path: PathBuf,
    directory: Mutex<Option<Arc<ZipDirectory>>>,
}

impl SharedZipFileAccess {
    fn new(path: &Path) -> io::Result<Arc<Self>> {
        Ok(Arc::new(Self {
            path: path.to_path_buf(),
            directory: Mutex::new(Some(ZipDirectory::open(path)?)),
        }))
    }

    fn get(&self) -> io::Result<Arc<ZipDirectory>> {
        let mut directory = self.directory.lock().expect("ZIP directory lock");
        if let Some(directory) = &*directory {
            return Ok(directory.clone());
        }
        let reopened = ZipDirectory::open(&self.path)?;
        *directory = Some(reopened.clone());
        Ok(reopened)
    }

    fn close(&self) {
        if let Some(directory) = self.directory.lock().expect("ZIP directory lock").take() {
            directory.reader.lock().expect("ZIP access lock").take();
        }
    }
}

struct ZipDirectory {
    reader: Mutex<Option<File>>,
    entries: BTreeMap<String, ZipEntry>,
    directory_start: u64,
}

#[derive(Clone, Copy)]
struct ZipEntry {
    offset: u64,
    compressed: u64,
    size: u64,
    crc: u32,
    method: u16,
    flags: u16,
}

impl ZipDirectory {
    fn open(path: &Path) -> io::Result<Arc<Self>> {
        let mut file = File::open(path)?;
        let size = file.metadata()?.len();
        let tail_size = size.min(22 + u64::from(u16::MAX)) as usize;
        let tail_start = size - tail_size as u64;
        file.seek(SeekFrom::Start(tail_start))?;
        let mut tail = vec![0; tail_size];
        file.read_exact(&mut tail)?;
        let end_index = (0..tail.len().saturating_sub(21))
            .rev()
            .find(|&index| {
                u32_at(&tail, index) == END
                    && index + 22 + usize::from(u16_at(&tail, index + 20)) == tail.len()
            })
            .ok_or_else(|| invalid("missing ZIP end of central directory"))?;
        let end = &tail[end_index..];
        let end_offset = tail_start + end_index as u64;
        if u16_at(end, 4) != 0 || u16_at(end, 6) != 0 || u16_at(end, 8) != u16_at(end, 10) {
            return Err(invalid("multi-disk ZIP archives are unsupported"));
        }

        let mut count = u64::from(u16_at(end, 10));
        let mut length = u64::from(u32_at(end, 12));
        let mut start = u64::from(u32_at(end, 16));
        let mut directory_limit = end_offset;
        if let Some(locator_offset) = end_offset.checked_sub(20) {
            file.seek(SeekFrom::Start(locator_offset))?;
            let mut locator = [0; 20];
            file.read_exact(&mut locator)?;
            if u32_at(&locator, 0) == ZIP64_LOCATOR {
                if u32_at(&locator, 4) != 0 || u32_at(&locator, 16) != 1 {
                    return Err(invalid("multi-disk ZIP64 archives are unsupported"));
                }
                directory_limit = u64_at(&locator, 8);
                if directory_limit
                    .checked_add(56)
                    .is_none_or(|end| end > locator_offset)
                {
                    return Err(invalid("invalid ZIP64 directory locator"));
                }
                file.seek(SeekFrom::Start(directory_limit))?;
                let mut record = [0; 56];
                file.read_exact(&mut record)?;
                if u32_at(&record, 0) != ZIP64_END
                    || u64_at(&record, 4) < 44
                    || u32_at(&record, 16) != 0
                    || u32_at(&record, 20) != 0
                    || u64_at(&record, 24) != u64_at(&record, 32)
                {
                    return Err(invalid("invalid ZIP64 end of central directory"));
                }
                count = u64_at(&record, 32);
                length = u64_at(&record, 40);
                start = u64_at(&record, 48);
            }
        }
        if start
            .checked_add(length)
            .is_none_or(|end| end > directory_limit)
            || count > length / 46
        {
            return Err(invalid("ZIP central directory is out of bounds"));
        }

        file.seek(SeekFrom::Start(start))?;
        let mut directory = BufReader::new((&mut file).take(length));
        let mut entries = BTreeMap::new();
        for _ in 0..count {
            let mut header = [0; 46];
            directory.read_exact(&mut header)?;
            if u32_at(&header, 0) != CENTRAL || u16_at(&header, 34) != 0 {
                return Err(invalid("invalid ZIP central directory entry"));
            }
            let mut name = vec![0; usize::from(u16_at(&header, 28))];
            let mut extra = vec![0; usize::from(u16_at(&header, 30))];
            directory.read_exact(&mut name)?;
            directory.read_exact(&mut extra)?;
            let comment_length = u64::from(u16_at(&header, 32));
            if io::copy(&mut (&mut directory).take(comment_length), &mut io::sink())?
                != comment_length
            {
                return Err(invalid("truncated ZIP entry comment"));
            }
            let (size, compressed, offset) = zip64_fields(&header, &extra)?;
            let name =
                String::from_utf8(name).map_err(|_| invalid("invalid UTF-8 ZIP entry name"))?;
            entries.insert(
                name,
                ZipEntry {
                    offset,
                    compressed,
                    size,
                    crc: u32_at(&header, 16),
                    method: u16_at(&header, 10),
                    flags: u16_at(&header, 8),
                },
            );
        }
        Ok(Arc::new(Self {
            reader: Mutex::new(Some(file)),
            entries,
            directory_start: start,
        }))
    }

    fn supplier(self: &Arc<Self>, name: String, entry: ZipEntry) -> IoSupplier {
        let archive = self.clone();
        IoSupplier::new(move || archive.open_entry(&name, entry))
    }

    fn open_entry(
        self: &Arc<Self>,
        name: &str,
        entry: ZipEntry,
    ) -> io::Result<Box<dyn Read + Send>> {
        if entry.flags & 1 != 0 || !matches!(entry.method, 0 | 8) {
            return Err(invalid("unsupported ZIP entry encryption or compression"));
        }
        if entry.method == 0 && entry.size != entry.compressed {
            return Err(invalid("inconsistent stored ZIP entry length"));
        }
        let start = {
            let mut guard = self.reader.lock().expect("ZIP access lock");
            let file = guard
                .as_mut()
                .ok_or_else(|| io::Error::other("ZIP pack closed"))?;
            if entry
                .offset
                .checked_add(30)
                .is_none_or(|end| end > self.directory_start)
            {
                return Err(invalid("ZIP local header is out of bounds"));
            }
            file.seek(SeekFrom::Start(entry.offset))?;
            let mut header = [0; 30];
            file.read_exact(&mut header)?;
            if u32_at(&header, 0) != LOCAL
                || u16_at(&header, 8) != entry.method
                || u16_at(&header, 6) & 1 != 0
            {
                return Err(invalid("invalid ZIP local file header"));
            }
            let name_length = u64::from(u16_at(&header, 26));
            let extra_length = u64::from(u16_at(&header, 28));
            let start = entry
                .offset
                .checked_add(30 + name_length + extra_length)
                .ok_or_else(|| invalid("ZIP entry offset overflow"))?;
            if start
                .checked_add(entry.compressed)
                .is_none_or(|end| end > self.directory_start)
            {
                return Err(invalid("ZIP entry data is out of bounds"));
            }
            let mut local_name = vec![0; name_length as usize];
            file.read_exact(&mut local_name)?;
            if local_name != name.as_bytes() {
                return Err(invalid("ZIP central and local names disagree"));
            }
            start
        };
        let compressed = EntryBytes {
            archive: self.clone(),
            position: start,
        }
        .take(entry.compressed);
        let data = if entry.method == 0 {
            EntryData::Stored(compressed)
        } else {
            EntryData::Deflated(DeflateDecoder::new(compressed))
        };
        Ok(Box::new(CheckedEntry {
            data,
            remaining: entry.size,
            expected_crc: entry.crc,
            compressed_size: entry.compressed,
            crc: flate2::Crc::new(),
            verified: false,
        }))
    }
}

fn zip64_fields(header: &[u8], mut extra: &[u8]) -> io::Result<(u64, u64, u64)> {
    let mut sizes = [24, 20, 42].map(|offset| u64::from(u32_at(header, offset)));
    if !sizes.contains(&u64::from(u32::MAX)) {
        return Ok((sizes[0], sizes[1], sizes[2]));
    }
    while extra.len() >= 4 {
        let id = u16_at(extra, 0);
        let len = usize::from(u16_at(extra, 2));
        let field = extra
            .get(4..4 + len)
            .ok_or_else(|| invalid("truncated ZIP extra field"))?;
        if id == 1 {
            let mut values = field.as_chunks::<8>().0.iter();
            for size in &mut sizes {
                if *size == u64::from(u32::MAX) {
                    *size = u64_at(
                        values
                            .next()
                            .ok_or_else(|| invalid("truncated ZIP64 extra field"))?,
                        0,
                    );
                }
            }
            return Ok((sizes[0], sizes[1], sizes[2]));
        }
        extra = &extra[4 + len..];
    }
    Err(invalid("missing ZIP64 size or offset"))
}

struct EntryBytes {
    archive: Arc<ZipDirectory>,
    position: u64,
}
impl Read for EntryBytes {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut guard = self.archive.reader.lock().expect("ZIP access lock");
        let file = guard
            .as_mut()
            .ok_or_else(|| io::Error::other("ZIP pack closed"))?;
        file.seek(SeekFrom::Start(self.position))?;
        let size = file.read(buf)?;
        self.position += size as u64;
        Ok(size)
    }
}

enum EntryData {
    Stored(Take<EntryBytes>),
    Deflated(DeflateDecoder<Take<EntryBytes>>),
}

impl Read for EntryData {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Stored(reader) => reader.read(buf),
            Self::Deflated(reader) => reader.read(buf),
        }
    }
}

struct CheckedEntry {
    data: EntryData,
    remaining: u64,
    expected_crc: u32,
    compressed_size: u64,
    crc: flate2::Crc,
    verified: bool,
}
impl Read for CheckedEntry {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.verified || buf.is_empty() {
            return Ok(0);
        }
        if self.remaining == 0 {
            if self.data.read(&mut [0])? != 0
                || self.crc.sum() != self.expected_crc
                || matches!(&self.data, EntryData::Deflated(reader) if reader.total_in() != self.compressed_size)
            {
                return Err(invalid("ZIP entry size or CRC mismatch"));
            }
            self.verified = true;
            return Ok(0);
        }
        let limit = self.remaining.min(buf.len() as u64) as usize;
        let size = self.data.read(&mut buf[..limit])?;
        if size == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.remaining -= size as u64;
        self.crc.update(&buf[..size]);
        Ok(size)
    }
}

pub struct FilePackResources {
    base: AbstractPackMetadataResources,
    archive: Arc<SharedZipFileAccess>,
    prefix: String,
}

impl FilePackResources {
    pub fn new(location: PackLocationInfo, path: impl AsRef<Path>) -> io::Result<Self> {
        Ok(Self::from_archive(
            location,
            SharedZipFileAccess::new(path.as_ref())?,
            String::new(),
        ))
    }

    fn from_archive(
        location: PackLocationInfo,
        archive: Arc<SharedZipFileAccess>,
        prefix: String,
    ) -> Self {
        Self {
            base: AbstractPackMetadataResources::new(location),
            archive,
            prefix,
        }
    }

    fn entry(&self, name: String) -> Option<IoSupplier> {
        let archive = self.archive.get().ok()?;
        let (name, entry) = archive
            .entries
            .get_key_value(&name)
            .or_else(|| archive.entries.get_key_value(&(name + "/")))?;
        Some(archive.supplier(name.clone(), *entry))
    }

    fn prefix(&self, path: &str) -> String {
        if self.prefix.is_empty() {
            path.into()
        } else {
            format!("{}/{path}", self.prefix)
        }
    }

    pub fn extract_namespace<'a>(prefix: &str, name: &'a str) -> &'a str {
        name.strip_prefix(prefix)
            .and_then(|rest| rest.split('/').next())
            .unwrap_or("")
    }
}

impl PackMetadataResources for FilePackResources {
    fn location(&self) -> &PackLocationInfo {
        &self.base.location
    }
    fn get_root_resource(&self, path: &[&str]) -> Option<IoSupplier> {
        if path.is_empty() || !path.iter().all(|name| valid_segment(name)) {
            return None;
        }
        self.entry(self.prefix(&path.join("/")))
    }
    fn metadata(&self) -> io::Result<ResourceMetadata> {
        self.base.metadata(self)
    }
    fn close(&self) {
        self.archive.close();
    }
}
impl PackResources for FilePackResources {
    fn get_resource(&self, kind: PackType, id: &ResourceId) -> Option<IoSupplier> {
        if !valid_path(id.path()) {
            return None;
        }
        self.entry(self.prefix(&format!(
            "{}/{}/{}",
            kind.directory(),
            id.namespace(),
            id.path()
        )))
    }
    fn namespaces(&self, kind: PackType) -> BTreeSet<String> {
        let prefix = self.prefix(&format!("{}/", kind.directory()));
        let Ok(archive) = self.archive.get() else {
            return BTreeSet::new();
        };
        archive
            .entries
            .range(prefix.clone()..)
            .take_while(|(name, _)| name.starts_with(&prefix))
            .map(|(name, _)| Self::extract_namespace(&prefix, name))
            .filter(|namespace| !namespace.is_empty() && valid_namespace(namespace))
            .map(str::to_owned)
            .collect()
    }
    fn list_resources(
        &self,
        kind: PackType,
        namespace: &str,
        directory: &str,
        output: &mut ResourceOutput<'_>,
    ) {
        if !valid_namespace(namespace) || !valid_path(directory) {
            return;
        }
        let root = self.prefix(&format!("{}/{namespace}/", kind.directory()));
        let prefix = format!("{root}{directory}/");
        let Ok(archive) = self.archive.get() else {
            return;
        };
        for (name, entry) in archive
            .entries
            .range(prefix.clone()..)
            .take_while(|(name, _)| name.starts_with(&prefix))
        {
            let relative = &name[root.len()..];
            if valid_path(relative)
                && let Ok(id) = ResourceId::new(namespace, relative)
            {
                output(id, archive.supplier(name.clone(), *entry));
            }
        }
    }
}

pub struct FileResourcesSupplier(pub PathBuf);

impl ResourcesSupplier for FileResourcesSupplier {
    fn open_metadata(&self, location: &PackLocationInfo) -> io::Result<PackHandle> {
        Ok(Arc::new(FilePackResources::new(location.clone(), &self.0)?))
    }
    fn open_resources(
        &self,
        location: &PackLocationInfo,
        metadata: &PackMetadata,
    ) -> io::Result<Vec<PackHandle>> {
        let archive = SharedZipFileAccess::new(&self.0)?;
        let primary = Arc::new(FilePackResources::from_archive(
            location.clone(),
            archive.clone(),
            String::new(),
        ));
        let overlays = metadata
            .overlays
            .iter()
            .filter(|name| valid_overlay_directory(name))
            .map(|overlay| {
                Arc::new(FilePackResources::from_archive(
                    location.clone(),
                    archive.clone(),
                    overlay.clone(),
                )) as PackHandle
            })
            .collect();
        Ok(vec![with_overlays(primary, overlays)])
    }
}
