//! Common SavedData transport for the disposable world. The caller holds
//! the session lock. Copied dimensions only seed the outer save once.
use super::{COPY_MARKER, Dimension, check_directory, invalid, open_regular, read_nbt_file};
use crate::chunk::DATA_VERSION;
use crate::nbt::{self, Compound, Tag};
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::path::Path;
use tempfile::NamedTempFile;

const PACK_SELECTION: &str = "datapacks.dat";
const SERVER_DATA: &str = "rustolia.global";

#[derive(Default)]
pub(crate) struct LevelSummary {
    has_pack_selection: bool,
    enabled_packs: Vec<String>,
    disabled_packs: Vec<String>,
}

impl LevelSummary {
    pub(crate) fn read(root: &Path) -> io::Result<Self> {
        if !super::has_level_data(root)? {
            return Ok(Self::default());
        }
        let save = super::LevelSave::inspect(root)?;
        Ok(Self::from_nbt(save.metadata.as_nbt()))
    }

    pub(crate) fn read_datapacks(overlay_root: &Path, metadata_root: &Path) -> io::Result<Self> {
        // Generator setup can request the selection before a new save directory exists.
        match overlay_root.symlink_metadata() {
            Err(error) if error.kind() == ErrorKind::NotFound => return Self::read(metadata_root),
            Err(error) => return Err(error),
            Ok(_) => {}
        }
        if let Some(document) = read_saved_in(overlay_root, SERVER_DATA, PACK_SELECTION)? {
            return Ok(Self::from_packs(data(&document)?));
        }
        Self::read(metadata_root)
    }

    pub(crate) fn write_datapacks(
        root: &Path,
        enabled: &[String],
        disabled: &[String],
        published: impl FnOnce(),
    ) -> io::Result<()> {
        let document = [
            ("DataVersion", Tag::Int(DATA_VERSION)),
            ("data", Tag::Compound(Self::pack_fields(enabled, disabled))),
        ]
        .into_iter()
        .collect();
        replace_saved_in_after_publish(
            root,
            SERVER_DATA,
            PACK_SELECTION,
            &document,
            |previous| previous.map_or(Ok(()), |document| data(document).map(|_| ())),
            published,
        )
    }

    pub(super) fn pack_fields(enabled: &[String], disabled: &[String]) -> Compound {
        let strings = |names: &[String]| {
            Tag::List(names.iter().map(|name| Tag::String(name.as_str().into())).collect())
        };
        [("Enabled", strings(enabled)), ("Disabled", strings(disabled))]
            .into_iter()
            .collect()
    }

    fn from_nbt(root: &Compound) -> Self {
        let Some(Tag::Compound(data)) = root.get("Data") else {
            return Self::default();
        };
        let Some(Tag::Compound(packs)) = data.get("DataPacks") else {
            return Self::default();
        };
        Self::from_packs(packs)
    }

