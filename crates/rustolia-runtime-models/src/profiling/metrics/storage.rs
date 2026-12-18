//! Saves per-category CSVs, deviation profiles, and report archives.
use super::{MetricCategory, MetricId, MetricSampler};
use crate::profiling::{ProfileResults, time::deviation_date};
use flate2::{Compression, CrcReader, write::DeflateEncoder};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, BufWriter, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

pub struct RecordedDeviation {
    pub timestamp: SystemTime,
    pub tick: i32,
    pub profiler_result_at_tick: Box<dyn ProfileResults>,
}

pub type Deviations = BTreeMap<MetricId, Vec<RecordedDeviation>>;

pub const PROFILING_RESULTS_DIR: &str = "debug/profiling";
pub const METRICS_DIR_NAME: &str = "metrics";
pub const DEVIATIONS_DIR_NAME: &str = "deviations";
pub const PROFILING_RESULT_FILENAME: &str = "profiling.txt";

#[derive(Clone, Debug)]
pub struct MetricsPersister {
    root_folder_name: String,
    results_dir: PathBuf,
}

impl MetricsPersister {
    pub fn new(root_folder_name: impl Into<String>) -> Self {
        Self::with_results_directory(root_folder_name, PROFILING_RESULTS_DIR)
    }

    pub fn with_results_directory(
        root_folder_name: impl Into<String>,
        results_dir: impl Into<PathBuf>,
    ) -> Self {
        Self {
            root_folder_name: root_folder_name.into(),
            results_dir: results_dir.into(),
        }
    }

    pub fn save_reports(
        &self,
        samplers: &mut [MetricSampler],
        deviations: &Deviations,
        profile: &dyn ProfileResults,
    ) -> io::Result<PathBuf> {
        fs::create_dir_all(&self.results_dir)?;
        let directory = tempfile::Builder::new()
            .prefix("minecraft-profiling")
            .tempdir()?;
        self.save_reports_in(directory.path(), samplers, deviations, profile)?;
        Ok(directory.keep())
    }

    pub fn save_reports_in(
        &self,
        directory: &Path,
        samplers: &mut [MetricSampler],
        deviations: &Deviations,
        profile: &dyn ProfileResults,
    ) -> io::Result<()> {
        let mut components = Path::new(&self.root_folder_name).components();
        if !matches!(components.next(), Some(Component::Normal(_))) || components.next().is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid report folder name",
            ));
        }
        if samplers.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Expected at least one sampler to persist",
            ));
        }

        let root = directory.join(&self.root_folder_name);
        let metrics = root.join(METRICS_DIR_NAME);
        fs::create_dir_all(&metrics)?;
        let mut by_category = BTreeMap::<MetricCategory, Vec<&mut MetricSampler>>::new();
        for sampler in samplers {
            by_category
                .entry(sampler.id().category)
                .or_default()
                .push(sampler);
        }
        for (category, samplers) in by_category {
            let path = metrics.join(format!("{}.csv", sanitize(category.description())));
            save_category(&path, samplers)?;
        }

        for (sampler, deviations) in deviations {
            let folder = root.join(DEVIATIONS_DIR_NAME).join(sanitize(&sampler.name));
            for deviation in deviations {
                let filename = format!(
                    "{}@{}.txt",
                    deviation.tick,
                    deviation_date(deviation.timestamp)
                );
                write_profile(&*deviation.profiler_result_at_tick, &folder.join(filename))?;
            }
        }
        write_profile(profile, &root.join(PROFILING_RESULT_FILENAME))
    }

    /// Archives paths relative to the supplied report directory.
    pub fn archive_zip(directory: &Path, destination: &Path) -> io::Result<()> {
        let mut paths = Vec::new();
        collect_files(directory, directory, &mut paths)?;
        let parent = destination
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        fs::create_dir_all(parent)?;
        let mut zip = tempfile::NamedTempFile::new_in(parent)?;
        write_zip(zip.as_file_mut(), directory, paths)?;
        zip.persist_noclobber(destination)
            .map_err(|error| error.error)?;
        Ok(())
    }
}

fn write_profile(profile: &dyn ProfileResults, path: &Path) -> io::Result<()> {
    if profile.is_empty() {
        Ok(())
    } else {
        profile.write_report(path)
    }
}

fn save_category(path: &Path, mut samplers: Vec<&mut MetricSampler>) -> io::Result<()> {
    samplers.sort_by(|a, b| a.id().name.cmp(&b.id().name));
    let mut writer = BufWriter::new(File::create(path)?);
    writer.write_all(b"@tick")?;
    for sampler in &samplers {
        write!(writer, ",{}", csv(&sampler.id().name))?;
    }
    writer.write_all(b"\r\n")?;

    let results: Vec<_> = samplers
        .iter_mut()
        .map(|sampler| sampler.result())
        .collect();
    let mut populated = results.iter().filter(|result| !result.is_empty());
    if let Some(first) = populated.next() {
        let (start, end) = populated.fold(
            (first.first_tick, first.last_tick),
            |(start, end), result| (start.min(result.first_tick), end.max(result.last_tick)),
        );
        for tick in start..=end {
            write!(writer, "{tick}")?;
            for result in &results {
                let value = result.value_at_tick(tick);
                let token = super::super::jfr::serialize::float_token(
                    value,
                    value.to_string(),
                    format!("{value:e}"),
                );
                write!(writer, ",{token}")?;
            }
            writer.write_all(b"\r\n")?;
        }
    }
    writer.flush()
}

