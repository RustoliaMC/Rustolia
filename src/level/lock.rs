use super::{check_directory, open_regular};
use std::fs::File;
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub(crate) struct MarkerLock {
    pub(crate) file: File,
}

impl MarkerLock {
    pub(crate) fn acquire(file: File) -> io::Result<Self> {
        file.try_lock().map_err(io::Error::from)?;
        Ok(Self { file })
    }

    pub(crate) fn check(&self, path: &Path, expected: &[u8]) -> io::Result<()> {
        let current = path.symlink_metadata()?;
        let held = self.file.metadata()?;
        if !current.is_file() || current.len() != held.len() || held.len() != expected.len() as u64
        {
            return Err(super::invalid("lost disposable world marker"));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::{FileExt, MetadataExt};
            if current.dev() != held.dev() || current.ino() != held.ino() {
                return Err(super::invalid("disposable world lock was replaced"));
            }
            // Check through the held descriptor without racing another
            // stripe's seek or reading an arbitrarily large replacement.
            let mut marker = [0; 64];
            let bytes = &mut marker[..expected.len()];
            self.file.read_exact_at(bytes, 0)?;
            if bytes != expected {
                return Err(super::invalid("disposable world marker changed"));
            }
        }
        Ok(())
    }
}

impl Drop for MarkerLock {
    fn drop(&mut self) {
        // A concurrent child can inherit the open file description until
        // exec. Release ownership now even if that descriptor is still open.
        let _ = self.file.unlock();
    }
}

/// An exclusive session.lock. Dropping the guard releases the OS lock and
/// leaves the snowman marker in place, just like Minecraft's DirectoryLock.
#[derive(Debug)]
pub struct SessionLock {
    _file: File,
    directory: PathBuf,
}

// Closing the descriptor alone can leave the lock active briefly while a
// concurrently spawned child between fork and exec also holds the descriptor.
#[cfg(target_os = "linux")]
impl Drop for SessionLock {
    fn drop(&mut self) {
        use nix::fcntl::{FcntlArg, fcntl};
        let mut lock = record();
        lock.l_type = nix::libc::F_UNLCK as _;
        let _ = fcntl(&self._file, FcntlArg::F_OFD_SETLK(&lock));
    }
}

impl SessionLock {
    pub(crate) fn open(directory: &Path) -> io::Result<Self> {
        match Self::try_existing(directory) {
            Err(e) if e.kind() == ErrorKind::NotFound => match Self::create_new(directory) {
                Err(e) if e.kind() == ErrorKind::AlreadyExists => Self::try_existing(directory),
                result => result,
            },
            result => result,
        }
        .map_err(|e| {
            io::Error::new(
                e.kind(),
                format!("{}: {e}", directory.join("session.lock").display()),
            )
        })
    }

    /// Only create a new lock file. An existing lock marker is never replaced.
    pub fn create_new(directory: impl AsRef<Path>) -> io::Result<Self> {
        let directory = directory.as_ref();
        check_directory(directory)?;
        if !cfg!(any(target_os = "linux", windows)) {
            return Err(unsupported());
        }
        let mut file = File::create_new(directory.join("session.lock"))?;
        acquire(&file)?;
        file.write_all("☃".as_bytes())?;
        file.sync_all()?;
        Ok(Self {
            _file: file,
            directory: directory.canonicalize()?,
        })
    }

    /// Exclusively claim a pre-existing marker without changing its bytes.
    pub fn try_existing(directory: impl AsRef<Path>) -> io::Result<Self> {
        let directory = directory.as_ref();
        check_directory(directory)?;
        let file = open_regular(&directory.join("session.lock"), true)?;
        acquire(&file)?;
        Ok(Self {
            _file: file,
            directory: directory.canonicalize()?,
        })
    }

    /// Check that a borrowed lock belongs to the world being written. On
    /// Unix a replaced session.lock can exist beside an open old descriptor.
    pub fn guards(&self, directory: impl AsRef<Path>) -> io::Result<bool> {
        let directory = directory.as_ref();
        check_directory(directory)?;
        if self.directory != directory.canonicalize()? {
            return Ok(false);
        }
        let current = directory.join("session.lock").symlink_metadata()?;
        if !current.is_file() {
            return Ok(false);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let held = self._file.metadata()?;
            Ok(held.dev() == current.dev() && held.ino() == current.ino())
        }
        #[cfg(not(unix))]
        Ok(true)
    }

    /// Check the OS lock, never marker contents or age. The result is only a
    /// snapshot. Writers must still acquire and retain a guard.
    pub fn is_locked(directory: impl AsRef<Path>) -> io::Result<bool> {
        let directory = directory.as_ref();
        check_directory(directory)?;
        match open_regular(&directory.join("session.lock"), false) {
            Ok(file) => probe(&file),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
            Err(e) if e.kind() == ErrorKind::PermissionDenied => Ok(true),
            Err(e) => Err(e),
        }
    }
}

fn unsupported() -> io::Error {
    io::Error::new(
        ErrorKind::Unsupported,
        "Java-compatible session locks unavailable on this platform",
    )
}

// Java FileChannel.tryLock uses POSIX record locks on Linux. Rust's standard
// Unix file lock uses flock, which occupies a different locking domain. OFD
// locks conflict with Java and stay held when a second probe closes its fd.
#[cfg(target_os = "linux")]
fn record() -> nix::libc::flock {
    use nix::libc;
    libc::flock {
        l_type: libc::F_WRLCK as _,
        l_whence: libc::SEEK_SET as _,
        l_start: 0,
        l_len: 0,
        l_pid: 0,
    }
}

#[cfg(target_os = "linux")]
fn probe(file: &File) -> io::Result<bool> {
    use nix::fcntl::{FcntlArg, fcntl};
    let mut lock = record();
    fcntl(file, FcntlArg::F_OFD_GETLK(&mut lock))?;
    Ok(i32::from(lock.l_type) != nix::libc::F_UNLCK)
}

#[cfg(target_os = "linux")]
fn acquire(file: &File) -> io::Result<()> {
    use nix::errno::Errno;
    use nix::fcntl::{FcntlArg, fcntl};
    match fcntl(file, FcntlArg::F_OFD_SETLK(&record())) {
        Ok(_) => Ok(()),
        Err(Errno::EACCES | Errno::EAGAIN) => Err(io::Error::new(
            ErrorKind::WouldBlock,
            "world already locked",
        )),
        Err(e) => Err(e.into()),
    }
}

#[cfg(windows)]
fn acquire(file: &File) -> io::Result<()> {
    file.try_lock().map_err(io::Error::from)
}

#[cfg(windows)]
fn probe(file: &File) -> io::Result<bool> {
    match acquire(file) {
        Ok(()) => Ok(false),
        Err(e)
            if matches!(
                e.kind(),
                ErrorKind::WouldBlock | ErrorKind::PermissionDenied
            ) =>
        {
            Ok(true)
        }
        Err(e) => Err(e),
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
fn acquire(_: &File) -> io::Result<()> {
    Err(unsupported())
}

#[cfg(not(any(target_os = "linux", windows)))]
fn probe(_: &File) -> io::Result<bool> {
    // Do not report an existing lock as available without a compatible probe.
    Ok(true)
}
