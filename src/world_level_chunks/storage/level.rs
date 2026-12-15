use std::{
    fmt, fs, io,
    path::{Component, Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{
    level::{self, SessionLock},
    nbt::{self, Compound, Tag},
};

use super::{TagValueInput, ValueInput, atomic_write, invalid};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LevelResource(pub &'static str);

impl LevelResource {
    pub const PLAYER_ADVANCEMENTS_DIR: Self = Self("players/advancements");
    pub const PLAYER_STATS_DIR: Self = Self("players/stats");
    pub const PLAYER_DATA_DIR: Self = Self("players/data");
    pub const PLAYER_OLD_DATA_DIR: Self = Self("players");
    pub const LEVEL_DATA_FILE: Self = Self("level.dat");
    pub const OLD_LEVEL_DATA_FILE: Self = Self("level.dat_old");
    pub const ICON_FILE: Self = Self("icon.png");
    pub const LOCK_FILE: Self = Self("session.lock");
    pub const GENERATED_DIR: Self = Self("generated");
    pub const DATAPACK_DIR: Self = Self("datapacks");
    pub const MAP_RESOURCE_FILE: Self = Self("resourcepacks/resources.zip");
    pub const DATA: Self = Self("data");
    pub const ROOT: Self = Self(".");
    pub fn id(self) -> &'static str {
        self.0
    }
}

impl fmt::Display for LevelResource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "/{}", self.0)
    }
}

pub struct FileNameDateFormatter;

impl FileNameDateFormatter {
    /// Format already-resolved local date/time fields.
    pub fn format(year: i32, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> String {
        let abs = year.unsigned_abs();
        let prefix = if year < 0 {
            "-"
        } else if abs > 9999 {
            "+"
        } else {
            ""
        };
        format!("{prefix}{abs:04}-{month:02}-{day:02}_{hour:02}-{minute:02}-{second:02}")
    }
}

pub trait WorldData {
    type GameType;
    type Difficulty;
    fn level_name(&self) -> &str;
    fn game_type(&self) -> Self::GameType;
    fn is_hardcore(&self) -> bool;
    fn allow_commands(&self) -> bool;
    fn difficulty(&self) -> Self::Difficulty;
    fn difficulty_locked(&self) -> bool;
}

pub trait ServerLevelData {
    type RespawnData;
    fn respawn_data(&self) -> &Self::RespawnData;
    fn game_time(&self) -> i64;
    fn initialized(&self) -> bool;
    fn set_spawn(&mut self, respawn: Self::RespawnData);
    fn crash_details(&self, _details: &mut Vec<(String, String)>) {}
}

pub struct DerivedLevelData<'a, W, S> {
    pub world_data: &'a W,
    pub wrapped: &'a mut S,
}

