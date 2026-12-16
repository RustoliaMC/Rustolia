use super::vfs::{FileMove, FileSystemCapabilities};
use crate::world_misc_core::crash::{CrashCause, CrashReport, SystemReport};
use std::borrow::Cow;
use std::collections::HashSet;
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::sync::OnceLock;
use std::{fmt, io};

type BoxedError = Box<dyn Error + Send + Sync>;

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
    Base {
        cause: Option<io::Error>,
        capabilities: Option<FileSystemCapabilities>,
    },
    WithSuppressed(Box<FileFixWithSuppressed>),
}

#[derive(Debug)]
pub struct FileFixWithSuppressed {
    exception: FileFixException,
    suppressed: Vec<BoxedError>,
}

impl FileFixException {
    pub fn new(cause: Option<io::Error>, capabilities: Option<FileSystemCapabilities>) -> Self {
        Self::Base {
            cause,
            capabilities,
        }
    }

    pub(crate) fn abort(cause: io::Error) -> Self {
        Self::Aborted {
            cause,
            not_reverted_moves: Vec::new(),
            capabilities: None,
        }
    }

    fn exception(&self) -> &Self {
        match self {
            Self::WithSuppressed(details) => &details.exception,
            exception => exception,
        }
    }

    pub fn capabilities(&self) -> Option<FileSystemCapabilities> {
        match self.exception() {
            Self::Aborted { capabilities, .. } | Self::Base { capabilities, .. } => *capabilities,
            Self::AtomicMoveNotSupported(capabilities)
            | Self::FailedCleanup { capabilities, .. } => Some(*capabilities),
            _ => None,
        }
    }

    pub fn not_reverted_moves(&self) -> &[FileMove] {
        match self.exception() {
            Self::Aborted {
                not_reverted_moves, ..
            } => not_reverted_moves,
            _ => &[],
        }
    }

    pub fn new_world_folder_name(&self) -> Option<&OsStr> {
        match self.exception() {
            Self::FailedCleanup {
                new_world_folder_name,
                ..
            } => Some(new_world_folder_name.as_os_str()),
            _ => None,
        }
    }

    pub fn with_suppressed(mut self, error: impl Into<BoxedError>) -> Self {
        let error = error.into();
        if let Self::WithSuppressed(details) = &mut self {
            details.suppressed.push(error);
            self
        } else {
            Self::WithSuppressed(Box::new(FileFixWithSuppressed {
                exception: self,
                suppressed: vec![error],
            }))
        }
    }

    pub fn suppressed(&self) -> &[BoxedError] {
        match self {
            Self::WithSuppressed(details) => &details.suppressed,
            _ => &[],
        }
    }

