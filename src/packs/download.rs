//! Serialized pack downloads, content-addressed caching and eviction.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{self, BufWriter, Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    thread::{self, JoinHandle},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use crate::civil_time::civil_from_days;
use serde::{Serialize, Serializer, ser::SerializeMap};
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};

use super::invalid;

pub struct DownloadCacheCleaner;

struct PathAndTime {
    path: PathBuf,
    modified: SystemTime,
}
struct PathAndPriority {
    path: PathBuf,
    priority: usize,
}

impl DownloadCacheCleaner {
    pub fn vacuum_cache_dir(root: &Path, max_files: usize) -> io::Result<()> {
        let mut files = Vec::new();
        let mut directories = vec![root.to_path_buf()];
        while let Some(directory) = directories.pop() {
            let entries = match fs::read_dir(&directory) {
                Ok(entries) => entries,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            for entry in entries {
                let entry = entry?;
                let file_type = entry.file_type()?;
                if file_type.is_dir() {
                    directories.push(entry.path());
                } else if file_type.is_file() && directory != root {
                    files.push(PathAndTime {
                        path: entry.path(),
                        modified: entry.metadata()?.modified()?,
                    });
                }
            }
        }
        let remove = files.len().saturating_sub(max_files);
        if remove == 0 {
            return Ok(());
        }
        files.sort_by_key(|file| Reverse(file.modified));
        let mut counts = BTreeMap::<PathBuf, usize>::new();
        let mut priorities = Vec::with_capacity(files.len());
        for file in files {
            let priority = counts
                .entry(file.path.parent().expect("cache file parent").to_path_buf())
                .or_default();
            priorities.push(PathAndPriority {
                path: file.path,
                priority: *priority,
            });
            *priority += 1;
        }
        priorities.reverse();
        priorities.sort_by_key(|file| Reverse(file.priority));
        let mut cleanup = BTreeSet::new();
        let mut failure = None;
        for item in priorities.into_iter().take(remove) {
            match fs::remove_file(&item.path) {
                Ok(()) if item.priority == 0 => {
                    cleanup.insert(item.path.parent().expect("cache file parent").to_path_buf());
                }
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => {
                    failure.get_or_insert(error);
                }
            }
        }
        for directory in cleanup {
            if let Err(error) = fs::remove_dir(directory)
                && !matches!(
                    error.kind(),
                    io::ErrorKind::DirectoryNotEmpty | io::ErrorKind::NotFound
                )
            {
                failure.get_or_insert(error);
            }
        }
        failure.map_or(Ok(()), Err)
    }
}

pub trait DownloadProgressListener: Send + Sync {
    fn request_start(&self) {}
    fn download_start(&self, _size: Option<u64>) {}
    fn downloaded_bytes(&self, _bytes: u64) {}
    fn request_finished(&self, _success: bool) {}
}

#[derive(Clone, Copy, Debug)]
pub enum DownloadHash {
    Sha1,
    Sha256,
    Sha512,
    Md5,
}

impl DownloadHash {
    fn size(self) -> usize {
        match self {
            Self::Sha1 => 20,
            Self::Sha256 => 32,
            Self::Sha512 => 64,
            Self::Md5 => 16,
        }
    }

    fn hasher(self) -> DownloadHasher {
        match self {
            Self::Sha1 => DownloadHasher::Sha1(Sha1::new()),
            Self::Sha256 => DownloadHasher::Sha256(Sha256::new()),
            Self::Sha512 => DownloadHasher::Sha512(Sha512::new()),
            Self::Md5 => DownloadHasher::Md5(md5::Context::new()),
        }
    }
}

enum DownloadHasher {
    Sha1(Sha1),
    Sha256(Sha256),
    Sha512(Sha512),
    Md5(md5::Context),
}

impl DownloadHasher {
    fn update(&mut self, bytes: &[u8]) {
        match self {
            Self::Sha1(hash) => hash.update(bytes),
            Self::Sha256(hash) => hash.update(bytes),
            Self::Sha512(hash) => hash.update(bytes),
            Self::Md5(hash) => hash.consume(bytes),
        }
    }

