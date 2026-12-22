//! Host-managed, UUID-keyed ServerOpList. Publish each change only after
//! replacing the file. Authorizations read a snapshot, never the filesystem.
use super::*;
use crate::level::{check_directory, open_regular};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::RwLock;

type Uuid = [u8; 16];

pub(super) fn format_uuid(uuid: Uuid) -> String {
    let id = format!("{:032x}", u128::from_be_bytes(uuid));
    format!(
        "{}-{}-{}-{}-{}",
        &id[..8],
        &id[8..12],
        &id[12..16],
        &id[16..20],
        &id[20..]
    )
}

impl PlayerSnapshot {
    pub fn uuid_string(&self) -> String {
        format_uuid(self.uuid)
    }
}

pub(crate) fn parse_uuid(text: &str) -> io::Result<Uuid> {
    if text.len() != 36
        || !text.bytes().enumerate().all(|(i, ch)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                ch == b'-'
            } else {
                ch.is_ascii_hexdigit()
            }
        })
    {
        return Err(invalid("invalid UUID in ops.json"));
    }
    u128::from_str_radix(&text.replace('-', ""), 16)
        .map(u128::to_be_bytes)
        .map_err(|_| invalid("invalid UUID in ops.json"))
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Entry {
    uuid: String,
    name: String,
    #[serde(default)]
    level: i32,
    #[serde(default, rename = "bypassesPlayerLimit")]
    bypass: bool,
    #[serde(flatten)]
    extra: serde_json::Map<String, serde_json::Value>,
}

#[derive(Clone, Default)]
struct Table {
    entries: BTreeMap<Uuid, Entry>,
    source: Option<Vec<u8>>,
}

impl Table {
    fn load(source: Option<Vec<u8>>) -> io::Result<Self> {
        let mut entries = BTreeMap::new();
        if let Some(bytes) = &source {
            for mut entry in serde_json::from_slice::<Vec<Entry>>(bytes).map_err(|e| {
                io::Error::new(io::ErrorKind::InvalidData, format!("invalid ops.json: {e}"))
            })? {
                let id = parse_uuid(&entry.uuid)?;
                entry.uuid = format_uuid(id);
                entry.level = entry.level.clamp(0, 4);
                // StoredUserList loads entries into a UUID map in array order.
                entries.insert(id, entry);
            }
        }
        Ok(Self { entries, source })
    }

    fn named(&self, name: &str) -> io::Result<Option<Uuid>> {
        let mut matches = self
            .entries
            .iter()
            .filter(|(_, op)| name.eq_ignore_ascii_case(&op.name));
        let id = matches.next().map(|(id, _)| *id);
        if matches.next().is_some() {
            return Err(invalid("ambiguous operator name"));
        }
        Ok(id)
    }
}

