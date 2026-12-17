// SPDX-License-Identifier: GPL-3.0-only
use std::{
    fs,
    path::{Path, PathBuf},
};
use wasmtime::{Result, StoreLimits, component::ResourceTable, ensure};
use wasmtime_wasi::{FsPerms, WasiCtx, WasiCtxView, WasiView};

pub struct HostState<B> {
    pub(crate) backend: B,
    pub(crate) limits: StoreLimits,
    wasi: WasiCtx,
    table: ResourceTable,
}
impl<B: Send> WasiView for HostState<B> {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

pub(crate) fn validate(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty()
            && name.len() <= 128
            && name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-')),
        "invalid plugin name {name:?}"
    );
    let upper = name.to_ascii_uppercase();
    ensure!(
        !matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            && !(upper.len() == 4
                && (upper.starts_with("COM") || upper.starts_with("LPT"))
                && upper.as_bytes()[3].is_ascii_digit()),
        "reserved plugin name"
    );
    Ok(())
}
pub(crate) fn child(parent: &Path, name: &str) -> Result<PathBuf> {
    validate(name)?;
    let path = parent.join(name);
    match fs::create_dir(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.into()),
    }
    ensure!(
        path.symlink_metadata()?.is_dir() && path.canonicalize()? == path,
        "unexpected plugin directory {}",
        path.display()
    );
    Ok(path)
}

// Keep both directory descriptors alive through the WASI open. Never reopen
// a checked child through its original, potentially replaced, directory entry.
#[cfg(target_os = "linux")]
fn preopen(root: &Path, name: &str, builder: &mut wasmtime_wasi::WasiCtxBuilder) -> Result<()> {
    use std::os::{fd::AsRawFd, unix::fs::OpenOptionsExt};
    fn pin(parent: &Path, name: &str) -> Result<fs::File> {
        validate(name)?;
        let path = parent.join(name);
        if let Err(e) = fs::create_dir(&path)
            && e.kind() != std::io::ErrorKind::AlreadyExists
        {
            return Err(e.into());
        }
        Ok(fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(path)?)
    }
    let fd_path = |f: &fs::File| PathBuf::from(format!("/proc/self/fd/{}", f.as_raw_fd()));
    let plugins = pin(root, "plugins")?;
    let data = pin(&fd_path(&plugins), name)?;
    builder.preopened_dir(fd_path(&data), "/data", FsPerms::ReadWrite)?;
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn preopen(root: &Path, name: &str, builder: &mut wasmtime_wasi::WasiCtxBuilder) -> Result<()> {
    // The server operator exclusively owns the plugins parent directory.
    let plugins = child(root, "plugins")?;
    let data = child(&plugins, name)?;
    builder.preopened_dir(&data, "/data", FsPerms::ReadWrite)?;
    Ok(())
}
impl<B> HostState<B> {
    pub(crate) fn new(root: &Path, name: &str, backend: B) -> Result<Self> {
        let mut builder = Self::builder();
        preopen(&root.canonicalize()?, name, &mut builder)?;
        Ok(Self::build(builder, backend))
    }

    fn builder() -> wasmtime_wasi::WasiCtxBuilder {
        let mut builder = WasiCtx::builder();
        builder
            .allow_tcp(false)
            .allow_udp(false)
            .allow_ip_name_lookup(false);
        builder
    }

    fn build(mut builder: wasmtime_wasi::WasiCtxBuilder, backend: B) -> Self {
        Self {
            backend,
            limits: crate::limits(),
            wasi: builder.build(),
            table: ResourceTable::new(),
        }
    }
}

impl HostState<()> {
    /// Preview 2 startup imports are available without any preopens.
    pub(crate) fn probe() -> Self {
        Self::build(Self::builder(), ())
    }
}
