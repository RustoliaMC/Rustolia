//! Daily event log files and streaming JSON records.

use flate2::{Compression, read::MultiGzDecoder, write::GzEncoder};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

mod lenient;
use lenient::JsonValues;
use std::{
    collections::BTreeSet,
    fmt,
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct LogDate {
    year: u16,
    month: u8,
    day: u8,
}

impl LogDate {
    pub fn new(year: u16, month: u8, day: u8) -> Option<Self> {
        let leap =
            year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
        let max_day = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if leap => 29,
            2 => 28,
            _ => return None,
        };
        (year <= 9999 && (1..=max_day).contains(&day)).then_some(Self { year, month, day })
    }

    fn parse(input: &str) -> Option<Self> {
        let date = input.get(..8)?;
        if !date.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        let valid_offset = match &input[8..] {
            "" | "Z" | "z" => true,
            suffix if suffix.starts_with('+') && matches!(suffix.len(), 3 | 5 | 7) => {
                let digits = &suffix[1..];
                if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
                    return None;
                }
                let hours = digits[..2].parse::<u8>().ok()?;
                let minutes = digits
                    .get(2..4)
                    .map_or(Some(0), |value| value.parse::<u8>().ok())?;
                let seconds = digits
                    .get(4..6)
                    .map_or(Some(0), |value| value.parse::<u8>().ok())?;
                hours < 24 && minutes < 60 && seconds < 60
            }
            _ => false,
        };
        if !valid_offset {
            return None;
        }
        Self::new(
            date[..4].parse().ok()?,
            date[4..6].parse().ok()?,
            date[6..].parse().ok()?,
        )
    }

    fn days(self) -> i64 {
        let year = i64::from(self.year) - i64::from(self.month <= 2);
        let era = year.div_euclid(400);
        let year_in_era = year.rem_euclid(400);
        let month = (i64::from(self.month) + 9) % 12;
        let day_in_year = (153 * month + 2) / 5 + i64::from(self.day) - 1;
        era * 146_097 + year_in_era * 365 + year_in_era / 4 - year_in_era / 100 + day_in_year
    }
}

impl fmt::Display for LogDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}{:02}{:02}", self.year, self.month, self.day)
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct FileId {
    pub date: LogDate,
    pub index: i32,
}

impl FileId {
    pub fn parse(name: &str) -> Option<Self> {
        let (date, index) = name.split_once('-')?;
        Some(Self {
            date: LogDate::parse(date)?,
            index: index.parse().ok()?,
        })
    }

    pub fn to_file_name(self, extension: &str) -> String {
        format!("{self}{extension}")
    }
}

impl fmt::Display for FileId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", self.date, self.index)
    }
}

#[derive(Clone, Debug)]
pub struct RawFile {
    pub path: PathBuf,
    pub id: FileId,
}

impl RawFile {
    pub fn open_channel(&self) -> io::Result<File> {
        OpenOptions::new().read(true).write(true).open(&self.path)
    }

    pub fn open_reader(&self) -> io::Result<Option<Box<dyn BufRead>>> {
        Ok(open_optional(&self.path)?
            .map(|file| Box::new(BufReader::new(file)) as Box<dyn BufRead>))
    }

    pub fn compress(&self) -> io::Result<CompressedFile> {
        let mut destination = self.path.as_os_str().to_owned();
        destination.push(".gz");
        let destination = PathBuf::from(destination);
        if destination.try_exists()? {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Compressed log already exists",
            ));
        }
        let mut raw = self.open_channel()?;
        lock_raw_file(&raw)?;

        // Publish the complete gzip before deleting the original. A failed write
        // drops the temporary file and leaves the readable log in place.
        let parent = self
            .path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let temporary = tempfile::NamedTempFile::new_in(parent)?;
        let mut gzip = GzEncoder::new(temporary, Compression::default());
        io::copy(&mut raw, &mut gzip)?;
        let compressed = gzip.finish()?;
        compressed.as_file().sync_all()?;
        compressed
            .persist_noclobber(&destination)
            .map_err(|error| error.error)?;
        fs::remove_file(&self.path)?;
        Ok(CompressedFile {
            path: destination,
            id: self.id,
        })
    }
}

#[cfg(target_os = "linux")]
fn lock_raw_file(file: &File) -> io::Result<()> {
    use nix::{
        fcntl::{FcntlArg, fcntl},
        libc,
    };
    let lock = libc::flock {
        l_type: libc::F_WRLCK as _,
        l_whence: libc::SEEK_SET as _,
        l_start: 0,
        l_len: 0,
        l_pid: 0,
    };
    fcntl(file, FcntlArg::F_OFD_SETLK(&lock))
        .map(|_| ())
        .map_err(|error| io::Error::from_raw_os_error(error as i32))
}

#[cfg(not(target_os = "linux"))]
fn lock_raw_file(file: &File) -> io::Result<()> {
    file.try_lock().map_err(io::Error::from)
}