fn csv(value: &str) -> String {
    if value.contains([',', '"', '\r', '\n']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_owned()
    }
}

fn sanitize(value: &str) -> String {
    let normalized: String = value
        .to_lowercase()
        .encode_utf16()
        .map(|c| match c {
            45..=57 | 95 | 97..=122 => char::from_u32(c.into()).unwrap(),
            _ => '_',
        })
        .collect();
    normalized
        .split('/')
        .map(|segment| match segment {
            "" | "." | ".." => "_",
            other => other,
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn collect_files(root: &Path, directory: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let path = entry.path();
        if kind.is_dir() {
            collect_files(root, &path, files)?;
        } else if kind.is_file() {
            files.push(path.strip_prefix(root).unwrap().to_owned());
        } else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "archive entries must be regular files or directories",
            ));
        }
    }
    Ok(())
}

struct ZipEntry {
    name: String,
    crc: u32,
    uncompressed: u32,
    compressed: u32,
    offset: u32,
}

impl ZipEntry {
    fn header(&self, writer: &mut File, central: bool) -> io::Result<()> {
        u32le(writer, if central { 0x0201_4b50 } else { 0x0403_4b50 })?;
        if central {
            u16le(writer, 20)?;
        }
        u16le(writer, 20)?;
        u16le(writer, 1 << 11)?;
        u16le(writer, 8)?;
        u16le(writer, 0)?;
        u16le(writer, 33)?;
        u32le(writer, self.crc)?;
        u32le(writer, self.compressed)?;
        u32le(writer, self.uncompressed)?;
        u16le(writer, zip_limit(self.name.len())?)?;
        u16le(writer, 0)?;
        if central {
            u16le(writer, 0)?;
            u16le(writer, 0)?;
            u16le(writer, 0)?;
            u32le(writer, 0)?;
            u32le(writer, self.offset)?;
        }
        writer.write_all(self.name.as_bytes())
    }
}

fn write_zip(writer: &mut File, directory: &Path, mut paths: Vec<PathBuf>) -> io::Result<()> {
    paths.sort();
    let mut entries = Vec::with_capacity(paths.len());
    let count = zip_limit(paths.len())?;
    for path in paths {
        let name = path
            .components()
            .map(|component| {
                component
                    .as_os_str()
                    .to_str()
                    .filter(|part| !part.contains(['\\', '\0']))
                    .ok_or_else(|| {
                        io::Error::new(io::ErrorKind::InvalidInput, "invalid ZIP entry name")
                    })
            })
            .collect::<io::Result<Vec<_>>>()?
            .join("/");
        let mut source = CrcReader::new(File::open(directory.join(path))?);
        let offset = writer.stream_position()?;
        let mut entry = ZipEntry {
            name,
            crc: 0,
            uncompressed: 0,
            compressed: 0,
            offset: zip_limit(offset)?,
        };
        entry.header(writer, false)?;
        let data_start = writer.stream_position()?;
        let mut encoder = DeflateEncoder::new(&mut *writer, Compression::default());
        let uncompressed = io::copy(&mut source, &mut encoder)?;
        encoder.finish()?;
        let end = writer.stream_position()?;

        entry.crc = source.crc().sum();
        entry.uncompressed = zip_limit(uncompressed)?;
        entry.compressed = zip_limit(end - data_start)?;
        writer.seek(SeekFrom::Start(offset))?;
        entry.header(writer, false)?;
        writer.seek(SeekFrom::Start(end))?;
        entries.push(entry);
    }
    let central_start = writer.stream_position()?;
    for entry in entries {
        entry.header(writer, true)?;
    }
    let central_size = writer.stream_position()? - central_start;
    u32le(writer, 0x0605_4b50)?;
    u16le(writer, 0)?;
    u16le(writer, 0)?;
    u16le(writer, count)?;
    u16le(writer, count)?;
    u32le(writer, zip_limit(central_size)?)?;
    u32le(writer, zip_limit(central_start)?)?;
    u16le(writer, 0)?;
    writer.flush()
}

fn zip_limit<T: TryFrom<U>, U>(value: U) -> io::Result<T> {
    T::try_from(value)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "report exceeds ZIP32 limits"))
}

fn u16le(writer: &mut File, value: u16) -> io::Result<()> {
    writer.write_all(&value.to_le_bytes())
}
fn u32le(writer: &mut File, value: u32) -> io::Result<()> {
    writer.write_all(&value.to_le_bytes())
}
