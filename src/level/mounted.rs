use super::{
    BuiltinDimension, Dimension, LevelMetadata, SessionLock, check_directory, dimension_path,
};
use crate::nbt::{Compound, Tag};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, Weak};
use tempfile::NamedTempFile;

static MOUNTS: LazyLock<Mutex<HashMap<PathBuf, Weak<MountedJava>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Authorizes the existing SavedData stores for a Java dimension only while
/// its Java session is held by this process.
#[derive(Debug)]
pub(crate) struct MountedJava {
    pub path: PathBuf,
    pub id: BuiltinDimension,
    custom_key: Option<String>,
    primary: Arc<SessionLock>,
    metadata_writer: Arc<Mutex<()>>,
    primary_path: PathBuf,
    local: Option<(PathBuf, SessionLock)>,
}

impl MountedJava {
    pub fn primary(path: &Path) -> io::Result<Arc<Self>> {
        let path = path.canonicalize()?;
        let primary = Arc::new(SessionLock::open(&path)?);
        Ok(Self::register(Self {
            path: path.clone(),
            id: BuiltinDimension::Overworld,
            custom_key: None,
            primary,
            metadata_writer: Arc::default(),
            primary_path: path,
            local: None,
        }))
    }

    pub fn dimension(&self, id: BuiltinDimension) -> io::Result<Option<Arc<Self>>> {
        self.check()?;
        let root = &self.primary_path;
        let (suffix, vanilla) = match id {
            BuiltinDimension::Nether => ("_nether", "DIM-1"),
            BuiltinDimension::End => ("_the_end", "DIM1"),
            BuiltinDimension::Overworld => return Ok(None),
        };
        let mut name = root
            .file_name()
            .expect("world directory name")
            .to_os_string();
        name.push(suffix);
        let sibling = root.with_file_name(name);
        let mut initial_spawn = None;
        let (path, local) = if present(&sibling)? {
            let lock = SessionLock::open(&sibling)?;
            let nested = sibling.join(vanilla);
            let namespaced = dimension_path(&sibling, id.id())?;
            let path = if present(&nested)? {
                nested
            } else if namespaced_present(&sibling, &namespaced)? {
                namespaced
            } else {
                sibling.clone()
            };
            (path, Some((sibling, lock)))
        } else if present(&root.join(vanilla))? {
            (root.join(vanilla), None)
        } else {
            let path = dimension_path(root, id.id())?;
            if !namespaced_present(root, &path)? {
                let metadata = self.metadata()?;
                metadata.require_current()?;
                // Modern saves declare the available stems independently of
                // which dimensions have ever generated a chunk. Older seeded
                // saves use the built-in presets.
                let registered = match overworld_layout(root)?.world_gen_settings()? {
                    Some(settings) => settings.stem(id.id()).is_some(),
                    None => level_options(id, &metadata, true)?.is_some(),
                };
                if !registered {
                    return Ok(None);
                }
                // Namespaced dimensions belong to the primary session. Never
                // traverse a symlink or acquire a second sibling world lock.
                let mut dir = root.clone();
                for part in path.strip_prefix(root).expect("dimension under world") {
                    dir.push(part);
                    if !present(&dir)? {
                        fs::create_dir(&dir)?;
                    }
                }
                initial_spawn = Some(Self::dimension_spawn(id, &metadata.spawn));
            }
            (path, None)
        };
        let mount = Self::register(Self {
            path,
            id,
            custom_key: None,
            primary: self.primary.clone(),
            metadata_writer: self.metadata_writer.clone(),
            primary_path: root.clone(),
            local,
        });
        if let Some(spawn) = initial_spawn {
            mount.save_spawn(spawn, false)?;
        }
        Ok(Some(mount))
    }

    pub(crate) fn custom_dimension(&self, key: &str, id: BuiltinDimension) -> io::Result<Arc<Self>> {
        self.check()?;
        let root = &self.primary_path;
        let path = dimension_path(root, key)?;
        let mut current = root.clone();
        for part in path.strip_prefix(root).expect("dimension under world") {
            current.push(part);
            match fs::create_dir(&current) {
                Ok(()) => {}
                Err(error) if error.kind() == ErrorKind::AlreadyExists => check_directory(&current)?,
                Err(error) => return Err(error),
            }
        }
        Ok(Self::register(Self {
            path,
            id,
            custom_key: Some(key.to_owned()),
            primary: self.primary.clone(),
            metadata_writer: self.metadata_writer.clone(),
            primary_path: root.clone(),
            local: None,
        }))
    }

