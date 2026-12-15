//! Canvas DedicatedServerProperties and Settings. Loading never writes a file.
//! The normalized map retains unknown entries as well as configured values
//! whose effective runtime defaults differ, such as an empty level seed.

mod format;
mod values;

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::ops::Deref;
use std::path::Path;
pub use values::{Difficulty, GameMode, ServerValues};

type Entries = BTreeMap<String, String>;

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn entropy(bytes: &mut [u8]) -> io::Result<()> {
    getrandom::fill(bytes).map_err(|_| io::Error::other("OS randomness unavailable"))
}

/// Typed fields are readable through Deref. Changing a value rebuilds the
/// snapshot, keeping the normalized properties and the typed fields in sync.
/// Do not log the serialized data, which can include server credentials.
#[derive(Clone)]
pub struct ServerProperties {
    entries: Entries,
    values: ServerValues,
}

impl Deref for ServerProperties {
    type Target = ServerValues;

    fn deref(&self) -> &Self::Target {
        &self.values
    }
}

impl ServerProperties {
    /// A missing file supplies the defaults. Other I/O failures are returned
    /// to the caller, so an unreadable configuration cannot become a reset.
    pub fn load(path: impl AsRef<Path>) -> io::Result<Self> {
        match fs::read(path) {
            Ok(bytes) => Self::from_bytes(&bytes),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Self::from_bytes(&[]),
            Err(error) => Err(error),
        }
    }

    pub fn from_bytes(bytes: &[u8]) -> io::Result<Self> {
        Self::new(format::read(bytes)?)
    }

    fn new(mut entries: Entries) -> io::Result<Self> {
        let values = ServerValues::normalize(&mut entries)?;
        Ok(Self { entries, values })
    }

    /// Like MutableValue.update, clone the normalized settings before
    /// applying changes. An invalid override leaves the old snapshot intact.
    pub fn with_overrides<K: Into<String>, V: Into<String>>(
        &self,
        overrides: impl IntoIterator<Item = (K, V)>,
    ) -> io::Result<Self> {
        let mut entries = self.entries.clone();
        entries.extend(overrides.into_iter().map(|(k, v)| (k.into(), v.into())));
        Self::new(entries)
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries.get(key).map(String::as_str)
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &str)> {
        self.entries
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
    }

    /// DedicatedServerProperties accepts a signed int. Check its range
    /// separately when configuring the listening socket.
    pub fn port(&self) -> io::Result<u16> {
        self.server_port
            .try_into()
            .map_err(|_| invalid("server-port must be between 0 and 65535"))
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        format::write(&self.entries)
    }

    /// Write a new private file in the destination directory and replace
    /// the destination only after a successful flush. Reject links, special
    /// files and read-only destinations instead of replacing them.
    pub fn store(&self, path: impl AsRef<Path>) -> io::Result<()> {
        let path = path.as_ref();
        match fs::symlink_metadata(path) {
            Ok(meta) if !meta.is_file() || meta.permissions().readonly() => {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "expected a writable regular properties file",
                ));
            }
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        let mut nonce = [0; 8];
        entropy(&mut nonce)?;
        let temp = path.with_file_name(format!(
            ".rustolia-properties-{:016x}.tmp",
            u64::from_ne_bytes(nonce)
        ));
        let mut options = OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp)?;
        let result = file
            .write_all(&self.to_bytes())
            .and_then(|_| file.sync_all());
        drop(file);
        let result = result.and_then(|_| fs::rename(&temp, path));
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }
}
