//! Per-dimension PaperLevelOverrides. A copied Java world seeds the settings
//! and the disposable lab owns its writable overlay.
use crate::chunk::DATA_VERSION;
use crate::level::saved::{SavedLevel, data, lab_is_copy};
use crate::level::{
    BuiltinDimension, Dimension, LevelMetadata, LevelOverrides, LevelSave, LevelSource,
    MountedJava, check_directory,
};
use crate::nbt::{self, Compound, Tag};
use crate::properties::Difficulty;
use crate::protocol::invalid;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, Ordering};
use tempfile::NamedTempFile;

const OVERWORLD: &str = "minecraft:overworld";
const LEVELS: [(Difficulty, &str); 4] = [
    (Difficulty::Peaceful, "peaceful"),
    (Difficulty::Easy, "easy"),
    (Difficulty::Normal, "normal"),
    (Difficulty::Hard, "hard"),
];

#[derive(Debug)]
pub(crate) struct SavedDifficulty {
    root: std::path::PathBuf,
    mount: Option<std::sync::Arc<MountedJava>>,
    target: Dimension,
    overlay: Option<SavedLevel>,
    template: LevelOverrides,
    current: AtomicU8,
    persisted: Mutex<Option<(Difficulty, bool, bool)>>,
}

impl SavedDifficulty {
    /// The caller holds the disposable world lock. An existing local override
    /// takes precedence over both the copied dimension and server.properties.
    pub(crate) fn open_disposable(
        root: &Path,
        initial: (Difficulty, bool),
        hardcore: bool,
    ) -> io::Result<Self> {
        Self::open_level(root, BuiltinDimension::Overworld, initial, hardcore)
    }

    pub(crate) fn open_level(
        root: &Path,
        id: BuiltinDimension,
        initial: (Difficulty, bool),
        hardcore: bool,
    ) -> io::Result<Self> {
        let copy = lab_is_copy(root)?;
        let root = root.canonicalize()?;
        let mount = MountedJava::lookup(&root)?;
        let target = match &mount {
            Some(mount) => mount.layout(id)?,
            None => Dimension {
                id: id.id().into(),
                path: root.clone(),
            },
        };
        let overlay = (copy && id != BuiltinDimension::Overworld)
            .then(|| SavedLevel::open(&root, id))
            .transpose()?;
        let existing = match &overlay {
            Some(level) => level
                .read("level_overrides.dat")?
                .map(|tag| LevelOverrides::from_nbt(id.id(), tag))
                .transpose()?,
            None => target.level_overrides()?,
        };
        let template = match existing {
            Some(saved) => saved,
            None if copy && id == BuiltinDimension::Overworld => imported(&root.join("world"))?,
            None => defaults(
                id,
                LEVELS[initial.0 as usize].1,
                initial.1,
                hardcore,
                mount
                    .as_ref()
                    .map(|mount| mount.metadata())
                    .transpose()?
                    .as_ref(),
            )?,
        };
        data(template.as_nbt())?;
        let &(difficulty, _) = LEVELS
            .iter()
            .find(|(_, name)| *name == template.difficulty)
            .ok_or_else(|| invalid("invalid saved difficulty"))?;
        let locked = template.difficulty_locked;
        let hardcore = template.hardcore;
        Ok(Self {
            root,
            mount,
            target,
            overlay,
            template,
            current: AtomicU8::new(difficulty as u8 | (u8::from(locked) << 2) | (u8::from(hardcore) << 3)),
            persisted: Mutex::new(Some((difficulty, locked, hardcore))),
        })
    }

    pub(crate) fn hardcore(&self) -> bool {
        self.current.load(Ordering::Acquire) & 8 != 0
    }

    pub(crate) fn set_hardcore(&self, enabled: bool) {
        if enabled {
            self.current.fetch_or(8, Ordering::AcqRel);
        } else {
            self.current.fetch_and(!8, Ordering::AcqRel);
        }
    }

    pub(crate) fn get(&self) -> (Difficulty, bool) {
        // The lock and level form one snapshot for persistence and notifications.
        let state = self.current.load(Ordering::Acquire);
        (LEVELS[(state & 3) as usize].0, state & 4 != 0)
    }

    pub(crate) fn set_locked(&self, locked: bool) {
        if locked {
            self.current.fetch_or(4, Ordering::AcqRel);
        } else {
            self.current.fetch_and(!4, Ordering::AcqRel);
        }
    }

    pub(crate) fn set(&self, difficulty: Difficulty) {
        // DifficultyCommand calls MinecraftServer.setDifficulty with
        // ignoreLock=true. Hardcore is enforced on change, not on load.
        let _ = self.current.try_update(Ordering::AcqRel, Ordering::Acquire, |old| {
            let effective = if old & 8 != 0 { Difficulty::Hard } else { difficulty };
            Some((old & !3) | effective as u8)
        });
    }