    fn finalize_hex(self) -> String {
        match self {
            Self::Sha1(hash) => hex(&hash.finalize()),
            Self::Sha256(hash) => hex(&hash.finalize()),
            Self::Sha512(hash) => hex(&hash.finalize()),
            Self::Md5(hash) => hex(&hash.finalize().0),
        }
    }
}

pub struct BatchConfig {
    pub hash_function: DownloadHash,
    pub max_size: u64,
    pub headers: BTreeMap<String, String>,
    pub proxy: Option<ureq::Proxy>,
    pub listener: Option<Arc<dyn DownloadProgressListener>>,
}

#[derive(Clone, Debug)]
pub struct DownloadRequest {
    pub url: String,
    pub hash: Option<String>,
}

pub type DownloadId = [u8; 16];

#[derive(Default, Debug)]
pub struct BatchResult {
    pub downloaded: BTreeMap<DownloadId, PathBuf>,
    pub failed: BTreeSet<DownloadId>,
}

struct Batch {
    config: BatchConfig,
    requests: BTreeMap<DownloadId, DownloadRequest>,
    finished: mpsc::SyncSender<BatchResult>,
}

pub struct DownloadQueue {
    requests: Option<mpsc::Sender<Batch>>,
    worker: Option<JoinHandle<io::Result<()>>>,
}

impl DownloadQueue {
    pub const MAX_KEPT_PACKS: usize = 20;

    pub fn new(cache: impl Into<PathBuf>) -> io::Result<Self> {
        let cache = cache.into();
        fs::create_dir_all(&cache)?;
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(cache.join("log.json"))?;
        let _ = DownloadCacheCleaner::vacuum_cache_dir(&cache, Self::MAX_KEPT_PACKS);
        let (sender, receiver) = mpsc::channel::<Batch>();
        let worker = thread::Builder::new()
            .name("pack-downloads".into())
            .spawn(move || {
                let mut log = BufWriter::new(log);
                for batch in receiver {
                    let result = run_batch(&cache, &mut log, &batch.config, batch.requests);
                    let _ = batch.finished.send(result);
                }
                log.flush()
            })?;
        Ok(Self {
            requests: Some(sender),
            worker: Some(worker),
        })
    }

    pub fn download_batch(
        &self,
        config: BatchConfig,
        requests: BTreeMap<DownloadId, DownloadRequest>,
    ) -> io::Result<mpsc::Receiver<BatchResult>> {
        let (finished, result) = mpsc::sync_channel(1);
        self.requests
            .as_ref()
            .ok_or_else(|| io::Error::other("download queue closed"))?
            .send(Batch {
                config,
                requests,
                finished,
            })
            .map_err(io::Error::other)?;
        Ok(result)
    }

    pub fn close(&mut self) -> io::Result<()> {
        self.requests.take();
        if let Some(worker) = self.worker.take() {
            worker
                .join()
                .map_err(|_| io::Error::other("download worker panicked"))??;
        }
        Ok(())
    }
}
impl Drop for DownloadQueue {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

#[derive(Serialize)]
struct FileInfoEntry {
    name: String,
    size: u64,
}

enum DownloadOutcome {
    File(FileInfoEntry),
    Error(&'static str),
}

struct LogEntry<'a> {
    id: &'a str,
    url: &'a str,
    time: &'a str,
    hash: Option<&'a str>,
    outcome: DownloadOutcome,
}

impl Serialize for LogEntry<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(4 + usize::from(self.hash.is_some())))?;
        map.serialize_entry("id", self.id)?;
        map.serialize_entry("url", self.url)?;
        map.serialize_entry("time", self.time)?;
        if let Some(hash) = self.hash {
            map.serialize_entry("hash", hash)?;
        }
        match &self.outcome {
            DownloadOutcome::File(file) => map.serialize_entry("file", file)?,
            DownloadOutcome::Error(error) => map.serialize_entry("error", error)?,
        }
        map.end()
    }
}

fn run_batch(
    cache: &Path,
    log: &mut impl Write,
    config: &BatchConfig,
    requests: BTreeMap<DownloadId, DownloadRequest>,
) -> BatchResult {
    let mut result = BatchResult::default();
    let agent = ureq::Agent::config_builder()
        .proxy(config.proxy.clone())
        .tls_config(crate::crypto::system_http_tls())
        .timeout_global(Some(Duration::from_secs(120)))
        .build()
        .new_agent();
    for (id, request) in requests {
        let name = uuid_string(id);
        if let Some(listener) = &config.listener {
            listener.request_start();
        }
        let downloaded = download(&agent, &cache.join(&name), &request, config);
        if let Some(listener) = &config.listener {
            listener.request_finished(downloaded.is_ok());
        }
        let outcome = match downloaded {
            Ok(path) => {
                let details = path.strip_prefix(cache).ok().zip(fs::metadata(&path).ok());
                let outcome =
                    details.map_or(DownloadOutcome::Error("no_access"), |(name, meta)| {
                        DownloadOutcome::File(FileInfoEntry {
                            name: name.to_string_lossy().into_owned(),
                            size: meta.len(),
                        })
                    });
                result.downloaded.insert(id, path);
                outcome
            }
            Err(_) => {
                result.failed.insert(id);
                DownloadOutcome::Error("download_failed")
            }
        };
        if let Ok(time) = timestamp(SystemTime::now()) {
            let entry = LogEntry {
                id: &name,
                url: &request.url,
                time: &time,
                hash: request.hash.as_deref(),
                outcome,
            };
            if let Ok(mut bytes) = serde_json::to_vec(&entry) {
                bytes.push(b'\n');
                let _ = log.write_all(&bytes).and_then(|()| log.flush());
            }
        }
    }
    result
}