    pub fn java_class_name(&self) -> &'static str {
        macro_rules! class_name {
            ($class:literal) => {
                concat!("net.minecraft.util.filefix.", $class)
            };
        }
        match self.exception() {
            Self::Aborted { .. } => class_name!("AbortedFileFixException"),
            Self::AtomicMoveNotSupported(_) => {
                class_name!("AtomicMoveNotSupportedFileFixException")
            }
            Self::Canceled => class_name!("CanceledFileFixException"),
            Self::FailedCleanup { .. } => class_name!("FailedCleanupFileFixException"),
            _ => class_name!("FileFixException"),
        }
    }

    /// The detail message inherited from Java's cause-only constructor.
    /// Untyped Rust I/O causes use the Java IOException class name.
    pub fn message(&self) -> Option<String> {
        self.source().map(|cause| {
            let (class, message) = java_error_details(cause);
            match message {
                Some(message) => format!("{class}: {message}"),
                None => class.to_owned(),
            }
        })
    }

    pub const fn title(&self) -> &'static str {
        "Upgrading world failed with errors"
    }

    /// Builds the report snapshot. The original cause and suppressed errors
    /// are available through the reported exception.
    pub fn create_crash_report(&self) -> CrashReport {
        let mut exception =
            CrashCause::capture(self.java_class_name(), self.message().unwrap_or_default());
        let mut visited = HashSet::new();
        let chain: Vec<_> = std::iter::successors(self.source(), |&error| error.source())
            .take_while(|&error| visited.insert(std::ptr::from_ref(error).cast::<()>()))
            .map(|error| {
                let (class, message) = java_error_details(error);
                CrashCause {
                    kind: class.to_owned(),
                    message: message.unwrap_or_default(),
                    stack: Vec::new(),
                    cause: None,
                }
            })
            .collect();
        exception.cause = chain.into_iter().rev().fold(None, |cause, mut error| {
            error.cause = cause;
            Some(Box::new(error))
        });
        let mut report = CrashReport::new(self.title(), exception, SystemReport::default());
        let capabilities = report.add_category("File system capabilities");
        let capability = |enabled: Option<bool>| match enabled {
            Some(true) => "true",
            Some(false) => "false",
            None => "null",
        };
        let fs = self.capabilities();
        capabilities.set_detail(
            "Hard Links",
            Some(capability(fs.map(|c| c.hard_links)).into()),
        );
        capabilities.set_detail(
            "Atomic Move",
            Some(capability(fs.map(|c| c.atomic_move)).into()),
        );

        match self.exception() {
            Self::Aborted { .. } => {
                let reverts = report.add_category("Moves that failed to revert");
                for (index, movement) in self.not_reverted_moves().iter().enumerate() {
                    reverts.set_detail(
                        index.to_string(),
                        Some(format!(
                            "{} -> {}",
                            movement.from.display(),
                            movement.to.display()
                        )),
                    );
                }
            }
            Self::FailedCleanup {
                new_world_folder_name,
                ..
            } => {
                report.add_category("World upgrade").set_detail(
                    "New Name",
                    Some(new_world_folder_name.to_string_lossy().into_owned()),
                );
            }
            _ => {}
        }
        report
    }

    pub fn make_reported_exception(self) -> ReportedFileFixException {
        ReportedFileFixException {
            report: Box::new(self.create_crash_report()),
            exception: self,
        }
    }
}

impl fmt::Display for FileFixException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message().as_deref().unwrap_or_default())
    }
}

impl Error for FileFixException {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self.exception() {
            Self::Aborted { cause, .. } | Self::FailedCleanup { cause, .. } => Some(cause),
            Self::Base { cause, .. } => cause.as_ref().map(|cause| cause as &dyn Error),
            _ => None,
        }
    }
}

impl From<io::Error> for FileFixException {
    fn from(cause: io::Error) -> Self {
        Self::abort(cause)
    }
}

#[derive(Debug)]
pub struct ReportedFileFixException {
    report: Box<CrashReport>,
    exception: FileFixException,
}

impl ReportedFileFixException {
    pub fn report(&self) -> &CrashReport {
        &self.report
    }
}

impl fmt::Display for ReportedFileFixException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.report.title)
    }
}

impl Error for ReportedFileFixException {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.exception)
    }
}

