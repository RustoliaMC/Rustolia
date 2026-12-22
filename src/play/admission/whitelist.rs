use super::*;
use crate::play::operators::format_uuid;
use serde_json::json;

const FILE: &str = "whitelist.json";

pub(super) fn configured_message(root: &Path) -> io::Result<String> {
    let Some(source) = read(root, "spigot.yml")? else {
        return Ok(UNLISTED.into());
    };
    let yaml = std::str::from_utf8(&source).map_err(io::Error::other)?;
    let config: Value = serde_saphyr::from_str(yaml).map_err(io::Error::other)?;
    Ok(config["messages"]["whitelist"]
        .as_str()
        .unwrap_or(UNLISTED)
        .replace("\\n", "\n"))
}

#[derive(serde::Deserialize)]
struct Identity {
    #[serde(deserialize_with = "uuid")]
    uuid: Uuid,
    name: Option<String>,
}

pub(super) struct Whitelist {
    pub(super) members: HashMap<Uuid, String>,
    source: Option<Vec<u8>>,
}

impl Whitelist {
    pub(super) fn load(root: &Path) -> io::Result<Self> {
        Self::parse(read(root, FILE)?)
    }

    fn parse(source: Option<Vec<u8>>) -> io::Result<Self> {
        // NameAndId requires both fields. StoredUserList keys by UUID and
        // later entries replace earlier ones, even after a name change.
        let members = entries::<Identity>(source.as_deref(), FILE)?
            .into_iter()
            .filter_map(|row| Some((row.uuid, row.name?)))
            .collect();
        Ok(Self { members, source })
    }

    fn list(&self) -> String {
        let mut names: Vec<_> = self.members.values().map(String::as_str).collect();
        if names.is_empty() {
            return "There are no whitelisted players".into();
        }
        names.sort_unstable();
        format!(
            "There are {} whitelisted players: {}",
            names.len(),
            names.join(", ")
        )
    }

    fn named(&self, name: &str) -> io::Result<Option<Uuid>> {
        let mut ids = self
            .members
            .iter()
            .filter(|(_, stored)| stored.eq_ignore_ascii_case(name))
            .map(|(id, _)| *id);
        let id = ids.next();
        if ids.next().is_some() {
            return Err(invalid("ambiguous whitelist name, specify a UUID"));
        }
        Ok(id)
    }

    fn update(&self, root: &Path, id: Uuid, name: &str, add: bool) -> io::Result<Self> {
        // Edit the complete source array, preserving foreign fields and
        // ordering. Remove every matching row so a duplicate cannot reappear.
        let mut rows = entries::<Value>(self.source.as_deref(), FILE)?;
        let uuid = format_uuid(id);
        rows.retain(|row| {
            !row["name"].is_string()
                || !row["uuid"]
                    .as_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case(&uuid))
        });
        if add {
            rows.push(json!({ "uuid": uuid, "name": name }));
        }
        replace(root, FILE, self.source.as_deref(), &rows, Self::parse)
    }
}

impl LocalServer {
    pub fn whitelist_command(&self, args: &[&str]) -> io::Result<String> {
        self.roster.edit_whitelist(args)
    }
}

impl Roster {
    pub(in crate::play) fn whitelist_names(&self) -> Vec<String> {
        let Some(access) = &self.admission else {
            return vec![];
        };
        access
            .rules
            .read()
            .unwrap()
            .whitelist
            .members
            .values()
            .cloned()
            .collect()
    }