fn uuid_string(bytes: DownloadId) -> String {
    let value = hex(&bytes);
    format!(
        "{}-{}-{}-{}-{}",
        &value[..8],
        &value[8..12],
        &value[12..16],
        &value[16..20],
        &value[20..]
    )
}

fn timestamp(time: SystemTime) -> io::Result<String> {
    let time = time.duration_since(UNIX_EPOCH).map_err(io::Error::other)?;
    let seconds = time.as_secs();
    let (year, month, day) = civil_from_days((seconds / 86_400) as i64);
    if year > 9999 {
        return Err(io::Error::other(
            "date is outside the supported calendar range",
        ));
    }
    let clock = format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600 % 24,
        seconds / 60 % 60,
        seconds % 60
    );
    let fractional = time.subsec_nanos();
    if fractional == 0 {
        Ok(format!("{year}-{month:02}-{day:02}T{clock}Z"))
    } else {
        Ok(format!(
            "{year}-{month:02}-{day:02}T{clock}.{fractional:09}Z"
        ))
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(output, "{byte:02x}").expect("writing to String");
    }
    output
}

fn cached_file_valid(path: &Path, digest: DownloadHash, expected: &str, limit: u64) -> bool {
    (|| -> io::Result<bool> {
        let metadata = fs::symlink_metadata(path)?;
        if !metadata.is_file() || metadata.len() > limit {
            return Ok(false);
        }
        let mut file = File::open(path)?.take(limit.saturating_add(1));
        let mut hash = digest.hasher();
        let mut block = [0; 8196];
        loop {
            let read = file.read(&mut block)?;
            if read == 0 {
                break;
            }
            hash.update(&block[..read]);
        }
        Ok(hash.finalize_hex() == expected)
    })()
    .unwrap_or(false)
}

fn touch(path: &Path) {
    if let Ok(file) = File::open(path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

fn download(
    agent: &ureq::Agent,
    directory: &Path,
    request: &DownloadRequest,
    config: &BatchConfig,
) -> io::Result<PathBuf> {
    let digest = config.hash_function;
    let expected = request.hash.as_ref().map(|hash| hash.to_ascii_lowercase());
    if let Some(expected) = &expected
        && (expected.len() != digest.size() * 2 || !expected.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(invalid("invalid download hash"));
    }
    if let Ok(attrs) = fs::symlink_metadata(directory)
        && !attrs.is_dir()
    {
        return Err(invalid("download directory must be a regular directory"));
    }
    if let Some(expected) = &expected {
        let target = directory.join(expected);
        if cached_file_valid(&target, digest, expected, config.max_size) {
            touch(&target);
            return Ok(target);
        }
    }
    let mut query = agent.get(&request.url);
    for (name, value) in &config.headers {
        query = query.header(name.as_str(), value.as_str());
    }
    let mut response = query.call().map_err(io::Error::other)?;
    let size = response
        .headers()
        .get("content-length")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse().ok());
    if let Some(listener) = &config.listener {
        listener.download_start(size);
    }
    if size.is_some_and(|size| size > config.max_size) {
        return Err(invalid("download exceeds size limit"));
    }

    fs::create_dir_all(directory)?;
    let mut temporary = tempfile::Builder::new()
        .prefix("download")
        .suffix(".tmp")
        .tempfile_in(directory)?;
    let mut hash = digest.hasher();
    let mut reader = response.body_mut().as_reader();
    let mut block = [0; 8196];
    let mut total = 0;
    loop {
        let read = reader.read(&mut block)?;
        if read == 0 {
            break;
        }
        total += read as u64;
        if let Some(listener) = &config.listener {
            listener.downloaded_bytes(total);
        }
        if total > config.max_size {
            return Err(invalid("download exceeds size limit"));
        }
        hash.update(&block[..read]);
        temporary.write_all(&block[..read])?;
    }
    let actual = hash.finalize_hex();
    if expected
        .as_ref()
        .is_some_and(|expected| *expected != actual)
    {
        return Err(invalid("download hash does not match"));
    }
    let target = directory.join(&actual);
    if cached_file_valid(&target, digest, &actual, config.max_size) {
        touch(&target);
    } else {
        temporary.persist(&target).map_err(|error| error.error)?;
    }
    Ok(target)
}
