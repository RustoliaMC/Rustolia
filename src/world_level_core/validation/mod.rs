//! Directory validation using the stored target of each symbolic link.

mod pattern;

use pattern::Pattern;
use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::io::{self, BufRead};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ForbiddenSymlinkInfo {
    pub link: PathBuf,
    pub target: PathBuf,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContentValidationException {
    pub directory: PathBuf,
    pub entries: Vec<ForbiddenSymlinkInfo>,
}

impl fmt::Display for ContentValidationException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Failed to validate '{}'. Found forbidden symlinks: ",
            self.directory.display()
        )?;
        for (i, entry) in self.entries.iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{}->{}", entry.link.display(), entry.target.display())?;
        }
        Ok(())
    }
}

impl std::error::Error for ContentValidationException {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PathRule {
    Prefix(String),
    Glob(String),
    Regex(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AllowListError {
    pub definition: String,
}

impl fmt::Display for AllowListError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "invalid path allow-list definition {:?}",
            self.definition
        )
    }
}

impl std::error::Error for AllowListError {}

impl PathRule {
    pub fn parse(definition: &str) -> Result<Option<Self>, AllowListError> {
        if definition.trim().is_empty() || definition.starts_with('#') {
            return Ok(None);
        }
        let rule = if let Some(inner) = definition.strip_prefix('[') {
            let (kind, value) = inner.split_once(']').ok_or_else(|| AllowListError {
                definition: definition.into(),
            })?;
            match kind {
                "prefix" => Self::Prefix(value.into()),
                "glob" => Self::Glob(value.into()),
                "regex" => Self::Regex(value.into()),
                _ => {
                    return Err(AllowListError {
                        definition: definition.into(),
                    });
                }
            }
        } else {
            Self::Prefix(definition.into())
        };
        Ok(Some(rule))
    }
}

#[derive(Clone, Debug)]
enum Matcher {
    Prefix(String),
    Pattern(Pattern),
}

#[derive(Clone, Debug, Default)]
pub struct PathAllowList {
    matchers: Vec<Matcher>,
    invalid_pattern: Option<AllowListError>,
}

impl PathAllowList {
    /// An invalid filesystem pattern disables the whole allow-list.
    pub fn new(rules: impl IntoIterator<Item = PathRule>) -> Self {
        let mut matchers = Vec::new();
        for rule in rules {
            let (compiled, text) = match rule {
                PathRule::Prefix(value) => {
                    matchers.push(Matcher::Prefix(value));
                    continue;
                }
                PathRule::Glob(value) => (Pattern::glob(&value), format!("glob:{value}")),
                PathRule::Regex(value) => (Pattern::regex(&value), format!("regex:{value}")),
            };
            let Some(pattern) = compiled else {
                return Self {
                    matchers: vec![],
                    invalid_pattern: Some(AllowListError { definition: text }),
                };
            };
            matchers.push(Matcher::Pattern(pattern));
        }
        Self {
            matchers,
            invalid_pattern: None,
        }
    }

    pub fn read_plain(reader: impl BufRead) -> io::Result<Self> {
        let mut rules = Vec::new();
        for line in reader.lines() {
            match PathRule::parse(&line?)
                .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?
            {
                Some(rule) => rules.push(rule),
                None => continue,
            }
        }
        Ok(Self::new(rules))
    }

    pub fn invalid_pattern(&self) -> Option<&AllowListError> {
        self.invalid_pattern.as_ref()
    }

    pub fn matches(&self, path: &Path) -> bool {
        self.matchers.iter().any(|matcher| match matcher {
            Matcher::Prefix(prefix) => path
                .as_os_str()
                .as_encoded_bytes()
                .starts_with(prefix.as_bytes()),
            Matcher::Pattern(pattern) => path.to_str().is_some_and(|text| pattern.matches(text)),
        })
    }
}

pub trait SymlinkTargetMatcher {
    fn allows(&self, target: &Path) -> bool;
}

impl SymlinkTargetMatcher for PathAllowList {
    fn allows(&self, target: &Path) -> bool {
        self.matches(target)
    }
}

impl<F: Fn(&Path) -> bool> SymlinkTargetMatcher for F {
    fn allows(&self, target: &Path) -> bool {
        self(target)
    }
}

pub struct DirectoryValidator<M = PathAllowList> {
    allow: M,
}

impl<M: SymlinkTargetMatcher> DirectoryValidator<M> {
    pub const fn new(allow: M) -> Self {
        Self { allow }
    }

    pub fn validate_symlink(&self, path: &Path) -> io::Result<Vec<ForbiddenSymlinkInfo>> {
        let mut issues = Vec::new();
        self.collect_symlink(path, path, &mut issues)?;
        Ok(issues)
    }

