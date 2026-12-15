use super::vfs::{FileMove, FileSystemCapabilities};
use std::ffi::OsString;
use std::{fmt, io};

#[derive(Debug)]
pub enum FileFixException {
    Aborted {
        cause: io::Error,
        not_reverted_moves: Vec<FileMove>,
        capabilities: Option<FileSystemCapabilities>,
    },
    AtomicMoveNotSupported(FileSystemCapabilities),
    Canceled,
    FailedCleanup {
        cause: io::Error,
        new_world_folder_name: OsString,
        capabilities: FileSystemCapabilities,
    },
}

impl FileFixException {
    pub(crate) fn abort(cause: io::Error) -> Self {
        Self::Aborted {
            cause,
            not_reverted_moves: Vec::new(),
            capabilities: None,
        }
    }

    pub fn capabilities(&self) -> Option<FileSystemCapabilities> {
        match self {
            Self::Aborted { capabilities, .. } => *capabilities,
            Self::AtomicMoveNotSupported(capabilities)
            | Self::FailedCleanup { capabilities, .. } => Some(*capabilities),
            Self::Canceled => None,
        }
    }
}

impl fmt::Display for FileFixException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Aborted {
                cause,
                not_reverted_moves,
                ..
            } => {
                write!(f, "world upgrade aborted: {cause}")?;
                for movement in not_reverted_moves {
                    write!(
                        f,
                        "\nfailed to revert {} -> {}",
                        movement.from.display(),
                        movement.to.display()
                    )?;
                }
            }
            Self::AtomicMoveNotSupported(_) => {
                f.write_str("world upgrade requires atomic moves")?
            }
            Self::Canceled => f.write_str("world upgrade canceled")?,
            Self::FailedCleanup {
                cause,
                new_world_folder_name,
                ..
            } => {
                write!(
                    f,
                    "world upgrade cleanup failed: {cause} (upgraded world at {})",
                    new_world_folder_name.to_string_lossy()
                )?;
            }
        }
        if let Some(c) = self.capabilities() {
            write!(
                f,
                " (atomic move: {}, hard links: {})",
                c.atomic_move, c.hard_links
            )?;
        }
        Ok(())
    }
}

impl std::error::Error for FileFixException {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Aborted { cause, .. } | Self::FailedCleanup { cause, .. } => Some(cause),
            _ => None,
        }
    }
}

/// Rust equivalents of the provider's checked filesystem exceptions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CowFsError {
    Creation,
    DirectoryNotEmpty,
    AlreadyExists,
    FileSystem,
    IllegalArgument,
    NoSuchFile,
    NotDirectory,
    Symlink,
}

impl CowFsError {
    pub(crate) fn at(self, path: &std::path::Path) -> io::Error {
        let kind = match self {
            Self::Creation => io::ErrorKind::PermissionDenied,
            Self::DirectoryNotEmpty => io::ErrorKind::DirectoryNotEmpty,
            Self::AlreadyExists => io::ErrorKind::AlreadyExists,
            Self::FileSystem => io::ErrorKind::Other,
            Self::IllegalArgument => io::ErrorKind::InvalidInput,
            Self::NoSuchFile => io::ErrorKind::NotFound,
            Self::NotDirectory => io::ErrorKind::NotADirectory,
            Self::Symlink => io::ErrorKind::Unsupported,
        };
        io::Error::new(kind, format!("{self:?}: {}", path.display()))
    }
}

impl From<io::Error> for FileFixException {
    fn from(cause: io::Error) -> Self {
        Self::abort(cause)
    }
}