fn read(root: &Path) -> io::Result<Option<Vec<u8>>> {
    check_directory(root)?;
    match open_regular(&root.join("ops.json"), false) {
        Ok(mut file) => {
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)?;
            Ok(Some(bytes))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Loaded once at startup. `op-permission-level` only applies to new grants.
/// Store this in PlaySettings::operators to require explicit privileges.
pub struct Operators {
    root: Option<PathBuf>,
    grant_level: i32,
    table: RwLock<Arc<Table>>,
    writer: Mutex<()>,
}

impl Operators {
    pub fn empty(grant_level: i32) -> Self {
        Self {
            root: None,
            grant_level: grant_level.clamp(0, 4),
            table: Default::default(),
            writer: Mutex::new(()),
        }
    }

    pub fn load(root: impl AsRef<Path>, grant_level: i32) -> io::Result<Self> {
        let root = root.as_ref().canonicalize()?;
        Ok(Self {
            table: RwLock::new(Arc::new(Table::load(read(&root)?)?)),
            root: Some(root),
            ..Self::empty(grant_level)
        })
    }

    /// Level zero is distinct from absence for duplicate grants.
    pub fn level(&self, id: Uuid) -> Option<u8> {
        self.table
            .read()
            .unwrap()
            .entries
            .get(&id)
            .map(|op| op.level as u8)
    }

    pub(super) fn can_bypass_player_limit(&self, id: Uuid) -> bool {
        self.table
            .read()
            .unwrap()
            .entries
            .get(&id)
            .is_some_and(|op| op.bypass)
    }

    pub(super) fn bypass_count(&self) -> usize {
        self.table
            .read()
            .unwrap()
            .entries
            .values()
            .filter(|op| op.bypass)
            .count()
    }

    pub(super) fn spawn_protection_applies(&self, id: Uuid) -> bool {
        // DedicatedServer checks membership even for a level-zero operator.
        // Read both conditions from the same snapshot across live op changes.
        let table = self.table.read().unwrap();
        !table.entries.is_empty() && !table.entries.contains_key(&id)
    }

    /// Snapshot the ops file independently of online and visible players.
    pub fn profiles(&self) -> Vec<(Uuid, String)> {
        let table = self.table.read().unwrap().clone();
        table
            .entries
            .iter()
            .map(|(id, entry)| (*id, entry.name.clone()))
            .collect()
    }

    /// Positive IDs must still identify the exact login. OfflinePlayer uses
    /// -1 and supplies an explicit UUID, even when no name is known.
    pub fn set_player(
        &self,
        players: &PlayerEntities,
        id: i32,
        uuid: Uuid,
        grant: bool,
    ) -> io::Result<bool> {
        let name = match id {
            -1 => String::new(),
            1.. => players
                .operator_name(id, uuid)
                .ok_or_else(|| invalid("operator login unavailable"))?,
            _ => return Err(invalid("invalid operator login")),
        };
        self.update(&name, grant, true, Some(uuid))
            .map(|change| change.is_some())
    }

    pub(super) fn names(&self) -> Vec<String> {
        let table = self.table.read().unwrap().clone();
        table
            .entries
            .values()
            .map(|entry| entry.name.clone())
            .collect()
    }

    pub(super) fn update(
        &self,
        name: &str,
        grant: bool,
        verified: bool,
        resolved: Option<Uuid>,
    ) -> io::Result<Option<String>> {
        let _writer = self.writer.lock().unwrap();
        let current = self.table.read().unwrap().clone();
        let id = match resolved {
            Some(id) => id,
            None if !grant => match current.named(name)? {
                Some(id) => id,
                None => return Ok(None),
            },
            None if verified => {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "No verified profile was found for that name",
                ));
            }
            None => crate::protocol::Profile::offline(name)?.id,
        };
        if current.entries.contains_key(&id) == grant {
            return Ok(None);
        }
        let mut next = (*current).clone();
        if grant {
            next.entries.insert(
                id,
                Entry {
                    uuid: format_uuid(id),
                    name: name.to_owned(),
                    level: self.grant_level,
                    bypass: false,
                    extra: Default::default(),
                },
            );
        } else {
            next.entries.remove(&id);
        }
        if let Some(root) = self.root.as_deref() {
            let bytes = serde_json::to_vec_pretty(&next.entries.values().collect::<Vec<_>>())?;
            let mut stage = tempfile::NamedTempFile::new_in(root)?;
            stage.write_all(&bytes)?;
            stage.as_file().sync_all()?;
            if read(root)? != current.source {
                return Err(invalid(
                    "ops.json changed outside the server, restart before editing",
                ));
            }
            let path = root.join("ops.json");
            if current.source.is_some() {
                stage.persist(path)?;
            } else {
                stage.persist_noclobber(path)?;
            }
            next.source = Some(bytes);
        }
        *self.table.write().unwrap() = Arc::new(next);
        #[cfg(unix)]
        if let Some(root) = &self.root {
            std::fs::File::open(root)?.sync_all()?;
        }
        Ok(Some(name.to_owned()))
    }
}

impl LocalServer {
    pub fn operators(&self) -> Option<Arc<Operators>> {
        self.roster.operators.clone()
    }

    /// Host-only operation. Grants use the resolved administrative profile.
    /// A stored name may be used to revoke an offline operator.
    /// Returns the profile name on change, None on a duplicate request.
    pub fn set_operator(&self, name: &str, grant: bool) -> io::Result<Option<String>> {
        let ops = self
            .roster
            .operators
            .as_ref()
            .ok_or_else(|| invalid("operator management requires a configured server"))?;
        let profile = if grant {
            Some(self.roster.administrative_profile(name, None)?)
        } else if self.roster.verified {
            self.roster.administrative_profile(name, None).ok()
        } else {
            self.roster
                .online_identity(name, None)?
                .map(|p| crate::protocol::Profile {
                    id: p.uuid,
                    name: p.name,
                })
        };
        let changed = ops.update(
            profile.as_ref().map_or(name, |p| &p.name),
            grant,
            self.roster.verified,
            profile.as_ref().map(|p| p.id),
        )?;
        if !grant && changed.is_some() {
            self.kick_unlisted_players()?;
        }
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn offline_set_op_is_op_and_revoke_survive_reopen() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let players = PlayerEntities::empty();
        let uuid = [0x23; 16];
        let ops = Operators::load(dir.path(), 0)?;
        assert!(ops.level(uuid).is_none());
        assert!(ops.set_player(&players, -1, uuid, true)?);
        assert!(!ops.set_player(&players, -1, uuid, true)?);
        assert_eq!(ops.level(uuid), Some(0));
        let ops = Operators::load(dir.path(), 4)?;
        assert_eq!(ops.level(uuid), Some(0));
        assert!(!ops.can_bypass_player_limit(uuid));
        assert!(ops.set_player(&players, -1, uuid, false)?);
        assert!(!ops.set_player(&players, -1, uuid, false)?);
        assert!(Operators::load(dir.path(), 4)?.level(uuid).is_none());
        Ok(())
    }

