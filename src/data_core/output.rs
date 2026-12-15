use serde_json::Value;
use std::{
    fmt, fs,
    io::{self, Write},
    path::{Component, Path, PathBuf},
    str::FromStr,
};

use super::invalid;

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Identifier {
    namespace: String,
    path: String,
}

impl Identifier {
    pub fn parse(value: &str) -> io::Result<Self> {
        let (namespace, path) = match value.split_once(':') {
            Some(("", path)) => ("minecraft", path),
            Some(parts) => parts,
            None => ("minecraft", value),
        };
        let valid = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || b"_.-".contains(&c);
        if namespace.is_empty()
            || matches!(namespace, "." | "..")
            || !namespace.bytes().all(valid)
            || !path.bytes().all(|c| c == b'/' || valid(c))
        {
            return Err(invalid(format!("invalid identifier {value:?}")));
        }
        relative(Path::new(path))?;
        Ok(Self {
            namespace: namespace.into(),
            path: path.into(),
        })
    }

    pub fn namespace(&self) -> &str {
        &self.namespace
    }
    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn with_path(&self, path: &str) -> io::Result<Self> {
        Self::parse(&format!("{}:{path}", self.namespace))
    }
}

impl FromStr for Identifier {
    type Err = io::Error;
    fn from_str(value: &str) -> io::Result<Self> {
        Self::parse(value)
    }
}

impl fmt::Display for Identifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.namespace, self.path)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Target {
    DataPack,
    ResourcePack,
    Reports,
}

impl Target {
    pub const fn directory(self) -> &'static str {
        match self {
            Self::DataPack => "data",
            Self::ResourcePack => "assets",
            Self::Reports => "reports",
        }
    }
}

#[derive(Clone, Debug)]
pub struct PackOutput(PathBuf);

impl PackOutput {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self(root.into())
    }
    pub fn root(&self) -> &Path {
        &self.0
    }
    pub fn target(&self, target: Target) -> PathBuf {
        self.0.join(target.directory())
    }

    pub fn file(&self, path: impl AsRef<Path>) -> io::Result<PathBuf> {
        let path = path.as_ref();
        relative(path)?;
        Ok(self.0.join(path))
    }

    pub fn path_provider(&self, target: Target, kind: &str) -> io::Result<PathProvider> {
        relative(Path::new(kind))?;
        Ok(PathProvider {
            root: self.target(target),
            kind: kind.into(),
        })
    }

    pub fn registry_elements(&self, registry: &Identifier) -> io::Result<PathProvider> {
        self.path_provider(Target::DataPack, registry.path())
    }

    pub fn registry_tags(&self, registry: &Identifier) -> io::Result<PathProvider> {
        self.path_provider(Target::DataPack, &format!("tags/{}", registry.path()))
    }

    pub fn registry_components(&self, registry: &Identifier) -> io::Result<PathProvider> {
        self.path_provider(Target::Reports, &format!("components/{}", registry.path()))
    }
}

#[derive(Clone, Debug)]
pub struct PathProvider {
    root: PathBuf,
    kind: PathBuf,
}

impl PathProvider {
    pub fn file(&self, id: &Identifier, extension: &str) -> io::Result<PathBuf> {
        if extension.is_empty()
            || !extension
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
        {
            return Err(invalid("invalid output extension"));
        }
        Ok(self
            .root
            .join(id.namespace())
            .join(&self.kind)
            .join(format!("{}.{extension}", id.path())))
    }

    pub fn json(&self, id: &Identifier) -> PathBuf {
        self.root
            .join(id.namespace())
            .join(&self.kind)
            .join(format!("{}.json", id.path()))
    }
}

pub(crate) fn relative(path: &Path) -> io::Result<&str> {
    let text = path
        .to_str()
        .ok_or_else(|| invalid("output path must be UTF-8"))?;
    if text.contains(['\\', ':', '\n', '\r', '\0'])
        || text.split('/').any(|part| matches!(part, "" | "." | ".."))
        || path
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(invalid(format!("invalid relative output path {path:?}")));
    }
    Ok(text)
}

pub(crate) fn checked_path(root: &Path, path: &Path, create: bool) -> io::Result<PathBuf> {
    relative(path)?;
    let mut current = root.to_owned();
    let mut parts = path.components().peekable();
    while let Some(part) = parts.next() {
        current.push(part);
        let directory = parts.peek().is_some();
        match fs::symlink_metadata(&current) {
            Ok(meta)
                if if directory {
                    meta.is_dir()
                } else {
                    meta.is_file()
                } => {}
            Ok(_) => {
                return Err(invalid(format!(
                    "unexpected output file type at {}",
                    current.display()
                )));
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                if directory && create {
                    match fs::create_dir(&current) {
                        Ok(()) => {}
                        Err(err)
                            if err.kind() == io::ErrorKind::AlreadyExists
                                && fs::symlink_metadata(&current)?.is_dir() => {}
                        Err(err) => return Err(err),
                    }
                }
            }
            Err(err) => return Err(err),
        }
    }
    Ok(current)
}

pub(crate) fn atomic_write(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut temp = tempfile::NamedTempFile::new_in(
        path.parent()
            .ok_or_else(|| invalid("missing output directory"))?,
    )?;
    temp.write_all(data)?;
    temp.persist(path)?;
    Ok(())
}

pub trait CachedOutput {
    /// Write a file produced by a pack path provider. Returns whether it was written.
    fn write_if_needed(&mut self, path: &Path, bytes: &[u8]) -> io::Result<bool>;
}

pub trait DataProvider {
    fn name(&self) -> &str;
    fn run(&self, output: &PackOutput, cache: &mut dyn CachedOutput) -> io::Result<()>;
}

pub fn save_json(cache: &mut dyn CachedOutput, path: &Path, value: &Value) -> io::Result<()> {
    cache.write_if_needed(path, &stable_json(value)?)?;
    Ok(())
}

pub fn save_all<'a>(
    cache: &mut dyn CachedOutput,
    paths: &PathProvider,
    entries: impl IntoIterator<Item = (&'a Identifier, &'a Value)>,
) -> io::Result<()> {
    for (id, value) in entries {
        save_json(cache, &paths.json(id), value)?;
    }
    Ok(())
}

/// Canvas DataProvider JSON uses two-space indents, with type and parent first.
pub fn stable_json(value: &Value) -> io::Result<Vec<u8>> {
    fn order(value: &Value) -> Value {
        match value {
            Value::Object(fields) => {
                let mut fields: Vec<_> = fields
                    .iter()
                    .filter(|(_, value)| !value.is_null())
                    .collect();
                let rank = |key: &str| match key {
                    "type" => 0,
                    "parent" => 1,
                    _ => 2,
                };
                fields.sort_by(|(a, _), (b, _)| {
                    rank(a)
                        .cmp(&rank(b))
                        .then_with(|| a.encode_utf16().cmp(b.encode_utf16()))
                });
                Value::Object(
                    fields
                        .into_iter()
                        .map(|(key, value)| (key.clone(), order(value)))
                        .collect(),
                )
            }
            Value::Array(values) => Value::Array(values.iter().map(order).collect()),
            scalar => scalar.clone(),
        }
    }
    let json = serde_json::to_string_pretty(&order(value))?;
    Ok(json
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
        .into_bytes())
}
