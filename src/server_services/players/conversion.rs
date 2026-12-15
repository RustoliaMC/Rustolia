use super::{
    CachedUserNameToIdResolver, CivilTime, NameAndId, PlayerId, ProfileRepository, format_uuid,
    parse_uuid, write_atomic,
};
use crate::{
    nbt::{self, Compound, Limits, Tag},
    storage::Compression,
};
use serde_json::{Map, Value};
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};

pub struct OldUsersConverter<'a> {
    pub directory: &'a Path,
    pub uses_authentication: bool,
    pub proxy_online_mode: bool,
    pub operator_level: super::super::permissions::PermissionLevel,
    pub profiles: &'a dyn ProfileRepository,
    pub cache: &'a CachedUserNameToIdResolver,
}

impl OldUsersConverter<'_> {
    pub const OLD_IPBANLIST: &str = "banned-ips.txt";
    pub const OLD_USERBANLIST: &str = "banned-players.txt";
    pub const OLD_OPLIST: &str = "ops.txt";
    pub const OLD_WHITELIST: &str = "white-list.txt";

    fn lookup(&self, name: &str) -> io::Result<Option<NameAndId>> {
        if name.is_empty() {
            return Ok(None);
        }
        let profile = if self.uses_authentication || self.proxy_online_mode {
            self.profiles.find_by_name(name)?
        } else {
            Some(NameAndId::create_offline(name))
        };
        if let Some(profile) = &profile {
            self.cache.add(profile.clone())?;
        }
        Ok(profile)
    }

    pub fn convert_user_banlist(&self) -> io::Result<()> {
        self.convert_banlist(Self::OLD_USERBANLIST, "banned-players.json", true)
    }

    pub fn convert_ip_banlist(&self) -> io::Result<()> {
        self.convert_banlist(Self::OLD_IPBANLIST, "banned-ips.json", false)
    }

    fn convert_banlist(&self, old: &str, new: &str, profiles: bool) -> io::Result<()> {
        let old = self.directory.join(old);
        if !old.is_file() {
            return Ok(());
        }
        let target = self.directory.join(new);
        let mut rows = read_list(&target).unwrap_or_default();
        let source = fs::read_to_string(&old)?;
        let mut lines = std::collections::BTreeMap::new();
        for line in source.lines().map(|line| line.trim_matches(|ch| ch <= ' ')) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let fields: Vec<_> = line.trim_end_matches('|').split('|').collect();
            lines.insert(fields[0].to_lowercase(), fields);
        }
        let now = super::unix_millis(SystemTime::now()).div_euclid(1000) as i64;
        let zone = self.cache.config.utc_offset_at;
        for name in lines.keys() {
            let mut row = Map::new();
            let key;
            let key_name;
            let fields = if profiles {
                let Some(profile) = self.lookup(name)? else {
                    continue;
                };
                let fields = lines
                    .get(&profile.name.to_lowercase())
                    .ok_or_else(|| io::Error::other("Profile not in the conversionlist"))?;
                profile.append_to(&mut row);
                key = format_uuid(profile.id);
                key_name = "uuid";
                fields
            } else {
                row.insert("ip".into(), name.clone().into());
                key = name.clone();
                key_name = "ip";
                &lines[name]
            };
            let format_date = |seconds| CivilTime::from_seconds(seconds, zone(seconds)).to_string();
            let date = |index| {
                fields
                    .get(index)
                    .and_then(|text: &&str| CivilTime::parse_seconds(text))
            };
            row.insert("created".into(), format_date(date(1).unwrap_or(now)).into());
            row.insert(
                "source".into(),
                fields.get(2).copied().unwrap_or("(Unknown)").into(),
            );
            row.insert(
                "expires".into(),
                date(3).map_or_else(|| "forever".into(), format_date).into(),
            );
            row.insert(
                "reason".into(),
                fields.get(4).map_or(Value::Null, |reason| (*reason).into()),
            );
            upsert(&mut rows, key_name, &key, row);
        }
        finish(&old, &target, &rows)
    }

    pub fn convert_ops_list(&self) -> io::Result<()> {
        self.convert_names(Self::OLD_OPLIST, "ops.json", true)
    }
    pub fn convert_white_list(&self) -> io::Result<()> {
        self.convert_names(Self::OLD_WHITELIST, "whitelist.json", false)
    }

    fn convert_names(&self, old: &str, new: &str, operators: bool) -> io::Result<()> {
        let old = self.directory.join(old);
        if !old.is_file() {
            return Ok(());
        }
        let target = self.directory.join(new);
        let mut rows = read_list(&target).unwrap_or_default();
        for name in fs::read_to_string(&old)?.lines() {
            let Some(profile) = self.lookup(name)? else {
                continue;
            };
            let mut row = Map::new();
            profile.append_to(&mut row);
            if operators {
                row.insert("level".into(), self.operator_level.id().into());
                row.insert("bypassesPlayerLimit".into(), false.into());
            }
            upsert(&mut rows, "uuid", &format_uuid(profile.id), row);
        }
        finish(&old, &target, &rows)
    }

    pub fn convert_mob_owner(&self, owner: &str, singleplayer: bool) -> Option<PlayerId> {
        if owner.is_empty() || owner.encode_utf16().count() > 16 {
            return parse_uuid(owner);
        }
        if let Ok(Some(profile)) = self.cache.get(owner) {
            return Some(profile.id);
        }
        if !singleplayer && self.uses_authentication {
            self.lookup(owner).ok().flatten().map(|profile| profile.id)
        } else {
            Some(NameAndId::create_offline(owner).id)
        }
    }

    pub fn convert_players(
        &self,
        old_dir: &Path,
        new_dir: &Path,
        unknown_dir: &Path,
        mut report_nbt_error: impl FnMut(&Path, &io::Error),
    ) -> io::Result<()> {
        if !old_dir.is_dir() {
            return Ok(());
        }
        for entry in fs::read_dir(old_dir)? {
            let entry = entry?;
            if !entry.file_type()?.is_file() {
                continue;
            }
            let filename = entry.file_name();
            let Some(filename) = filename.to_str() else {
                continue;
            };
            if !filename.to_ascii_lowercase().ends_with(".dat") || filename.len() == 4 {
                continue;
            }
            let name = &filename[..filename.len() - 4];
            let old = entry.path();
            let (dest_dir, dest_name) = match self.lookup(name)? {
                Some(profile) => (new_dir, format_uuid(profile.id)),
                None => (unknown_dir, name.to_owned()),
            };
            if let Err(error) = set_last_known_name(&old, name) {
                report_nbt_error(&old, &error);
            }
            fs::create_dir_all(dest_dir)?;
            fs::rename(old, dest_dir.join(format!("{dest_name}.dat")))?;
        }
        Ok(())
    }

    pub fn remaining_userlists(directory: &Path) -> Vec<PathBuf> {
        [
            Self::OLD_USERBANLIST,
            Self::OLD_IPBANLIST,
            Self::OLD_OPLIST,
            Self::OLD_WHITELIST,
        ]
        .into_iter()
        .map(|name| directory.join(name))
        .filter(|file| file.is_file())
        .collect()
    }

    pub fn are_old_userlists_removed(directory: &Path) -> bool {
        Self::remaining_userlists(directory).is_empty()
    }
}

