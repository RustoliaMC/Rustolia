//! Buffered input, Java data output, CSV, PNG header parsing and download caching.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

pub struct FastBufferedInputStream<R>(BufReader<R>);
impl<R: Read> FastBufferedInputStream<R> {
    pub fn new(input: R) -> Self {
        Self::with_capacity(8192, input)
    }
    pub fn with_capacity(capacity: usize, input: R) -> Self {
        Self(BufReader::with_capacity(capacity.max(1), input))
    }
    pub fn buffered(&self) -> usize {
        self.0.buffer().len()
    }
    pub fn skip(&mut self, count: u64) -> io::Result<u64> {
        let available = self.buffered();
        if available == 0 {
            return io::copy(&mut self.0.get_mut().take(count), &mut io::sink());
        }
        let skipped = count.min(available as u64);
        self.0.consume(skipped as usize);
        Ok(skipped)
    }
}
impl<R: Read> Read for FastBufferedInputStream<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        self.0.read(out)
    }
}
impl<R: Read> BufRead for FastBufferedInputStream<R> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        self.0.fill_buf()
    }
    fn consume(&mut self, count: usize) {
        self.0.consume(count);
    }
}

pub struct DelegateDataOutput<W> {
    pub parent: W,
}
impl<W: Write> DelegateDataOutput<W> {
    pub fn new(parent: W) -> Self {
        Self { parent }
    }
    pub fn boolean(&mut self, value: bool) -> io::Result<()> {
        self.write_all(&[u8::from(value)])
    }
    pub fn byte(&mut self, value: i8) -> io::Result<()> {
        self.write_all(&value.to_be_bytes())
    }
    pub fn short(&mut self, value: i16) -> io::Result<()> {
        self.write_all(&value.to_be_bytes())
    }
    pub fn char(&mut self, value: u16) -> io::Result<()> {
        self.write_all(&value.to_be_bytes())
    }
    pub fn int(&mut self, value: i32) -> io::Result<()> {
        self.write_all(&value.to_be_bytes())
    }
    pub fn long(&mut self, value: i64) -> io::Result<()> {
        self.write_all(&value.to_be_bytes())
    }
    pub fn float(&mut self, value: f32) -> io::Result<()> {
        self.int(if value.is_nan() {
            0x7fc00000
        } else {
            value.to_bits() as i32
        })
    }
    pub fn double(&mut self, value: f64) -> io::Result<()> {
        self.long(if value.is_nan() {
            0x7ff8000000000000
        } else {
            value.to_bits() as i64
        })
    }
    pub fn bytes(&mut self, value: &str) -> io::Result<()> {
        for unit in value.encode_utf16() {
            self.write_all(&[unit as u8])?;
        }
        Ok(())
    }
    pub fn chars(&mut self, value: &str) -> io::Result<()> {
        for unit in value.encode_utf16() {
            self.char(unit)?;
        }
        Ok(())
    }
    pub fn utf(&mut self, value: &str) -> io::Result<()> {
        self.modified_utf(value.encode_utf16())
    }
    pub fn modified_utf(&mut self, units: impl IntoIterator<Item = u16>) -> io::Result<()> {
        let mut encoded = Vec::new();
        for unit in units {
            match unit {
                1..=0x7f => encoded.push(unit as u8),
                0..=0x7ff => encoded.extend([(0xc0 | unit >> 6) as u8, (0x80 | unit & 63) as u8]),
                _ => encoded.extend([
                    (0xe0 | unit >> 12) as u8,
                    (0x80 | unit >> 6 & 63) as u8,
                    (0x80 | unit & 63) as u8,
                ]),
            }
            if encoded.len() > u16::MAX as usize {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "modified UTF exceeds 65535 bytes",
                ));
            }
        }
        self.char(encoded.len() as u16)?;
        self.write_all(&encoded)
    }
}
impl<W: Write> Write for DelegateDataOutput<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.parent.write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.parent.flush()
    }
}

