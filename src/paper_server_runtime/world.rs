use super::{Key, entity::EntityHandle, persistence::Compound, profile::ProfileId, util::BlockPos};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub const DATA_DIRECTORIES: [&str; 3] = ["region", "entities", "poi"];
pub const WORLD_METADATA: &str = "paper:metadata";
pub const WORLD_PDC: &str = "paper:persistent_data_container";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Environment {
    Normal,
    Nether,
    TheEnd,
    Custom,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldLoadingInfo {
    pub dimension: Key,
    pub environment: Environment,
    pub enabled: bool,
}

impl WorldLoadingInfo {
    pub fn new(dimension: Key, allow_nether: bool, allow_end: bool) -> Self {
        let (environment, enabled) = match dimension.as_str() {
            "minecraft:overworld" => (Environment::Normal, true),
            "minecraft:the_nether" => (Environment::Nether, allow_nether),
            "minecraft:the_end" => (Environment::TheEnd, allow_end),
            _ => (Environment::Custom, true),
        };
        Self {
            dimension,
            environment,
            enabled,
        }
    }

    pub fn world_name(&self, level_id: &str) -> String {
        match self.environment {
            Environment::Normal => level_id.to_owned(),
            Environment::Nether => format!("{level_id}_nether"),
            Environment::TheEnd => format!("{level_id}_the_end"),
            Environment::Custom => {
                let (namespace, path) = self.dimension.parts();
                format!("{level_id}_{namespace}_{path}")
            }
        }
    }
}

pub struct LoadedWorldData<O> {
    pub name: String,
    pub uuid: ProfileId,
    pub persistent_data: Option<Compound>,
    pub overrides: O,
}

pub trait WorldLoadHost {
    type Error;
    type World: Copy;
    type Overrides;
    type WorldGen;
    fn has_dimension_data(&self, dimension: &Key) -> bool;
    fn migrate_startup(&mut self, world: &WorldLoadingInfo, name: &str) -> Result<(), Self::Error>;
    fn load_data(
        &mut self,
        dimension: &Key,
        name: String,
    ) -> Result<LoadedWorldData<Self::Overrides>, Self::Error>;
    fn world_gen(
        &mut self,
        existing_dimension: Option<&Key>,
    ) -> Result<Self::WorldGen, Self::Error>;
    fn set_primary_metadata(&mut self, data: &LoadedWorldData<Self::Overrides>);
    fn force_upgrade(&mut self) -> Result<(), Self::Error>;
    fn create_level(
        &mut self,
        info: &WorldLoadingInfo,
        data: LoadedWorldData<Self::Overrides>,
        world_gen: Self::WorldGen,
    ) -> Result<Self::World, Self::Error>;
    fn prepare(&mut self, world: Self::World) -> Result<(), Self::Error>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadError<E> {
    MissingOverworld,
    Host(E),
}

pub fn load_initial_worlds<H: WorldLoadHost>(
    host: &mut H,
    level_id: &str,
    dimensions: &[WorldLoadingInfo],
    force_upgrade: bool,
) -> Result<Vec<H::World>, LoadError<H::Error>> {
    let primary = dimensions
        .iter()
        .find(|info| info.environment == Environment::Normal)
        .ok_or(LoadError::MissingOverworld)?;
    let mut worlds = Vec::new();
    for info in std::iter::once(primary).chain(
        dimensions
            .iter()
            .filter(|info| info.environment != Environment::Normal),
    ) {
        let existed = host.has_dimension_data(&info.dimension);
        if !info.enabled {
            continue;
        }
        let name = info.world_name(level_id);
        host.migrate_startup(info, &name).map_err(LoadError::Host)?;
        let data = host
            .load_data(&info.dimension, name)
            .map_err(LoadError::Host)?;
        let world_gen = host
            .world_gen(
                (info.environment != Environment::Normal && existed).then_some(&info.dimension),
            )
            .map_err(LoadError::Host)?;
        if info.environment == Environment::Normal {
            host.set_primary_metadata(&data);
        }
        if force_upgrade {
            host.force_upgrade().map_err(LoadError::Host)?;
        }
        worlds.push(
            host.create_level(info, data, world_gen)
                .map_err(LoadError::Host)?,
        );
    }
    for &world in &worlds {
        host.prepare(world).map_err(LoadError::Host)?;
    }
    Ok(worlds)
}

pub fn dimension_folder(root: &Path, dimension: &Key) -> Option<PathBuf> {
    let (namespace, name) = dimension.parts();
    let valid = |segment: &str| !segment.is_empty() && !matches!(segment, "." | "..");
    if !valid(namespace) || !name.split('/').all(valid) {
        return None;
    }
    Some(root.join("dimensions").join(namespace).join(name))
}

pub fn legacy_dimension_folders(root: &Path, dimension: &Key) -> Vec<PathBuf> {
    let mut candidates: Vec<_> = dimension_folder(root, dimension).into_iter().collect();
    let known = match dimension.as_str() {
        "minecraft:overworld" => Some(root.to_owned()),
        "minecraft:the_nether" => Some(root.join("DIM-1")),
        "minecraft:the_end" => Some(root.join("DIM1")),
        _ => None,
    };
    candidates.extend(known);
    candidates
}

pub fn legacy_uuid(bytes: &[u8]) -> Option<ProfileId> {
    bytes.get(..16)?.try_into().ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MigrationKind {
    Vanilla,
    CraftBukkit,
    ApiWorld,
}

pub const FILE_FIXER_INTRODUCTION_VERSION: i32 = 4772;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MigrationState {
    pub root_has_world_data: bool,
    pub separate_legacy_root: bool,
    pub has_paper_data: bool,
    pub dimension_exists: bool,
    pub root_data_version: i32,
}

impl MigrationState {
    pub fn startup_kind(self) -> Option<MigrationKind> {
        if !self.root_has_world_data {
            return None;
        }
        if self.separate_legacy_root {
            return Some(MigrationKind::CraftBukkit);
        }
        if self.has_paper_data
            || (!self.dimension_exists && self.root_data_version >= FILE_FIXER_INTRODUCTION_VERSION)
        {
            return None;
        }
        Some(MigrationKind::Vanilla)
    }
}

pub trait MigrationHost {
    type Error;
    fn inspect(&self, info: &WorldLoadingInfo, name: &str) -> Result<MigrationState, Self::Error>;
    fn startup_notice(&mut self) -> Result<(), Self::Error>;
    fn migrate(
        &mut self,
        kind: MigrationKind,
        info: &WorldLoadingInfo,
        name: &str,
    ) -> Result<(), Self::Error>;
    fn canvas_file_migration(
        &mut self,
        info: &WorldLoadingInfo,
        name: &str,
    ) -> Result<(), Self::Error>;
}

#[derive(Default)]
pub struct WorldFolderMigration {
    noticed: bool,
}

impl WorldFolderMigration {
    pub fn startup<H: MigrationHost>(
        &mut self,
        host: &mut H,
        info: &WorldLoadingInfo,
        name: &str,
    ) -> Result<(), H::Error> {
        if let Some(kind) = host.inspect(info, name)?.startup_kind() {
            if !self.noticed {
                self.noticed = true;
                host.startup_notice()?;
            }
            host.migrate(kind, info, name)?;
        }
        host.canvas_file_migration(info, name)
    }

    pub fn api_world<H: MigrationHost>(
        &mut self,
        host: &mut H,
        info: &WorldLoadingInfo,
        name: &str,
    ) -> Result<(), H::Error> {
        host.migrate(MigrationKind::ApiWorld, info, name)
    }
}

pub struct PaperWorldMetadata {
    uuid: ProfileId,
    pub dirty: bool,
}

impl PaperWorldMetadata {
    pub fn new(uuid: ProfileId) -> Self {
        Self { uuid, dirty: false }
    }
    pub fn uuid(&self) -> ProfileId {
        self.uuid
    }
    pub fn set(&mut self, uuid: ProfileId) {
        if self.uuid != uuid {
            self.uuid = uuid;
            self.dirty = true;
        }
    }
}

#[derive(Default)]
pub struct PaperWorldPdc {
    data: Compound,
    pub dirty: bool,
}

impl PaperWorldPdc {
    pub fn new(data: Compound) -> Self {
        Self { data, dirty: false }
    }
    pub fn data(&self) -> &Compound {
        &self.data
    }
    pub fn set_from(&mut self, source: &Compound) {
        if self.data != *source {
            self.data.clone_from(source);
            self.dirty = true;
        }
    }
}

pub fn flat_bedrock(
    pos: BlockPos,
    true_at_and_below: i32,
    false_at_and_above: i32,
    is_roof: bool,
    flat: bool,
    sample: impl FnOnce(BlockPos) -> f32,
) -> bool {
    let (lower, upper) = if flat {
        let cutoff = if is_roof {
            false_at_and_above.max(true_at_and_below).saturating_sub(1)
        } else {
            false_at_and_above.min(true_at_and_below)
        };
        (cutoff, cutoff)
    } else {
        (true_at_and_below, false_at_and_above)
    };
    if pos.y <= lower {
        return true;
    }
    if pos.y >= upper {
        return false;
    }
    let gradient = (f64::from(pos.y) - f64::from(lower)) / (f64::from(upper) - f64::from(lower));
    f64::from(sample(pos)) < 1.0 - gradient
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FallLocation {
    Generic,
    Ladder,
    Vines,
    WeepingVines,
    TwistingVines,
    Scaffolding,
    OtherClimbable,
    Water,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PaperCombatEntry<D> {
    pub source: D,
    pub damage: f32,
    pub fall_location: Option<FallLocation>,
    pub fall_distance: f32,
}

pub trait CombatTrackerHost<D> {
    type Component;
    fn entries(&self, entity: EntityHandle) -> &[PaperCombatEntry<D>];
    fn set_entries(&mut self, entity: EntityHandle, entries: Vec<PaperCombatEntry<D>>);
    fn significant_fall(&self, entity: EntityHandle) -> Option<&PaperCombatEntry<D>>;
    fn death_message(&self, entity: EntityHandle) -> Self::Component;
    fn reset(&mut self, entity: EntityHandle);
    fn state(&self, entity: EntityHandle) -> CombatState;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CombatState {
    pub in_combat: bool,
    pub taking_damage: bool,
    pub duration: i32,
    pub last_damage_time: i32,
}

pub fn required_features(enabled: &BTreeSet<Key>, known: &BTreeSet<Key>) -> BTreeSet<Key> {
    enabled.intersection(known).cloned().collect()
}

#[derive(Debug, Clone)]
pub struct WorldMigrationContext {
    pub base_root: PathBuf,
    pub target_dimension: PathBuf,
    pub world_name: String,
    pub stem: Key,
    pub dimension: Key,
}

impl WorldMigrationContext {
    pub fn target_data_root(&self) -> PathBuf {
        self.target_dimension.join("data")
    }
}

pub fn saved_data_path(data_root: &Path, data_type: &Key) -> Option<PathBuf> {
    let (namespace, path) = data_type.parts();
    if matches!(namespace, "." | "..")
        || path
            .split('/')
            .any(|component| matches!(component, "" | "." | ".."))
    {
        return None;
    }
    Some(data_root.join(namespace).join(format!("{path}.dat")))
}

pub fn find_saved_data(roots: &[PathBuf], key: &Key) -> Option<PathBuf> {
    roots
        .iter()
        .filter_map(|root| saved_data_path(root, key))
        .find(|path| path.is_file())
}

pub fn copy_saved_data(
    source_roots: &[PathBuf],
    target_root: &Path,
    key: &Key,
    overwrite: bool,
) -> std::io::Result<bool> {
    use std::{fs, io};
    let target = saved_data_path(target_root, key).ok_or(io::ErrorKind::InvalidInput)?;
    let Some(source) = find_saved_data(source_roots, key) else {
        return Ok(false);
    };
    if source == target || (!overwrite && target.is_file()) {
        return Ok(true);
    }
    let parent = target.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(parent)?;
    if overwrite {
        super::util_support::atomic_write(&target, |output| {
            io::copy(&mut fs::File::open(&source)?, output)?;
            Ok(())
        })?;
    } else {
        let mut from = fs::File::open(source)?;
        let mut output = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)?;
        let result = io::copy(&mut from, &mut output);
        drop(output);
        if let Err(error) = result {
            let _ = fs::remove_file(target);
            return Err(error);
        }
    }
    Ok(true)
}

pub fn migrate_world_config(source_root: &Path, target_dimension: &Path) -> std::io::Result<bool> {
    let source = source_root.join("paper-world.yml");
    let target = target_dimension.join("paper-world.yml");
    if !source.is_file() || target.exists() {
        return Ok(false);
    }
    std::fs::create_dir_all(target_dimension)?;
    super::util_support::atomic_move(&source, &target, false)?;
    Ok(true)
}

pub fn move_dimension_directories(source: &Path, target: &Path) -> std::io::Result<()> {
    if source == target {
        return Ok(());
    }
    if DATA_DIRECTORIES
        .iter()
        .any(|name| target.starts_with(source.join(name)))
    {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    for name in DATA_DIRECTORIES {
        let directory = source.join(name);
        if directory.exists() {
            merge_move(&directory, &target.join(name))?;
        }
    }
    Ok(())
}

fn merge_move(source: &Path, target: &Path) -> std::io::Result<()> {
    use std::{fs, io};
    if source.symlink_metadata()?.file_type().is_dir() {
        fs::create_dir_all(target)?;
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            merge_move(&entry.path(), &target.join(entry.file_name()))?;
        }
        return match fs::remove_dir(source) {
            Err(error) if error.kind() == io::ErrorKind::DirectoryNotEmpty => Ok(()),
            result => result,
        };
    }
    let parent = target.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(parent)?;
    super::util_support::atomic_move(source, target, false)
}

pub fn vanilla_saved_data_types(overworld: bool) -> impl Iterator<Item = &'static str> {
    [
        "world_gen_settings",
        "game_rules",
        "weather",
        "world_clocks",
    ]
    .into_iter()
    .chain(
        ["scheduled_events", "wandering_trader"]
            .into_iter()
            .filter(move |_| overworld),
    )
}

pub fn craftbukkit_saved_data_types(end: bool) -> impl Iterator<Item = &'static str> {
    [
        "game_rules",
        "weather",
        "scheduled_events",
        "wandering_trader",
        "chunk_tickets",
        "raids",
        "world_gen_settings",
        "world_clocks",
        "world_border",
    ]
    .into_iter()
    .chain(end.then_some("ender_dragon_fight"))
}

pub fn world_border_source(
    initial_explicit: Option<PathBuf>,
    root_owned: &[PathBuf],
    other_roots: &[PathBuf],
) -> Option<PathBuf> {
    if let Some(path) = initial_explicit.filter(|path| path.is_file()) {
        return Some(path);
    }
    root_owned
        .iter()
        .flat_map(|root| {
            ["minecraft/world_border.dat", "world_border.dat"].map(|name| root.join(name))
        })
        .find(|path| path.is_file())
        .or_else(|| find_saved_data(other_roots, &Key::parse("minecraft:world_border").ok()?))
}

pub struct MigrationLevelData<O> {
    pub overrides: O,
    pub persistent_data: Option<Compound>,
    pub explicit_paper_respawn_dimension: Option<Key>,
    pub vanilla_respawn_dimension: Key,
}

pub struct MigratedData<O> {
    pub uuid: Option<ProfileId>,
    pub overrides: Option<O>,
    pub persistent_data: Option<Compound>,
}

/// The host decodes and data-fixes level.dat and commits native saved-data
/// files while holding the appropriate world storage handle.
pub trait WorldMigrationStorage {
    type Overrides;
    fn read_fixed_level_data(
        &mut self,
        source: &Path,
    ) -> std::io::Result<MigrationLevelData<Self::Overrides>>;
    fn set_uninitialized(&mut self, overrides: &mut Self::Overrides);
    fn generate_uuid(&mut self) -> ProfileId;
    fn save(
        &mut self,
        target_data_root: &Path,
        data: MigratedData<Self::Overrides>,
    ) -> std::io::Result<()>;
    fn clear_legacy_pdc(&mut self, source: &Path) -> std::io::Result<()>;
    /// Releases the source-world storage handle and completes its removal.
    fn finish_legacy_import(&mut self, source: &Path) -> std::io::Result<()>;
}

fn overworld_data_roots(root: &Path) -> [PathBuf; 2] {
    [
        root.join("dimensions/minecraft/overworld/data"),
        root.join("data"),
    ]
}

fn add_distinct(roots: &mut Vec<PathBuf>, path: PathBuf) {
    if !roots.contains(&path) {
        roots.push(path);
    }
}

fn craftbukkit_dimension_roots(context: &WorldMigrationContext, source: &Path) -> Vec<PathBuf> {
    let has_root_data = source.join("data").is_dir()
        || source.join("paper-world.yml").is_file()
        || source.join("uid.dat").is_file()
        || DATA_DIRECTORIES
            .iter()
            .any(|name| source.join(name).is_dir());
    let mut roots = Vec::new();
    for root in dimension_folder(source, &context.stem)
        .into_iter()
        .chain(dimension_folder(source, &context.dimension))
        .chain(has_root_data.then(|| source.to_owned()))
        .chain(match context.stem.as_str() {
            "minecraft:the_nether" => Some(source.join("DIM-1")),
            "minecraft:the_end" => Some(source.join("DIM1")),
            _ => None,
        })
        .filter(|root| root.is_dir())
    {
        add_distinct(&mut roots, root);
    }
    roots
}

fn explicit_data_roots(source: &Path, dimensions: &[PathBuf]) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if dimensions.iter().any(|root| root == source) {
        roots.push(source.join("data"));
    }
    roots.extend(
        dimensions
            .iter()
            .filter(|root| *root != source)
            .map(|root| root.join("data")),
    );
    roots
}

fn read_uuid(root: &Path) -> Option<ProfileId> {
    use std::io::Read;
    let mut uuid = [0; 16];
    std::fs::File::open(root.join("uid.dat"))
        .ok()?
        .read_exact(&mut uuid)
        .ok()?;
    Some(uuid)
}

pub const WORLD_LEVEL_OVERRIDES: &str = "paper:level_overrides";

fn internal_saved_data(root: &Path, name: &str) -> std::io::Result<PathBuf> {
    let key = Key::parse(name).map_err(|_| std::io::ErrorKind::InvalidInput)?;
    saved_data_path(root, &key).ok_or_else(|| std::io::ErrorKind::InvalidInput.into())
}

fn copy_explicit(source: &Path, target: &Path) -> std::io::Result<()> {
    use std::{fs, io};
    if source == target {
        return Ok(());
    }
    fs::create_dir_all(target.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    super::util_support::atomic_write(target, |output| {
        io::copy(&mut fs::File::open(source)?, output)?;
        Ok(())
    })
}

fn delete_if_present(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

pub fn migrate_vanilla_world(
    context: &WorldMigrationContext,
    storage: &mut impl WorldMigrationStorage,
) -> std::io::Result<()> {
    let mut level = storage.read_fixed_level_data(&context.base_root)?;
    let is_overworld = context.dimension.as_str() == "minecraft:overworld";
    let target = context.target_data_root();
    let roots = overworld_data_roots(&context.base_root);
    let save_metadata = is_overworld && !internal_saved_data(&target, WORLD_METADATA)?.exists();
    if is_overworld {
        migrate_world_config(&context.base_root, &context.target_dimension)?;
    }
    let uuid = save_metadata
        .then(|| read_uuid(&context.base_root).unwrap_or_else(|| storage.generate_uuid()));

    for name in vanilla_saved_data_types(is_overworld) {
        let key = Key::parse(name).map_err(|_| std::io::ErrorKind::InvalidInput)?;
        copy_saved_data(&roots, &target, &key, false)?;
    }
    let create_overrides = !internal_saved_data(&target, WORLD_LEVEL_OVERRIDES)?.exists();
    if create_overrides
        && level.explicit_paper_respawn_dimension.is_none()
        && level.vanilla_respawn_dimension != context.dimension
    {
        storage.set_uninitialized(&mut level.overrides);
    }
    let pdc = if internal_saved_data(&target, WORLD_PDC)?.exists() {
        None
    } else {
        level.persistent_data
    };
    let clear_legacy_pdc = pdc.is_some();
    if uuid.is_some() || create_overrides || clear_legacy_pdc {
        storage.save(
            &target,
            MigratedData {
                uuid,
                overrides: create_overrides.then_some(level.overrides),
                persistent_data: pdc,
            },
        )?;
    }
    if save_metadata {
        delete_if_present(&context.base_root.join("uid.dat"))?;
    }
    if clear_legacy_pdc {
        storage.clear_legacy_pdc(&context.base_root)?;
    }
    if is_overworld {
        for name in vanilla_saved_data_types(true) {
            if internal_saved_data(&target, name)?.is_file() {
                delete_if_present(&internal_saved_data(&roots[1], name)?)?;
            }
        }
    }
    Ok(())
}

pub fn migrate_craftbukkit_world(
    context: &WorldMigrationContext,
    source: &Path,
    api_world: bool,
    storage: &mut impl WorldMigrationStorage,
) -> std::io::Result<()> {
    if api_world
        && (!source.is_dir()
            || (!source.join("level.dat").is_file() && !source.join("level.dat_old").is_file()))
    {
        return Ok(());
    }
    // The cleanup hook needs a separate legacy world. Never let it point at
    // the current world or at a root containing the destination.
    if std::fs::canonicalize(source)? == std::fs::canonicalize(&context.base_root)?
        || context.target_dimension.starts_with(source)
    {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    let target = context.target_data_root();
    let root_owned = overworld_data_roots(source);
    let dimension_roots = craftbukkit_dimension_roots(context, source);
    let explicit_roots = explicit_data_roots(source, &dimension_roots);
    let first_border = world_border_source(None, &explicit_roots, &[]);
    let level = storage.read_fixed_level_data(source)?;
    std::fs::create_dir_all(&target)?;
    for dimension_root in &dimension_roots {
        move_dimension_directories(dimension_root, &context.target_dimension)?;
    }
    migrate_world_config(source, &context.target_dimension)?;
    let mut saved_roots =
        explicit_data_roots(source, &craftbukkit_dimension_roots(context, source));
    for root in &root_owned {
        add_distinct(&mut saved_roots, root.clone());
    }

    let end = context.stem.as_str() == "minecraft:the_end";
    for name in craftbukkit_saved_data_types(end) {
        if name == "world_border" {
            if let Some(path) = world_border_source(first_border.clone(), &root_owned, &saved_roots)
            {
                copy_explicit(&path, &internal_saved_data(&target, name)?)?;
            }
        } else {
            let key = Key::parse(name).map_err(|_| std::io::ErrorKind::InvalidInput)?;
            copy_saved_data(&saved_roots, &target, &key, true)?;
        }
    }
    if !end {
        delete_if_present(&internal_saved_data(&target, "ender_dragon_fight")?)?;
    }
    let uuid = read_uuid(source).unwrap_or_else(|| storage.generate_uuid());
    storage.save(
        &target,
        MigratedData {
            uuid: Some(uuid),
            overrides: Some(level.overrides),
            persistent_data: level.persistent_data,
        },
    )?;
    storage.finish_legacy_import(source)
}
