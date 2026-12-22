use super::{PlayerData, check_uuid, invalid};
use crate::level::{MountedJava, check_directory, open_regular, read_gzip};
use crate::nbt;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

mod statistics;

fn file_name(uuid: [u8; 16]) -> String {
    let id = format!("{:032x}", u128::from_be_bytes(uuid));
    format!(
        "{}-{}-{}-{}-{}.dat",
        &id[0..8],
        &id[8..12],
        &id[12..16],
        &id[16..20],
        &id[20..32]
    )
}

/// LevelResource.PLAYER_DATA_DIR in 26.3. The root can also be the lab
/// wrapper of a copied world. The two sets of profiles remain independent.
pub fn player_path(root: impl AsRef<Path>, uuid: [u8; 16]) -> PathBuf {
    root.as_ref().join("players/data").join(file_name(uuid))
}

impl PlayerData {
    pub(crate) fn profile_effects(&self) -> io::Result<crate::effects::ActiveEffects> {
        let mut effects = self.active_effects()?;
        effects.load_absorption(&self.root, false)?;
        Ok(effects)
    }

    pub(crate) fn set_profile_effects(
        &mut self,
        effects: &crate::effects::ActiveEffects,
    ) -> io::Result<()> {
        self.set_active_effects(effects)?;
        effects.save_absorption(&mut self.root, false);
        Ok(())
    }

    // A mounted animal is also mirrored in its rider's profile. Use the
    // native ownership check in set_native_mount to preserve foreign records.
    pub(crate) fn filter_native_mount(&mut self) -> io::Result<()> {
        use nbt::Tag;
        if let Some(Tag::Compound(vehicle)) = self.root.get("RootVehicle")
            && let Some(Tag::Compound(entity)) = vehicle.get("Entity")
            && entity.get("Bukkit.persist") == Some(&Tag::Byte(0))
        {
            self.set_native_mount(None)?;
        }
        Ok(())
    }

    pub fn read(path: impl AsRef<Path>, uuid: [u8; 16]) -> io::Result<Self> {
        let root = crate::level::upgrade::upgrade_nbt_in_memory(
            read_gzip(path.as_ref())?,
            crate::filefix::access::DataType::Player,
        )?;
        Self::from_nbt(root, uuid)
    }
}

const MARKERS: [(&str, &[u8]); 3] = [
    ("rustolia.terrain", crate::generation::MARKER),
    ("rustolia.flat", b"Rustolia disposable flat world v1\n"),
    ("rustolia.copy", crate::level::COPY_MARKER),
];

