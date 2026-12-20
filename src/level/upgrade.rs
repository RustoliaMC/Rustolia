//! Offline, transactional upgrades of Anvil world saves.

#![forbid(unsafe_code)]

use super::{
    ANVIL_VERSION, LevelMetadata, LevelSource, SessionLock, check_directory, invalid, open_regular,
    read_gzip, read_nbt_file,
};
use crate::{
    dataconverter_core::{
        DataKind, SaveUpgradePipeline,
        adapter::{filefix_kind, unversioned_saved_payload},
        versions::CURRENT_VERSION,
    },
    filefix::{
        FileFixException, FileFixerUpper, UpgradeProgress,
        access::{ChunkNbt, CompressedNbt, DataFixer, DataType, MissingSeverity},
        vfs::CopyOnWriteFileSystem,
    },
    nbt::{self, Compound, Limits, Tag},
    nbt_tags_server::resources::Identifier,
    region::ChunkPos,
    storage::{RegionFile, RegionPos},
    world_level_chunks::storage::{LevelDirectory, TagValueInput, ValueInput},
};
use std::{
    ffi::OsStr,
    fs::{self, File},
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    sync::OnceLock,
};

static READ_PIPELINE: OnceLock<SaveUpgradePipeline> = OnceLock::new();

fn read_pipeline() -> io::Result<&'static SaveUpgradePipeline> {
    if let Some(pipeline) = READ_PIPELINE.get() {
        return Ok(pipeline);
    }
    let built = SaveUpgradePipeline::new().map_err(io::Error::other)?;
    let _ = READ_PIPELINE.set(built);
    Ok(READ_PIPELINE.get().expect("initialized read pipeline"))
}

/// Upgrade an older on-disk SavedData compound in memory to `CURRENT_VERSION`,
/// matching Vanilla/CanvasMC's lazy on-read DataFixer behavior on worlds whose
/// `level.dat` is already current while untouched `data/*.dat` files remain at
/// an earlier DataVersion (e.g. 26.2 = 4903). Future versions (`> CURRENT_VERSION`)
/// and missing/non-positive versions are returned untouched so callers reject them.
pub(crate) fn upgrade_saved_in_memory(path: &Path, mut root: Compound) -> io::Result<Compound> {
    let Some(&Tag::Int(from)) = root.get("DataVersion") else {
        return Ok(root);
    };
    if from <= 0 || from >= CURRENT_VERSION {
        return Ok(root);
    }
    if let Some(name) = path.file_name().and_then(OsStr::to_str)
        && let Some(kind_name) = saved_kind(path, name)
    {
        let kind = DataType::SavedData(kind_name);
        if filefix_kind(kind).is_ok() || unversioned_saved_payload(kind_name) {
            let fixer = read_pipeline()?.file_fixer();
            let Tag::Compound(fixed) =
                fixer.update(kind, Tag::Compound(root), from, CURRENT_VERSION)?
            else {
                return Err(invalid("converted saved data has no compound root"));
            };
            root = fixed;
        }
    }
    root.insert("DataVersion", Tag::Int(CURRENT_VERSION));
    Ok(root)
}

/// Upgrade an older on-disk Chunk, EntityChunk, PoiChunk, or Player compound in
/// memory to `CURRENT_VERSION`, matching Vanilla/CanvasMC lazy on-read DataFixer
/// upgrades. Future (`> CURRENT_VERSION`) or missing/non-positive versions pass
/// through untouched so callers fail closed.
pub(crate) fn upgrade_nbt_in_memory(root: Compound, kind: DataType) -> io::Result<Compound> {
    let Some(&Tag::Int(from)) = root.get("DataVersion") else {
        return Ok(root);
    };
    if from <= 0 || from >= CURRENT_VERSION {
        return Ok(root);
    }
    let fixer = read_pipeline()?.file_fixer();
    let Tag::Compound(mut fixed) =
        fixer.update(kind, Tag::Compound(root), from, CURRENT_VERSION)?
    else {
        return Err(invalid("converted NBT record has no compound root"));
    };
    fixed.insert("DataVersion", Tag::Int(CURRENT_VERSION));
    Ok(fixed)
}

