//! PaperLootable, its block and entity adapters, and PaperLootableInventoryData.

use std::collections::BTreeMap;

use super::Uuid;

pub const NBT_ROOT: &str = "Paper.LootableData";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PaperLootable {
    pub table: Option<String>,
    pub seed: i64,
}

impl PaperLootable {
    pub fn set_loot_table(&mut self, table: Option<String>, seed: i64) {
        self.table = table;
        self.seed = seed;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RefillConfig {
    pub auto_replenish: bool,
    pub max_refills: Option<u32>,
    pub refresh_min_seconds: u64,
    pub refresh_max_seconds: u64,
    pub reset_seed_on_fill: bool,
    pub restrict_player_reloot: bool,
    /// An absent duration restricts re-looting indefinitely when enabled.
    pub restrict_player_reloot_seconds: Option<u64>,
}

impl Default for RefillConfig {
    fn default() -> Self {
        Self {
            auto_replenish: false,
            max_refills: None,
            refresh_min_seconds: 12 * 3600,
            refresh_max_seconds: 48 * 3600,
            reset_seed_on_fill: true,
            restrict_player_reloot: true,
            restrict_player_reloot_seconds: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefillError {
    InvertedInterval,
    DrawOutsideInterval,
    InvalidTime,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReplenishEvent<H> {
    pub inventory: H,
    pub player: Uuid,
    pub cancelled: bool,
}

/// Fields in the Paper.LootableData compound. Missing fields have Java's defaults.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SavedLootableData {
    pub last_fill: Option<i64>,
    pub next_refill: Option<i64>,
    pub num_refills: Option<i32>,
    pub looted_players: Vec<(Uuid, i64)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PaperLootableInventoryData {
    last_fill: Option<i64>,
    next_refill: Option<i64>,
    num_refills: i32,
    looted_players: BTreeMap<Uuid, i64>,
}

impl PaperLootableInventoryData {
    pub fn load_nbt(saved: SavedLootableData) -> Self {
        Self {
            last_fill: saved.last_fill.filter(|&time| time != -1),
            next_refill: saved.next_refill.filter(|&time| time != -1),
            num_refills: saved.num_refills.unwrap_or_default(),
            looted_players: saved.looted_players.into_iter().collect(),
        }
    }

    pub fn save_nbt(&self) -> Option<SavedLootableData> {
        let data = SavedLootableData {
            last_fill: self.last_fill,
            next_refill: self.next_refill,
            num_refills: (self.num_refills != 0).then_some(self.num_refills),
            looted_players: self
                .looted_players
                .iter()
                .map(|(&id, &time)| (id, time))
                .collect(),
        };
        (data != SavedLootableData::default()).then_some(data)
    }

    pub fn last_fill(&self) -> i64 {
        self.last_fill.unwrap_or(-1)
    }

    pub fn has_been_filled(&self) -> bool {
        self.last_fill.is_some()
    }

    pub fn next_refill(&self) -> i64 {
        self.next_refill.unwrap_or(-1)
    }

    pub fn set_next_refill(&mut self, timestamp: i64) -> i64 {
        let previous = self.next_refill();
        self.next_refill = (timestamp >= 0).then_some(timestamp);
        previous
    }

    pub fn has_pending_refill(&self) -> bool {
        self.next_refill.is_some_and(|next| next > self.last_fill())
    }

    pub fn num_refills(&self) -> i32 {
        self.num_refills
    }

    pub fn last_looted(&self, player: Uuid) -> Option<i64> {
        self.looted_players.get(&player).copied()
    }

    pub fn has_player_looted(&self, player: Uuid) -> bool {
        self.looted_players.contains_key(&player)
    }

    pub fn set_has_player_looted(&mut self, player: Uuid, looted: bool, now: i64) -> bool {
        let previous = self.has_player_looted(player);
        if previous != looted {
            self.record_player(player, looted, now);
        }
        previous
    }

    fn record_player(&mut self, player: Uuid, looted: bool, now: i64) {
        if looted {
            self.looted_players.insert(player, now);
        } else {
            self.looted_players.remove(&player);
        }
    }

    pub fn can_player_loot(&self, player: Uuid, config: &RefillConfig, now: i64) -> bool {
        if !config.restrict_player_reloot {
            return true;
        }
        let Some(last) = self.last_looted(player) else {
            return true;
        };
        config
            .restrict_player_reloot_seconds
            .is_some_and(|seconds| i128::from(last) + i128::from(seconds) * 1000 < i128::from(now))
    }

    pub fn should_replenish<H>(
        &self,
        lootable: &PaperLootable,
        config: &RefillConfig,
        inventory: H,
        player: Option<Uuid>,
        now: i64,
        dispatch: impl FnOnce(&mut ReplenishEvent<H>),
    ) -> bool {
        if lootable.table.is_none() {
            return false;
        }
        if !self.has_been_filled() || !config.auto_replenish {
            return true;
        }
        let (Some(player), Some(next)) = (player, self.next_refill) else {
            return false;
        };
        if next > now
            || config
                .max_refills
                .is_some_and(|max| i64::from(self.num_refills) >= i64::from(max))
        {
            return false;
        }
        let mut event = ReplenishEvent {
            inventory,
            player,
            cancelled: !self.can_player_loot(player, config, now),
        };
        dispatch(&mut event);
        !event.cancelled
    }

    /// Records a successful fill and returns whether the caller should clear
    /// the table. The host draws uniformly from the inclusive seconds range.
    pub fn should_clear_loot_table(
        &mut self,
        lootable: &mut PaperLootable,
        config: &RefillConfig,
        player: Option<Uuid>,
        now: i64,
        draw: impl FnOnce(std::ops::RangeInclusive<u64>) -> u64,
    ) -> Result<bool, RefillError> {
        if now == -1 {
            return Err(RefillError::InvalidTime);
        }
        if !config.auto_replenish {
            self.last_fill = Some(now);
            return Ok(true);
        }
        let range = config.refresh_min_seconds..=config.refresh_max_seconds;
        if range.is_empty() {
            return Err(RefillError::InvertedInterval);
        }
        let seconds = draw(range.clone());
        if !range.contains(&seconds) {
            return Err(RefillError::DrawOutsideInterval);
        }
        let next = i128::from(now) + i128::from(seconds) * 1000;
        self.last_fill = Some(now);
        self.next_refill = Some(next.min(i128::from(i64::MAX)) as i64).filter(|&time| time != -1);
        self.num_refills = self.num_refills.saturating_add(1);
        if config.reset_seed_on_fill {
            lootable.seed = 0;
        }
        if let Some(player) = player {
            self.record_player(player, true, now);
        }
        Ok(false)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PaperLootableInventory {
    pub lootable: PaperLootable,
    pub replenishment: PaperLootableInventoryData,
}

impl PaperLootableInventory {
    pub fn is_refill_enabled(config: &RefillConfig) -> bool {
        config.auto_replenish
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaperLootableBlock(pub super::block::CraftBlock);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaperLootableEntity(pub Uuid);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaperLootableBlockInventory(pub PaperLootableBlock);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaperLootableEntityInventory(pub PaperLootableEntity);

/// Entity inventories, including chest minecarts, are resolved by the world
/// using the entity ID on each access.
pub trait EntityLootWorld {
    fn entity_loot(&self, entity: Uuid) -> Option<&PaperLootableInventory>;
    fn entity_loot_mut(&mut self, entity: Uuid) -> Option<&mut PaperLootableInventory>;
}

impl PaperLootableEntityInventory {
    pub fn data(self, world: &impl EntityLootWorld) -> Option<&PaperLootableInventory> {
        world.entity_loot(self.0.0)
    }

    pub fn data_mut(self, world: &mut impl EntityLootWorld) -> Option<&mut PaperLootableInventory> {
        world.entity_loot_mut(self.0.0)
    }
}

impl SavedLootableData {
    /// Reads Paper's named compound from the containing tile or entity NBT.
    pub fn read(root: &super::block::Compound) -> Self {
        use super::block::Tag;
        let Some(Tag::Compound(data)) = root.get(NBT_ROOT) else {
            return Self::default();
        };
        let timestamp = |key| match data.get(key) {
            Some(Tag::Long(value)) => Some(*value),
            _ => None,
        };
        let num_refills = match data.get("numRefills") {
            Some(Tag::Int(value)) => Some(*value),
            _ => None,
        };
        let looted_players = match data.get("lootedPlayers") {
            Some(Tag::List(entries)) => entries
                .iter()
                .filter_map(|entry| {
                    let Tag::Compound(fields) = entry else {
                        return None;
                    };
                    let Some(Tag::Ints(words)) = fields.get("UUID") else {
                        return None;
                    };
                    let words: &[i32; 4] = words.as_slice().try_into().ok()?;
                    let mut id = [0; 16];
                    for (target, word) in id.as_chunks_mut::<4>().0.iter_mut().zip(words) {
                        *target = word.to_be_bytes();
                    }
                    let time = match fields.get("Time") {
                        Some(Tag::Long(time)) => *time,
                        _ => 0,
                    };
                    Some((id, time))
                })
                .collect(),
            _ => Vec::new(),
        };
        Self {
            last_fill: timestamp("lastFill"),
            next_refill: timestamp("nextRefill"),
            num_refills,
            looted_players,
        }
    }

    pub fn write(&self, root: &mut super::block::Compound) {
        use super::block::{Compound, Tag};
        let mut data = Compound::new();
        if let Some(time) = self.last_fill.filter(|&time| time != -1) {
            data.insert("lastFill".into(), Tag::Long(time));
        }
        if let Some(time) = self.next_refill.filter(|&time| time != -1) {
            data.insert("nextRefill".into(), Tag::Long(time));
        }
        if let Some(count) = self.num_refills.filter(|&count| count != 0) {
            data.insert("numRefills".into(), Tag::Int(count));
        }
        if !self.looted_players.is_empty() {
            let entries = self
                .looted_players
                .iter()
                .map(|(id, time)| {
                    let packed = id
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|word| i32::from_be_bytes(*word))
                        .collect();
                    let mut entry = Compound::from([("UUID".into(), Tag::Ints(packed))]);
                    if *time != 0 {
                        entry.insert("Time".into(), Tag::Long(*time));
                    }
                    Tag::Compound(entry)
                })
                .collect();
            data.insert("lootedPlayers".into(), Tag::List(entries));
        }
        if data.is_empty() {
            root.remove(NBT_ROOT);
        } else {
            root.insert(NBT_ROOT.into(), Tag::Compound(data));
        }
    }
}
