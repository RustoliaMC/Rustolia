//! The advancement and statistics directories belong beside shared player data.
//! Use the same lab lock, real directories and atomic publication as profiles.
use super::*;
use crate::crypto::sha256;

const MAX_BYTES: u64 = 8 * 1024 * 1024;

fn read_json(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let file = match open_regular(path, false) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(invalid("player JSON too large"));
    }
    Ok(Some(bytes))
}

impl PlayerStore {
    fn json_path(&self, uuid: [u8; 16], folder: &str) -> io::Result<PathBuf> {
        self.paths(uuid)?;
        let dir = self.root.join(folder);
        let dir = match check_directory(&dir) {
            Ok(()) => dir,
            Err(e) if e.kind() == ErrorKind::NotFound && self.java.is_some() => {
                // Existing Java worlds can still have root-level auxiliary data.
                let legacy = self.root.join(folder.trim_start_matches("players/"));
                match check_directory(&legacy) {
                    Ok(()) => legacy,
                    Err(e) if e.kind() == ErrorKind::NotFound => dir,
                    Err(e) => return Err(e),
                }
            }
            Err(e) if e.kind() == ErrorKind::NotFound => dir,
            Err(e) => return Err(e),
        };
        directory(&dir)?;
        Ok(dir.join(file_name(uuid)).with_extension("json"))
    }

    pub(crate) fn load_stats(&self, uuid: [u8; 16], name: &str) -> io::Result<Option<Vec<u8>>> {
        let _lock = self
            .writer
            .lock()
            .map_err(|_| invalid("player store poisoned"))?;
        let path = self.json_path(uuid, "players/stats")?;
        if let Some(bytes) = read_json(&path)? {
            return Ok(Some(bytes));
        }
        // PlayerList.locateStatsFile migrates legacy name-based files
        // only if the player's canonical path is absent.
        super::super::validate_name(name)?;
        let legacy = path.with_file_name(format!("{name}.json"));
        let Some(bytes) = read_json(&legacy)? else {
            return Ok(None);
        };
        fs::hard_link(&legacy, &path)?;
        fs::remove_file(legacy)?;
        sync_directory(path.parent().unwrap())?;
        Ok(Some(bytes))
    }

    pub(crate) fn load_advancements(&self, uuid: [u8; 16]) -> io::Result<Option<Vec<u8>>> {
        let _lock = self
            .writer
            .lock()
            .map_err(|_| invalid("player store poisoned"))?;
        read_json(&self.json_path(uuid, "players/advancements")?)
    }

    pub(crate) fn save_stats(
        &self,
        uuid: [u8; 16],
        prior: &mut Option<[u8; 32]>,
        bytes: &[u8],
    ) -> io::Result<()> {
        self.save_json(uuid, "players/stats", prior, bytes, sync_directory)
    }

    pub(crate) fn save_advancements(
        &self,
        uuid: [u8; 16],
        prior: &mut Option<[u8; 32]>,
        bytes: &[u8],
    ) -> io::Result<()> {
        self.save_json(uuid, "players/advancements", prior, bytes, sync_directory)
    }

    fn save_json(
        &self,
        uuid: [u8; 16],
        folder: &str,
        prior: &mut Option<[u8; 32]>,
        bytes: &[u8],
        sync: impl FnOnce(&Path) -> io::Result<()>,
    ) -> io::Result<()> {
        if bytes.len() as u64 > MAX_BYTES {
            return Err(invalid("player JSON too large"));
        }
        let _lock = self
            .writer
            .lock()
            .map_err(|_| invalid("player store poisoned"))?;
        let path = self.json_path(uuid, folder)?;
        let dir = path.parent().unwrap();
        if read_json(&path)?.as_deref().map(sha256) != *prior {
            return Err(invalid("player JSON changed while online"));
        }
        let (temp, mut file) = Temp::create(dir)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        if prior.is_some() {
            fs::rename(&temp.0, &path)?;
        } else {
            fs::hard_link(&temp.0, &path)?;
        }
        drop(temp);
        *prior = Some(sha256(bytes));
        sync(dir)
    }
}

#[test]
fn player_json_retries_a_changed_save_after_directory_sync_failure() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("rustolia.copy"), crate::level::COPY_MARKER)?;
    let store = PlayerStore::open_disposable(root.path())?;
    for folder in ["players/stats", "players/advancements"] {
        let uuid = [7; 16];
        let mut source = None;
        let failure = |_: &Path| Err(io::Error::other("injected directory sync failure"));
        assert!(
            store
                .save_json(uuid, folder, &mut source, b"{}", failure)
                .is_err()
        );
        assert_eq!(source, Some(sha256(b"{}")));
        assert!(
            store
                .save_json(uuid, folder, &mut source, br#"{"step":1}"#, failure)
                .is_err()
        );
        store.save_json(uuid, folder, &mut source, br#"{"step":2}"#, sync_directory)?;

        let path = store.json_path(uuid, folder)?;
        assert_eq!(fs::read(&path)?, br#"{"step":2}"#);
        fs::write(&path, b"{}")?;
        let before = source;
        assert!(
            store
                .save_json(uuid, folder, &mut source, br#"{"step":3}"#, sync_directory)
                .is_err()
        );
        assert_eq!(source, before);
        assert_eq!(fs::read(&path)?, b"{}");
    }
    Ok(())
}