fn check_lab(root: &Path) -> io::Result<()> {
    check_directory(root)?;
    for (name, marker) in MARKERS {
        let file = match open_regular(&root.join(name), false) {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        let mut bytes = Vec::new();
        file.take(marker.len() as u64 + 1).read_to_end(&mut bytes)?;
        if bytes == marker {
            return Ok(());
        }
        return Err(invalid("invalid disposable world marker"));
    }
    Err(io::Error::new(
        ErrorKind::PermissionDenied,
        "player writes require a disposable world marker",
    ))
}

fn directory(path: &Path) -> io::Result<()> {
    match fs::create_dir(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => check_directory(path),
        Err(e) => Err(e),
    }
}

/// The owner must keep the lab's world lock for the lifetime of this store.
/// Operations within the store are serialized, including old-file rotation.
#[derive(Debug)]
pub struct PlayerStore {
    root: PathBuf,
    data: PathBuf,
    java: Option<Arc<MountedJava>>,
    writer: Mutex<()>,
}

impl PlayerStore {
    pub fn open_disposable(root: impl AsRef<Path>) -> io::Result<Self> {
        let root = root.as_ref();
        check_lab(root)?;
        let root = root.canonicalize()?;
        directory(&root.join("players"))?;
        directory(&root.join("players/data"))?;
        Ok(Self {
            data: root.join("players/data"),
            root,
            java: None,
            writer: Mutex::new(()),
        })
    }

    pub(crate) fn open_java(mount: Arc<MountedJava>) -> io::Result<Self> {
        mount.check()?;
        let root = mount.primary_path().to_owned();
        directory(&root.join("players"))?;
        let data = root.join("players/data");
        directory(&data)?;
        Ok(Self {
            root,
            data,
            java: Some(mount),
            writer: Mutex::new(()),
        })
    }

    pub(crate) fn flush_directory(&self) -> io::Result<()> {
        check_directory(&self.data)?;
        sync_directory(&self.data)?;
        let players = self.root.join("players");
        check_directory(&players)?;
        sync_directory(&players)?;
        Ok(())
    }

    fn paths(&self, uuid: [u8; 16]) -> io::Result<(PathBuf, PathBuf)> {
        check_uuid(uuid)?;
        if let Some(mount) = &self.java {
            mount.check()?;
        } else {
            check_lab(&self.root)?;
        }
        check_directory(&self.root.join("players"))?;
        check_directory(&self.data)?;
        let path = self.data.join(file_name(uuid));
        let backup = path.with_extension("dat_old");
        Ok((path, backup))
    }

    /// Missing and corrupt primary data can fall back to the old copy. Never
    /// substitute a backup after a UUID, version, permission or path failure.
    pub fn load(&self, uuid: [u8; 16]) -> io::Result<Option<PlayerData>> {
        let _guard = self
            .writer
            .lock()
            .map_err(|_| io::Error::other("player store poisoned"))?;
        self.load_current(uuid)
    }

    fn load_current(&self, uuid: [u8; 16]) -> io::Result<Option<PlayerData>> {
        let (path, backup) = self.paths(uuid)?;
        if let Some(data) = Self::load_pair(&path, &backup, uuid)? {
            return Ok(Some(data));
        }
        if self.java.is_none() {
            return Ok(None);
        }
        let legacy = self.root.join("playerdata");
        match check_directory(&legacy) {
            Ok(()) => {
                let path = legacy.join(file_name(uuid));
                Self::load_pair(&path, &path.with_extension("dat_old"), uuid)
            }
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Route by the offline profile's saved dimension, but defer consuming it
    /// until admission, inventory and all other live login checks succeed.
    pub(crate) fn load_login(
        &self,
        uuid: [u8; 16],
        name: &str,
        online: bool,
    ) -> io::Result<Option<PlayerData>> {
        let _guard = self
            .writer
            .lock()
            .map_err(|_| io::Error::other("player store poisoned"))?;
        let current = self.load_current(uuid)?;
        if current.is_some() || !online {
            return Ok(current);
        }
        let Ok(offline) = crate::protocol::Profile::offline(name) else {
            return Ok(None);
        };
        if offline.id == uuid {
            return Ok(None);
        }
        Ok(self.offline_candidate(offline.id)?.map(|(_, data)| data))
    }

    fn offline_candidate(&self, uuid: [u8; 16]) -> io::Result<Option<(PathBuf, PlayerData)>> {
        let (path, backup) = self.paths(uuid)?;
        // A consumed primary must never allow a second claim via its old copy.
        for source in [&path, &backup] {
            match offline_marker(source).symlink_metadata() {
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(e) => return Err(e),
                Ok(_) => {
                    return Err(io::Error::new(
                        ErrorKind::AlreadyExists,
                        "offline profile already claimed",
                    ));
                }
            }
        }
        Self::read_pair(&path, &backup, uuid)
    }

    pub(crate) fn migrate_login(&self, data: &PlayerData) -> io::Result<()> {
        let name = data
            .name
            .as_deref()
            .ok_or_else(|| invalid("missing login name"))?;
        let offline = crate::protocol::Profile::offline(name)?;
        let _guard = self
            .writer
            .lock()
            .map_err(|_| io::Error::other("player store poisoned"))?;
        if self.load_current(data.uuid)?.is_some() {
            return Err(io::Error::new(
                ErrorKind::AlreadyExists,
                "login profile already exists",
            ));
        }
        let (source, mut original) = self
            .offline_candidate(offline.id)?
            .ok_or_else(|| invalid("missing offline profile"))?;
        original.rebind_login(data.uuid, name)?;
        if original.as_nbt() != data.as_nbt() {
            return Err(invalid("offline profile changed during login"));
        }
        // Reserve the archive without overwriting an earlier claim. The source
        // remains readable until the authenticated copy is durable.
        let marker = offline_marker(&source);
        fs::hard_link(&source, &marker)?;
        if let Err(error) = self.publish_new(data) {
            let _ = fs::remove_file(&marker);
            return Err(error);
        }
        fs::remove_file(source)?;
        sync_directory(&self.data)
    }

    fn load_pair(path: &Path, backup: &Path, uuid: [u8; 16]) -> io::Result<Option<PlayerData>> {
        Ok(Self::read_pair(path, backup, uuid)?.map(|(_, data)| data))
    }

    fn read_pair(
        path: &Path,
        backup: &Path,
        uuid: [u8; 16],
    ) -> io::Result<Option<(PathBuf, PlayerData)>> {
        match PlayerData::read(path, uuid) {
            Ok(data) => Ok(Some((path.to_owned(), data))),
            Err(error) if recoverable(&error) => match PlayerData::read(backup, uuid) {
                Ok(data) => Ok(Some((backup.to_owned(), data))),
                Err(e) if e.kind() == ErrorKind::NotFound => {
                    if error.kind() == ErrorKind::NotFound {
                        Ok(None)
                    } else {
                        Err(error)
                    }
                }
                Err(e) => Err(e),
            },
            Err(e) => Err(e),
        }
    }

    /// One-shot import. Existing primary, backup, symlink or broken link
    /// blocks the operation, without attempting ordinary backup rotation.
    pub(crate) fn create_import(&self, data: &PlayerData) -> io::Result<PathBuf> {
        if !data.is_imported() {
            return Err(invalid("expected bound import profile"));
        }
        let _guard = self
            .writer
            .lock()
            .map_err(|_| io::Error::other("player store poisoned"))?;
        self.publish_new(data)
    }

    fn publish_new(&self, data: &PlayerData) -> io::Result<PathBuf> {
        let (path, backup) = self.paths(data.uuid)?;
        for candidate in [&path, &backup] {
            match candidate.symlink_metadata() {
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => return Err(error),
                Ok(_) => {
                    return Err(io::Error::new(
                        ErrorKind::AlreadyExists,
                        "a local profile or its backup already exists",
                    ));
                }
            }
        }
        let bytes = nbt::encode_gzip_save(data.as_nbt())?;
        let parent = path.parent().expect("player data directory");
        let (stage, mut file) = Temp::create(parent)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        fs::hard_link(&stage.0, &path)?;
        drop(stage);
        sync_directory(parent)?;
        Ok(path)
    }

    /// Stage and fsync the new bytes, then publish the previous primary as a
    /// backup without first removing the primary. If only a valid backup is
    /// available preserve it and retain the damaged primary for inspection.
    pub fn save(&self, data: &PlayerData) -> io::Result<()> {
        let bytes = nbt::encode_gzip_save(data.as_nbt())?;
        let _guard = self
            .writer
            .lock()
            .map_err(|_| io::Error::other("player store poisoned"))?;
        let (path, backup) = self.paths(data.uuid)?;
        let parent = path.parent().expect("player data directory");
        // Validate both paths before rotating. In particular a foreign UUID
        // or incompatible version must never be replaced by a new login.
        let primary = PlayerData::read(&path, data.uuid);
        let has_backup = match PlayerData::read(&backup, data.uuid) {
            Ok(_) => true,
            Err(e) if e.kind() == ErrorKind::NotFound => false,
            Err(e) if primary.is_ok() && recoverable(&e) => false,
            Err(e) => return Err(e),
        };
        let previous = match primary {
            Ok(_) => Some(backup),
            Err(e) if e.kind() == ErrorKind::NotFound => None,
            Err(e) if has_backup && recoverable(&e) => {
                Some(path.with_extension(format!("dat_corrupted_{}", nonce()?)))
            }
            Err(e) => return Err(e),
        };
        let (stage, mut file) = Temp::create(parent)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        if let Some(destination) = previous {
            let prior = Temp::link(&path, parent)?;
            fs::rename(&prior.0, destination)?;
            sync_directory(parent)?;
            fs::rename(&stage.0, &path)?;
        } else {
            // First save must fail rather than clobber a competing create.
            fs::hard_link(&stage.0, &path)?;
        }
        drop(stage);
        sync_directory(parent)
    }
}

fn offline_marker(source: &Path) -> PathBuf {
    let mut path = source.as_os_str().to_owned();
    path.push(".offline-read");
    path.into()
}

fn recoverable(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::NotFound | ErrorKind::InvalidData | ErrorKind::UnexpectedEof
    )
}

fn nonce() -> io::Result<String> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
    Ok(format!("{:032x}", u128::from_be_bytes(bytes)))
}

fn sync_directory(_parent: &Path) -> io::Result<()> {
    #[cfg(unix)]
    File::open(_parent)?.sync_all()?;
    Ok(())
}

struct Temp(PathBuf);

impl Temp {
    fn create(directory: &Path) -> io::Result<(Self, File)> {
        let path = directory.join(format!(".player-{}.tmp", nonce()?));
        let file = File::create_new(&path)?;
        Ok((Self(path), file))
    }

    fn link(source: &Path, directory: &Path) -> io::Result<Self> {
        let path = directory.join(format!(".backup-{}.tmp", nonce()?));
        fs::hard_link(source, &path)?;
        Ok(Self(path))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, data: &PlayerData) -> io::Result<()> {
        fs::write(path, nbt::encode_gzip_save(data.as_nbt())?)
    }

    #[test]
    fn offline_migration_respects_mode_identity_backups_and_collisions() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let store = PlayerStore::open_java(MountedJava::primary(root.path())?)?;
        let offline = crate::protocol::Profile::offline("Steve")?.id;
        let online = [7; 16];
        let candidate = PlayerData::new_creative("Steve", offline, Default::default())?;
        let (source, old) = store.paths(offline)?;
        let (dest, backup) = store.paths(online)?;
        write(&old, &candidate)?;
        assert!(store.load_login(online, "Steve", false)?.is_none());
        let load = || store.load_login(online, "Steve", true);
        let mut data = load()?.unwrap();
        data.rebind_login(online, "Steve")?;
        let marker = offline_marker(&old);
        fs::write(&marker, b"claimed")?;
        assert_eq!(
            store.migrate_login(&data).unwrap_err().kind(),
            ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&marker)?, b"claimed");
        assert!(!dest.exists());
        fs::remove_file(&marker)?;
        let existing = PlayerData::new_creative("Other", online, Default::default())?;
        write(&backup, &existing)?;
        assert_eq!(load()?.unwrap().as_nbt(), existing.as_nbt());
        assert!(store.migrate_login(&data).is_err());
        assert!(old.exists() && !marker.exists());
        fs::remove_file(&backup)?;
        write(&source, &existing)?;
        assert_eq!(load().unwrap_err().kind(), ErrorKind::InvalidInput);
        write(
            &source,
            &PlayerData::new_creative("Other", offline, Default::default())?,
        )?;
        assert!(store.migrate_login(&data).is_err());
        assert!(!dest.exists() && source.exists());
        fs::remove_file(&source)?;
        store.migrate_login(&data)?;
        assert!(marker.exists() && !old.exists());
        assert_eq!(
            PlayerData::read(marker, offline)?.as_nbt(),
            candidate.as_nbt()
        );
        assert_eq!(load()?.unwrap().as_nbt(), data.as_nbt());
        Ok(())
    }

    #[test]
    fn java_current_profiles_precede_legacy_per_uuid() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let legacy = root.path().join("playerdata");
        fs::create_dir(&legacy)?;
        fs::create_dir_all(root.path().join("players/data"))?;

        let shared = [1; 16];
        let current = PlayerData::new_creative("Current", shared, Default::default())?;
        let old = PlayerData::new_creative("Legacy", shared, Default::default())?;
        let current_path = player_path(root.path(), shared);
        let old_path = legacy.join(file_name(shared));
        write(&current_path, &current)?;
        write(&old_path, &old)?;
        let store = PlayerStore::open_java(MountedJava::primary(root.path())?)?;
        assert_eq!(store.load(shared)?.unwrap().as_nbt(), current.as_nbt());
        fs::rename(&current_path, current_path.with_extension("dat_old"))?;
        assert_eq!(store.load(shared)?.unwrap().as_nbt(), current.as_nbt());

        let legacy_only = [2; 16];
        let path = legacy.join(file_name(legacy_only));
        let old = PlayerData::new_creative("Legacy", legacy_only, Default::default())?;
        write(&path.with_extension("dat_old"), &old)?;
        let mut migrated = store.load(legacy_only)?.unwrap();
        assert_eq!(migrated.as_nbt(), old.as_nbt());
        migrated.set_name("Migrated")?;
        store.save(&migrated)?;
        assert_eq!(
            store.load(legacy_only)?.unwrap().as_nbt(),
            migrated.as_nbt()
        );
        assert_eq!(
            PlayerData::read(path.with_extension("dat_old"), legacy_only)?.as_nbt(),
            old.as_nbt()
        );

        fs::write(current_path, [0x1f, 0x8b])?;
        fs::remove_file(player_path(root.path(), shared).with_extension("dat_old"))?;
        assert_eq!(
            store.load(shared).unwrap_err().kind(),
            ErrorKind::InvalidData
        );
        Ok(())
    }

    #[test]
    fn corrupt_backup_is_replaced_when_saving_a_healthy_profile() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        fs::write(root.path().join(MARKERS[1].0), MARKERS[1].1)?;
        let uuid = [3; 16];
        let mut previous = PlayerData::new_creative("Alex", uuid, Default::default())?;
        previous.set_stack(0, Some(super::super::Item::new("stone", 1)?))?;
        let backup = player_path(root.path(), uuid).with_extension("dat_old");
        {
            let store = PlayerStore::open_disposable(root.path())?;
            store.save(&previous)?;
            fs::write(&backup, [0x1f, 0x8b])?;
            let mut session = store.load(uuid)?.unwrap();
            session.set_stack(0, Some(super::super::Item::new("stone", 2)?))?;
            store.save(&session)?;
        }

        let store = PlayerStore::open_disposable(root.path())?;
        assert_eq!(
            store.load(uuid)?.unwrap().hotbar[0].as_ref().unwrap().count,
            2
        );
        assert_eq!(PlayerData::read(backup, uuid)?.as_nbt(), previous.as_nbt());
        Ok(())
    }
}
