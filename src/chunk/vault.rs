//! Generated trial vaults. Keep the private award queue and linked UUIDs
//! off the wire, and retain the template's config and all outer fields.
use super::{BlockState, ChunkData};
use crate::loot::trial::vault::OMINOUS;
use crate::nbt::{Compound, Tag};
use crate::player_data::Item;
use crate::protocol::invalid;
use std::collections::HashSet;
use std::io;
use std::sync::Arc;

pub(crate) const ID: &str = "minecraft:vault";
pub(crate) const MAX_REWARDED: usize = 128;
pub(crate) const MAX_ITEMS: usize = 128;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum Phase {
    Inactive,
    Active,
    Unlocking,
    Ejecting,
}

impl Phase {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Inactive => "inactive",
            Self::Active => "active",
            Self::Unlocking => "unlocking",
            Self::Ejecting => "ejecting",
        }
    }

    fn parse(state: &BlockState) -> io::Result<Self> {
        let value = state
            .property("vault_state")
            .ok_or_else(|| invalid("missing vault state"))?;
        [
            Self::Inactive,
            Self::Active,
            Self::Unlocking,
            Self::Ejecting,
        ]
        .into_iter()
        .find(|phase| *value == phase.name())
        .ok_or_else(|| invalid("invalid vault state"))
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Shared {
    pub display: Option<Item>,
    pub connected: Vec<[u8; 16]>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Vault {
    pub pos: [i32; 3],
    pub phase: Phase,
    pub ominous: bool,
    pub required: Item,
    pub loot_table: String,
    pub display_table: Option<String>,
    pub shared: Shared,
    pub rewarded: Vec<[u8; 16]>,
    pub resumes: i64,
    pub pending: Vec<Item>,
    pub total: i32,
}

fn uuids(fields: &Compound, key: &str) -> io::Result<Vec<[u8; 16]>> {
    let Some(tag) = fields.get(key) else {
        return Ok(Vec::new());
    };
    let Tag::List(entries) = tag else {
        return Err(invalid("invalid vault player list"));
    };
    let mut seen = HashSet::new();
    let mut ids = Vec::with_capacity(entries.len());
    for tag in entries {
        let Tag::IntArray(words) = tag else {
            return Err(invalid("invalid vault UUID"));
        };
        let mut uuid = [0; 16];
        if words.len() != 4 {
            return Err(invalid("invalid vault UUID length"));
        }
        for (part, word) in uuid.as_chunks_mut::<4>().0.iter_mut().zip(words) {
            part.copy_from_slice(&word.to_be_bytes());
        }
        if !seen.insert(uuid) {
            return Err(invalid("duplicate vault player"));
        }
        ids.push(uuid);
    }
    Ok(ids)
}

fn write_uuids(fields: &mut Compound, key: &str, players: &[[u8; 16]]) {
    if players.is_empty() {
        return;
    }
    let entries = players
        .iter()
        .map(|uuid| {
            Tag::IntArray(
                uuid.as_chunks::<4>()
                    .0
                    .iter()
                    .map(|&word| i32::from_be_bytes(word))
                    .collect(),
            )
        })
        .collect();
    fields.insert(key, Tag::List(entries));
}

fn item(tag: &Tag) -> io::Result<Item> {
    let Tag::Compound(fields) = tag else {
        return Err(invalid("invalid vault item"));
    };
    let stack = Item::parse(fields)?;
    if !crate::menu::supported(&stack)
        || stack.map_post_processing().is_some()
        || stack.compound(None) != *tag
    {
        return Err(invalid("unsupported vault item"));
    }
    Ok(stack)
}

impl Shared {
    fn parse(fields: &Compound) -> io::Result<Self> {
        let shared = Self {
            display: fields.get("display_item").map(item).transpose()?,
            connected: uuids(fields, "connected_players")?,
        };
        if shared.save() != *fields {
            return Err(invalid("unsupported vault shared data"));
        }
        Ok(shared)
    }
    fn save(&self) -> Compound {
        let mut fields = Compound::new();
        if let Some(stack) = &self.display {
            fields.insert("display_item", stack.compound(None));
        }
        write_uuids(&mut fields, "connected_players", &self.connected);
        fields
    }
    pub(crate) fn update(&self) -> Tag {
        let mut fields = Compound::new();
        fields.insert("shared_data", Tag::Compound(self.save()));
        Tag::Compound(fields)
    }
}

impl Vault {
    pub(crate) fn accepts(&self, held: &Item) -> bool {
        if held.count < self.required.count {
            return false;
        }
        let mut required = self.required.clone();
        required.count = held.count;
        required == *held
    }

    fn parse(pos: [i32; 3], state: &BlockState, fields: &Compound) -> io::Result<Self> {
        let (Some(Tag::Compound(config)), Some(Tag::Compound(shared)), Some(Tag::Compound(data))) = (
            fields.get("config"),
            fields.get("shared_data"),
            fields.get("server_data"),
        ) else {
            return Err(invalid("missing vault configuration"));
        };
        let ominous = match state.property("ominous") {
            Some(s) if *s == "true" => true,
            Some(s) if *s == "false" => false,
            _ => return Err(invalid("invalid vault ominous property")),
        };
        let pending = match data.get("items_to_eject") {
            None => Vec::new(),
            Some(Tag::List(entries)) if entries.len() <= MAX_ITEMS => {
                entries.iter().map(item).collect::<io::Result<_>>()?
            }
            _ => return Err(invalid("invalid vault reward queue")),
        };
        let total = match data.get("total_ejections_needed") {
            None => 0,
            Some(&Tag::Int(n)) => n,
            _ => return Err(invalid("invalid vault ejection count")),
        };
        let Some(Tag::Compound(key)) = config.get("key_item") else {
            return Err(invalid("missing vault key"));
        };
        let table = |name| -> io::Result<Option<String>> {
            match config.get(name) {
                None => Ok(None),
                Some(Tag::String(value)) => crate::data_worldgen_loot::Identifier::parse(
                    &value.to_string_lossy(),
                )
                .map(|id| Some(id.to_string()))
                .map_err(|_| invalid("invalid vault loot table")),
                _ => Err(invalid("invalid vault loot table")),
            }
        };
        let vault = Self {
            pos,
            phase: Phase::parse(state)?,
            ominous,
            required: Item::parse(key)?,
            loot_table: table("loot_table")?
                .unwrap_or_else(|| crate::loot::trial::vault::NORMAL.to_owned()),
            display_table: table("override_loot_table_to_display")?,
            shared: Shared::parse(shared)?,
            rewarded: uuids(data, "rewarded_players")?,
            resumes: match data.get("state_updating_resumes_at") {
                None => 0,
                Some(&Tag::Long(n)) => n,
                _ => return Err(invalid("invalid vault resume time")),
            },
            pending,
            total,
        };
        if config.len() != 1 + usize::from(config.get("loot_table").is_some())
            + usize::from(vault.display_table.is_some())
            || vault.rewarded.len() > MAX_REWARDED
            || !(vault.pending.len() as i32..=MAX_ITEMS as i32).contains(&total)
            || vault.server_data() != *data
        {
            return Err(invalid("unsupported vault configuration or private data"));
        }
        Ok(vault)
    }
    fn server_data(&self) -> Compound {
        let mut data = Compound::new();
        write_uuids(&mut data, "rewarded_players", &self.rewarded);
        if self.resumes != 0 {
            data.insert("state_updating_resumes_at", Tag::Long(self.resumes));
        }
        if !self.pending.is_empty() {
            data.insert(
                "items_to_eject",
                Tag::List(
                    self.pending
                        .iter()
                        .map(|item| item.compound(None))
                        .collect(),
                ),
            );
        }
        if self.total != 0 {
            data.insert("total_ejections_needed", Tag::Int(self.total));
        }
        data
    }
}

impl ChunkData {
    fn has_vaults(&self) -> bool {
        self.data_version() == super::DATA_VERSION
    }

    /// Called on an editable chunk after the block was replaced. A placed
    /// vault carries the default configuration: only its key item.
    pub(crate) fn place_vault(&mut self, pos: [i32; 3]) -> io::Result<()> {
        let [x, y, z] = pos;
        let state = self
            .block(x, y, z)
            .ok_or_else(|| invalid("missing vault block"))?;
        let ominous = state.property("ominous").is_some_and(|v| *v == "true");
        if !self.has_vaults() || !self.add_empty_entity(pos, ID)? {
            return Err(invalid("cannot replace existing vault data"));
        }
        let key = if ominous {
            "minecraft:ominous_trial_key"
        } else {
            "minecraft:trial_key"
        };
        let mut config = Compound::new();
        config.insert("key_item", Item::new(key, 1)?.compound(None));
        if ominous {
            config.insert("loot_table", Tag::String(OMINOUS.into()));
        }
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Some(Tag::Compound(fields)) = entries.last_mut() else {
            unreachable!()
        };
        fields.insert("config", Tag::Compound(config));
        fields.insert("shared_data", Tag::Compound(Compound::new()));
        fields.insert("server_data", Tag::Compound(Compound::new()));
        self.vault(pos).map(|_| ())
    }

    /// Drop the block entity of a replaced or broken vault. The queued
    /// rewards and rewarded players are lost with the block, as in Java.
    pub(crate) fn remove_vault(&mut self, pos: [i32; 3]) -> io::Result<()> {
        // A block placed without data has nothing to clean up.
        let Some((index, _)) = self.find_block_entity_id(pos, ID)? else {
            return Ok(());
        };
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        entries.remove(index);
        Ok(())
    }

    /// Check the two tick gates on the stored fields first. Large item
    /// components need decoding only for a due transition or display roll.
    pub(crate) fn due_vaults(&self, now: i64, indices: &[usize]) -> Vec<Vault> {
        if !self.has_vaults() {
            return Vec::new();
        }
        let entries = self.block_entities().unwrap_or_default();
        indices
            .iter()
            .filter_map(|&index| {
                let Tag::Compound(fields) = entries.get(index)? else {
                    return None;
                };
                if !matches!(fields.get("id"), Some(Tag::String(id)) if *id == ID) {
                    return None;
                }
                let [Some(Tag::Int(x)), Some(Tag::Int(y)), Some(Tag::Int(z))] =
                    ["x", "y", "z"].map(|key| fields.get(key))
                else {
                    return None;
                };
                let Some(Tag::Compound(server)) = fields.get("server_data") else {
                    return None;
                };
                if matches!(server.get("state_updating_resumes_at"), Some(&Tag::Long(resumes)) if resumes > now)
                    && !(now % 20 == 0 && Phase::parse(self.block(*x, *y, *z)?).ok()? == Phase::Active)
                {
                    return None;
                }
                self.vault([*x, *y, *z]).ok()
            })
            .collect()
    }

    pub(crate) fn vault(&self, pos: [i32; 3]) -> io::Result<Vault> {
        if !self.has_vaults() {
            return Err(invalid("foreign vault"));
        }
        let (_, fields) = self
            .find_block_entity(pos, ID)?
            .ok_or_else(|| invalid("missing vault"))?;
        let [x, y, z] = pos;
        Vault::parse(pos, self.block(x, y, z).unwrap(), fields)
    }

    pub(crate) fn set_vault(&mut self, vault: &Vault) -> io::Result<()> {
        let (index, _) = self
            .find_block_entity(vault.pos, ID)?
            .ok_or_else(|| invalid("missing vault"))?;
        let [x, y, z] = vault.pos;
        let state = self.block(x, y, z).unwrap();
        if Phase::parse(state)? != vault.phase {
            let updated = state
                .clone()
                .with_property("vault_state", vault.phase.name());
            self.set_block(x, y, z, updated).map_err(io::Error::other)?;
        }
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Tag::Compound(fields) = &mut entries[index] else {
            unreachable!()
        };
        fields.insert("server_data", Tag::Compound(vault.server_data()));
        fields.insert("shared_data", Tag::Compound(vault.shared.save()));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::region::ChunkPos;

    const POS: [i32; 3] = [4, 70, -9];

    fn fixture(ominous: bool) -> ChunkData {
        let mut chunk = crate::storage::flat_chunk(ChunkPos::new(0, -1));
        let [x, y, z] = POS;
        let state = BlockState::new(ID)
            .with_property("facing", "north")
            .with_property("ominous", if ominous { "true" } else { "false" })
            .with_property("vault_state", "inactive");
        chunk.set_block(x, y, z, state).expect("vault block");
        chunk
    }

    #[test]
    fn player_placed_vault_works_outside_trial_chambers() {
        let mut chunk = fixture(false);
        assert!(chunk.fields.get("rustolia:terrain").is_none());
        assert!(chunk.vault(POS).is_err());
        chunk.place_vault(POS).unwrap();
        assert!(chunk.place_vault(POS).is_err());
        let mut chunk = ChunkData::from_nbt(chunk.into_nbt()).unwrap();
        let vault = chunk.vault(POS).unwrap();
        assert_eq!(vault.phase, Phase::Inactive);
        assert_eq!(vault.required.id, "minecraft:trial_key");
        assert!(vault.pending.is_empty() && vault.rewarded.is_empty());
        chunk.remove_vault(POS).unwrap();
        assert!(chunk.block_entities().unwrap().is_empty());
        chunk.remove_vault(POS).unwrap();
    }

    #[test]
    fn ominous_placed_vault_uses_the_ominous_key() {
        let mut chunk = fixture(true);
        chunk.place_vault(POS).unwrap();
        let vault = chunk.vault(POS).unwrap();
        assert!(vault.ominous);
        assert_eq!(vault.required.id, "minecraft:ominous_trial_key");
    }

    #[test]
    fn configured_vault_preserves_loot_and_requires_matching_key_components() {
        let mut chunk = fixture(false);
        chunk.place_vault(POS).unwrap();
        let mut key = Item::new("minecraft:emerald", 2).unwrap();
        key.set_custom_name(Some("Gate")).unwrap();
        let Some(Tag::List(entries)) = Arc::make_mut(&mut chunk.fields).get_mut("block_entities")
        else { unreachable!() };
        let Tag::Compound(fields) = entries.last_mut().unwrap() else { unreachable!() };
        let Some(Tag::Compound(config)) = fields.get_mut("config") else { unreachable!() };
        config.insert("key_item", key.compound(None));
        config.insert("loot_table", Tag::String("demo:prize".into()));
        let mut vault = chunk.vault(POS).unwrap();
        assert_eq!(vault.loot_table, "demo:prize");
        assert!(!vault.accepts(&Item::new("minecraft:emerald", 2).unwrap()));
        key.count = 1;
        assert!(!vault.accepts(&key));
        key.count = 3;
        assert!(vault.accepts(&key));
        key.id = "minecraft:diamond".into();
        assert!(!vault.accepts(&key));
        vault.resumes = 45;
        chunk.set_vault(&vault).unwrap();
        assert_eq!(ChunkData::from_nbt(chunk.into_nbt()).unwrap().vault(POS).unwrap(), vault);
    }
}