    pub(in crate::play) fn edit_whitelist(&self, args: &[&str]) -> io::Result<String> {
        let access = self
            .admission
            .as_ref()
            .ok_or_else(|| invalid("whitelist management requires a configured server"))?;
        if args == ["reload"] {
            let _writer = access.writer.lock().unwrap();
            let next = Whitelist::load(&access.root)?;
            access.rules.write().unwrap().whitelist = Arc::new(next);
            self.kick_unlisted_players()?;
            return Ok("Reloaded the whitelist".into());
        }
        if let [value @ ("on" | "off")] = args {
            let _writer = access.writer.lock().unwrap();
            let enabled = *value == "on";
            if access.whitelist_enabled.load(Ordering::Acquire) == enabled {
                return Err(invalid(if enabled {
                    "Whitelist is already turned on"
                } else {
                    "Whitelist is already turned off"
                }));
            }
            self.limits.whitelist(enabled)?;
            access.whitelist_enabled.store(enabled, Ordering::Release);
            if enabled {
                self.kick_unlisted_players()?
            }
            return Ok(format!("Whitelist is now turned {value}"));
        }
        let current = access.rules.read().unwrap().whitelist.clone();
        let (add, name, explicit) = match args {
            ["list"] => return Ok(current.list()),
            [action @ ("add" | "remove"), name, rest @ ..] if rest.len() <= 1 => {
                let id = rest
                    .first()
                    .map(|id| parse_uuid(id))
                    .transpose()
                    .map_err(|_| invalid("invalid whitelist UUID"))?;
                (*action == "add", *name, id)
            }
            _ => {
                return Err(invalid(
                    "whitelist add|remove <player> [uuid] | list | reload | on | off",
                ));
            }
        };
        let (name, id, resolved) = if add {
            let profile = self.administrative_profile(name, explicit)?;
            (profile.name, profile.id, true)
        } else if let Some(player) = self.online_identity(name, explicit)? {
            (player.name, player.uuid, true)
        } else if let Some(profile) = self
            .verified_cached_identity(name)
            .filter(|profile| explicit.is_none_or(|id| id == profile.id))
        {
            (profile.name, profile.id, true)
        } else {
            let id = match explicit {
                Some(id) => id,
                None => current
                    .named(name)?
                    .ok_or_else(|| invalid("player is not whitelisted"))?,
            };
            (name.to_owned(), id, false)
        };

        match (add, current.members.get(&id)) {
            (true, Some(_)) => return Err(invalid("player is already whitelisted")),
            (false, None) => return Err(invalid("player is not whitelisted")),
            (false, Some(stored)) if !resolved && !stored.eq_ignore_ascii_case(&name) => {
                return Err(invalid("UUID and name differ from the whitelist entry"));
            }
            _ => {}
        }
        // WhitelistCommand counts eligible targets even if UserWhiteList
        // vetoes persistence. Its removal sweep checks the actual live list.
        self.change_whitelist(access, &current, id, &name, add)?;
        if !add {
            self.kick_unlisted_players()?;
        }

        Ok(if add {
            format!("Added {name} to the whitelist")
        } else {
            format!("Removed {name} from the whitelist")
        })
    }

    fn change_whitelist(
        &self,
        access: &Admission,
        snapshot: &Whitelist,
        id: Uuid,
        name: &str,
        add: bool,
    ) -> io::Result<()> {
        let stored = snapshot.members.get(&id);
        let target = if add {
            name
        } else {
            stored.map_or(name, String::as_str)
        };
        // Listeners may query or edit admission synchronously, including from
        // another plugin callback. Hold neither the writer nor a snapshot guard.
        if let Some(events) = self.extra_events.get()
            && !(events.update)(id, target, add)?
        {
            return Ok(());
        }
        let _writer = access.writer.lock().unwrap();
        let current = access.rules.read().unwrap().whitelist.clone();
        if current.members.get(&id) != stored {
            return Err(invalid("whitelist entry changed during event"));
        }
        let next = current.update(&access.root, id, name, add)?;
        access.rules.write().unwrap().whitelist = Arc::new(next);
        sync_directory(&access.root)
    }
}

impl AdmissionAccess {
    pub fn has_whitelist(&self) -> bool {
        self.admission.whitelist_enabled.load(Ordering::Acquire)
    }

    pub fn set_whitelist(&self, enabled: bool) -> io::Result<()> {
        let _writer = self.admission.writer.lock().unwrap();
        self.roster.limits.whitelist(enabled)?;
        self.admission
            .whitelist_enabled
            .store(enabled, Ordering::Release);
        Ok(())
    }

    pub fn is_whitelist_enforced(&self) -> bool {
        self.admission.enforce_whitelist.load(Ordering::Acquire)
    }

    pub fn set_whitelist_enforced(&self, enabled: bool) {
        let _writer = self.admission.writer.lock().unwrap();
        self.admission
            .enforce_whitelist
            .store(enabled, Ordering::Release);
    }

    pub fn is_whitelisted(&self, uuid: Uuid) -> bool {
        self.admission
            .rules
            .read()
            .unwrap()
            .whitelist
            .members
            .contains_key(&uuid)
    }

    pub fn set_whitelisted(&self, uuid: Uuid, name: &str, add: bool) -> io::Result<()> {
        let access = &self.admission;
        let current = access.rules.read().unwrap().whitelist.clone();
        let stored = current.members.get(&uuid);
        if (!add && stored.is_none())
            || (add && stored.is_some_and(|old| old == name || name.is_empty()))
        {
            return Ok(());
        }
        self.roster
            .change_whitelist(access, &current, uuid, name, add)
    }

    pub fn whitelisted_entries(&self) -> Vec<(Uuid, String)> {
        let rules = self.admission.rules.read().unwrap();
        rules
            .whitelist
            .members
            .iter()
            .map(|(&id, name)| (id, name.clone()))
            .collect()
    }

    pub fn reload_whitelist(&self) -> io::Result<()> {
        let access = &self.admission;
        let _writer = access.writer.lock().unwrap();
        let next = Whitelist::load(&access.root)?;
        access.rules.write().unwrap().whitelist = Arc::new(next);
        Ok(())
    }
}