/// Rust equivalents of the provider's filesystem exception classes.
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
    pub const fn io_kind(self) -> io::ErrorKind {
        match self {
            Self::Creation => io::ErrorKind::PermissionDenied,
            Self::DirectoryNotEmpty => io::ErrorKind::DirectoryNotEmpty,
            Self::AlreadyExists => io::ErrorKind::AlreadyExists,
            Self::FileSystem => io::ErrorKind::Other,
            Self::IllegalArgument => io::ErrorKind::InvalidInput,
            Self::NoSuchFile => io::ErrorKind::NotFound,
            Self::NotDirectory => io::ErrorKind::NotADirectory,
            Self::Symlink => io::ErrorKind::Unsupported,
        }
    }

    pub const fn java_class_name(self) -> &'static str {
        macro_rules! class_name {
            ($class:literal) => {
                concat!(
                    "net.minecraft.util.filefix.virtualfilesystem.exception.",
                    $class
                )
            };
        }
        match self {
            Self::Creation => class_name!("CowFSCreationException"),
            Self::DirectoryNotEmpty => class_name!("CowFSDirectoryNotEmptyException"),
            Self::AlreadyExists => class_name!("CowFSFileAlreadyExistsException"),
            Self::FileSystem => class_name!("CowFSFileSystemException"),
            Self::IllegalArgument => class_name!("CowFSIllegalArgumentException"),
            Self::NoSuchFile => class_name!("CowFSNoSuchFileException"),
            Self::NotDirectory => class_name!("CowFSNotDirectoryException"),
            Self::Symlink => class_name!("CowFSSymlinkException"),
        }
    }

    /// Constructs the Canvas exception from its single nullable string.
    pub fn exception(self, message: Option<OsString>) -> CowFsException {
        let (file, detail) = if self == Self::IllegalArgument {
            (None, message)
        } else {
            (message, None)
        };
        CowFsException {
            class: self,
            file,
            other_file: None,
            detail,
            cause: OnceLock::new(),
            suppressed: Vec::new(),
        }
    }

    pub(crate) fn at(self, path: &Path) -> io::Error {
        let prefix = match self {
            Self::Creation => {
                "Cannot build copy-on-write file system, missing write access for file: "
            }
            Self::Symlink => "Cannot build copy-on-write file system when symlink is present: ",
            _ => "",
        };
        let mut message = OsString::from(prefix);
        message.push(path.as_os_str());
        if self == Self::NotDirectory {
            message.push(" was a file, expected directory");
        }
        self.exception(Some(message)).into()
    }
}

#[derive(Debug)]
pub struct CowFsException {
    class: CowFsError,
    file: Option<OsString>,
    other_file: Option<OsString>,
    detail: Option<OsString>,
    cause: OnceLock<Option<BoxedError>>,
    suppressed: Vec<BoxedError>,
}

impl CowFsException {
    /// Constructs a filesystem error with the fields supported by Java's
    /// three-argument FileSystemException constructor.
    pub fn with_paths(
        file: Option<OsString>,
        other_file: Option<OsString>,
        reason: Option<OsString>,
    ) -> Self {
        Self {
            class: CowFsError::FileSystem,
            file,
            other_file,
            detail: reason,
            cause: OnceLock::new(),
            suppressed: Vec::new(),
        }
    }

    pub const fn class(&self) -> CowFsError {
        self.class
    }

    pub fn file(&self) -> Option<&OsStr> {
        self.file.as_deref()
    }

    pub fn other_file(&self) -> Option<&OsStr> {
        self.other_file.as_deref()
    }

    pub fn reason(&self) -> Option<&OsStr> {
        if self.class == CowFsError::IllegalArgument {
            None
        } else {
            self.detail.as_deref()
        }
    }

    /// Initializes the cause once. An explicit null cause counts as initialization.
    pub fn init_cause(&mut self, cause: Option<BoxedError>) -> Result<(), Option<BoxedError>> {
        self.cause.set(cause)
    }

    pub fn add_suppressed(&mut self, error: impl Into<BoxedError>) {
        self.suppressed.push(error.into());
    }

    pub fn suppressed(&self) -> &[BoxedError] {
        &self.suppressed
    }

    pub fn message(&self) -> Option<Cow<'_, str>> {
        let file = self.file();
        let other = self.other_file();
        let detail = self.detail.as_deref();
        if file.is_none() && other.is_none() {
            return detail.map(OsStr::to_string_lossy);
        }
        if other.is_none() && detail.is_none() {
            return file.map(OsStr::to_string_lossy);
        }
        let mut message = file.map_or_else(String::new, |file| file.to_string_lossy().into_owned());
        if let Some(other) = other {
            message.push_str(" -> ");
            message.push_str(&other.to_string_lossy());
        }
        if let Some(detail) = detail {
            message.push_str(": ");
            message.push_str(&detail.to_string_lossy());
        }
        Some(Cow::Owned(message))
    }
}