    pub(crate) fn save(&self) -> io::Result<()> {
        // Serialize writers only. The dirty check compares the current value
        // to the exact snapshot published, including after concurrent sets.
        let mut persisted = self.persisted.lock().unwrap();
        let state = self.current.load(Ordering::Acquire);
        let (difficulty, locked, hardcore) = (LEVELS[(state & 3) as usize].0, state & 4 != 0, state & 8 != 0);
        if *persisted == Some((difficulty, locked, hardcore)) {
            return Ok(());
        }
        if let Some(overlay) = &self.overlay {
            let mut root = self.template.as_nbt().clone();
            Self::update(&mut root, difficulty, locked, hardcore)?;
            overlay.write("level_overrides.dat", &root)?;
            *persisted = Some((difficulty, locked, hardcore));
            return Ok(());
        }
        let mut write = || self.save_target(difficulty, locked, hardcore, &mut persisted);
        if let Some(mount) = &self.mount {
            mount.with_metadata_writer(write)
        } else {
            lab_is_copy(&self.root)?;
            write()
        }
    }

    fn save_target(
        &self,
        difficulty: Difficulty,
        locked: bool,
        hardcore: bool,
        persisted: &mut Option<(Difficulty, bool, bool)>,
    ) -> io::Result<()> {
        let previous = self.target.level_overrides()?;
        let mut root = previous.as_ref().unwrap_or(&self.template).as_nbt().clone();
        Self::update(&mut root, difficulty, locked, hardcore)?;
        let bytes = nbt::encode_gzip_save(&root)?;
        let path = self.target.level_overrides_path();
        let directory = path.parent().unwrap();
        for dir in [self.target.data_dir().as_path(), directory] {
            match fs::create_dir(dir) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => check_directory(dir)?,
                Err(e) => return Err(e),
            }
        }
        let mut stage = NamedTempFile::new_in(directory)?;
        stage.write_all(&bytes)?;
        stage.as_file().sync_all()?;
        // If the rename succeeds but the directory sync fails, even a
        // concurrent return to the old difficulty still needs a retry.
        *persisted = None;
        if previous.is_some() {
            stage.persist(&path)?;
        } else {
            stage.persist_noclobber(&path)?;
        }
        #[cfg(unix)]
        fs::File::open(directory)?.sync_all()?;
        *persisted = Some((difficulty, locked, hardcore));
        Ok(())
    }
    fn update(
        root: &mut Compound,
        difficulty: Difficulty,
        locked: bool,
        hardcore: bool,
    ) -> io::Result<()> {
        data(root)?;
        let Some(Tag::Compound(fields)) = root.get_mut("data") else {
            unreachable!("validated level overrides")
        };
        let Some(Tag::Compound(settings)) = fields.get_mut("difficulty_settings") else {
            unreachable!("validated difficulty settings")
        };
        settings.insert(
            "difficulty",
            Tag::String(LEVELS[difficulty as usize].1.into()),
        );
        settings.insert("locked", Tag::Byte(locked.into()));
        settings.insert("hardcore", Tag::Byte(hardcore.into()));
        if fields.get("Canvas.Distance").is_none() {
            fields.insert("Canvas.Distance", Tag::Compound(Compound::new()));
        }
        Ok(())
    }
}

fn imported(world: &Path) -> io::Result<LevelOverrides> {
    let level = LevelSave::inspect(world)?;
    level.metadata.require_current()?;
    if level.source != LevelSource::Primary {
        return Err(invalid(
            "missing primary level metadata for difficulty import",
        ));
    }
    let dimension = level
        .dimensions
        .iter()
        .find(|d| d.id == OVERWORLD)
        .ok_or_else(|| invalid("missing copied overworld"))?;
    if let Some(saved) = dimension.level_overrides()? {
        return Ok(saved);
    }
    let info = &level.metadata;
    defaults(
        BuiltinDimension::Overworld,
        &info.difficulty,
        info.difficulty_locked,
        info.hardcore,
        Some(info),
    )
}

fn nested<const N: usize>(fields: [(&str, Tag); N]) -> Tag {
    Tag::Compound(fields.into_iter().collect())
}

// PaperLevelOverrides.createFromRawLevelData and the empty constructor.
// Native spawn and clocks have their own stores outside this file.
fn defaults(
    id: BuiltinDimension,
    name: &str,
    locked: bool,
    hardcore: bool,
    source: Option<&LevelMetadata>,
) -> io::Result<LevelOverrides> {
    let spawn = source
        .map(|s| MountedJava::dimension_spawn(id, &s.spawn))
        .unwrap_or_default();
    let spawn = nested([
        ("pos", Tag::IntArray(spawn.pos.into())),
        ("yaw", Tag::Float(spawn.yaw.to_bits())),
        ("pitch", Tag::Float(spawn.pitch.to_bits())),
    ]);
    let settings = nested([
        ("difficulty", Tag::String(name.into())),
        ("hardcore", Tag::Byte(hardcore.into())),
        ("locked", Tag::Byte(locked.into())),
    ]);
    let distance = source
        .and_then(|s| match s.as_nbt().get("Data") {
            Some(Tag::Compound(fields)) => fields.get("Canvas.Distance").cloned(),
            _ => None,
        })
        .unwrap_or_else(|| Tag::Compound(Compound::new()));
    let fields = nested([
        ("spawn", spawn),
        ("game_time", Tag::Long(source.map_or(0, |s| s.game_time))),
        (
            "initialized",
            Tag::Byte(source.is_some_and(|s| s.initialized).into()),
        ),
        ("game_type", Tag::Int(source.map_or(0, |s| s.game_type))),
        ("difficulty_settings", settings),
        ("Canvas.Distance", distance),
    ]);
    LevelOverrides::from_nbt(
        id.id(),
        [("DataVersion", Tag::Int(DATA_VERSION)), ("data", fields)]
            .into_iter()
            .collect(),
    )
}