#[derive(Default)]
pub struct CsvBuilder {
    headers: Vec<String>,
}
impl CsvBuilder {
    pub fn add_column(mut self, header: impl Into<String>) -> Self {
        self.headers.push(header.into());
        self
    }
    pub fn build<W: Write>(self, output: W) -> io::Result<CsvOutput<W>> {
        let mut csv = CsvOutput {
            output,
            columns: self.headers.len(),
        };
        csv.write_line(self.headers.iter().map(String::as_str))?;
        Ok(csv)
    }
}
pub struct CsvOutput<W> {
    output: W,
    columns: usize,
}
impl<W: Write> CsvOutput<W> {
    pub fn new(output: W, headers: &[&str]) -> io::Result<Self> {
        let mut csv = Self {
            output,
            columns: headers.len(),
        };
        csv.write_line(headers.iter().copied())?;
        Ok(csv)
    }
    pub fn into_inner(self) -> W {
        self.output
    }
    pub fn write_row(&mut self, values: &[Option<&str>]) -> io::Result<()> {
        if values.len() != self.columns {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid number of CSV columns",
            ));
        }
        self.write_line(values.iter().map(|value| value.unwrap_or("[null]")))
    }
    fn write_line<'a>(&mut self, values: impl IntoIterator<Item = &'a str>) -> io::Result<()> {
        let mut line = String::new();
        for (index, value) in values.into_iter().enumerate() {
            if index > 0 {
                line.push(',');
            }
            if value.contains([',', '"', '\r', '\n']) {
                line.push('"');
                line.push_str(&value.replace('"', "\"\""));
                line.push('"');
            } else {
                line.push_str(value);
            }
        }
        line.push_str("\r\n");
        self.output.write_all(line.as_bytes())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PngInfo {
    pub width: i32,
    pub height: i32,
    pub bit_depth: u8,
    pub color_type: u8,
}
impl PngInfo {
    pub fn from_bytes(bytes: &[u8]) -> io::Result<Self> {
        Self::from_stream(bytes)
    }
    pub fn from_stream(mut input: impl Read) -> io::Result<Self> {
        fn read<const N: usize>(input: &mut impl Read) -> io::Result<[u8; N]> {
            let mut bytes = [0; N];
            input.read_exact(&mut bytes)?;
            Ok(bytes)
        }
        let invalid = |message| io::Error::new(io::ErrorKind::InvalidData, message);
        if read::<8>(&mut input)? != *b"\x89PNG\r\n\x1a\n" {
            return Err(invalid("bad PNG signature"));
        }
        if i32::from_be_bytes(read(&mut input)?) != 13 {
            return Err(invalid("bad IHDR length"));
        }
        if read::<4>(&mut input)? != *b"IHDR" {
            return Err(invalid("bad IHDR type"));
        }
        let width = i32::from_be_bytes(read(&mut input)?);
        let height = i32::from_be_bytes(read(&mut input)?);
        let [bit_depth] = read(&mut input)?;
        if !matches!(bit_depth, 1 | 2 | 4 | 8 | 16) {
            return Err(invalid("invalid bit depth"));
        }
        let [color_type] = read(&mut input)?;
        if !matches!(color_type, 0 | 2 | 3 | 4 | 6) {
            return Err(invalid("invalid color type"));
        }
        if bit_depth == 16
            && i32::try_from(
                4i64.wrapping_mul(i64::from(width))
                    .wrapping_mul(i64::from(height))
                    .wrapping_mul(2),
            )
            .is_err()
        {
            return Err(invalid("PNG bounds check failed"));
        }
        Ok(Self {
            width,
            height,
            bit_depth,
            color_type,
        })
    }
    pub fn validate_header(bytes: &[u8]) -> io::Result<()> {
        if bytes.len() < 33 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "PNG header missing",
            ));
        }
        Self::from_bytes(bytes).map(|_| ())
    }
}

pub const FALLBACK_PORT: u16 = 25564;
pub fn available_port() -> u16 {
    TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0))
        .and_then(|socket| socket.local_addr())
        .map_or(FALLBACK_PORT, |address| address.port())
}
pub fn is_port_available(port: i32) -> bool {
    let Ok(port) = u16::try_from(port) else {
        return false;
    };
    TcpListener::bind((Ipv4Addr::UNSPECIFIED, port))
        .and_then(|socket| socket.local_addr())
        .is_ok_and(|address| address.port() == port)
}