    fn from_packs(packs: &Compound) -> Self {
        let strings = |key| match packs.get(key) {
            Some(Tag::List(values)) => values
                .iter()
                .map(|value| match value {
                    Tag::String(name) => Some(name.to_string_lossy()),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        Self {
            has_pack_selection: true,
            enabled_packs: strings("Enabled"),
            disabled_packs: strings("Disabled"),
        }
    }

    pub(crate) fn initial_datapacks<'a>(
        &'a self,
        initial: Option<&'a (Vec<String>, Vec<String>)>,
    ) -> (&'a [String], &'a [String], bool) {
        if !self.has_pack_selection && let Some((enabled, disabled)) = initial {
            return (enabled, disabled, true);
        }
        (&self.enabled_packs, &self.disabled_packs, false)
    }

    pub(crate) fn datapacks(&self) -> (&[String], &[String]) {
        (&self.enabled_packs, &self.disabled_packs)
    }
}

/// Generated dimensions each have their own locked disposable directory.
/// Imported dimensions keep distinct writable overlays in the outer lab,
/// never in the Java dimension's SavedData directory.
#[derive(Debug, Clone)]
pub(crate) struct SavedLevel {
    root: std::path::PathBuf,
    namespace: &'static str,
    pub dimension: super::BuiltinDimension,
}

impl SavedLevel {
    pub fn open(root: &Path, id: super::BuiltinDimension) -> io::Result<Self> {
        use super::BuiltinDimension::{End, Nether};
        let namespace = match (lab_is_copy(root)?, id) {
            (true, Nether) => "rustolia.the_nether",
            (true, End) => "rustolia.the_end",
            _ => "minecraft",
        };
        Ok(Self {
            root: root.canonicalize()?,
            namespace,
            dimension: id,
        })
    }

    /// Server SavedData and the Overworld's SavedData have distinct roots
    /// in Java. Keep the same separation in the disposable overlay.
    pub(crate) fn server(&self) -> Self {
        debug_assert_eq!(self.dimension, super::BuiltinDimension::Overworld);
        Self {
            namespace: "rustolia.global",
            ..self.clone()
        }
    }

    pub fn read(&self, file: &str) -> io::Result<Option<Compound>> {
        let local = read_saved_in(&self.root, self.namespace, file)?;
        if local.is_none()
            && self.namespace == "minecraft"
            && let Some(mount) = super::MountedJava::lookup(&self.root)?
        {
            let layout = mount.layout(self.dimension)?;
            if layout.path != self.root {
                return read_saved(&layout.path, file);
            }
        }
        Ok(local)
    }

    pub fn write(&self, file: &str, value: &Compound) -> io::Result<()> {
        write_saved_in(&self.root, self.namespace, file, value)
    }

    pub fn imported(&self) -> io::Result<Option<std::path::PathBuf>> {
        Ok(lab_is_copy(&self.root)?.then(|| self.root.join("world")))
    }

    pub fn mounted_java(&self) -> io::Result<Option<std::sync::Arc<super::MountedJava>>> {
        super::MountedJava::lookup(&self.root)
    }
}

/// Only the Overworld falls back to a root-level vanilla SavedData file.
pub(crate) fn read_dimension(
    world: &Path,
    dimension: Option<&Dimension>,
    id: super::BuiltinDimension,
    file: &str,
) -> io::Result<Option<Compound>> {
    if id == super::BuiltinDimension::Overworld {
        return read_overworld(world, dimension, file);
    }
    let dimension = dimension.ok_or_else(|| invalid("missing imported dimension"))?;
    read_saved(&dimension.path, file)
}

pub(crate) fn data(root: &Compound) -> io::Result<&Compound> {
    if root.get("DataVersion") != Some(&Tag::Int(DATA_VERSION)) {
        return Err(invalid("unsupported saved data version"));
    }
    match root.get("data") {
        Some(Tag::Compound(fields)) => Ok(fields),
        _ => Err(invalid("missing or invalid saved data compound")),
    }
}

pub(crate) fn lab_is_copy(root: &Path) -> io::Result<bool> {
    check_directory(root)?;
    for (name, marker, copy) in [
        ("rustolia.copy", COPY_MARKER, true),
        ("rustolia.terrain", crate::generation::MARKER, false),
        (
            "rustolia.flat",
            b"Rustolia disposable flat world v1\n".as_slice(),
            false,
        ),
    ] {
        let file = match open_regular(&root.join(name), false) {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        let mut bytes = Vec::new();
        file.take(marker.len() as u64 + 1).read_to_end(&mut bytes)?;
        if bytes == marker {
            return Ok(copy);
        }
        return Err(invalid("invalid disposable world marker"));
    }
    if super::MountedJava::lookup(root)?.is_some() {
        return Ok(false);
    }
    Err(io::Error::new(
        ErrorKind::PermissionDenied,
        "saved data persistence requires a world marker or mounted Java session",
    ))
}

pub(crate) fn read_saved(root: &Path, file: &str) -> io::Result<Option<Compound>> {
    read_saved_in(root, "minecraft", file)
}

fn namespace_dir(root: &Path, namespace: &str) -> io::Result<std::path::PathBuf> {
    if Path::new(namespace).file_name() != Some(namespace.as_ref()) {
        return Err(invalid("invalid saved data namespace"));
    }
    Ok(root.join("data").join(namespace))
}

pub(crate) fn read_saved_in(
    root: &Path,
    namespace: &str,
    file: &str,
) -> io::Result<Option<Compound>> {
    read_namespaced(
        root,
        &namespace_dir(root, namespace)?.join(file),
        nbt::Limits::uncompressed(),
    )
}

/// Read a canonical SavedData file under data/<namespace>, checking the
/// actual namespace directory even for non-Minecraft data such as Paper.
pub(crate) fn read_namespaced(
    root: &Path,
    path: &Path,
    limits: nbt::Limits,
) -> io::Result<Option<Compound>> {
    check_directory(root)?;
    let read = || {
        check_directory(&root.join("data"))?;
        check_directory(path.parent().expect("namespaced saved data path"))?;
        read_nbt_file(path, limits, false)
    };
    match read() {
        Ok(root) => Ok(Some(super::upgrade::upgrade_saved_in_memory(path, root)?)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Paper's dimension-scoped data takes precedence over the vanilla root.
pub(crate) fn read_overworld(
    world: &Path,
    overworld: Option<&Dimension>,
    file: &str,
) -> io::Result<Option<Compound>> {
    if let Some(dimension) = overworld
        && let Some(saved) = read_saved(&dimension.path, file)?
    {
        return Ok(Some(saved));
    }
    read_saved(world, file)
}

pub(crate) fn write_saved(root: &Path, file: &str, new: &Compound) -> io::Result<()> {
    write_saved_in(root, "minecraft", file, new)
}

pub(crate) fn write_saved_in(
    root: &Path,
    namespace: &str,
    file: &str,
    new: &Compound,
) -> io::Result<()> {
    replace_saved_in(root, namespace, file, new, |previous| {
        if let Some(saved) = previous {
            data(saved)?;
        }
        Ok(())
    })
}

/// Migrations also accept pre-wrapper data. Require the caller to check
/// the previous document before atomically publishing the replacement.
pub(crate) fn replace_saved_in(
    root: &Path,
    namespace: &str,
    file: &str,
    new: &Compound,
    check: impl FnOnce(Option<&Compound>) -> io::Result<()>,
) -> io::Result<()> {
    replace_saved_in_after_publish(root, namespace, file, new, check, || {})
}

pub(crate) fn replace_saved_in_after_publish(
    root: &Path,
    namespace: &str,
    file: &str,
    new: &Compound,
    check: impl FnOnce(Option<&Compound>) -> io::Result<()>,
    published: impl FnOnce(),
) -> io::Result<()> {
    lab_is_copy(root)?;
    let dir = namespace_dir(root, namespace)?;
    for path in [root.join("data"), dir.clone()] {
        match fs::create_dir(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::AlreadyExists => check_directory(&path)?,
            Err(e) => return Err(e),
        }
    }
    let previous = read_saved_in(root, namespace, file)?;
    check(previous.as_ref())?;
    let bytes = nbt::encode_gzip_save(new)?;
    let mut stage = NamedTempFile::new_in(&dir)?;
    stage.write_all(&bytes)?;
    stage.as_file().sync_all()?;
    let path = dir.join(file);
    if previous.is_some() {
        stage.persist(path)?;
    } else {
        stage.persist_noclobber(path)?;
    }
    published();
    #[cfg(test)]
    if FAIL_NEXT_DIRECTORY_SYNC.take() {
        return Err(io::Error::other("injected directory sync failure"));
    }
    #[cfg(unix)]
    File::open(dir)?.sync_all()?;
    Ok(())
}

#[cfg(test)]
thread_local! {
    pub(crate) static FAIL_NEXT_DIRECTORY_SYNC: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