#[cfg(test)]
mod comparison;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level::{ANVIL_VERSION, COPY_MARKER, dimension_path, read_gzip};
    use Difficulty::*;

    #[test]
    fn plugin_hardcore_survives_difficulty_changes_and_reload() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        fs::write(root.join("rustolia.flat"), b"Rustolia disposable flat world v1\n")?;
        let live = SavedDifficulty::open_disposable(root, (Easy, true), false)?;
        live.set_hardcore(true);
        live.set(Normal);
        assert_eq!(live.get(), (Hard, true));
        live.save()?;
        let loaded = SavedDifficulty::open_disposable(root, (Normal, false), false)?;
        assert!(loaded.hardcore());
        loaded.set_hardcore(false);
        loaded.set(Easy);
        assert_eq!(loaded.get(), (Easy, true));
        loaded.save()?;
        assert!(!SavedDifficulty::open_disposable(root, (Hard, false), true)?.hardcore());
        Ok(())
    }

    #[test]
    fn difficulty_only_saves_changes_and_retries_after_a_version_error() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let file = root.join("data/paper/level_overrides.dat");
        assert!(SavedDifficulty::open_disposable(root, (Easy, false), false).is_err());
        fs::write(
            root.join("rustolia.flat"),
            b"Rustolia disposable flat world v1\n",
        )?;
        let live = SavedDifficulty::open_disposable(root, (Easy, false), false)?;
        live.set(Easy);
        live.save()?;
        assert!(!file.try_exists()?);
        live.set(Hard);
        live.save()?;
        let original = fs::read(&file)?;
        let mut future = read_gzip(&file)?;
        future.insert("DataVersion", Tag::Int(DATA_VERSION + 1));
        let future = nbt::encode_gzip_save(&future)?;
        fs::write(&file, &future)?;
        live.save()?; // Already saved, so the file stays untouched.
        live.set(Peaceful);
        assert!(live.save().is_err());
        assert_eq!(fs::read(&file)?, future);
        fs::write(&file, original)?;
        live.save()?;
        let loaded = SavedDifficulty::open_disposable(root, (Normal, true), true)?;
        assert_eq!(loaded.get(), (Peaceful, false));
        loaded.set(Easy);
        assert_eq!(loaded.get(), (Easy, false));
        Ok(())
    }

    #[test]
    fn difficulty_keeps_copied_hardcore_lock_and_unrelated_overrides() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let world = root.join("world");
        let paper = dimension_path(&world, OVERWORLD)?.join("data/paper");
        fs::create_dir_all(&paper)?;
        fs::write(root.join("rustolia.copy"), COPY_MARKER)?;
        let metadata = nested([
            ("DataVersion", Tag::Int(DATA_VERSION)),
            ("Version", nested([("Id", Tag::Int(DATA_VERSION))])),
            ("version", Tag::Int(ANVIL_VERSION)),
        ]);
        fs::write(
            world.join("level.dat"),
            nbt::encode_gzip_save(&[("Data", metadata)].into_iter().collect())?,
        )?;
        let mut expected = defaults(BuiltinDimension::Overworld, "easy", true, true, None)?
            .as_nbt()
            .clone();
        let Some(Tag::Compound(fields)) = expected.get_mut("data") else {
            unreachable!()
        };
        fields.insert("game_time", Tag::Long(721));
        fields.insert("Canvas.Distance", nested([("ViewDistance", Tag::Int(11))]));
        fields.insert("custom", Tag::LongArray(vec![1, 2, 3]));
        let original = nbt::encode_gzip_save(&expected)?;
        let source = paper.join("level_overrides.dat");
        fs::write(&source, &original)?;
        let live = SavedDifficulty::open_disposable(root, (Normal, false), false)?;
        assert_eq!(live.get(), (Easy, true));
        live.set(Peaceful);
        assert_eq!(live.get(), (Hard, true));
        live.save()?;
        assert_eq!(fs::read(&source)?, original);
        let Some(Tag::Compound(fields)) = expected.get_mut("data") else {
            unreachable!()
        };
        let Some(Tag::Compound(settings)) = fields.get_mut("difficulty_settings") else {
            unreachable!()
        };
        settings.insert("difficulty", Tag::String("hard".into()));
        assert_eq!(
            read_gzip(&root.join("data/paper/level_overrides.dat"))?,
            expected
        );
        assert_eq!(
            SavedDifficulty::open_disposable(root, (Easy, false), false)?.get(),
            (Hard, true)
        );
        Ok(())
    }
}