#[derive(Clone, Debug)]
pub struct CompressedFile {
    pub path: PathBuf,
    pub id: FileId,
}

impl CompressedFile {
    pub fn open_reader(&self) -> io::Result<Option<Box<dyn BufRead>>> {
        Ok(open_optional(&self.path)?
            .map(|file| Box::new(BufReader::new(MultiGzDecoder::new(file))) as Box<dyn BufRead>))
    }

    pub fn compress(&self) -> CompressedFile {
        self.clone()
    }
}

fn open_optional(path: &Path) -> io::Result<Option<File>> {
    match File::open(path) {
        Ok(file) => Ok(Some(file)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

#[derive(Clone, Debug)]
pub enum EventLogFile {
    Raw(RawFile),
    Compressed(CompressedFile),
}

impl EventLogFile {
    pub fn path(&self) -> &Path {
        match self {
            Self::Raw(file) => &file.path,
            Self::Compressed(file) => &file.path,
        }
    }

    pub fn id(&self) -> FileId {
        match self {
            Self::Raw(file) => file.id,
            Self::Compressed(file) => file.id,
        }
    }

    pub fn open_reader(&self) -> io::Result<Option<Box<dyn BufRead>>> {
        match self {
            Self::Raw(file) => file.open_reader(),
            Self::Compressed(file) => file.open_reader(),
        }
    }

    pub fn compress(&self) -> io::Result<CompressedFile> {
        match self {
            Self::Raw(file) => file.compress(),
            Self::Compressed(file) => Ok(file.compress()),
        }
    }
}

pub struct EventLogDirectory {
    root: PathBuf,
    extension: String,
}

impl EventLogDirectory {
    pub fn open(root: impl Into<PathBuf>, extension: impl Into<String>) -> io::Result<Self> {
        let root = root.into();
        let extension = extension.into();
        fs::create_dir_all(&root)?;
        Ok(Self { root, extension })
    }

    pub fn list_files(&self) -> io::Result<FileList> {
        let compressed_extension = format!("{}.gz", self.extension);
        let mut files = Vec::new();
        for entry in fs::read_dir(&self.root)? {
            let path = entry?.path();
            if !path.is_file() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let Some(dot) = name.find('.') else { continue };
            let (name, extension) = name.split_at(dot);
            let Some(id) = FileId::parse(name) else {
                continue;
            };
            if extension == self.extension {
                files.push(EventLogFile::Raw(RawFile { path, id }));
            } else if extension == compressed_extension {
                files.push(EventLogFile::Compressed(CompressedFile { path, id }));
            }
        }
        Ok(FileList {
            files,
            failures: Vec::new(),
        })
    }

    pub fn create_new_file(&self, date: LogDate) -> io::Result<RawFile> {
        let ids = self.list_files()?.ids();
        for index in 1..=i32::MAX {
            let id = FileId { date, index };
            if ids.contains(&id) {
                continue;
            }
            let path = self.root.join(id.to_file_name(&self.extension));
            let mut gzip_path = path.as_os_str().to_owned();
            gzip_path.push(".gz");
            if Path::new(&gzip_path).try_exists()? {
                continue;
            }
            match File::create_new(&path) {
                Ok(_) => return Ok(RawFile { path, id }),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::other("Event log sequence exhausted"))
    }
}

pub struct FileList {
    files: Vec<EventLogFile>,
    failures: Vec<(PathBuf, io::Error)>,
}

impl FileList {
    pub fn iter(&self) -> impl Iterator<Item = &EventLogFile> {
        self.files.iter()
    }

    pub fn ids(&self) -> BTreeSet<FileId> {
        self.iter().map(EventLogFile::id).collect()
    }

    pub fn prune(&mut self, date: LogDate, expiry_days: i32) -> &mut Self {
        self.files.retain(|file| {
            if date.days() < file.id().date.days() + i64::from(expiry_days) {
                return true;
            }
            match fs::remove_file(file.path()) {
                Ok(()) => false,
                Err(error) => {
                    self.failures.push((file.path().into(), error));
                    true
                }
            }
        });
        self
    }

    pub fn compress_all(&mut self) -> &mut Self {
        for file in &mut self.files {
            match file.compress() {
                Ok(compressed) => *file = EventLogFile::Compressed(compressed),
                Err(error) => self.failures.push((file.path().into(), error)),
            }
        }
        self
    }

    pub fn take_failures(&mut self) -> Vec<(PathBuf, io::Error)> {
        std::mem::take(&mut self.failures)
    }
}

impl<'a> IntoIterator for &'a FileList {
    type Item = &'a EventLogFile;
    type IntoIter = std::slice::Iter<'a, EventLogFile>;

    fn into_iter(self) -> Self::IntoIter {
        self.files.iter()
    }
}

type EncodeEvent<T> = dyn Fn(&T) -> io::Result<Value> + Send + Sync;
type DecodeEvent<T> = dyn Fn(Value) -> io::Result<T> + Send + Sync;

pub struct JsonEventCodec<T> {
    encode: Arc<EncodeEvent<T>>,
    decode: Arc<DecodeEvent<T>>,
}

impl<T> JsonEventCodec<T> {
    pub fn new(
        encode: impl Fn(&T) -> io::Result<Value> + Send + Sync + 'static,
        decode: impl Fn(Value) -> io::Result<T> + Send + Sync + 'static,
    ) -> Self {
        Self {
            encode: Arc::new(encode),
            decode: Arc::new(decode),
        }
    }
}

impl<T: Serialize + DeserializeOwned> Default for JsonEventCodec<T> {
    fn default() -> Self {
        Self::new(
            |event| serde_json::to_value(event).map_err(io::Error::from),
            |value| serde_json::from_value(value).map_err(io::Error::from),
        )
    }
}

pub struct JsonEventLog<T> {
    channel: Arc<Mutex<File>>,
    codec: JsonEventCodec<T>,
}

impl<T: Serialize + DeserializeOwned> JsonEventLog<T> {
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        Self::open_with_codec(path, JsonEventCodec::default())
    }
}

impl<T> JsonEventLog<T> {
    pub fn open_with_codec(path: impl AsRef<Path>, codec: JsonEventCodec<T>) -> io::Result<Self> {
        let channel = OpenOptions::new()
            .create(true)
            .read(true)
            .append(true)
            .open(path)?;
        Ok(Self::from_channel(channel, codec))
    }

    pub fn from_channel(channel: File, codec: JsonEventCodec<T>) -> Self {
        Self {
            channel: Arc::new(Mutex::new(channel)),
            codec,
        }
    }

    pub fn write(&self, event: &T) -> io::Result<()> {
        let mut value = (self.codec.encode)(event)?;
        omit_null_object_fields(&mut value);
        let json = serde_json::to_string(&value)?;
        let mut encoded = Vec::with_capacity(json.len() + 1);
        for ch in json.chars() {
            let escape = match ch {
                '<' => Some(br"\u003c"),
                '>' => Some(br"\u003e"),
                '&' => Some(br"\u0026"),
                '=' => Some(br"\u003d"),
                '\'' => Some(br"\u0027"),
                '\u{2028}' => Some(br"\u2028"),
                '\u{2029}' => Some(br"\u2029"),
                _ => None,
            };
            if let Some(escape) = escape {
                encoded.extend_from_slice(escape);
            } else {
                encoded.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
            }
        }
        encoded.push(b'\n');
        let mut channel = self
            .channel
            .lock()
            .map_err(|_| io::Error::other("Event log channel lock is poisoned"))?;
        channel.seek(SeekFrom::End(0))?;
        channel.write_all(&encoded)?;
        channel.flush()
    }

    pub fn open_reader(&self) -> JsonEventLogReader<T, LogChannelReader> {
        JsonEventLogReader::with_decoder(
            LogChannelReader {
                channel: self.channel.clone(),
                position: 0,
            },
            self.codec.decode.clone(),
        )
    }

    pub fn close(self) {}
}

// Gson's default writer omits null object fields and retains null array members.
fn omit_null_object_fields(value: &mut Value) {
    match value {
        Value::Object(fields) => fields.retain(|_, value| {
            if value.is_null() {
                return false;
            }
            omit_null_object_fields(value);
            true
        }),
        Value::Array(values) => values.iter_mut().for_each(omit_null_object_fields),
        _ => {}
    }
}

pub struct LogChannelReader {
    channel: Arc<Mutex<File>>,
    position: u64,
}

impl Read for LogChannelReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let mut channel = self
            .channel
            .lock()
            .map_err(|_| io::Error::other("Event log channel lock is poisoned"))?;
        channel.seek(SeekFrom::Start(self.position))?;
        let read = channel.read(buffer)?;
        self.position += read as u64;
        Ok(read)
    }
}

pub struct JsonEventLogReader<T, R: Read> {
    values: JsonValues<R>,
    decode: Arc<DecodeEvent<T>>,
}

impl<T: DeserializeOwned, R: Read> JsonEventLogReader<T, R> {
    pub fn create(reader: R) -> Self {
        Self::with_decoder(
            reader,
            Arc::new(|value| serde_json::from_value(value).map_err(io::Error::from)),
        )
    }
}

impl<T, R: Read> JsonEventLogReader<T, R> {
    pub fn create_with_codec(reader: R, codec: &JsonEventCodec<T>) -> Self {
        Self::with_decoder(reader, codec.decode.clone())
    }

    fn with_decoder(reader: R, decode: Arc<DecodeEvent<T>>) -> Self {
        Self {
            values: JsonValues::new(reader),
            decode,
        }
    }

    pub fn read_next(&mut self) -> io::Result<Option<T>> {
        self.values
            .read_next()?
            .map(|value| (self.decode)(value))
            .transpose()
    }

    pub fn close(self) {}
}
