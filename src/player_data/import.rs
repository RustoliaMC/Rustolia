//! A copied Java profile is only eligible for a specific, explicitly named
//! login identity. Imported data lives exclusively in the outer lab store.
use super::*;
use crate::properties::GameMode;
use crate::registry::RegistrySnapshot;

const BINDING: &str = "rustolia:copied_player";

pub(crate) struct ImportIdentity<'a> {
    pub uuid: [u8; 16],
    online: bool,
    name: &'a str,
}

impl<'a> ImportIdentity<'a> {
    pub(crate) fn parse(mode: &str, text: &str, name: &'a str) -> io::Result<Self> {
        let online = match mode {
            "online" => true,
            "offline" => false,
            _ => return Err(invalid("expected offline or online import identity")),
        };
        if text.len() != 36
            || !text.bytes().enumerate().all(|(i, b)| {
                if matches!(i, 8 | 13 | 18 | 23) {
                    b == b'-'
                } else {
                    b.is_ascii_hexdigit()
                }
            })
        {
            return Err(invalid("expected full hyphenated player UUID"));
        }
        let uuid = u128::from_str_radix(&text.replace('-', ""), 16)
            .map_err(|_| invalid("invalid player UUID"))?
            .to_be_bytes();
        let identity = Self { uuid, online, name };
        identity.check()?;
        Ok(identity)
    }

    fn check(&self) -> io::Result<()> {
        let offline = crate::protocol::Profile::offline(self.name)?;
        if self.online {
            if self.uuid[6] >> 4 != 4 || self.uuid[8] >> 6 != 2 {
                return Err(invalid("expected a version 4 online player UUID"));
            }
        } else if self.uuid != offline.id {
            return Err(invalid(
                "offline UUID does not match this exact player name",
            ));
        }
        Ok(())
    }

    fn binding(&self) -> Tag {
        Tag::Compound(
            [
                ("version", Tag::Int(1)),
                ("online", Tag::Byte(self.online.into())),
                ("uuid", uuid_tag(self.uuid)),
                ("name", Tag::String(self.name.into())),
            ]
            .into_iter()
            .collect(),
        )
    }
}

fn check_stack(stack: &Compound, slotted: bool, registry: &RegistrySnapshot) -> io::Result<()> {
    if stack.iter().any(|(key, _)| {
        !matches!(
            key.to_string_lossy().as_str(),
            "id" | "count" | "components"
        ) && !(slotted && *key == "Slot")
    }) {
        return Err(invalid("unrecognized field in imported item stack"));
    }
    let item = Item::parse(stack)?;
    let metadata = item
        .metadata(registry)
        .ok_or_else(|| invalid("unknown item in copied profile"))?;
    if !metadata.enabled
        || item.count > metadata.max_stack_size
        || !crate::menu::supported_with_registry(&item, registry)
    {
        return Err(invalid("unsupported stack or components in copied profile"));
    }
    Ok(())
}

impl PlayerData {
    pub(crate) fn is_imported(&self) -> bool {
        self.root.get(BINDING).is_some()
    }

    pub(crate) fn bind_import(
        &mut self,
        identity: &ImportIdentity<'_>,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        if self.is_imported()
            || self.uuid != identity.uuid
            || self
                .name
                .as_deref()
                .is_some_and(|name| name != identity.name)
        {
            return Err(invalid(
                "copied profile identity does not match the requested player",
            ));
        }
        self.validate_import(registry)?;
        if self.vitals()?.health == 0. {
            return Err(invalid("cannot import a player pending respawn"));
        }
        self.set_name(identity.name)?;
        self.root.insert(BINDING, identity.binding());
        Ok(())
    }

    pub(crate) fn check_import_login(
        &self,
        copied: bool,
        online: bool,
        name: &str,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        let Some(binding) = self.root.get(BINDING) else {
            return Ok(());
        };
        let identity = ImportIdentity {
            uuid: self.uuid,
            online,
            name,
        };
        if !copied || self.name.as_deref() != Some(name) || *binding != identity.binding() {
            return Err(io::Error::new(
                ErrorKind::PermissionDenied,
                "copied profile requires the original login mode, UUID and name",
            ));
        }
        identity.check()?;
        self.validate_import(registry)
    }

    fn validate_import(&self, registry: &RegistrySnapshot) -> io::Result<()> {
        if self.root.get("DataVersion") != Some(&Tag::Int(DATA_VERSION))
            || self.dimension != "minecraft:overworld"
            || self.root.get("RootVehicle").is_some()
            || self.root.get("Passengers").is_some()
            || integer(&self.root, "SleepTimer", 0)? != 0
            || !(-90.0..=90.0).contains(&self.pose.rotation[1])
        {
            return Err(invalid(
                "unsupported copied player dimension, pose or attachment",
            ));
        }
        if let Some(motion) = self.root.get("Motion") {
            let Tag::List(values) = motion else {
                return Err(invalid("invalid copied Motion"));
            };
            if values.len() != 3
                || values.iter().any(
                    |value| !matches!(value,Tag::Double(bits) if f64::from_bits(*bits).is_finite()),
                )
            {
                return Err(invalid("invalid copied Motion vector"));
            }
        }
        if GameMode::from_id(integer(&self.root, "playerGameType", 0)?).is_none()
            || !(-1..=3).contains(&integer(&self.root, "previousPlayerGameType", -1)?)
        {
            return Err(invalid("unsupported copied player game mode"));
        }
        let abilities = self.abilities()?;
        if let Some(fields) = child(&self.root, "abilities")? {
            for (key, flag) in [
                ("invulnerable", abilities.mode.may_fly()),
                ("mayfly", abilities.mode.may_fly()),
                ("instabuild", abilities.mode == GameMode::Creative),
                ("mayBuild", abilities.mode.may_build()),
                ("flying", abilities.flying),
            ] {
                if fields
                    .get(key)
                    .is_some_and(|tag| *tag != Tag::Byte(flag.into()))
                {
                    return Err(invalid("unsupported custom player abilities"));
                }
            }
        }
        self.vitals()?;
        self.exposure()?;
        self.experience()?;
        self.respawn_experience()?;
        self.last_death()?;
        self.active_effects()?;
        self.raid_omen_position()?;
        self.warden_tracker()?;
        self.glowing_tag()?;
        // The inspection API preserves out-of-range slots. Live menus must
        // refuse those slots before a save can shrink the inventory.
        self.ender_items()?;
        for (key, capacity) in [("Inventory", 36), ("EnderItems", 54)] {
            let Some(Tag::List(items)) = self.root.get(key) else {
                continue;
            };
            for entry in items {
                let Tag::Compound(stack) = entry else {
                    return Err(invalid("invalid imported stack"));
                };
                match stack.get("Slot") {
                    None => {}
                    Some(Tag::Byte(slot)) if (*slot as u8) < capacity => {}
                    _ => return Err(invalid("slot outside the supported imported inventory")),
                }
                check_stack(stack, true, registry)?;
            }
        }
        if let Some(equipment) = child(&self.root, "equipment")? {
            for (key, value) in equipment.iter() {
                if !matches!(
                    key.to_string_lossy().as_str(),
                    "feet" | "legs" | "chest" | "head" | "offhand"
                ) {
                    return Err(invalid("unsupported imported equipment slot"));
                }
                let Tag::Compound(stack) = value else {
                    return Err(invalid("invalid copied equipment"));
                };
                check_stack(stack, false, registry)?;
            }
        }
        Ok(())
    }
}