pub(crate) fn upgrade_json_in_memory(
    root: serde_json::Value,
    kind: DataKind,
) -> io::Result<(serde_json::Value, bool)> {
    if !root.is_object() {
        return Err(invalid("expected a JSON object"));
    }
    let from = match root.get("DataVersion") {
        Some(version) => version
            .as_i64()
            .and_then(|n| i32::try_from(n).ok())
            .ok_or_else(|| invalid("invalid DataVersion"))?,
        None if kind == DataKind::Stats && root.get("stats").is_none() => 1343,
        None => return Ok((root, false)),
    };
    if from == CURRENT_VERSION {
        return Ok((root, false));
    }
    if from <= 0 || from > CURRENT_VERSION {
        return Err(invalid(format!(
            "unsupported data version {from}, expected <= {CURRENT_VERSION}"
        )));
    }

    let mut upgraded = read_pipeline()?
        .convert_json(kind, root, from, CURRENT_VERSION)
        .map_err(io::Error::other)?;
    upgraded["DataVersion"] = CURRENT_VERSION.into();
    Ok((upgraded, true))
}

#[test]
fn json_upgrade_validates_versions_and_accepts_unversioned_current_layouts() {
    use serde_json::json;

    for root in [
        json!([]),
        json!({"DataVersion": "4903", "stats": {}}),
        json!({"DataVersion": 4903.5, "stats": {}}),
        json!({"DataVersion": i64::MAX, "stats": {}}),
        json!({"DataVersion": 0, "stats": {}}),
        json!({"DataVersion": -1, "stats": {}}),
        json!({"DataVersion": CURRENT_VERSION + 1, "stats": {}}),
    ] {
        assert!(upgrade_json_in_memory(root, DataKind::Stats).is_err());
    }
    for (kind, root) in [
        (DataKind::Stats, json!({"stats": {}})),
        (
            DataKind::Stats,
            json!({"DataVersion": CURRENT_VERSION, "stats": {}}),
        ),
        (DataKind::Advancements, json!({"test:root": {"done": true}})),
    ] {
        assert_eq!(
            upgrade_json_in_memory(root.clone(), kind).unwrap(),
            (root, false)
        );
    }
}

const PENDING: &str = ".upgrade-ready";
const PENDING_CONTENTS: &[u8] = b"Rustolia world upgrade\n";