    #[test]
    fn stale_logins_cannot_fall_back_to_offline_grants() {
        let ops = Operators::empty(4);
        for id in [-2, 0, 42] {
            assert!(
                ops.set_player(&PlayerEntities::empty(), id, [3; 16], true)
                    .is_err()
            );
        }
        assert!(ops.profiles().is_empty());
    }

    #[test]
    fn verified_grants_require_an_online_uuid_and_never_hash_the_display_name() {
        let table = Operators::empty(3);
        let offline = crate::protocol::Profile::offline("Jamie").unwrap().id;
        let authenticated = [1; 16];
        let err = table.update("Jamie", true, true, None).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(table.level(offline), None);
        assert_eq!(
            table
                .update("Jamie", true, true, Some(authenticated))
                .unwrap()
                .as_deref(),
            Some("Jamie")
        );
        assert_eq!(table.level(authenticated), Some(3));
        assert_eq!(table.level(offline), None);
        // The same account retains its privileges after a name change.
        assert_eq!(
            table
                .update("Renamed", true, true, Some(authenticated))
                .unwrap(),
            None
        );
        assert!(table.update("jamie", false, true, None).unwrap().is_some());
        assert_eq!(table.level(authenticated), None);
    }

    #[test]
    fn profile_id_overrides_names_and_preserves_foreign_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("ops.json");
        let first = [0x12; 16];
        let second = [0x34; 16];
        let third = [0x56; 16];
        let raw = serde_json::json!([
            {"uuid": format_uuid(first), "name":"Older", "level":3},
            {"uuid": format_uuid(first), "name":"Jamie", "level":-2},
            {"uuid": format_uuid(second), "name":"Jamie", "level":9,
                "bypassesPlayerLimit":true,"extra":{"owner":"fixture"}},
            {"uuid": format_uuid(third), "name":"Morgan"}
        ]);
        fs::write(&file, raw.to_string()).unwrap();
        let ops = Operators::load(dir.path(), 3).unwrap();
        assert_eq!(ops.level(first), Some(0));
        assert_eq!(ops.level(second), Some(4));
        assert_eq!(ops.level(third), Some(0));
        assert!(ops.update("Jamie", false, true, None).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), raw.to_string());
        ops.update("Jamie", false, true, Some(first)).unwrap();
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert_eq!(saved[0]["bypassesPlayerLimit"], true);
        assert_eq!(saved[0]["extra"]["owner"], "fixture");
        assert_eq!(saved[0]["level"], 4);
        let reopened = Operators::load(dir.path(), 1).unwrap();
        assert_eq!(reopened.level(first), None);
        assert_eq!(reopened.level(second), Some(4));
        assert_eq!(reopened.level(third), Some(0));
    }

    #[test]
    fn stale_and_malformed_files_are_never_silently_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("ops.json");
        let ops = Operators::load(dir.path(), 2).unwrap();
        assert!(!file.exists());
        assert!(ops.update("bad name", true, false, None).is_err());
        let profile = crate::protocol::Profile::offline("Alex").unwrap();
        ops.update("Alex", true, false, None).unwrap();
        assert_eq!(ops.level(profile.id), Some(2));
        let before = fs::read(&file).unwrap();
        for invalid in ["not json", "{}", r#"[{"uuid":"broken","name":"Alex"}]"#] {
            fs::write(&file, invalid).unwrap();
            assert!(Operators::load(dir.path(), 2).is_err());
            assert!(ops.update("Alex", false, false, None).is_err());
            assert_eq!(ops.level(profile.id), Some(2));
            assert_eq!(fs::read_to_string(&file).unwrap(), invalid);
        }
        fs::write(&file, before).unwrap();
        assert!(ops.update("Alex", false, false, None).unwrap().is_some());
        assert_eq!(ops.level(profile.id), None);
        assert_eq!(fs::read_to_string(&file).unwrap(), "[]");
    }

    #[cfg(unix)]
    #[test]
    fn operator_file_must_be_regular() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("ops.json");
        let other = dir.path().join("other.json");
        fs::write(&other, "[]").unwrap();
        let ops = Operators::load(dir.path(), 4).unwrap();
        std::os::unix::fs::symlink(&other, &file).unwrap();
        assert!(Operators::load(dir.path(), 4).is_err());
        assert!(ops.update("Alex", true, false, None).is_err());
        assert_eq!(fs::read_to_string(&other).unwrap(), "[]");
    }
}