pub(in crate::server_services) fn read_list(path: &Path) -> io::Result<Vec<Value>> {
    match fs::read(path) {
        Ok(contents) => {
            Ok(serde_json::from_slice::<Option<Vec<_>>>(&contents)?.unwrap_or_default())
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}

fn upsert(rows: &mut Vec<Value>, key_name: &str, key: &str, row: Map<String, Value>) {
    let matches = |item: &Value| {
        item.get(key_name)
            .and_then(Value::as_str)
            .is_some_and(|value| value.eq_ignore_ascii_case(key))
    };
    if let Some(index) = rows.iter().position(matches) {
        rows[index] = Value::Object(row);
    } else {
        rows.push(Value::Object(row));
    }
}

fn finish(old: &Path, target: &Path, rows: &[Value]) -> io::Result<()> {
    write_atomic(target, &serde_json::to_vec_pretty(rows)?)?;
    let name = old.file_name().unwrap().to_string_lossy();
    fs::rename(old, old.with_file_name(format!("{name}.converted")))
}

fn set_last_known_name(path: &Path, old_name: &str) -> io::Result<()> {
    let bytes = Compression::Gzip.decode(
        &fs::read(path)?,
        usize::try_from(Limits::uncompressed().max_bytes).unwrap_or(usize::MAX),
    )?;
    let mut root = nbt::read_file(&bytes, Limits::uncompressed()).map_err(io::Error::other)?;
    if root.get("bukkit").is_none() {
        root.insert("bukkit", Tag::Compound(Compound::new()));
    }
    if let Some(Tag::Compound(tag)) = root.get_mut("bukkit") {
        tag.insert("lastKnownName", Tag::String(old_name.into()));
    }
    write_atomic(path, &nbt::encode_gzip_save(&root)?)
}