pub trait DownloadProgressListener {
    fn request_start(&mut self);
    fn download_start(&mut self, size_bytes: Option<u64>);
    fn downloaded_bytes(&mut self, bytes_so_far: u64);
    fn request_finished(&mut self, success: bool);
}

pub struct DownloadRequest<'a> {
    pub target_directory: &'a Path,
    pub url: &'a str,
    pub headers: &'a [(&'a str, &'a str)],
    pub requested_hash: Option<&'a [u8]>,
    pub max_size: u64,
}
pub struct DownloadResponse<R> {
    pub body: R,
    pub content_length: Option<u64>,
}

pub trait DownloadHasher {
    fn update(&mut self, bytes: &[u8]);
    fn finish(self) -> Vec<u8>;
}

fn cache_path(directory: &Path, hash: &[u8]) -> io::Result<PathBuf> {
    use std::fmt::Write as _;
    if hash.is_empty() || hash.len() > 127 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid download hash length",
        ));
    }
    let mut name = String::with_capacity(hash.len() * 2);
    for byte in hash {
        let _ = write!(name, "{byte:02x}");
    }
    Ok(directory.join(name))
}

fn hash_cached<H: DownloadHasher>(path: &Path, mut hasher: H, hash: &[u8]) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(info) if !info.is_file() => return Ok(false),
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    }
    let mut source = File::open(path)?;
    let mut buffer = [0; 8196];
    loop {
        let read = source.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher.finish() == hash)
}

fn touch(path: &Path) {
    if let Ok(file) = File::open(path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

struct TemporaryDownload(PathBuf);
impl Drop for TemporaryDownload {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// The transport is supplied by the caller so TLS, redirects and proxies use its HTTP client.
pub fn download_file<R: Read, H: DownloadHasher>(
    request: &DownloadRequest<'_>,
    transport: impl FnOnce(&DownloadRequest<'_>) -> io::Result<DownloadResponse<R>>,
    new_hasher: impl Fn() -> H,
    listener: &mut impl DownloadProgressListener,
    cancelled: impl Fn() -> bool,
) -> io::Result<PathBuf> {
    listener.request_start();
    let result = (|| {
        if let Some(hash) = request.requested_hash {
            let cached = cache_path(request.target_directory, hash)?;
            if hash_cached(&cached, new_hasher(), hash).unwrap_or(false) {
                touch(&cached);
                return Ok(cached);
            }
        }
        let DownloadResponse {
            mut body,
            content_length,
        } = transport(request)?;
        super::filesystem::create_directories_safe(request.target_directory)?;
        listener.download_start(content_length);
        let size_error =
            || io::Error::new(io::ErrorKind::InvalidData, "download exceeds maximum size");
        if content_length.is_some_and(|length| length > request.max_size) {
            return Err(size_error());
        }
        static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
        let (mut file, temporary) = loop {
            let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
            let path = request
                .target_directory
                .join(format!("download-{}-{id}.tmp", std::process::id()));
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(file) => break (file, TemporaryDownload(path)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        };
        let transfer = (|| {
            let mut buffer = [0; 8196];
            let mut total = 0u64;
            let mut hasher = new_hasher();
            loop {
                let read = body.read(&mut buffer)?;
                if read == 0 {
                    break;
                }
                total = total.checked_add(read as u64).ok_or_else(size_error)?;
                listener.downloaded_bytes(total);
                if total > request.max_size {
                    return Err(size_error());
                }
                if cancelled() {
                    return Err(io::Error::new(
                        io::ErrorKind::Interrupted,
                        "download interrupted",
                    ));
                }
                file.write_all(&buffer[..read])?;
                hasher.update(&buffer[..read]);
            }
            let hash = hasher.finish();
            if request
                .requested_hash
                .is_some_and(|requested| requested != hash)
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "download hash mismatch",
                ));
            }
            file.sync_all()?;
            Ok(hash)
        })();
        drop(file);
        transfer.and_then(|hash| {
            let destination = cache_path(request.target_directory, &hash)?;
            if hash_cached(&destination, new_hasher(), &hash)? {
                touch(&destination);
            } else {
                fs::rename(&temporary.0, &destination)?;
            }
            Ok(destination)
        })
    })();
    listener.request_finished(result.is_ok());
    result
}