/// Upgrade an offline Anvil world and return its current metadata.
///
/// The original directory becomes a sibling with the suffix
/// `.upgrade-backup`. Publication uses an atomic
/// directory exchange on supported filesystems. Re-running an interrupted
/// upgrade can recover from the old metadata or discard an unpublished stage.
pub fn upgrade_world_save(world: impl AsRef<Path>) -> io::Result<LevelMetadata> {
    let world = world.as_ref();
    check_directory(world)?;
    let world = world.canonicalize()?;
    let parent = world
        .parent()
        .ok_or_else(|| invalid("world has no parent directory"))?;
    let mut backup_name = world
        .file_name()
        .ok_or_else(|| invalid("world has no directory name"))?
        .to_owned();
    backup_name.push(".upgrade-backup");
    let backup = parent.join(backup_name);

    // Serialize upgrades even when a legacy world has no session.lock yet.
    let parent_handle = File::open(parent)?;
    let _publication_lock = super::MarkerLock::acquire(parent_handle)?;
    let session = match SessionLock::try_existing(&world) {
        Ok(lock) => Some(lock),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };

    let (mut metadata, source) = load_metadata(&world)?;
    let source_kind = if source.ends_with("level.dat_old") {
        LevelSource::Backup
    } else {
        LevelSource::Primary
    };
    metadata.upgrade_source = Some(source_kind);
    let level = level_data(metadata.as_nbt())?;
    let from = metadata.data_version;
    let mut inventory = Vec::new();
    scan(&world, Path::new(""), &mut inventory)?;
    let mut needs_update = from < CURRENT_VERSION || source_kind == LevelSource::Backup;
    for path in &inventory {
        if let Some(store) = store(path)? {
            needs_update |=
                preflight(&world.join(path), &store).map_err(|error| at_path(path, error))?;
        }
    }

    let pending_live = pending_marker(&world)?;
    let pending_backup = match backup.symlink_metadata() {
        Ok(meta) if meta.is_dir() => pending_marker(&backup)?,
        Ok(_) => return Err(invalid("upgrade backup path is not a directory")),
        Err(e) if e.kind() == ErrorKind::NotFound => false,
        Err(e) => return Err(e),
    };
    if !needs_update {
        metadata.require_current()?;
        if pending_live {
            fs::remove_file(world.join(PENDING))?;
            sync_dir(&world)?;
        }
        return Ok(metadata);
    }
    if pending_live || (backup.try_exists()? && !pending_backup) {
        return Err(io::Error::new(
            ErrorKind::AlreadyExists,
            "world upgrade backup already exists",
        ));
    }

    let pipeline = SaveUpgradePipeline::new().map_err(io::Error::other)?;
    let fixer = pipeline.file_fixer();
    let temp = tempfile::tempdir_in(parent)?;
    let staged = temp.path().join("world");
    let mut cow = CopyOnWriteFileSystem::create(&world, &temp.path().join("cow"), |_| false)?;
    let original_bytes = fs::read(&source)?;
    if !cow.exists(Path::new("level.dat")) || source_kind == LevelSource::Backup {
        cow.write(Path::new("level.dat"), &original_bytes)?;
    }
    let layout = FileFixerUpper::default();
    let mut progress = UpgradeProgress::default();
    let displaced_player = if layout.requires_file_fixing(from) && from < 4772 {
        embedded_player(level, &pipeline, from)?
    } else {
        None
    };
    if layout.requires_file_fixing(from) || from < CURRENT_VERSION {
        layout
            .apply_file_fixers(&mut cow, from, CURRENT_VERSION, &fixer, &mut progress)
            .map_err(filefix_error)?;
        // Preserve outer metadata fields and retain the source level.dat.
        let mut root = metadata.as_nbt().clone();
        let fixed = read_gzip(cow.backing_file(Path::new("level.dat"))?)?;
        root.insert("Data", Tag::Compound(level_data(&fixed)?.clone()));
        compressed("level.dat").write(&mut cow, &root)?;
    }
    cow.write(Path::new("level.dat_old"), &original_bytes)?;
    if let Some((path, player)) = displaced_player
        && !cow.exists(&path)
    {
        compressed(&path).write(&mut cow, &player)?;
    }

    // The layout passes can move or create resources. Enumerate their final
    // paths and upgrade the contents in the same copy-on-write transaction.
    let layout_files = cow.collect_move_operations(Path::new(""));
    for file in layout_files
        .preexisting_files
        .into_iter()
        .chain(layout_files.copied_files)
    {
        let path = file.to;
        if let Some(store) = store(&path)? {
            upgrade_store(&mut cow, &path, &store, &fixer, level, &mut progress)
                .map_err(|error| at_path(&path, error))?;
        }
    }
    materialize(&cow, &staged)?;
    cow.close()?;
    let mut current = LevelMetadata::read(staged.join("level.dat"))?;
    current.require_current()?;
    current.upgrade_source = Some(source_kind);

    let staged_lock = SessionLock::create_new(&staged)?;
    let marker = File::create_new(staged.join(PENDING))?;
    use std::io::Write as _;
    (&marker).write_all(PENDING_CONTENTS)?;
    marker.sync_all()?;
    sync_dir(&staged)?;

    let _session = match session {
        Some(lock) => lock,
        None => SessionLock::create_new(&world)?,
    };
    if pending_backup {
        fs::rename(&backup, temp.path().join("interrupted"))?;
    }
    publish(&world, &staged, &backup)?;
    sync_dir(parent)?;
    fs::remove_file(world.join(PENDING))?;
    sync_dir(&world)?;
    drop(staged_lock);
    Ok(current)
}