impl fmt::Display for CowFsException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message().as_deref().unwrap_or_default())
    }
}

impl Error for CowFsException {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.cause
            .get()
            .and_then(Option::as_deref)
            .map(|cause| cause as &dyn Error)
    }
}

impl From<CowFsException> for io::Error {
    fn from(error: CowFsException) -> Self {
        Self::new(error.class().io_kind(), error)
    }
}

fn java_error_details<'a>(error: &'a (dyn Error + 'static)) -> (&'a str, Option<String>) {
    let io_error = error.downcast_ref::<io::Error>();
    let wrapped = io_error
        .and_then(io::Error::get_ref)
        .map(|error| error as &(dyn Error + 'static));
    let payload = wrapped.unwrap_or(error);
    if let Some(cow) = payload.downcast_ref::<CowFsException>() {
        (
            cow.class().java_class_name(),
            cow.message().map(Cow::into_owned),
        )
    } else if let Some(file_fix) = payload.downcast_ref::<FileFixException>() {
        (file_fix.java_class_name(), file_fix.message())
    } else if let Some(cause) = payload.downcast_ref::<CrashCause>() {
        (
            &cause.kind,
            (!cause.message.is_empty()).then(|| cause.message.clone()),
        )
    } else if io_error.is_some() {
        ("java.io.IOException", Some(error.to_string()))
    } else {
        ("java.lang.Exception", Some(error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAPABILITIES: FileSystemCapabilities = FileSystemCapabilities {
        atomic_move: false,
        hard_links: true,
    };

    #[test]
    fn file_fix_exception_nullable_constructor_and_reported_cause() {
        let empty = FileFixException::new(None, None);
        assert_eq!(empty.message(), None);
        assert_eq!(empty.to_string(), "");
        assert!(empty.source().is_none());
        assert!(empty.suppressed().is_empty());
        let report = empty.create_crash_report();
        assert_eq!(report.title, "Upgrading world failed with errors");
        assert_eq!(
            report.exception.kind,
            "net.minecraft.util.filefix.FileFixException"
        );
        assert_eq!(report.categories.len(), 1);
        let fs = &report.categories[0];
        assert_eq!(fs.title, "File system capabilities");
        assert_eq!(
            (&*fs.entries[0].key, &*fs.entries[0].value),
            ("Hard Links", "null")
        );
        assert_eq!(
            (&*fs.entries[1].key, &*fs.entries[1].value),
            ("Atomic Move", "null")
        );

        let cause = CowFsError::NoSuchFile.exception(Some("level.dat".into()));
        let error = FileFixException::new(Some(cause.into()), Some(CAPABILITIES));
        let expected = "net.minecraft.util.filefix.virtualfilesystem.exception.CowFSNoSuchFileException: level.dat";
        assert_eq!(error.message().as_deref(), Some(expected));
        assert_eq!(error.to_string(), expected);
        assert_eq!(error.capabilities(), Some(CAPABILITIES));
        let reported = error.make_reported_exception();
        assert_eq!(reported.to_string(), "Upgrading world failed with errors");
        assert_eq!(reported.report().exception.message, expected);
        let source = reported
            .source()
            .unwrap()
            .downcast_ref::<FileFixException>()
            .unwrap();
        assert_eq!(
            source
                .source()
                .unwrap()
                .downcast_ref::<io::Error>()
                .unwrap()
                .kind(),
            io::ErrorKind::NotFound
        );
        let fs = &reported.report().categories[0];
        assert_eq!(fs.entries[0].value, "true");
        assert_eq!(fs.entries[1].value, "false");
    }

    #[test]
    fn aborted_file_fix_exception_keeps_original_cause_and_failed_moves() {
        let plain = FileFixException::from(io::Error::other("stage failed"));
        assert!(matches!(&plain, FileFixException::Aborted { .. }));
        assert!(plain.not_reverted_moves().is_empty());
        assert_eq!(plain.capabilities(), None);
        assert_eq!(
            plain.create_crash_report().categories[1].title,
            "Moves that failed to revert"
        );

        let moves = vec![
            FileMove {
                from: "old/a".into(),
                to: "new/a".into(),
            },
            FileMove {
                from: "old/b".into(),
                to: "new/b".into(),
            },
        ];
        let error = FileFixException::Aborted {
            cause: io::Error::other("stage failed"),
            not_reverted_moves: moves.clone(),
            capabilities: Some(CAPABILITIES),
        }
        .with_suppressed(io::Error::other("close failed"))
        .with_suppressed(io::Error::other("journal removal failed"));
        assert_eq!(error.to_string(), "java.io.IOException: stage failed");
        assert_eq!(error.source().unwrap().to_string(), "stage failed");
        let suppressed: Vec<_> = error.suppressed().iter().map(ToString::to_string).collect();
        assert_eq!(suppressed, ["close failed", "journal removal failed"]);
        assert_eq!(error.not_reverted_moves(), moves);
        let report = error.create_crash_report();
        assert_eq!(
            report.exception.kind,
            "net.minecraft.util.filefix.AbortedFileFixException"
        );
        let reverts = &report.categories[1];
        assert_eq!(reverts.title, "Moves that failed to revert");
        assert_eq!(
            (&*reverts.entries[0].key, &*reverts.entries[0].value),
            ("0", "old/a -> new/a")
        );
        assert_eq!(
            (&*reverts.entries[1].key, &*reverts.entries[1].value),
            ("1", "old/b -> new/b")
        );
    }

    #[test]
    fn atomic_move_not_supported_file_fix_exception_has_only_capabilities() {
        let error = FileFixException::AtomicMoveNotSupported(CAPABILITIES);
        assert_eq!(
            error.java_class_name(),
            "net.minecraft.util.filefix.AtomicMoveNotSupportedFileFixException"
        );
        assert_eq!(error.message(), None);
        assert_eq!(error.to_string(), "");
        assert!(error.source().is_none());
        assert_eq!(error.capabilities(), Some(CAPABILITIES));
        let reported = error.make_reported_exception();
        assert_eq!(reported.to_string(), "Upgrading world failed with errors");
        assert_eq!(reported.report().categories.len(), 1);
    }

    #[test]
    fn canceled_file_fix_exception_has_no_message_or_cause() {
        let error = FileFixException::Canceled;
        assert_eq!(
            error.java_class_name(),
            "net.minecraft.util.filefix.CanceledFileFixException"
        );
        assert_eq!(error.message(), None);
        assert_eq!(error.to_string(), "");
        assert!(error.source().is_none());
        assert_eq!(error.capabilities(), None);
        assert_eq!(error.create_crash_report().categories.len(), 1);
        assert_eq!(
            error.make_reported_exception().to_string(),
            "Upgrading world failed with errors"
        );
    }

    #[test]
    fn failed_cleanup_file_fix_exception_keeps_folder_cause_and_suppression() {
        let mut cause = CowFsError::NoSuchFile.exception(Some("world/level.dat".into()));
        cause
            .init_cause(Some(Box::new(io::Error::other("rename failed"))))
            .unwrap();
        cause.add_suppressed(io::Error::other("unlock failed"));
        let error = FileFixException::FailedCleanup {
            cause: cause.into(),
            new_world_folder_name: "world upgraded".into(),
            capabilities: CAPABILITIES,
        }
        .with_suppressed(io::Error::other("close failed"));
        let expected = "net.minecraft.util.filefix.virtualfilesystem.exception.CowFSNoSuchFileException: world/level.dat";
        assert_eq!(error.to_string(), expected);
        assert_eq!(
            error.new_world_folder_name(),
            Some(OsStr::new("world upgraded"))
        );
        let cause = error.source().unwrap().downcast_ref::<io::Error>().unwrap();
        assert_eq!(cause.source().unwrap().to_string(), "rename failed");
        let cow = cause
            .get_ref()
            .unwrap()
            .downcast_ref::<CowFsException>()
            .unwrap();
        assert_eq!(cow.suppressed()[0].to_string(), "unlock failed");
        let reported = error.make_reported_exception();
        let source = reported
            .source()
            .unwrap()
            .downcast_ref::<FileFixException>()
            .unwrap();
        assert_eq!(source.suppressed()[0].to_string(), "close failed");
        let report = reported.report();
        assert_eq!(
            report.exception.kind,
            "net.minecraft.util.filefix.FailedCleanupFileFixException"
        );
        assert_eq!(
            report
                .exception
                .source()
                .unwrap()
                .source()
                .unwrap()
                .to_string(),
            "java.io.IOException: rename failed"
        );
        let upgrade = &report.categories[1];
        assert_eq!(upgrade.title, "World upgrade");
        assert_eq!(
            (&*upgrade.entries[0].key, &*upgrade.entries[0].value),
            ("New Name", "world upgraded")
        );
    }

    fn assert_cow_constructor(
        class: CowFsError,
        name: &str,
        kind: io::ErrorKind,
        detail: &str,
        file: Option<&OsStr>,
    ) {
        let error = class.exception(Some(detail.into()));
        assert_eq!(
            class.java_class_name(),
            format!("net.minecraft.util.filefix.virtualfilesystem.exception.{name}")
        );
        assert_eq!(error.class(), class);
        assert_eq!(error.file(), file);
        assert_eq!(error.other_file(), None);
        assert_eq!(error.reason(), None);
        assert_eq!(error.message().as_deref(), Some(detail));
        assert_eq!(error.to_string(), detail);
        assert!(error.source().is_none());
        assert!(error.suppressed().is_empty());

        let io_error = io::Error::from(error);
        assert_eq!(io_error.kind(), kind);
        assert_eq!(io_error.to_string(), detail);
        assert!(io_error.source().is_none());
        assert_eq!(
            io_error
                .into_inner()
                .unwrap()
                .downcast::<CowFsException>()
                .unwrap()
                .class(),
            class
        );

        let null = class.exception(None);
        assert_eq!(null.message(), None);
        assert_eq!(null.to_string(), "");
        assert_eq!(null.file(), None);
        let empty = class.exception(Some(OsString::new()));
        assert_eq!(empty.message().as_deref(), Some(""));
    }

    #[test]
    fn cow_fs_creation_exception_uses_the_single_argument_as_file() {
        let detail = "Cannot build copy-on-write file system, missing write access for file: world/level.dat";
        assert_cow_constructor(
            CowFsError::Creation,
            "CowFSCreationException",
            io::ErrorKind::PermissionDenied,
            detail,
            Some(OsStr::new(detail)),
        );
        assert_eq!(
            CowFsError::Creation
                .at(Path::new("world/level.dat"))
                .to_string(),
            detail
        );
    }

    #[test]
    fn cow_fs_directory_not_empty_exception_uses_the_single_argument_as_file() {
        assert_cow_constructor(
            CowFsError::DirectoryNotEmpty,
            "CowFSDirectoryNotEmptyException",
            io::ErrorKind::DirectoryNotEmpty,
            "world/data",
            Some(OsStr::new("world/data")),
        );
    }

    #[test]
    fn cow_fs_file_already_exists_exception_uses_the_single_argument_as_file() {
        assert_cow_constructor(
            CowFsError::AlreadyExists,
            "CowFSFileAlreadyExistsException",
            io::ErrorKind::AlreadyExists,
            "world/data",
            Some(OsStr::new("world/data")),
        );
    }

    #[test]
    fn cow_fs_file_system_exception_formats_file_other_file_and_reason() {
        assert_cow_constructor(
            CowFsError::FileSystem,
            "CowFSFileSystemException",
            io::ErrorKind::Other,
            "source: embedded reason",
            Some(OsStr::new("source: embedded reason")),
        );
        for (file, other, reason, message) in [
            (
                Some("src"),
                Some("dest"),
                Some("denied"),
                Some("src -> dest: denied"),
            ),
            (Some("src"), Some("dest"), None, Some("src -> dest")),
            (Some("src"), None, Some("denied"), Some("src: denied")),
            (Some("src"), None, Some(""), Some("src: ")),
            (None, Some("dest"), None, Some(" -> dest")),
            (None, Some("dest"), Some("denied"), Some(" -> dest: denied")),
            (None, None, Some("denied"), Some("denied")),
            (None, None, None, None),
        ] {
            let error = CowFsException::with_paths(
                file.map(Into::into),
                other.map(Into::into),
                reason.map(Into::into),
            );
            assert_eq!(error.file(), file.map(OsStr::new));
            assert_eq!(error.other_file(), other.map(OsStr::new));
            assert_eq!(error.reason(), reason.map(OsStr::new));
            assert_eq!(error.message().as_deref(), message);
            assert_eq!(error.to_string(), message.unwrap_or_default());
        }

        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;

            let path = OsStr::from_bytes(b"world/\xff");
            let error = CowFsError::FileSystem.at(Path::new(path));
            let payload = error
                .get_ref()
                .unwrap()
                .downcast_ref::<CowFsException>()
                .unwrap();
            assert_eq!(payload.file(), Some(path));
            assert_eq!(payload.to_string(), "world/\u{fffd}");
        }
    }

    #[test]
    fn cow_fs_illegal_argument_exception_uses_the_single_argument_as_message() {
        assert_cow_constructor(
            CowFsError::IllegalArgument,
            "CowFSIllegalArgumentException",
            io::ErrorKind::InvalidInput,
            "Other path is of mismatching file system",
            None,
        );
        let mut error = CowFsError::IllegalArgument.exception(None);
        error.init_cause(None).unwrap();
        assert!(
            error
                .init_cause(Some(Box::new(io::Error::other("second cause"))))
                .is_err()
        );
        assert!(error.source().is_none());
    }

    #[test]
    fn cow_fs_no_such_file_exception_keeps_its_cause_through_io_conversion() {
        assert_cow_constructor(
            CowFsError::NoSuchFile,
            "CowFSNoSuchFileException",
            io::ErrorKind::NotFound,
            "world/level.dat",
            Some(OsStr::new("world/level.dat")),
        );
        let mut error = CowFsError::NoSuchFile.exception(Some("world/level.dat".into()));
        error
            .init_cause(Some(Box::new(io::Error::other("lookup failed"))))
            .unwrap();
        assert!(error.init_cause(None).is_err());
        assert_eq!(error.source().unwrap().to_string(), "lookup failed");
        let error = io::Error::from(error);
        assert_eq!(error.source().unwrap().to_string(), "lookup failed");
    }

    #[test]
    fn cow_fs_not_directory_exception_uses_the_single_argument_as_file() {
        let detail = "world/level.dat was a file, expected directory";
        assert_cow_constructor(
            CowFsError::NotDirectory,
            "CowFSNotDirectoryException",
            io::ErrorKind::NotADirectory,
            detail,
            Some(OsStr::new(detail)),
        );
        assert_eq!(
            CowFsError::NotDirectory
                .at(Path::new("world/level.dat"))
                .to_string(),
            detail
        );
    }

    #[test]
    fn cow_fs_symlink_exception_uses_the_single_argument_as_file() {
        let detail = "Cannot build copy-on-write file system when symlink is present: world/link";
        assert_cow_constructor(
            CowFsError::Symlink,
            "CowFSSymlinkException",
            io::ErrorKind::Unsupported,
            detail,
            Some(OsStr::new(detail)),
        );
        assert_eq!(
            CowFsError::Symlink.at(Path::new("world/link")).to_string(),
            detail
        );
    }
}