impl<W: WorldData, S: ServerLevelData> DerivedLevelData<'_, W, S> {
    pub fn respawn_data(&self) -> &S::RespawnData {
        self.wrapped.respawn_data()
    }
    pub fn set_spawn(&mut self, respawn: S::RespawnData) {
        self.wrapped.set_spawn(respawn);
    }
    pub fn game_time(&self) -> i64 {
        self.wrapped.game_time()
    }
    pub fn initialized(&self) -> bool {
        self.wrapped.initialized()
    }
    pub fn level_name(&self) -> &str {
        self.world_data.level_name()
    }
    pub fn game_type(&self) -> W::GameType {
        self.world_data.game_type()
    }
    pub fn is_hardcore(&self) -> bool {
        self.world_data.is_hardcore()
    }
    pub fn allow_commands(&self) -> bool {
        self.world_data.allow_commands()
    }
    pub fn difficulty(&self) -> W::Difficulty {
        self.world_data.difficulty()
    }
    pub fn difficulty_locked(&self) -> bool {
        self.world_data.difficulty_locked()
    }
    pub fn set_game_time(&mut self, _time: i64) {}
    pub fn set_game_type(&mut self, _game_type: W::GameType) {}
    pub fn set_allow_commands(&mut self, _allow: bool) {}
    pub fn set_initialized(&mut self, _initialized: bool) {}
    pub fn crash_details(&self, details: &mut Vec<(String, String)>) {
        details.push(("Derived".into(), "true".into()));
        self.wrapped.crash_details(details);
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorldDataAndGenSettings<W, G> {
    pub data: W,
    pub gen_settings: G,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LevelDataAndDimensions<W, G, D> {
    pub world_data_and_gen_settings: WorldDataAndGenSettings<W, G>,
    pub dimensions: D,
}

impl<W, G, D> LevelDataAndDimensions<W, G, D> {
    pub fn create(data: W, gen_settings: G, dimensions: D) -> Self {
        Self {
            world_data_and_gen_settings: WorldDataAndGenSettings { data, gen_settings },
            dimensions,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BackupStatus {
    None,
    Downgrade,
    UpgradeToSnapshot,
    FileFixingRequired,
}

impl BackupStatus {
    pub fn should_backup(self) -> bool {
        self != Self::None
    }
    pub fn is_severe(self) -> bool {
        self == Self::Downgrade
    }
    pub fn translation_key(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Downgrade => "downgrade",
            Self::UpgradeToSnapshot => "snapshot",
            Self::FileFixingRequired => "file_fixing_required",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SummaryKind {
    Regular,
    Corrupted,
    Symlink,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LevelSummary {
    pub id: String,
    pub name: String,
    pub icon: PathBuf,
    pub last_played: i64,
    pub data_version: i32,
    pub series: String,
    pub version_name: String,
    pub game_mode: i32,
    pub hardcore: bool,
    pub commands: bool,
    pub experimental: bool,
    pub locked: bool,
    pub requires_manual_conversion: bool,
    pub requires_file_fixing: bool,
    pub kind: SummaryKind,
}

impl LevelSummary {
    pub fn level_name(&self) -> &str {
        if self.name.is_empty() {
            &self.id
        } else {
            &self.name
        }
    }
    pub fn compare(&self, other: &Self) -> std::cmp::Ordering {
        other
            .last_played
            .cmp(&self.last_played)
            .then_with(|| self.id.cmp(&other.id))
    }
    pub fn backup_status(&self, current_version: i32, stable: bool) -> BackupStatus {
        if self.requires_file_fixing {
            BackupStatus::FileFixingRequired
        } else if !stable && self.data_version < current_version {
            BackupStatus::UpgradeToSnapshot
        } else if self.data_version > current_version {
            BackupStatus::Downgrade
        } else {
            BackupStatus::None
        }
    }
    pub fn is_compatible(&self, current_series: &str) -> bool {
        self.series == current_series
    }
    pub fn is_disabled(&self, current_series: &str) -> bool {
        self.kind == SummaryKind::Regular
            && (self.locked
                || self.requires_manual_conversion
                || !self.is_compatible(current_series))
    }
    pub fn primary_action(&self) -> &'static str {
        match self.kind {
            SummaryKind::Corrupted => "recover_world.button",
            SummaryKind::Symlink => "symlink_warning.more_info",
            SummaryKind::Regular if self.requires_file_fixing => "selectWorld.upgrade_and_play",
            SummaryKind::Regular => "selectWorld.select",
        }
    }
    pub fn info_key(&self, current_series: &str) -> Option<&'static str> {
        match self.kind {
            SummaryKind::Corrupted => Some("recover_world.warning"),
            SummaryKind::Symlink => Some("symlink_warning.title"),
            SummaryKind::Regular if self.locked => Some("selectWorld.locked"),
            SummaryKind::Regular if self.requires_manual_conversion => {
                Some("selectWorld.conversion")
            }
            SummaryKind::Regular if !self.is_compatible(current_series) => {
                Some("selectWorld.incompatible.info")
            }
            SummaryKind::Regular => None,
        }
    }
    pub fn primary_action_active(&self, current_series: &str) -> bool {
        !self.is_disabled(current_series)
    }
    pub fn can_upload(&self) -> bool {
        self.kind == SummaryKind::Regular && !self.requires_manual_conversion && !self.locked
    }
    pub fn can_edit(&self, current_series: &str) -> bool {
        self.kind == SummaryKind::Regular
            && !self.is_disabled(current_series)
            && !self.requires_file_fixing
    }
    pub fn can_recreate(&self, current_series: &str) -> bool {
        self.can_edit(current_series)
    }
    pub fn can_delete(&self) -> bool {
        true
    }
}

#[derive(Debug)]
pub struct LevelStorageException(pub io::Error);

impl fmt::Display for LevelStorageException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "could not list worlds: {}", self.0)
    }
}

impl std::error::Error for LevelStorageException {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

#[derive(Clone, Debug)]
pub struct LevelDirectory(pub PathBuf);

impl LevelDirectory {
    pub fn directory_name(&self) -> Option<&str> {
        self.0.file_name()?.to_str()
    }
    pub fn path(&self, resource: LevelResource) -> PathBuf {
        self.0.join(resource.id())
    }
    pub fn data_file(&self) -> PathBuf {
        self.path(LevelResource::LEVEL_DATA_FILE)
    }
    pub fn old_data_file(&self) -> PathBuf {
        self.path(LevelResource::OLD_LEVEL_DATA_FILE)
    }
    pub fn icon_file(&self) -> PathBuf {
        self.path(LevelResource::ICON_FILE)
    }
    pub fn lock_file(&self) -> PathBuf {
        self.path(LevelResource::LOCK_FILE)
    }
    pub fn corrupted_data_file(&self, formatted_time: &str) -> PathBuf {
        self.0.join(format!("level.dat_corrupted_{formatted_time}"))
    }
    pub fn raw_data_file(&self, formatted_time: &str) -> PathBuf {
        self.0.join(format!("level.dat_raw_{formatted_time}"))
    }
}

#[derive(Clone, Debug)]
pub struct LevelStorageSource {
    base: PathBuf,
    backups: PathBuf,
}

impl LevelStorageSource {
    pub const TAG_DATA: &str = "Data";
    pub const ALLOWED_SYMLINKS_CONFIG_NAME: &str = "allowed_symlinks.txt";
    pub fn new(base: PathBuf, backups: PathBuf) -> Self {
        Self { base, backups }
    }
    pub fn create_default(base: PathBuf) -> Self {
        Self::new(base.clone(), base.join("../backups"))
    }
    pub fn base_dir(&self) -> &Path {
        &self.base
    }
    pub fn backup_path(&self) -> &Path {
        &self.backups
    }

    pub fn level_path(&self, id: &str) -> io::Result<PathBuf> {
        let mut parts = Path::new(id).components();
        if matches!(parts.next(), Some(Component::Normal(part)) if part == id)
            && parts.next().is_none()
        {
            Ok(self.base.join(id))
        } else {
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid world directory name",
            ))
        }
    }
    pub fn level_exists(&self, id: &str) -> bool {
        self.level_path(id).is_ok_and(|path| path.is_dir())
    }
    pub fn is_new_level_id_acceptable(&self, id: &str) -> bool {
        self.level_path(id).is_ok_and(|path| matches!(path.symlink_metadata(), Err(error) if error.kind() == io::ErrorKind::NotFound))
    }

    pub fn find_level_candidates(&self) -> Result<Vec<LevelDirectory>, LevelStorageException> {
        let mut candidates = Vec::new();
        for entry in fs::read_dir(&self.base).map_err(LevelStorageException)? {
            let entry = entry.map_err(LevelStorageException)?;
            if !entry.file_type().map_err(LevelStorageException)?.is_dir() {
                continue;
            }
            let directory = LevelDirectory(entry.path());
            if directory.data_file().is_file() || directory.old_data_file().is_file() {
                candidates.push(directory);
            }
        }
        candidates.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(candidates)
    }

    pub fn create_access(&self, id: &str) -> io::Result<LevelStorageAccess> {
        let directory = LevelDirectory(self.level_path(id)?);
        fs::create_dir_all(&directory.0)?;
        let lock = match SessionLock::create_new(&directory.0) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                SessionLock::try_existing(&directory.0)?
            }
            result => result?,
        };
        Ok(LevelStorageAccess {
            directory,
            lock: Some(lock),
            parent: self.clone(),
        })
    }

    /// Reject symlinks that the supplied directory policy does not permit.
    pub fn validate_and_create_access(
        &self,
        id: &str,
        allow_link: impl Fn(&Path, &Path) -> bool,
    ) -> io::Result<LevelStorageAccess> {
        let root = self.level_path(id)?;
        let mut pending = vec![root];
        while let Some(path) = pending.pop() {
            let meta = match path.symlink_metadata() {
                Ok(meta) => meta,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            if meta.is_symlink() {
                if !allow_link(&path, &fs::read_link(&path)?) {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        format!("disallowed symlink: {}", path.display()),
                    ));
                }
            } else if meta.is_dir() {
                for entry in fs::read_dir(path)? {
                    pending.push(entry?.path());
                }
            }
        }
        self.create_access(id)
    }

    pub fn load_level_summaries(
        &self,
        directories: &[LevelDirectory],
        requires_fixing: impl Fn(i32) -> bool,
    ) -> Vec<LevelSummary> {
        let mut summaries = Vec::new();
        for directory in directories {
            let id = directory.directory_name().unwrap_or_default().to_owned();
            let locked = SessionLock::is_locked(&directory.0).unwrap_or(true);
            let mut summary = LevelSummary {
                id,
                name: String::new(),
                icon: directory.icon_file(),
                last_played: modification_time(&directory.data_file())
                    .or_else(|| modification_time(&directory.old_data_file()))
                    .map_or(-1, epoch_millis),
                data_version: 0,
                series: "main".into(),
                version_name: String::new(),
                game_mode: 0,
                hardcore: false,
                commands: false,
                experimental: false,
                locked,
                requires_manual_conversion: false,
                requires_file_fixing: false,
                kind: SummaryKind::Corrupted,
            };
            let primary = directory.data_file();
            if primary
                .symlink_metadata()
                .is_ok_and(|meta| meta.is_symlink())
            {
                summary.kind = SummaryKind::Symlink;
            } else if let Ok(root) = level::read_gzip(&primary)
                && let Some(Tag::Compound(data)) = root.get("Data")
            {
                let input = TagValueInput::without_context(data);
                let version = input.child_or_empty("Version");
                let storage_version = input.get_int_or("version", 0);
                if !matches!(
                    storage_version,
                    level::ANVIL_VERSION | level::MCREGION_VERSION
                ) {
                    summaries.push(summary);
                    continue;
                }
                summary.kind = SummaryKind::Regular;
                summary.name = input
                    .get_string("LevelName")
                    .map_or_else(String::new, |v| v.to_string_lossy());
                summary.data_version = version.get_int_or("Id", 0);
                summary.version_name = version
                    .get_string("Name")
                    .map_or_else(String::new, |v| v.to_string_lossy());
                summary.series = version
                    .get_string("Series")
                    .map_or_else(|| "main".to_owned(), |v| v.to_string_lossy());
                summary.last_played = input.get_long_or("LastPlayed", 0);
                summary.game_mode = input.get_int_or("GameType", 0);
                summary.hardcore = input.get_boolean_or("hardcore", false);
                summary.commands = input.get_boolean_or("allowCommands", summary.game_mode == 1);
                summary.requires_manual_conversion = storage_version != level::ANVIL_VERSION;
                summary.requires_file_fixing = requires_fixing(input.get_int_or("DataVersion", -1));
                summary.experimental = matches!(data.get("enabled_features"), Some(Tag::List(items)) if
                    items.iter().any(|tag| matches!(tag, Tag::String(feature) if feature != &"minecraft:vanilla")));
            }
            summaries.push(summary);
        }
        summaries.sort_by(LevelSummary::compare);
        summaries
    }
}