fn load_metadata(world: &Path) -> io::Result<(LevelMetadata, PathBuf)> {
    let directory = LevelDirectory(world.to_owned());
    let read = |path: &Path| {
        let root = read_gzip(path)?;
        let level = level_data(&root)?;
        checked_version(level, -1)?;
        if let Some(Tag::Compound(version)) = level.get("Version") {
            check_version_field(version, "Id", 0)?;
        }
        if let Some(Tag::Compound(player)) = level.get("Player") {
            checked_version(player, -1)?;
        }
        let data = LevelMetadata::from_nbt(root)?;
        if data.series != "main" || data.storage_version != ANVIL_VERSION {
            return Err(io::Error::new(
                ErrorKind::Unsupported,
                "expected a main-series Anvil save",
            ));
        }
        Ok(data)
    };
    let primary = directory.data_file();
    match read(&primary) {
        Ok(data) => Ok((data, primary)),
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::InvalidData | ErrorKind::UnexpectedEof | ErrorKind::NotFound
            ) =>
        {
            let old = directory.old_data_file();
            read(&old).map(|data| (data, old)).map_err(|backup| {
                let kind = if backup.kind() == ErrorKind::NotFound {
                    error.kind()
                } else {
                    backup.kind()
                };
                io::Error::new(kind, format!("level.dat: {error}, level.dat_old: {backup}"))
            })
        }
        Err(error) => Err(error),
    }
}

fn level_data(root: &Compound) -> io::Result<&Compound> {
    match root.get("Data") {
        Some(Tag::Compound(data)) => Ok(data),
        _ => Err(invalid("missing level Data compound")),
    }
}

fn checked_version(data: &Compound, default: i32) -> io::Result<i32> {
    check_version_field(data, "DataVersion", default)
}

fn check_version_field(data: &Compound, key: &str, default: i32) -> io::Result<i32> {
    let version = match data.get(key) {
        None => return Ok(default),
        Some(Tag::Byte(_) | Tag::Short(_) | Tag::Int(_) | Tag::Long(_)) => {
            TagValueInput::without_context(data)
                .get_long(key)
                .ok_or_else(|| invalid("missing version number"))?
        }
        _ => return Err(invalid(format!("{key} must be an integer"))),
    };
    if version > i64::from(CURRENT_VERSION) {
        return Err(io::Error::new(
            ErrorKind::Unsupported,
            format!("{key} {version} exceeds {CURRENT_VERSION}"),
        ));
    }
    i32::try_from(version).map_err(|_| invalid(format!("{key} is out of range")))
}

fn scan(world: &Path, relative: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(world.join(relative))? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let path = relative.join(entry.file_name());
        if kind.is_dir() {
            scan(world, &path, files)?;
        } else if kind.is_file() {
            files.push(path);
        } else {
            return Err(invalid(format!(
                "unsupported save entry {}",
                path.display()
            )));
        }
    }
    Ok(())
}

