//! Offline, explicit import of one copied Java player into the lab wrapper.
//! No server is launched. The donor, its backup and world regions stay read-only.
use super::*;
use crate::player_data::{ImportIdentity, PlayerData, PlayerStore, player_path};

fn require_absent(path: &Path) -> io::Result<()> {
    match path.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
        Ok(_) => Err(invalid("conflicting lab marker or pending region recovery")),
    }
}

/// Import a specific current-version Java profile from the inner save of
/// a stopped disposable copy. The exact login mode, UUID and name remain
/// bound to the result. No profile remapping or backup fallback is attempted.
pub fn import_player(
    root: impl AsRef<Path>,
    mode: &str,
    uuid: &str,
    name: &str,
    registry: &RegistrySnapshot,
) -> io::Result<PathBuf> {
    if registry.protocol_version() != crate::protocol::VERSION
        || registry.data_version() != DATA_VERSION as u32
    {
        return Err(invalid("registry version does not match this build"));
    }
    let identity = ImportIdentity::parse(mode, uuid, name)?;
    let root = root.as_ref();
    level::check_directory(root)?;
    let marker = root.join("rustolia.copy");
    let lock = Save::lock_copy(&marker)?;
    for other in ["rustolia.flat", "rustolia.terrain"] {
        require_absent(&root.join(other))?;
    }
    let world = root.join("world");
    let session = SessionLock::try_existing(&world)?;
    let level = LevelSave::inspect(&world)?;
    if level.source != LevelSource::Primary {
        return Err(invalid(
            "repair copied level metadata before importing a player",
        ));
    }
    level.metadata.require_current()?;
    level::check_directory(&world.join("players"))?;
    level::check_directory(&world.join("players/data"))?;
    let mut player = PlayerData::read(player_path(&world, identity.uuid), identity.uuid)?;
    player.bind_import(&identity, registry)?;
    let [x, y, z] = player.pose.pos;
    if !crate::play::game::allowed(player.pose.pos) || !(-64.0..320.0).contains(&y) {
        return Err(invalid("copied player outside the supported overworld"));
    }
    let directory = level
        .dimensions
        .iter()
        .find(|d| d.id == player.dimension)
        .ok_or_else(|| invalid("missing copied player dimension"))?
        .region_dir();
    level::check_directory(&directory)?;
    require_absent(&directory.join(".rustolia-pair"))?;
    let pos = ChunkPos::new(x.floor() as i32 >> 4, z.floor() as i32 >> 4);
    let region = RegionPos::from(pos);
    if !directory.join(region.name()).symlink_metadata()?.is_file() {
        return Err(invalid("invalid region at copied player location"));
    }
    let mut file = RegionFile::open(&directory, region)?;
    if !file.entry(pos)?.is_some_and(|e| !e.external) {
        return Err(invalid("copied player needs an existing inline chunk"));
    }
    let chunk = file
        .read_chunk(pos)?
        .ok_or_else(|| invalid("missing copied player chunk"))?;
    Save::validate(&chunk, true)?;
    if !session.guards(&world)? {
        return Err(invalid("copied world lock was replaced"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let current = marker.symlink_metadata()?;
        let held = lock.file.metadata()?;
        if !current.is_file() || held.dev() != current.dev() || held.ino() != current.ino() {
            return Err(invalid("copied world marker was replaced"));
        }
    }
    let store = PlayerStore::open_disposable(root)?;
    let result = store.create_import(&player);
    drop(lock);
    result
}