pub struct LevelStorageAccess {
    pub directory: LevelDirectory,
    lock: Option<SessionLock>,
    parent: LevelStorageSource,
}

fn modification_time(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).ok()?.modified().ok()
}

fn epoch_millis(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(value) => value.as_millis().min(i64::MAX as u128) as i64,
        Err(value) => -(value.duration().as_millis().min(i64::MAX as u128) as i64),
    }
}

impl LevelStorageAccess {
    fn check_lock(&self) -> io::Result<()> {
        if self
            .lock
            .as_ref()
            .map(|lock| lock.guards(&self.directory.0))
            .transpose()?
            .unwrap_or(false)
        {
            Ok(())
        } else {
            Err(io::Error::other("world session lock was replaced"))
        }
    }
    pub fn has_world_data(&self) -> bool {
        self.directory.data_file().is_file() || self.directory.old_data_file().is_file()
    }
    pub fn read_data(&self, fallback: bool) -> io::Result<Compound> {
        self.check_lock()?;
        let path = if fallback {
            self.directory.old_data_file()
        } else {
            self.directory.data_file()
        };
        let mut root = level::read_gzip(&path)?;
        match root.remove("Data") {
            Some(Tag::Compound(data)) => Ok(data),
            _ => Err(invalid("missing level Data compound")),
        }
    }
    pub fn read_data_with_fallback(&self) -> io::Result<Compound> {
        self.read_data(false).or_else(|primary| {
            self.read_data(true).map_err(|old| {
                invalid(format!(
                    "primary level data: {primary}; backup level data: {old}"
                ))
            })
        })
    }
    pub fn save_level_data(&self, data: &Compound) -> io::Result<()> {
        self.check_lock()?;
        let mut root = Compound::new();
        root.insert("Data", Tag::Compound(data.clone()));
        let bytes = nbt::encode_gzip_save(&root)?;
        let current = self.directory.data_file();
        if current.is_file() {
            atomic_write(&self.directory.old_data_file(), &fs::read(&current)?)?;
        }
        atomic_write(&current, &bytes)
    }
    pub fn dimension_path(&self, id: &str) -> io::Result<PathBuf> {
        level::dimension_path(&self.directory.0, id)
    }
    pub fn rename_level(&self, name: &str, drop_player: bool) -> io::Result<()> {
        let mut data = self.read_data(false)?;
        data.insert("LevelName", Tag::String(name.trim().into()));
        if drop_player {
            data.remove("singleplayer_uuid");
        }
        self.save_level_data(&data)
    }
    pub fn restore_level_data_from_old(&self) -> io::Result<()> {
        self.check_lock()?;
        self.read_data(true)?;
        atomic_write(
            &self.directory.data_file(),
            &fs::read(self.directory.old_data_file())?,
        )
    }
    pub fn parent(&self) -> &LevelStorageSource {
        &self.parent
    }
    pub fn level_id(&self) -> Option<&str> {
        self.directory.directory_name()
    }
    pub fn resource_path(&self, resource: LevelResource) -> PathBuf {
        self.directory.path(resource)
    }
    pub fn icon_file(&self) -> Option<PathBuf> {
        self.check_lock().ok().map(|()| self.directory.icon_file())
    }
    pub fn file_modification_time(&self, fallback: bool) -> Option<SystemTime> {
        modification_time(&if fallback {
            self.directory.old_data_file()
        } else {
            self.directory.data_file()
        })
    }