enum Store {
    Player,
    Saved(Option<&'static str>),
    Region {
        region: RegionPos,
        kind: DataType,
        dimension: Identifier,
    },
}

fn store(path: &Path) -> io::Result<Option<Store>> {
    let Some(parent) = path.parent() else {
        return Ok(None);
    };
    let Some(name) = path.file_name().and_then(OsStr::to_str) else {
        return Ok(None);
    };
    if path.extension() == Some(OsStr::new("dat")) {
        if parent == Path::new("playerdata") || parent == Path::new("players/data") {
            return Ok(Some(Store::Player));
        }
        let in_saved_data = path.starts_with("data")
            || path.starts_with("saved_data")
            || parent.ancestors().any(|p| {
                p.file_name()
                    .is_some_and(|n| n == "data" || n == "saved_data")
            }) && (path.starts_with("dimensions")
                || path.starts_with("DIM-1")
                || path.starts_with("DIM1"));
        if in_saved_data {
            return Ok(Some(Store::Saved(saved_kind(path, name))));
        }
    }
    let kind = match parent.file_name().and_then(OsStr::to_str) {
        Some("region") => DataType::Chunk,
        Some("entities") => DataType::EntityChunk,
        Some("poi") => DataType::PoiChunk,
        _ => return Ok(None),
    };
    let dimension_dir = parent.parent().unwrap_or(Path::new(""));
    let dimension = match dimension_dir.to_str() {
        Some("") => "minecraft:overworld".into(),
        Some("DIM-1") => "minecraft:the_nether".into(),
        Some("DIM1") => "minecraft:the_end".into(),
        _ => {
            let Ok(path) = dimension_dir.strip_prefix("dimensions") else {
                return Ok(None);
            };
            let mut components = path.iter();
            let namespace = components
                .next()
                .and_then(OsStr::to_str)
                .ok_or_else(|| invalid("missing dimension namespace"))?;
            let name = components
                .as_path()
                .to_str()
                .filter(|name| !name.is_empty())
                .ok_or_else(|| invalid("missing dimension name"))?;
            format!(
                "{namespace}:{}",
                name.replace(std::path::MAIN_SEPARATOR, "/")
            )
        }
    };
    if name.ends_with(".mcr") {
        return Err(io::Error::new(
            ErrorKind::Unsupported,
            "McRegion files require Anvil conversion",
        ));
    }
    let Some(stem) = name.strip_suffix(".mca") else {
        return Ok(None);
    };
    let mut parts = stem.split('.');
    let region = match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some("r"), Some(x), Some(z), None) => RegionPos {
            x: x.parse()
                .map_err(|_| invalid("invalid region X coordinate"))?,
            z: z.parse()
                .map_err(|_| invalid("invalid region Z coordinate"))?,
        },
        _ => return Err(invalid("invalid Anvil region filename")),
    };
    if name != region.name() {
        return Err(invalid("noncanonical Anvil region filename"));
    }
    let dimension =
        Identifier::parse(&dimension).ok_or_else(|| invalid("invalid dimension identifier"))?;
    Ok(Some(Store::Region {
        region,
        kind,
        dimension,
    }))
}

fn saved_kind(path: &Path, name: &str) -> Option<&'static str> {
    // A foreign namespace owns its own schema. Maintain its bytes.
    if let Some(parent) = path.parent()
        && let Some(data) = parent.ancestors().find(|p| {
            p.file_name()
                .is_some_and(|n| n == "data" || n == "saved_data")
        })
        && let Ok(relative) = path.strip_prefix(data)
        && let Some(namespace) = relative.iter().next()
        && relative.components().count() > 1
        && namespace != "minecraft"
    {
        return None;
    }
    match name {
        "random_sequences.dat" => Some("random_sequences"),
        "scoreboard.dat" => Some("scoreboard"),
        "raids.dat" | "raids_end.dat" => Some("raids"),
        "idcounts.dat" | "map_index.dat" | "last_id.dat" => Some("map_index"),
        "chunks.dat" | "tickets.dat" | "chunk_tickets.dat" => Some("tickets"),
        "world_border.dat" => Some("world_border"),
        _ if name
            .strip_prefix("map_")
            .and_then(|n| n.strip_suffix(".dat"))
            .is_some_and(|n| n.parse::<i32>().is_ok())
            || path.parent().and_then(Path::file_name) == Some(OsStr::new("maps"))
            || name == "map_data.dat" =>
        {
            Some("map_data")
        }
        _ if name.starts_with("command_storage_")
            || path.parent().and_then(Path::file_name) == Some(OsStr::new("command_storage")) =>
        {
            Some("command_storage")
        }
        _ => {
            let stem = name.strip_suffix(".dat")?;
            [
                "world_gen_settings",
                "game_rules",
                "world_clocks",
                "weather",
                "scheduled_events",
                "wandering_trader",
                "custom_boss_events",
                "ender_dragon_fight",
                "stopwatches",
            ]
            .into_iter()
            .find(|kind| *kind == stem)
        }
    }
}

fn preflight(path: &Path, store: &Store) -> io::Result<bool> {
    match store {
        Store::Player | Store::Saved(_) => {
            let root = read_nbt_file(path, Limits::uncompressed(), matches!(store, Store::Player))?;
            let version = checked_version(&root, -1)?;
            Ok(!matches!(store, Store::Saved(None)) && version < CURRENT_VERSION)
        }
        Store::Region { region, .. } => {
            let mut input = RegionFile::open(
                path.parent()
                    .ok_or_else(|| invalid("missing region directory"))?,
                *region,
            )?;
            Ok(!old_chunks(&mut input)?.is_empty())
        }
    }
}

