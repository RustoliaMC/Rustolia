// SPDX-License-Identifier: GPL-3.0-only
use crate::abi::{command, events, permissions, types::Error};
use crate::scheduler_bridge::Job;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
use wasmtime::{Result, StoreLimits, component::ResourceTable, ensure};
use wasmtime_wasi::{FsPerms, WasiCtx, WasiCtxView, WasiView};

pub struct HostState<B> {
    pub(crate) backend: B,
    pub(crate) extensions: crate::extension::Extensions,
    pub(crate) startup: Startup,
    pub(crate) repeating: BTreeMap<u64, Job>,
    data_dir: Option<(PathBuf, String)>,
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
        let root = root.canonicalize()?;
        preopen(&root, name, &mut builder)?;
        let mut state = Self::build(builder, backend);
        state.data_dir = Some((root, name.into()));
        Ok(state)
    }

    pub(crate) fn reset_guest(&mut self) -> Result<()> {
        let mut builder = Self::builder();
        if let Some((root, name)) = &self.data_dir {
            preopen(root, name, &mut builder)?;
        }
        self.wasi = builder.build();
        self.table = ResourceTable::new();
        self.limits = crate::limits();
        self.extensions = Default::default();
        self.begin_startup();
        Ok(())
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
            extensions: Default::default(),
            startup: Startup::default(),
            repeating: BTreeMap::new(),
            data_dir: None,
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

// The backend survives a component trap. Reuse successful startup registrations
// in order so rebuilding guest callbacks does not duplicate live subscriptions.
#[derive(PartialEq)]
pub(crate) enum Registration {
    Command(String, u64),
    Listener(events::EventKind, events::EventPriority, bool, u64),
    Permission(String, permissions::PermissionDefault),
    Task(Job),
}

#[derive(Default)]
pub(crate) struct Startup {
    entries: Vec<(Registration, u64)>,
    cursor: Option<usize>,
}
impl Startup {
    pub(crate) fn active(&self) -> bool {
        self.cursor.is_some()
    }
    pub(crate) fn finish(&mut self) -> Result<()> {
        ensure!(
            self.cursor.is_none_or(|i| i == self.entries.len()),
            "plugin startup registrations changed during recovery"
        );
        self.cursor = None;
        Ok(())
    }
}
impl<B> HostState<B> {
    pub(crate) fn register_once(
        &mut self,
        key: Registration,
        register: impl FnOnce(&mut B) -> Result<u64, Error>,
    ) -> Result<u64, Error> {
        let Some(cursor) = self.startup.cursor.as_mut() else {
            return register(&mut self.backend);
        };
        if let Some((previous, id)) = self.startup.entries.get(*cursor) {
            if previous != &key {
                return Err(Error::Invalid(
                    "startup registration changed during recovery".into(),
                ));
            }
            *cursor += 1;
            return Ok(*id);
        }
        let id = register(&mut self.backend)?;
        self.startup.entries.push((key, id));
        *cursor += 1;
        Ok(id)
    }
    pub(crate) fn begin_startup(&mut self) {
        self.startup.cursor = Some(0);
    }
}
impl<B: command::Host> command::Host for HostState<B> {
    fn register(&mut self, tree: Vec<command::Node>, handler: u64) -> Result<(), Error> {
        let label = tree
            .first()
            .map(|node| node.name.clone())
            .unwrap_or_default();
        self.register_once(Registration::Command(label, handler), |b| {
            b.register(tree, handler).map(|_| 0)
        })
        .map(|_| ())
    }
}
impl<B: events::Host> events::Host for HostState<B> {
    fn listen(
        &mut self,
        kind: events::EventKind,
        priority: events::EventPriority,
        ignore_cancelled: bool,
        handler: u64,
    ) -> Result<(), Error> {
        self.register_once(
            Registration::Listener(kind, priority, ignore_cancelled, handler),
            |b| {
                b.listen(kind, priority, ignore_cancelled, handler)
                    .map(|_| 0)
            },
        )
        .map(|_| ())
    }
}
impl<B: permissions::Host> permissions::Host for HostState<B> {
    fn register(
        &mut self,
        node: String,
        value: permissions::PermissionDefault,
    ) -> Result<(), Error> {
        self.register_once(Registration::Permission(node.clone(), value), |b| {
            b.register(node, value).map(|_| 0)
        })
        .map(|_| ())
    }
    fn is_op(&mut self, player: (u64, u64)) -> bool {
        self.backend.is_op(player)
    }
    fn has_permission(&mut self, player: (u64, u64), node: String) -> bool {
        self.backend.has_permission(player, node)
    }
}