    pub fn release_temporarily_and_run(
        &mut self,
        work: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<()> {
        self.check_lock()?;
        drop(self.lock.take());
        let result = work();
        let lock = match SessionLock::try_existing(&self.directory.0) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                SessionLock::create_new(&self.directory.0)
            }
            result => result,
        }?;
        self.lock = Some(lock);
        result
    }

    pub fn estimate_disk_space(&self) -> u64 {
        #[cfg(target_os = "linux")]
        if let Ok(stats) = nix::sys::statvfs::statvfs(&self.directory.0) {
            return stats
                .blocks_available()
                .saturating_mul(stats.fragment_size());
        }
        i64::MAX as u64
    }

    pub fn check_for_low_disk_space(&self) -> bool {
        self.estimate_disk_space() < 64 * 1024 * 1024
    }

    pub fn make_world_backup(&self, formatted_time: &str) -> io::Result<(PathBuf, u64)> {
        self.check_lock()?;
        if formatted_time.is_empty()
            || !formatted_time
                .bytes()
                .all(|c| c.is_ascii_digit() || b"+-_".contains(&c))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid backup timestamp",
            ));
        }
        let id = self
            .level_id()
            .ok_or_else(|| invalid("level has no directory name"))?;
        fs::create_dir_all(self.parent.backup_path())?;
        let staging = tempfile::tempdir_in(self.parent.backup_path())?;
        let root = staging.path().join(id);
        fs::create_dir(&root)?;
        let mut pending = vec![(self.directory.0.clone(), root)];
        while let Some((source, destination)) = pending.pop() {
            for entry in fs::read_dir(source)? {
                let entry = entry?;
                if entry.file_name() == LevelResource::LOCK_FILE.id() {
                    continue;
                }
                let target = destination.join(entry.file_name());
                let kind = entry.file_type()?;
                if kind.is_dir() {
                    fs::create_dir(&target)?;
                    pending.push((entry.path(), target));
                } else if kind.is_file() {
                    if fs::hard_link(entry.path(), &target).is_err() {
                        fs::copy(entry.path(), &target)?;
                    }
                } else {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "world backup entry is not a regular file",
                    ));
                }
            }
        }
        for suffix in 0..u32::MAX {
            let filename = if suffix == 0 {
                format!("{formatted_time}_{id}.zip")
            } else {
                format!("{formatted_time}_{id} ({suffix}).zip")
            };
            let path = self.parent.backup_path().join(filename);
            match crate::profiling::metrics::MetricsPersister::archive_zip(staging.path(), &path) {
                Ok(()) => return Ok((path.clone(), path.metadata()?.len())),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "world backup names exhausted",
        ))
    }

    pub fn delete_level(mut self) -> io::Result<()> {
        self.check_lock()?;
        for entry in fs::read_dir(&self.directory.0)? {
            let entry = entry?;
            if entry.file_name() == LevelResource::LOCK_FILE.id() {
                continue;
            }
            if entry.file_type()?.is_dir() {
                fs::remove_dir_all(entry.path())?;
            } else {
                fs::remove_file(entry.path())?;
            }
        }
        drop(self.lock.take());
        fs::remove_file(self.directory.lock_file())?;
        fs::remove_dir(&self.directory.0)
    }

    pub fn close(self) {}
}