fn old_chunks(input: &mut RegionFile) -> io::Result<Vec<ChunkPos>> {
    let mut old = Vec::new();
    let positions: Vec<_> = input.entries().map(|record| record.chunk).collect();
    for position in positions {
        let raw = input
            .read(position)?
            .ok_or_else(|| invalid("region entry disappeared"))?;
        let root =
            nbt::read_file(&raw, Limits::uncompressed()).map_err(|e| invalid(e.to_string()))?;
        if checked_version(&root, -1)? < CURRENT_VERSION {
            old.push(position);
        }
    }
    Ok(old)
}

fn upgrade_store(
    cow: &mut CopyOnWriteFileSystem,
    path: &Path,
    store: &Store,
    fixer: &dyn DataFixer,
    level: &Compound,
    progress: &mut UpgradeProgress,
) -> io::Result<()> {
    let kind = match store {
        Store::Region {
            region,
            kind,
            dimension,
        } => {
            let directory = path
                .parent()
                .ok_or_else(|| invalid("missing region directory"))?;
            // The region and each external stream can have different backing
            // paths after a file fix, so open them with their logical names.
            let preview = tempfile::tempdir_in(cow.scratch())?;
            link_or_copy(cow.backing_file(path)?, &preview.path().join(region.name()))?;
            let mut input = RegionFile::open(preview.path(), *region)?;
            for record in input.entries().filter(|record| record.external) {
                let name = format!("c.{}.{}.mcc", record.chunk.x, record.chunk.z);
                link_or_copy(
                    cow.backing_file(&directory.join(&name))?,
                    &preview.path().join(name),
                )?;
            }
            let positions = old_chunks(&mut input)?;
            if positions.is_empty() {
                return Ok(());
            }
            let context = chunk_context(level, dimension);
            let resource = ChunkNbt {
                path: directory.to_owned(),
                kind: *kind,
                target_version: CURRENT_VERSION,
            };
            resource
                .update_region(
                    cow,
                    fixer,
                    *region,
                    &context,
                    !progress.suppress_below_zero_generation,
                    |_, chunk| Ok(chunk),
                    &positions,
                )
                .map_err(filefix_error)?;
            progress.finished_operations += positions.len();
            return Ok(());
        }
        Store::Player => DataType::Player,
        Store::Saved(Some(kind)) => DataType::SavedData(kind),
        Store::Saved(None) => return Ok(()),
    };

    let mut root = read_nbt_file(
        cow.backing_file(path)?,
        Limits::uncompressed(),
        kind == DataType::Player,
    )?;
    let from = checked_version(&root, -1)?;
    if from < CURRENT_VERSION {
        if filefix_kind(kind).is_ok()
            || matches!(kind, DataType::SavedData(name) if unversioned_saved_payload(name))
        {
            let Tag::Compound(fixed) =
                fixer.update(kind, Tag::Compound(root), from, CURRENT_VERSION)?
            else {
                return Err(invalid("converted file has no compound root"));
            };
            root = fixed;
        }
        root.insert("DataVersion", Tag::Int(CURRENT_VERSION));
        compressed(path).write(cow, &root)?;
    }
    Ok(())
}

fn chunk_context(level: &Compound, dimension: &Identifier) -> Compound {
    let name = dimension.as_str();
    let configured = match level.get("WorldGenSettings") {
        Some(Tag::Compound(settings)) => {
            let dimensions = match settings.get("dimensions") {
                Some(Tag::Compound(dimensions)) => dimensions.get(name),
                _ => None,
            };
            match dimensions {
                Some(Tag::Compound(entry)) => match entry.get("generator") {
                    Some(Tag::Compound(generator)) => generator.get("type"),
                    _ => None,
                },
                _ => None,
            }
        }
        _ => None,
    };
    let generator = match (configured, name, level.get("generatorName")) {
        (Some(Tag::String(id)), _, _) => id.clone(),
        (_, "minecraft:overworld", Some(Tag::String(id))) if id == &"flat" => {
            "minecraft:flat".into()
        }
        (_, "minecraft:overworld", Some(Tag::String(id))) if id == &"debug_all_block_states" => {
            "minecraft:debug".into()
        }
        _ => "minecraft:noise".into(),
    };
    [
        ("dimension", Tag::String(name.into())),
        ("level_identifier", Tag::String(name.into())),
        ("generator", Tag::String(generator)),
    ]
    .into_iter()
    .collect()
}