    fn collect_symlink(
        &self,
        path: &Path,
        display_path: &Path,
        issues: &mut Vec<ForbiddenSymlinkInfo>,
    ) -> io::Result<()> {
        let target = fs::read_link(path)?;
        if !self.allow.allows(&target) {
            issues.push(ForbiddenSymlinkInfo {
                link: display_path.into(),
                target,
            });
        }
        Ok(())
    }

    pub fn validate_directory(
        &self,
        directory: &Path,
        allow_top_symlink: bool,
    ) -> io::Result<Vec<ForbiddenSymlinkInfo>> {
        let kind = match fs::symlink_metadata(directory) {
            Ok(metadata) => metadata.file_type(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
            Err(error) => return Err(error),
        };
        if kind.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotADirectory,
                format!("Path {} is not a directory", directory.display()),
            ));
        }
        let mut issues = Vec::new();
        if kind.is_symlink() {
            if allow_top_symlink {
                // Canvas passes the stored target to its walk verbatim.
                self.validate_known_directory(&fs::read_link(directory)?, &mut issues)?;
            } else {
                self.collect_symlink(directory, directory, &mut issues)?;
            }
        } else {
            self.validate_known_directory(directory, &mut issues)?;
        }
        Ok(issues)
    }

    pub fn validate_known_directory(
        &self,
        path: &Path,
        issues: &mut Vec<ForbiddenSymlinkInfo>,
    ) -> io::Result<()> {
        let metadata = fs::symlink_metadata(path)?;
        if metadata.is_symlink() {
            return self.collect_symlink(path, path, issues);
        }
        if !metadata.is_dir() {
            return Ok(());
        }

        let root = DirectoryFrame::open(path, path.to_owned())?;
        let mut ancestors = HashSet::from([root.identity.clone()]);
        let mut stack = vec![root];
        while let Some(frame) = stack.last_mut() {
            let Some(entry) = frame.entries.next() else {
                ancestors.remove(&frame.identity);
                stack.pop();
                continue;
            };
            let entry = entry?;
            let path = entry.path();
            let display = frame.display.join(entry.file_name());
            let kind = fs::symlink_metadata(&path)?.file_type();
            if kind.is_symlink() {
                self.collect_symlink(&path, &display, issues)?;
            } else if kind.is_dir() {
                let child = DirectoryFrame::open(&path, display)?;
                if !ancestors.insert(child.identity.clone()) {
                    return Err(io::Error::other(format!(
                        "directory cycle at {}",
                        child.display.display()
                    )));
                }
                stack.push(child);
            }
        }
        Ok(())
    }
}

#[cfg(unix)]
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct DirectoryIdentity(u64, u64);
#[cfg(not(unix))]
type DirectoryIdentity = PathBuf;

struct DirectoryFrame {
    entries: fs::ReadDir,
    display: PathBuf,
    identity: DirectoryIdentity,
    #[cfg(target_os = "linux")]
    _handle: fs::File,
}

impl DirectoryFrame {
    #[cfg(target_os = "linux")]
    fn open(path: &Path, display: PathBuf) -> io::Result<Self> {
        use nix::fcntl::{OFlag, open};
        use nix::sys::stat::Mode;
        use std::os::fd::AsRawFd;
        use std::os::unix::fs::MetadataExt;

        // Open the final component without following a symlink. Descendant
        // lookups through the open directory stay attached if it is renamed.
        let flags = OFlag::O_DIRECTORY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC;
        let handle = fs::File::from(open(path, flags, Mode::empty()).map_err(io::Error::from)?);
        let metadata = handle.metadata()?;
        let entries = fs::read_dir(format!("/proc/self/fd/{}", handle.as_raw_fd()))?;
        Ok(Self {
            entries,
            display,
            identity: DirectoryIdentity(metadata.dev(), metadata.ino()),
            _handle: handle,
        })
    }

    #[cfg(not(target_os = "linux"))]
    fn open(path: &Path, display: PathBuf) -> io::Result<Self> {
        let metadata = fs::symlink_metadata(path)?;
        if !metadata.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotADirectory,
                display.display().to_string(),
            ));
        }
        #[cfg(unix)]
        let identity = {
            use std::os::unix::fs::MetadataExt;
            DirectoryIdentity(metadata.dev(), metadata.ino())
        };
        #[cfg(not(unix))]
        let identity = path.canonicalize()?;

        let entries = fs::read_dir(path)?;
        Ok(Self {
            entries,
            display,
            identity,
        })
    }
}
