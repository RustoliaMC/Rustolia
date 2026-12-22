use super::{
    BuiltinDimension, Dimension, LevelMetadata, SessionLock, check_directory, dimension_path,
};
use crate::nbt::{Compound, Tag};
use std::collections::HashMap;
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, Weak};

static MOUNTS: LazyLock<Mutex<HashMap<PathBuf, Weak<MountedJava>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Authorizes the existing SavedData stores for a Java dimension only while
/// its Java session is held by this process.
#[derive(Debug)]
pub(crate) struct MountedJava {
    pub path: PathBuf,
    pub id: BuiltinDimension,
    primary: Arc<SessionLock>,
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
            primary,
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
                return Ok(None);
            }
            (path, None)
        };
        Ok(Some(Self::register(Self {
            path,
            id,
            primary: self.primary.clone(),
            primary_path: root.clone(),
            local,
        })))
    }

    pub fn layout(&self, id: BuiltinDimension) -> io::Result<Dimension> {
        self.check()?;
        if id == BuiltinDimension::Overworld {
            return overworld_layout(&self.path);
        }
        Ok(Dimension {
            id: id.id().into(),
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

    pub fn metadata(&self) -> io::Result<LevelMetadata> {
        self.check()?;
        if let Some((root, _)) = &self.local
            && super::has_level_data(root)?
        {
            return Ok(super::LevelSave::inspect(root)?.metadata);
        }
        Ok(super::LevelSave::inspect(&self.primary_path)?.metadata)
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
            stem: Some(stem.clone()),
        })
    }
}

fn level_generation_options(
    id: BuiltinDimension,
    metadata: &LevelMetadata,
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