    pub(crate) fn dimension_key(&self) -> &str {
        self.custom_key.as_deref().unwrap_or(self.id.id())
    }

    pub(crate) fn dimension_spawn(id: BuiltinDimension, saved: &super::Spawn) -> super::Spawn {
        if saved.dimension == id.id() {
            return saved.clone();
        }
        let (pos, yaw) = match id {
            BuiltinDimension::Overworld => return saved.clone(),
            BuiltinDimension::Nether => ([0, 64, 0], 0.),
            BuiltinDimension::End => ([100, 49, 0], 90.),
        };
        super::Spawn {
            dimension: id.id().into(),
            pos,
            yaw,
            pitch: 0.,
        }
    }

    pub fn layout(&self, id: BuiltinDimension) -> io::Result<Dimension> {
        self.check()?;
        if id == BuiltinDimension::Overworld && self.custom_key.is_none() {
            return overworld_layout(&self.path);
        }
        Ok(Dimension {
            id: self.custom_key.as_deref().unwrap_or(id.id()).into(),
            path: self.path.clone(),
        })
    }

    pub fn primary_path(&self) -> &Path {
        &self.primary_path
    }

    pub fn legacy_uid(&self) -> io::Result<Option<[u8; 16]>> {
        let root = self.local.as_ref().map_or(&self.path, |(root, _)| root);
        match super::open_regular(&root.join("uid.dat"), false) {
            Ok(mut file) => {
                let mut uid = [0; 16];
                file.read_exact(&mut uid)?;
                Ok(Some(uid))
            }
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn metadata_path(&self) -> io::Result<&Path> {
        if let Some((root, _)) = &self.local
            && super::has_level_data(root)?
        {
            return Ok(root);
        }
        Ok(&self.primary_path)
    }

    pub fn metadata(&self) -> io::Result<LevelMetadata> {
        self.check()?;
        Ok(super::LevelSave::inspect(self.metadata_path()?)?.metadata)
    }

    pub(crate) fn with_metadata_writer<T>(
        &self,
        update: impl FnOnce() -> io::Result<T>,
    ) -> io::Result<T> {
        let _writer = self.metadata_writer.lock().unwrap();
        self.check()?;
        update()
    }

    pub(crate) fn save_datapacks(
        &self,
        enabled: &[String],
        disabled: &[String],
        published: impl FnOnce(),
    ) -> io::Result<()> {
        let _writer = self.metadata_writer.lock().unwrap();
        self.check()?;
        let save = super::LevelSave::inspect(&self.primary_path)?;
        save.metadata.require_current()?;
        let mut document = save.metadata.as_nbt().clone();
        let Some(Tag::Compound(data)) = document.get_mut("Data") else {
            return Err(super::invalid("missing level Data compound"));
        };
        let mut packs = match data.get("DataPacks") {
            Some(Tag::Compound(fields)) => fields.clone(),
            _ => Compound::new(),
        };
        for (key, value) in super::saved::LevelSummary::pack_fields(enabled, disabled).iter() {
            packs.insert(key.clone(), value.clone());
        }
        data.insert("DataPacks", Tag::Compound(packs));
        let (file, path) = stage(
            self.primary_path.join("level.dat"),
            &crate::nbt::encode_gzip_save(&document)?,
        )?;
        file.persist(path)?;
        published();
        #[cfg(unix)]
        File::open(&self.primary_path)?.sync_all()?;
        Ok(())
    }

    pub fn save_game_time(&self, time: i64) -> io::Result<()> {
        self.save_level_fields(None, Some(time), false)
    }

    pub fn save_spawn(&self, spawn: super::Spawn, selected: bool) -> io::Result<()> {
        self.save_level_fields(Some(spawn), None, selected)
    }

    fn save_level_fields(
        &self,
        spawn: Option<super::Spawn>,
        time: Option<i64>,
        selected: bool,
    ) -> io::Result<()> {
        let _writer = self.metadata_writer.lock().unwrap();
        self.check()?;
        let dir = self.metadata_path()?;
        let mut staged = Vec::new();
        let edit_root = |root: &Path, set_spawn: bool, time: Option<i64>| -> io::Result<_> {
            let save = super::LevelSave::inspect(root)?;
            let mut metadata = save.metadata;
            metadata.require_current()?;
            let original = metadata.as_nbt().clone();
            if set_spawn && let Some(spawn) = &spawn {
                metadata.set_spawn(spawn.clone())?;
            }
            if let Some(time) = time {
                metadata.set_game_time(time);
            }
            let mut document = metadata.as_nbt().clone();
            if let Some(spawn) = &spawn
                && set_spawn
                && selected
                && root == self.primary_path
                && let Some(Tag::Compound(data)) = document.get_mut("Data")
            {
                data.insert(
                    "paperSpawnDimension",
                    Tag::String(spawn.dimension.as_str().into()),
                );
            }
            if document == original && save.source == super::LevelSource::Primary {
                return Ok(Vec::new());
            }
            let mut files = Vec::new();
            if save.source == super::LevelSource::Primary {
                let mut original_bytes = Vec::new();
                super::open_regular(&root.join("level.dat"), false)?
                    .take(crate::nbt::Limits::uncompressed().max_bytes + 1)
                    .read_to_end(&mut original_bytes)?;
                files.push(stage(root.join("level.dat_old"), &original_bytes)?);
            }
            files.push(stage(
                root.join("level.dat"),
                &crate::nbt::encode_gzip_save(&document)?,
            )?);
            Ok(files)
        };
        let layout = self.layout(self.id)?;
        let overrides = layout.level_overrides()?;
        let use_local_time = dir != self.primary_path
            || self.dimension_key() == BuiltinDimension::Overworld.id();
        let local_spawn = spawn.is_some() && (selected || dir != self.primary_path);
        if local_spawn || time.is_some() && use_local_time {
            staged.extend(edit_root(dir, local_spawn, time)?);
        }
        if selected && dir != self.primary_path {
            staged.extend(edit_root(&self.primary_path, true, None)?);
        }
        if let Some(overrides) = overrides {
            let mut root = overrides.as_nbt().clone();
            edit_overrides(&mut root, spawn.as_ref(), time)?;
            if &root != overrides.as_nbt() {
                staged.push(stage(
                    layout.level_overrides_path(),
                    &crate::nbt::encode_gzip_save(&root)?,
                )?);
            }
        } else if !use_local_time || spawn.is_some() && !local_spawn {
            // A vanilla secondary dimension shares Time in level.dat.
            // Paper can store its separate clock without changing Overworld time.
            let metadata = self.metadata()?;
            let mut root = new_overrides(&metadata)?;
            edit_overrides(&mut root, spawn.as_ref(), time)?;
            let path = layout.level_overrides_path();
            for dir in [layout.data_dir(), path.parent().unwrap().to_owned()] {
                match fs::create_dir(&dir) {
                    Ok(()) => {}
                    Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                        check_directory(&dir)?
                    }
                    Err(error) => return Err(error),
                }
            }
            staged.push(stage(path, &crate::nbt::encode_gzip_save(&root)?)?);
        }
        for (file, path) in staged {
            file.persist(&path)?;
            #[cfg(unix)]
            File::open(path.parent().unwrap())?.sync_all()?;
        }
        Ok(())
    }

    pub fn generation_options(
        &self,
        dimension: &Dimension,
        metadata: &LevelMetadata,
    ) -> io::Result<Option<GenerationOptions>> {
        if let Some(settings) = dimension.world_gen_settings()? {
            return GenerationOptions::saved(self.id, settings).map(Some);
        }
        let has_local_metadata = match &self.local {
            Some((root, _)) => super::has_level_data(root)?,
            None => false,
        };
        if has_local_metadata && let Some(options) = level_generation_options(self.id, metadata)? {
            return Ok(Some(options));
        }
        if self.id != BuiltinDimension::Overworld
            && let Some(settings) = overworld_layout(&self.primary_path)?.world_gen_settings()?
        {
            return GenerationOptions::saved(self.id, settings).map(Some);
        }
        if has_local_metadata {
            let primary = super::LevelSave::inspect(&self.primary_path)?;
            level_generation_options(self.id, &primary.metadata)
        } else {
            level_generation_options(self.id, metadata)
        }
    }

    pub fn check(&self) -> io::Result<()> {
        check_directory(&self.path)?;
        if self.custom_key.is_some() && !namespaced_present(&self.primary_path, &self.path)? {
            return Err(super::invalid("Java dimension directory disappeared"));
        }
        if !self.primary.guards(&self.primary_path)?
            || match &self.local {
                Some((path, lock)) => !lock.guards(path)?,
                None => false,
            }
        {
            return Err(super::invalid("Java world session.lock was replaced"));
        }
        Ok(())
    }

    fn register(mount: Self) -> Arc<Self> {
        let mount = Arc::new(mount);
        let mut active = MOUNTS.lock().unwrap();
        active.retain(|_, mount| mount.strong_count() != 0);
        active.insert(mount.path.clone(), Arc::downgrade(&mount));
        mount
    }

    pub fn lookup(path: &Path) -> io::Result<Option<Arc<Self>>> {
        let path = path.canonicalize()?;
        let mount = MOUNTS.lock().unwrap().get(&path).and_then(Weak::upgrade);
        if let Some(mount) = &mount {
            mount.check()?;
        }
        Ok(mount)
    }
}

fn stage(path: PathBuf, bytes: &[u8]) -> io::Result<(NamedTempFile, PathBuf)> {
    let dir = path.parent().unwrap();
    check_directory(dir)?;
    match super::open_regular(&path, false) {
        Ok(_) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let mut file = NamedTempFile::new_in(dir)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    Ok((file, path))
}

fn new_overrides(metadata: &LevelMetadata) -> io::Result<Compound> {
    let difficulty = [
        (
            "difficulty",
            Tag::String(metadata.difficulty.as_str().into()),
        ),
        ("locked", Tag::Byte(i8::from(metadata.difficulty_locked))),
        ("hardcore", Tag::Byte(i8::from(metadata.hardcore))),
    ]
    .into_iter()
    .collect();
    let fields = [
        ("spawn", Tag::Compound(Compound::new())),
        ("game_type", Tag::Int(metadata.game_type)),
        ("initialized", Tag::Byte(i8::from(metadata.initialized))),
        ("difficulty_settings", Tag::Compound(difficulty)),
        ("Canvas.Distance", Tag::Compound(Compound::new())),
    ]
    .into_iter()
    .collect();
    let mut root = [
        ("DataVersion", Tag::Int(crate::chunk::DATA_VERSION)),
        ("data", Tag::Compound(fields)),
    ]
    .into_iter()
    .collect();
    edit_overrides(&mut root, Some(&metadata.spawn), Some(metadata.game_time))?;
    Ok(root)
}

fn edit_overrides(
    root: &mut Compound,
    spawn: Option<&super::Spawn>,
    time: Option<i64>,
) -> io::Result<()> {
    let Some(Tag::Compound(fields)) = root.get_mut("data") else {
        return Err(super::invalid("missing Paper level overrides"));
    };
    if let Some(spawn) = spawn {
        let Some(Tag::Compound(fields)) = fields.get_mut("spawn") else {
            return Err(super::invalid("missing Paper spawn"));
        };
        fields.insert("pos", Tag::IntArray(spawn.pos.into()));
        fields.insert("yaw", Tag::Float(spawn.yaw.to_bits()));
        fields.insert("pitch", Tag::Float(spawn.pitch.to_bits()));
    }
    if let Some(time) = time {
        fields.insert("game_time", Tag::Long(time));
    }
    Ok(())
}

fn overworld_layout(root: &Path) -> io::Result<Dimension> {
    let id = BuiltinDimension::Overworld.id();
    let mut path = root.to_owned();
    if !present(&root.join("region"))? {
        let namespaced = dimension_path(root, id)?;
        if namespaced_present(root, &namespaced)? {
            path = namespaced;
        }
    }
    Ok(Dimension {
        id: id.into(),
        path,
    })
}

#[derive(Debug)]
pub(crate) struct GenerationOptions {
    pub seed: i64,
    pub structures: bool,
    pub bonus_chest: bool,
    // Only old saves without a dimensions table can use the legacy preset.
    pub stem: Option<Compound>,
}

impl GenerationOptions {
    fn saved(id: BuiltinDimension, settings: super::WorldGenSettings) -> io::Result<Self> {
        let stem = settings.stem(id.id()).ok_or_else(|| {
            super::invalid(format!("missing saved dimension stem for {}", id.id()))
        })?;
        Ok(Self {
            seed: settings.seed,
            structures: settings.generate_structures,
            bonus_chest: settings.bonus_chest,
            stem: Some(stem.clone()),
        })
    }
}

fn level_generation_options(
    id: BuiltinDimension,
    metadata: &LevelMetadata,
) -> io::Result<Option<GenerationOptions>> {
    level_options(id, metadata, false)
}

fn level_options(
    id: BuiltinDimension,
    metadata: &LevelMetadata,
    allow_absent_stem: bool,
) -> io::Result<Option<GenerationOptions>> {
    let Some(seed) = metadata.world_seed()? else {
        return Ok(None);
    };
    let data = metadata.fields();
    let settings = match data
        .get("world_gen_settings")
        .or_else(|| data.get("WorldGenSettings"))
    {
        Some(Tag::Compound(settings)) => Some(settings),
        _ => None,
    };
    let structures = match settings
        .and_then(|settings| {
            settings
                .get("generate_structures")
                .or_else(|| settings.get("generate_features"))
        })
        .or_else(|| data.get("MapFeatures"))
    {
        Some(Tag::Byte(n)) => *n != 0,
        Some(Tag::Short(n)) => *n != 0,
        Some(Tag::Int(n)) => *n != 0,
        Some(Tag::Long(n)) => *n != 0,
        None => true,
        _ => return Err(super::invalid("invalid Java generate-structures setting")),
    };
    if let Some(settings) = settings.filter(|fields| fields.get("dimensions").is_some()) {
        let mut fields = settings.clone();
        fields.insert("generate_structures", Tag::Byte(i8::from(structures)));
        let saved = super::WorldGenSettings::from_nbt(
            [("data", Tag::Compound(fields))].into_iter().collect(),
        )?;
        if allow_absent_stem && saved.stem(id.id()).is_none() {
            return Ok(None);
        }
        return GenerationOptions::saved(id, saved).map(Some);
    }
    if data.get("generatorOptions").is_some()
        || data
            .get("generatorName")
            .is_some_and(|v| !matches!(v, Tag::String(name) if *name == "default"))
    {
        return Err(super::invalid("unsupported legacy Java generator"));
    }
    Ok(Some(GenerationOptions {
        seed,
        structures,
        bonus_chest: settings
            .and_then(|fields| fields.get("bonus_chest"))
            .is_some_and(|flag| matches!(flag, Tag::Byte(1))),
        stem: None,
    }))
}

fn present(path: &Path) -> io::Result<bool> {
    match check_directory(path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn namespaced_present(root: &Path, path: &Path) -> io::Result<bool> {
    let mut current = root.to_owned();
    for part in path.strip_prefix(root).expect("dimension under world") {
        current.push(part);
        if !present(&current)? {
            return Ok(false);
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nbt::{Compound, Tag};

    #[test]
    fn datapack_selection_updates_the_primary_java_metadata() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let mut data = crate::nbt::snbt::compound(
            r#"{version:19133,Time:42L,DataPacks:{Enabled:["vanilla"],future:1b}}"#,
        )?;
        data.insert("DataVersion", Tag::Int(crate::chunk::DATA_VERSION));
        data.insert(
            "Version",
            Tag::Compound([("Id", Tag::Int(crate::chunk::DATA_VERSION))].into_iter().collect()),
        );
        let metadata =
            LevelMetadata::from_nbt([("Data", Tag::Compound(data))].into_iter().collect())?;
        metadata.write_new(root.path().join("level.dat"))?;
        let primary = MountedJava::primary(root.path())?;
        let mut published = false;
        primary.save_datapacks(
            &["file/z".into(), "vanilla".into(), "file/a".into()],
            &["file/off".into()],
            || published = true,
        )?;
        assert!(published);
        let summary = super::super::saved::LevelSummary::read(root.path())?;
        let (enabled, disabled) = summary.datapacks();
        assert_eq!(enabled, ["file/z", "vanilla", "file/a"]);
        assert_eq!(disabled, ["file/off"]);
        let metadata = primary.metadata()?;
        let Some(Tag::Compound(data)) = metadata.as_nbt().get("Data") else {
            panic!("missing primary metadata");
        };
        assert_eq!(data.get("Time"), Some(&Tag::Long(42)));
        let Some(Tag::Compound(packs)) = data.get("DataPacks") else {
            panic!("missing datapack selection");
        };
        assert_eq!(packs.get("future"), Some(&Tag::Byte(1)));
        Ok(())
    }

    #[test]
    fn provisioning_skips_unregistered_stems_and_retains_the_primary_lock() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let mut data = crate::nbt::snbt::compound(
            r#"{version:19133,WorldGenSettings:{
            seed:456L,generate_features:0b,dimensions:{
                overworld:{type:overworld,generator:{type:noise}},
                the_nether:{type:the_nether,generator:{type:noise,settings:nether}}
            }
        }}"#,
        )?;
        data.insert("DataVersion", Tag::Int(crate::chunk::DATA_VERSION));
        data.insert(
            "Version",
            Tag::Compound(
                [("Id", Tag::Int(crate::chunk::DATA_VERSION))]
                    .into_iter()
                    .collect(),
            ),
        );
        let metadata =
            LevelMetadata::from_nbt([("Data", Tag::Compound(data))].into_iter().collect())?;
        metadata.write_new(root.path().join("level.dat"))?;
        let primary = MountedJava::primary(root.path())?;
        assert!(primary.dimension(BuiltinDimension::End)?.is_none());
        assert!(!dimension_path(root.path(), BuiltinDimension::End.id())?.exists());
        let nether = primary.dimension(BuiltinDimension::Nether)?.unwrap();
        drop(primary);
        assert!(SessionLock::is_locked(root.path())?);
        let layout = nether.layout(nether.id)?;
        assert_eq!(layout.level_overrides()?.unwrap().spawn.pos, [0, 64, 0]);
        let options = nether
            .generation_options(&layout, &nether.metadata()?)?
            .unwrap();
        assert!(!options.structures);
        assert_eq!(options.seed, 456);
        assert!(options.stem.is_some());
        drop(nether);
        assert!(!SessionLock::is_locked(root.path())?);
        Ok(())
    }

    #[test]
    fn generation_options_select_inline_stem_by_dimension() -> io::Result<()> {
        let root = crate::nbt::snbt::compound(
            r#"{Data:{version:19133,WorldGenSettings:{
            seed:456L,generate_features:0b,dimensions:{
                "minecraft:overworld":{type:overworld,generator:{type:flat,settings:{layers:[]}}},
                the_nether:{type:the_nether,generator:{type:noise,settings:nether}}
            }
        }}}"#,
        )?;
        let metadata = LevelMetadata::from_nbt(root)?;
        let options = level_generation_options(BuiltinDimension::Nether, &metadata)?.unwrap();
        assert_eq!(options.seed, 456);
        assert!(!options.structures);
        assert_eq!(
            options.stem.unwrap().get("type"),
            Some(&Tag::String("the_nether".into()))
        );
        let primary = level_generation_options(BuiltinDimension::Overworld, &metadata)?.unwrap();
        assert_eq!(
            primary.stem.unwrap().get("type"),
            Some(&Tag::String("overworld".into()))
        );
        assert!(level_generation_options(BuiltinDimension::End, &metadata).is_err());
        Ok(())
    }

    #[test]
    fn generation_options_read_modern_and_legacy_level_data() -> io::Result<()> {
        let modern: Compound = [
            ("seed", Tag::Long(-99)),
            ("generate_structures", Tag::Byte(0)),
        ]
        .into_iter()
        .collect();
        let options = |extra: Option<(&str, Tag)>| {
            let data = [
                ("version", Tag::Int(super::super::ANVIL_VERSION)),
                ("RandomSeed", Tag::Long(17)),
                ("MapFeatures", Tag::Byte(1)),
            ]
            .into_iter()
            .chain(extra)
            .collect();
            let metadata =
                LevelMetadata::from_nbt([("Data", Tag::Compound(data))].into_iter().collect())?;
            level_generation_options(BuiltinDimension::Overworld, &metadata)
                .map(|value| value.map(|options| (options.seed, options.structures)))
        };
        assert_eq!(options(None)?, Some((17, true)));
        assert_eq!(
            options(Some(("WorldGenSettings", Tag::Compound(modern))))?,
            Some((-99, false))
        );
        Ok(())
    }
}