fn embedded_player(
    level: &Compound,
    pipeline: &SaveUpgradePipeline,
    from: i32,
) -> io::Result<Option<(PathBuf, Compound)>> {
    let Some(Tag::Compound(player)) = level.get("Player") else {
        return Ok(None);
    };
    let from = checked_version(player, from)?;
    let mut player = pipeline
        .convert_compound(DataKind::Player, player.clone(), from, CURRENT_VERSION)
        .map_err(io::Error::other)?;
    let Some(Tag::IntArray(words)) = player.get("UUID") else {
        return Ok(None);
    };
    let &[a, b, c, d] = words.as_slice() else {
        return Err(invalid("invalid embedded player UUID"));
    };
    let (a, b, c, d) = (a as u32, b as u32, c as u32, d as u32);
    let name = format!(
        "{a:08x}-{:04x}-{:04x}-{:04x}-{:04x}{d:08x}.dat",
        b >> 16,
        b & 0xffff,
        c >> 16,
        c & 0xffff
    );
    player.insert("DataVersion", Tag::Int(CURRENT_VERSION));
    Ok(Some((Path::new("players/data").join(name), player)))
}

fn compressed(path: impl Into<PathBuf>) -> CompressedNbt {
    CompressedNbt::new(path.into(), MissingSeverity::Important)
}

fn materialize(cow: &CopyOnWriteFileSystem, staged: &Path) -> io::Result<()> {
    let files = cow.collect_move_operations(staged);
    fs::create_dir(staged)?;
    for directory in &files.directories {
        fs::create_dir(directory)?;
    }
    for file in files
        .preexisting_files
        .into_iter()
        .chain(files.copied_files)
    {
        if file.to == staged.join("session.lock") {
            continue;
        }
        fs::copy(file.from, &file.to)?;
        File::open(file.to)?.sync_all()?;
    }
    for directory in files.directories.iter().rev() {
        sync_dir(directory)?;
    }
    sync_dir(staged)
}

fn pending_marker(world: &Path) -> io::Result<bool> {
    let path = world.join(PENDING);
    match open_regular(&path, false) {
        Ok(file) if file.metadata()?.len() == PENDING_CONTENTS.len() as u64 => {
            use std::io::Read as _;
            let mut bytes = [0; PENDING_CONTENTS.len()];
            (&file).read_exact(&mut bytes)?;
            if bytes == PENDING_CONTENTS {
                Ok(true)
            } else {
                Err(invalid("invalid upgrade marker"))
            }
        }
        Ok(_) => Err(invalid("invalid upgrade marker")),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn publish(world: &Path, staged: &Path, backup: &Path) -> io::Result<()> {
    use nix::fcntl::{AT_FDCWD, RenameFlags, renameat2};
    renameat2(
        AT_FDCWD,
        staged,
        AT_FDCWD,
        backup,
        RenameFlags::RENAME_NOREPLACE,
    )?;
    sync_dir(
        world
            .parent()
            .ok_or_else(|| invalid("world has no parent"))?,
    )?;
    renameat2(
        AT_FDCWD,
        world,
        AT_FDCWD,
        backup,
        RenameFlags::RENAME_EXCHANGE,
    )?;
    Ok(())
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn publish(_: &Path, _: &Path, _: &Path) -> io::Result<()> {
    Err(io::Error::new(
        ErrorKind::Unsupported,
        "atomic directory exchange is unavailable",
    ))
}

fn sync_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    File::open(path)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn filefix_error(error: FileFixException) -> io::Error {
    match error {
        FileFixException::Aborted { cause, .. } => cause,
        error => io::Error::other(error),
    }
}

fn at_path(path: &Path, error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{}: {error}", path.display()))
}

fn link_or_copy(from: &Path, to: &Path) -> io::Result<()> {
    if fs::hard_link(from, to).is_err() {
        fs::copy(from, to)?;
    }
    Ok(())
}
