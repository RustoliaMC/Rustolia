//! The owner resolves a generated single chest before its slots are observed.
//! Opening and breaking share the roll, but the break commits the table
//! removal and the block edit in the same transaction.
use super::*;
use crate::loot::treasure::{
    ChestRoll, ChestTable, buried, city_with_random, dungeon, stronghold_with_random,
};
use crate::nbt::Compound;
use crate::play::{LootGenerate, LootGenerateEvents};
use crate::player_data::Item;

mod command;
mod maps;
mod sequence;

const TRIAL_EQUIPMENT: [&str; 2] = [
    "minecraft:equipment/trial_chamber_melee",
    "minecraft:equipment/trial_chamber_ranged",
];
const OMINOUS_ITEMS: &str = "minecraft:spawners/trial_chamber/items_to_drop_when_ominous";

struct LootEvent {
    owner: Weak<TickWorld>,
    datapacks: Weak<RwLock<DataPacks>>,
    dispatch: LootGenerateEvents,
}

#[derive(Clone, Copy)]
pub(super) struct VehicleLoot<'a> {
    pub holder: &'a crate::play::MoveInventory,
    pub opener: Option<&'a crate::mobs::LootPlayer>,
    pub dimension: &'static str,
}

pub(super) struct Treasure(
    sequence::Sequence,
    OnceLock<LootEvent>,
    RwLock<crate::config::LootableSettings>,
);

fn now_millis() -> i64 {
    std::time::SystemTime::UNIX_EPOCH
        .elapsed()
        .unwrap_or_default()
        .as_millis() as i64
}

fn player_key(uuid: [u8; 16]) -> Tag {
    Tag::IntArray(
        uuid.chunks_exact(4)
            .map(|word| i32::from_be_bytes(word.try_into().unwrap()))
            .collect(),
    )
}

fn refill_ready(
    settings: crate::config::LootableSettings,
    metadata: &Compound,
    player: &Tag,
    now: i64,
) -> bool {
    let hits_limit = matches!(metadata.get("numRefills"), Some(Tag::Int(count))
        if settings.max_refills != -1 && i64::from(*count) >= settings.max_refills);
    if hits_limit
        || !matches!(metadata.get("nextRefill"), Some(Tag::Long(time)) if (0..=now).contains(time))
    {
        return false;
    }
    if settings.restrict_reloot
        && let Some(Tag::List(players)) = metadata.get("lootedPlayers")
    {
        for entry in players {
            if let Tag::Compound(entry) = entry
                && entry.get("UUID") == Some(player)
                && let Some(Tag::Long(time)) = entry.get("Time")
            {
                return settings
                    .reloot_time
                    .is_some_and(|delay| time.saturating_add(delay) < now);
            }
        }
    }
    true
}

impl Treasure {
    pub(super) fn open(root: &Path, save: &Save) -> io::Result<Self> {
        sequence::Sequence::load(
            root,
            save.seed.unwrap_or_default(),
            save.is_copy() && !save.in_place_java(),
        )
        .map(|sequence| Self(sequence, OnceLock::new(), RwLock::default()))
    }

    pub(super) fn configure(&self, settings: crate::config::LootableSettings) {
        *self.2.write().unwrap() = settings;
    }

    pub(super) fn retain_shulker_table(&self) -> bool {
        self.2.read().unwrap().retain_shulker_table
    }

    pub(super) fn opening_roll(
        &self,
        grid: StorageGrid,
        data: &ChunkData,
        pos: [i32; 3],
        player: Option<[u8; 16]>,
    ) -> io::Result<Option<ChestRoll<String>>> {
        if let Some(roll) = grid.pending_loot(data, pos)? {
            return Ok(Some(roll));
        }
        let settings = *self.2.read().unwrap();
        if settings.auto_replenish
            && let Some(uuid) = player
            && let Some(metadata) = grid.loot_metadata(data, pos)?
            && refill_ready(settings, metadata, &player_key(uuid), now_millis())
        {
            return grid.saved_loot(data, pos);
        }
        Ok(None)
    }

    pub(super) fn lootable_settings(&self) -> crate::config::LootableSettings {
        *self.2.read().unwrap()
    }

    pub(super) fn can_refill(&self, metadata: &Compound, player: [u8; 16]) -> bool {
        let settings = self.lootable_settings();
        settings.auto_replenish
            && refill_ready(settings, metadata, &player_key(player), now_millis())
    }

    pub(super) fn record_fill(
        &self,
        settings: crate::config::LootableSettings,
        previous: Option<Compound>,
        player: Option<[u8; 16]>,
    ) -> io::Result<Compound> {
        use crate::random::RandomSource;
        let now = now_millis();
        let mut metadata = previous.unwrap_or_default();
        let count = match metadata.get("numRefills") {
            Some(Tag::Int(count)) => count.saturating_add(1),
            _ => 1,
        };
        let range = (settings.refresh_max - settings.refresh_min) / 1000 + 1;
        let sample = reward_random()?.next_long() as u64;
        let delay = settings.refresh_min + (sample % range as u64) as i64 * 1000;
        metadata.insert("lastFill", Tag::Long(now));
        metadata.insert("nextRefill", Tag::Long(now.saturating_add(delay)));
        metadata.insert("numRefills", Tag::Int(count));
        if let Some(uuid) = player {
            let uuid = player_key(uuid);
            let mut players = match metadata.remove("lootedPlayers") {
                Some(Tag::List(players)) => players,
                _ => Vec::new(),
            };
            players.retain(
                |entry| !matches!(entry, Tag::Compound(data) if data.get("UUID") == Some(&uuid)),
            );
            players.push(Tag::Compound(
                [("UUID", uuid), ("Time", Tag::Long(now))]
                    .into_iter()
                    .collect(),
            ));
            metadata.insert("lootedPlayers", Tag::List(players));
        }
        Ok(metadata)
    }

    pub(super) fn install_loot_event(
        &self,
        owner: &Arc<TickWorld>,
        datapacks: &Arc<RwLock<DataPacks>>,
        dispatch: LootGenerateEvents,
    ) {
        let _ = self.1.set(LootEvent {
            owner: Arc::downgrade(owner),
            datapacks: Arc::downgrade(datapacks),
            dispatch,
        });
    }

    pub(super) fn save(&self) -> io::Result<()> {
        self.0.save()
    }

    pub(super) fn vault_rewards(
        &self,
        registry: &RegistrySnapshot,
        ominous: bool,
    ) -> io::Result<Vec<crate::player_data::Item>> {
        use crate::loot::trial::vault;
        let enchant = self
            .0
            .enchantments
            .get()
            .ok_or_else(|| invalid("missing vault enchantments"))?;
        self.0.trial(vault::table(ominous), |rng| {
            vault::rewards(rng, registry, enchant, ominous)
        })
    }

    pub(super) fn configured_rewards(
        &self,
        registry: &RegistrySnapshot,
        table: &str,
        pos: [i32; 3],
    ) -> io::Result<Vec<crate::player_data::Item>> {
        use crate::loot::trial::vault;
        if let Some(loot) = self.0.loot.get()
            && loot.contains_datapack_table(table)
        {
            return self.0.by_key(table, |rng| {
                loot.roll_datapack(table, registry, rng).unwrap_or_else(|| Ok(Vec::new()))
            });
        }
        if matches!(table, vault::NORMAL | vault::OMINOUS) {
            return self.vault_rewards(registry, table == vault::OMINOUS);
        }
        if crate::loot::trial::SPAWNER_TABLES.contains(&table) {
            return self.trial_spawner(table, registry);
        }
        match ChestTable::all().find(|entry| entry.key() == table) {
            Some(entry) => self.0.command_items(entry, pos, registry),
            None => Ok(Vec::new()),
        }
    }

    /// Previews use the level random and never advance the reward stream.
    pub(super) fn vault_display(
        &self,
        registry: &RegistrySnapshot,
        table: &str,
        pos: [i32; 3],
        random: &mut impl crate::random::RandomSource,
    ) -> io::Result<Option<crate::player_data::Item>> {
        use crate::loot::trial::vault;
        let mut choices = if let Some(items) = self.0.loot.get()
            .and_then(|loot| loot.roll_datapack(table, registry, random))
        {
            items?
        } else if matches!(table, vault::NORMAL | vault::OMINOUS) {
            let enchant = self.0.enchantments.get()
                .ok_or_else(|| invalid("missing vault enchantments"))?;
            vault::rewards(random, registry, enchant, table == vault::OMINOUS)?
        } else if crate::loot::trial::SPAWNER_TABLES.contains(&table) {
            crate::loot::trial::spawner(table, random, registry)?
        } else if let Some(entry) = ChestTable::all().find(|entry| entry.key() == table) {
            self.0.items(entry, pos, registry, random)?
        } else {
            return Ok(None);
        };
        if choices.is_empty() {
            return Ok(None);
        }
        let index = random.next_bounded(choices.len() as i32) as usize;
        Ok(Some(choices.swap_remove(index)))
    }

    pub(super) fn ominous_items(
        &self,
        seed: i64,
        registry: &RegistrySnapshot,
    ) -> io::Result<Vec<crate::player_data::Item>> {
        if seed == 0 {
            self.0.trial(OMINOUS_ITEMS, |rng| {
                crate::loot::trial::ominous_items(rng, registry)
            })
        } else {
            crate::loot::trial::ominous_items(
                &mut crate::random::LegacyRandomSource::new(seed),
                registry,
            )
        }
    }

    pub(super) fn trial_equipment(&self, mob: &mut crate::mobs::Mob) -> io::Result<()> {
        let ranged = match mob.kind {
            crate::mobs::Kind::Zombie | crate::mobs::Kind::Husk => false,
            crate::mobs::Kind::Skeleton
            | crate::mobs::Kind::Stray
            | crate::mobs::Kind::Bogged
            | crate::mobs::Kind::Parched => true,
            _ => return Ok(()),
        };
        self.0.trial(TRIAL_EQUIPMENT[usize::from(ranged)], |rng| {
            mob.gear.roll_trial(rng, ranged);
            Ok(())
        })
    }

    pub(super) fn trial_spawner(
        &self,
        key: &str,
        registry: &RegistrySnapshot,
    ) -> io::Result<Vec<crate::player_data::Item>> {
        let table = crate::loot::trial::SPAWNER_TABLES
            .into_iter()
            .find(|name| *name == key)
            .ok_or_else(|| invalid("unknown trial spawner reward"))?;
        self.0.trial(table, |rng| {
            crate::loot::trial::spawner(table, rng, registry)
        })
    }

    pub(super) fn panda_sneeze(&self) -> io::Result<bool> {
        self.0.panda_sneeze()
    }

    pub(super) fn piglin_barter(
        &self,
        registry: &RegistrySnapshot,
    ) -> io::Result<Vec<crate::player_data::Item>> {
        self.0.piglin_barter(registry)
    }

    pub(super) fn fish(
        &self,
        registry: &RegistrySnapshot,
        open_water: bool,
        jungle: bool,
        luck: f32,
    ) -> io::Result<Vec<crate::player_data::Item>> {
        self.0.fish(crate::loot::fishing::Context {
            registry,
            enchanting: self
                .0
                .enchantments
                .get()
                .ok_or_else(|| invalid("missing fishing enchantments"))?,
            open_water,
            jungle,
            luck,
        })
    }

    pub(super) fn live_reward(
        &self,
        loot: &crate::loot::LootTables,
        key: &str,
        registry: &RegistrySnapshot,
        reward: crate::loot::LiveReward<'_>,
        location: crate::loot::LiveLootLocation<'_>,
    ) -> io::Result<Vec<crate::player_data::Item>> {
        loot.live_reward(key, registry, reward, location, |sequence, roll| {
            if let Some(sequence) = sequence {
                return self.0.by_key(sequence, roll);
            }
            let mut stream = self.0.anonymous.lock().unwrap();
            let mut attempt = stream.clone();
            let items = roll(&mut attempt)?;
            *stream = attempt;
            Ok(items)
        })
    }

    pub(super) fn archaeology(
        &self,
        table: &'static str,
        seed: i64,
        registry: &RegistrySnapshot,
    ) -> io::Result<crate::player_data::Item> {
        if seed == 0 {
            self.0.archaeology(table, registry)
        } else {
            crate::loot::archaeology::roll(
                &mut crate::random::LegacyRandomSource::new(seed),
                table,
                registry,
            )
        }
    }

    pub(super) fn hero_gifts(
        &self,
        registry: &RegistrySnapshot,
        profession: &str,
        baby: bool,
    ) -> io::Result<Vec<crate::player_data::Item>> {
        self.0.gift(
            crate::loot::gift::Gift::for_villager(profession, baby),
            registry,
        )
    }

    pub(super) fn roll(
        &self,
        roll: ChestRoll,
        pos: [i32; 3],
        registry: &RegistrySnapshot,
    ) -> io::Result<Vec<Option<crate::player_data::Item>>> {
        if roll.seed == 0 {
            return self.0.roll_at(roll.table, pos, registry);
        }
        match roll.table {
            ChestTable::Template(table) => self.0.template(
                table,
                pos,
                &mut crate::random::LegacyRandomSource::new(roll.seed),
                registry,
            ),
            ChestTable::Buried => buried(roll.seed),
            ChestTable::Dungeon => dungeon(roll.seed, registry),
            ChestTable::JungleDispenser => crate::loot::treasure::jungle_dispenser(
                &mut crate::random::LegacyRandomSource::new(roll.seed),
            ),
            ChestTable::EndCity => city_with_random(
                &mut crate::random::LegacyRandomSource::new(roll.seed),
                registry,
                self.0.enchantments.get(),
            ),
            ChestTable::StrongholdCorridor
            | ChestTable::StrongholdCrossing
            | ChestTable::StrongholdLibrary => stronghold_with_random(
                roll.table,
                &mut crate::random::LegacyRandomSource::new(roll.seed),
                registry,
                self.0.enchantments.get(),
            ),
        }
    }

    pub(super) fn unpack_pot(
        &self,
        pot: &mut crate::chunk::pot::Pot,
        data: &ChunkData,
        pos: [i32; 3],
        registry: &RegistrySnapshot,
    ) -> io::Result<bool> {
        let Some(roll) = pot.roll else {
            return Ok(false);
        };
        let [stack]: [Option<crate::player_data::Item>; 1] = self
            .roll_removal(data, pos, roll, 1, registry, None)?
            .try_into()
            .map_err(|_| invalid("unexpected decorated pot loot capacity"))?;
        pot.item = stack;
        pot.roll = None;
        Ok(true)
    }

    pub(super) fn registered(&self, roll: &ChestRoll<String>) -> bool {
        roll.table == "minecraft:empty"
            || roll.builtin().is_some()
            || self
                .0
                .loot
                .get()
                .is_some_and(|loot| loot.contains_datapack_table(&roll.table))
    }

    pub(super) fn unpack(
        &self,
        data: &mut ChunkData,
        pos: [i32; 3],
        registry: &RegistrySnapshot,
    ) -> io::Result<bool> {
        self.unpack_for(data, pos, registry, None)
    }

    pub(super) fn unpack_for(
        &self,
        data: &mut ChunkData,
        pos: [i32; 3],
        registry: &RegistrySnapshot,
        source: Option<(i32, f32)>,
    ) -> io::Result<bool> {
        self.unpack_player(data, pos, registry, source, None)
    }

    pub(super) fn unpack_player(
        &self,
        data: &mut ChunkData,
        pos: [i32; 3],
        registry: &RegistrySnapshot,
        source: Option<(i32, f32)>,
        player: Option<[u8; 16]>,
    ) -> io::Result<bool> {
        let [x, y, z] = pos;
        if data
            .block(x, y, z)
            .is_some_and(|s| *s.name() == crate::chunk::pot::ID)
        {
            let mut pot = data.pot(pos, registry)?;
            if !self.unpack_pot(&mut pot, data, pos, registry)? {
                return Ok(false);
            }
            data.set_pot(pos, &pot, registry)?;
            return Ok(true);
        }
        let Some(grid) = data.block(x, y, z).and_then(StorageGrid::loot_grid) else {
            return Ok(false);
        };
        let grid = if grid.is_barrel() {
            StorageGrid::barrel(self.0.barrel_rows.get().copied().unwrap_or(3))?
        } else {
            grid
        };
        let Some(roll) = self.opening_roll(grid, data, pos, player)? else {
            return Ok(false);
        };
        let initial = grid.pending_loot(data, pos)?.is_some();
        let settings = *self.2.read().unwrap();
        let mut generated = roll.clone();
        if settings.auto_replenish && settings.reset_seed {
            generated.seed = 0;
        }
        if initial {
            let slots =
                self.container_slots(data, pos, grid.capacity(), &generated, registry, source)?;
            if !grid.unpack_loot(data, pos, &roll, &slots, registry)? {
                return Ok(false);
            }
        } else {
            let mut items = grid.read(data, pos, registry)?;
            let empty = items.iter().filter(|item| item.is_none()).count();
            if empty != 0 {
                let slots = self.container_slots(data, pos, empty, &generated, registry, source)?;
                for (old, fresh) in items.iter_mut().filter(|item| item.is_none()).zip(slots) {
                    *old = fresh;
                }
                grid.write(data, pos, &items, registry)?;
            }
        }
        if settings.auto_replenish {
            let previous = grid.loot_metadata(data, pos)?.cloned();
            let metadata = self.record_fill(settings, previous, player)?;
            grid.record_loot_fill(data, pos, &generated, metadata)?;
        }
        Ok(true)
    }

    pub(super) fn roll_removal(
        &self,
        data: &ChunkData,
        pos: [i32; 3],
        roll: ChestRoll,
        capacity: usize,
        registry: &RegistrySnapshot,
        source: Option<(i32, f32)>,
    ) -> io::Result<Vec<Option<Item>>> {
        if self.1.get().is_none() {
            return self.roll(roll, pos, registry);
        }
        let roll = ChestRoll {
            table: roll.table.key().to_owned(),
            seed: roll.seed,
        };
        self.container_slots(data, pos, capacity, &roll, registry, source)
    }

    pub(super) fn container_slots(
        &self,
        data: &ChunkData,
        pos: [i32; 3],
        capacity: usize,
        roll: &ChestRoll<String>,
        registry: &RegistrySnapshot,
        source: Option<(i32, f32)>,
    ) -> io::Result<Vec<Option<Item>>> {
        self.container_slots_for(data, pos, capacity, roll, registry, source, None)
    }

    pub(super) fn vehicle_slots(
        &self,
        data: &ChunkData,
        roll: &ChestRoll<String>,
        registry: &RegistrySnapshot,
        source: Option<(i32, f32)>,
        vehicle: VehicleLoot<'_>,
    ) -> io::Result<Vec<Option<Item>>> {
        let capacity = vehicle.holder.slots.iter().filter(|slot| slot.is_none()).count();
        self.container_slots_for(data, vehicle.holder.pos, capacity, roll, registry, source, Some(vehicle))
    }

    fn container_slots_for(
        &self,
        data: &ChunkData,
        pos: [i32; 3],
        capacity: usize,
        roll: &ChestRoll<String>,
        registry: &RegistrySnapshot,
        source: Option<(i32, f32)>,
        vehicle: Option<VehicleLoot<'_>>,
    ) -> io::Result<Vec<Option<Item>>> {
        // Continue the same random stream for slot allocation after dispatch.
        let fill = |rng: &mut crate::random::XoroshiroRandomSource| {
            self.fill_container(data, pos, capacity, roll, registry, source, vehicle, rng)
        };
        if roll.seed != 0 {
            self.fill_container(
                data, pos, capacity, roll, registry, source, vehicle,
                &mut crate::random::LegacyRandomSource::new(roll.seed),
            )
        } else if let Some(builtin) = roll.builtin() {
            self.0.for_chest(builtin.table, fill)
        } else {
            self.0.by_key(&roll.table, fill)
        }
    }

    fn fill_container(
        &self,
        data: &ChunkData,
        pos: [i32; 3],
        capacity: usize,
        roll: &ChestRoll<String>,
        registry: &RegistrySnapshot,
        source: Option<(i32, f32)>,
        vehicle: Option<VehicleLoot<'_>>,
        rng: &mut impl crate::random::RandomSource,
    ) -> io::Result<Vec<Option<Item>>> {
        let raw = self.0.loot.get().and_then(|loot| {
            if let Some(vehicle) = vehicle {
                let origin = vehicle.holder.vehicle.as_ref()?.pose.pos;
                let [x, y, z] = pos;
                let biome = data.biome(x, y, z).map(|name| name.to_string_lossy());
                loot.roll_vehicle_datapack(&roll.table, registry, rng, origin, crate::loot::LiveLootLocation {
                    dimension: vehicle.dimension,
                    chunk: Some(data),
                    biome: biome.as_deref().unwrap_or_default(),
                }, vehicle.opener)
            } else {
                loot.roll_datapack(&roll.table, registry, rng)
            }
        });
        let items = if let Some(items) = raw {
            items?
        } else if roll.table == "minecraft:empty" {
            Vec::new()
        } else {
            let builtin = roll
                .builtin()
                .ok_or_else(|| invalid("unregistered container loot table"))?;
            self.0.items(builtin.table, pos, registry, rng)?
        };
        self.fill_edited_for(data, pos, capacity, &roll.table, source, vehicle.map(|vehicle| vehicle.holder), rng, items)
    }

    pub(super) fn fill_edited(
        &self,
        data: &ChunkData,
        pos: [i32; 3],
        capacity: usize,
        table: &str,
        source: Option<(i32, f32)>,
        rng: &mut impl crate::random::RandomSource,
        items: Vec<Item>,
    ) -> io::Result<Vec<Option<Item>>> {
        self.fill_edited_for(data, pos, capacity, table, source, None, rng, items)
    }

    fn fill_edited_for(
        &self,
        data: &ChunkData,
        pos: [i32; 3],
        capacity: usize,
        table: &str,
        source: Option<(i32, f32)>,
        vehicle: Option<&crate::play::MoveInventory>,
        rng: &mut impl crate::random::RandomSource,
        items: Vec<Item>,
    ) -> io::Result<Vec<Option<Item>>> {
        let items = if let Some(event) = self.1.get()
            && let Some(owner) = event.owner.upgrade()
            && let Some(datapacks) = event.datapacks.upgrade()
        {
            let definition = datapacks
                .read()
                .unwrap()
                .overlay
                .custom_loot_table_json(table)
                .cloned();
            (event.dispatch)(
                LootGenerate {
                    pos,
                    table,
                    definition,
                    source,
                    vehicle,
                    owner: &owner,
                    chunk: data,
                },
                items,
            )
        } else {
            Some(items)
        };
        match items {
            Some(items) => crate::loot::treasure::fill_datapack_slots(rng, items, capacity),
            // The pending table is still consumed, and cancellation skips the slot shuffle.
            None => Ok(vec![None; capacity]),
        }
    }
}

/// The published revision and the table consumed by this opener. A
/// competing player can receive the same contents without generating loot.
impl crate::trading::TradeRandom for Treasure {
    fn draw<T>(
        &self,
        sequence: Option<&str>,
        roll: impl FnOnce(&mut crate::random::XoroshiroRandomSource) -> io::Result<T>,
    ) -> io::Result<T> {
        match sequence {
            Some(id) => self.0.by_key(id, roll),
            None => roll(&mut self.0.anonymous.lock().unwrap()),
        }
    }
}

pub(in crate::play) struct OpenedChest {
    pub snapshot: Arc<ChunkData>,
    pub generated: Option<String>,
}

impl std::ops::Deref for OpenedChest {
    type Target = ChunkData;

    fn deref(&self) -> &ChunkData {
        &self.snapshot
    }
}

impl World {
    pub(in crate::play) fn share_random_sequences(&self, primary: &Self) {
        self.treasure.0.share(&primary.treasure.0);
    }

    pub(in crate::play) fn sequence_names(&self) -> Vec<String> {
        self.treasure.0.names()
    }

    pub(in crate::play) fn random_draw(
        &self,
        id: Option<&str>,
        min: i32,
        max: i32,
    ) -> io::Result<i32> {
        use crate::random::RandomSource;
        match id {
            Some(id) => self.treasure.0.draw(id, min, max),
            None => Ok(self
                .treasure
                .0
                .anonymous
                .lock()
                .unwrap()
                .next_int_inclusive(min, max)),
        }
    }

    pub(in crate::play) fn random_reset(
        &self,
        id: Option<&str>,
        options: Option<crate::commands::random::SeedOptions>,
    ) -> io::Result<i32> {
        self.treasure
            .0
            .reset(self.seed().unwrap_or_default(), id, options)
    }

    // Compile the extra on_random_loot choices once, before owner ticks.
    pub(in crate::play) fn install_chest_enchantments(
        &self,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        if let Some(loot) = &self.loot {
            self.treasure
                .0
                .loot
                .set(loot.clone())
                .map_err(|_| invalid("duplicate container loot tables"))?;
        }
        self.treasure
            .0
            .barrel_rows
            .set(self.barrel_rows)
            .map_err(|_| invalid("duplicate barrel row settings"))?;
        if let Some(maps) = maps::LootMaps::new(self, registry)? {
            self.treasure
                .0
                .maps
                .set(maps)
                .map_err(|_| invalid("duplicate chest map locator"))?;
        }
        if let Some(anvils) = &self.anvils {
            self.treasure
                .0
                .template_enchantments
                .set(crate::loot::treasure::TemplateEnchantments::new(
                    anvils, registry,
                )?)
                .map_err(|_| invalid("template chest enchantments already loaded"))?;
        }
        if let Some(table) = self.enchanting.as_ref() {
            self.treasure
                .0
                .enchantments
                .set(table.loot_rules(registry)?)
                .map_err(|_| invalid("chest enchantments already loaded"))?;
        }
        Ok(())
    }

    pub(super) fn loot_player_uuid(&self, source: Option<(i32, f32)>) -> Option<[u8; 16]> {
        self.mobs.get()?.players.plugin_player_uuid(source?.0)
    }

    pub(in crate::play) fn opening_loot(
        &self,
        grid: StorageGrid,
        snapshot: &ChunkData,
        pos: [i32; 3],
        source: Option<(i32, f32)>,
    ) -> io::Result<Option<ChestRoll<String>>> {
        self.treasure
            .opening_roll(grid, snapshot, pos, self.loot_player_uuid(source))
    }

    pub(in crate::play) fn unpack_loot(
        &self,
        view: &View,
        pos @ [x, y, z]: [i32; 3],
        expected: Arc<ChunkData>,
        source: Option<(i32, f32)>,
    ) -> io::Result<Option<OpenedChest>> {
        let key = ChunkPos::new(x >> 4, z >> 4);
        let Some(mut grid) = expected.block(x, y, z).and_then(StorageGrid::loot_grid) else {
            return Ok(None);
        };
        if grid.is_barrel() {
            grid = StorageGrid::barrel(self.barrel_rows)?;
        }
        if grid.is_half()
            || !self.supports_chests()
            || !visible(view.center, key)
            || expected.pos() != key
        {
            return Ok(None);
        }
        let player = self.loot_player_uuid(source);
        let Ok(Some(roll)) = self.treasure.opening_roll(grid, &expected, pos, player) else {
            return Ok(None);
        };
        // Serialize both racing visitors with the same file stripe as slot
        // changes and block removal. The tick worker never waits on disk.
        let _guard = self.files[stripe(key)].lock().unwrap();
        let registry = self.registry.clone().unwrap();
        let treasure = self.treasure.clone();
        let table = roll.table.clone();
        let candidate = self.call(view.center, move |chunks| -> io::Result<_> {
            let Some(loaded) = chunks.get_mut(&key) else {
                return Ok(None);
            };
            if !loaded.editable || loaded.copied || loaded.writing.strong_count() != 0 {
                return Ok(None);
            }
            let current = loaded.chunk.read().unwrap().clone();
            let Ok(lock) = grid.lock(&current, pos) else {
                return Ok(None);
            };
            if current.block(x, y, z) != expected.block(x, y, z) || lock != grid.lock(&expected, pos)? {
                return Ok(None);
            }
            match treasure.opening_roll(grid, &current, pos, player) {
                Ok(Some(now)) if now == roll => {}
                // A previous opener won the race. Always send the *current*
                // slots, even if that player has already taken some items.
                Ok(None) if grid.read(&current, pos, &registry).is_ok() => {
                    return Ok(Some((current, None)));
                }
                _ => return Ok(None),
            }
            let mut edited = (*current).clone();
            match treasure.unpack_player(&mut edited, pos, &registry, source, player) {
                Ok(true) => Ok(Some((Arc::new(edited), Some(loaded.begin_write())))),
                Ok(false) => Ok(None),
                Err(error) if error.kind() == io::ErrorKind::InvalidData => Ok(None),
                Err(error) => Err(error),
            }
        })??;
        let Some((data, token)) = candidate else {
            return Ok(None);
        };
        let generated = token.is_some().then_some(table);
        if let Some(_token) = token {
            self.save.write(&data)?;
            let published = data.clone();
            self.commit(view.center, move |chunks| {
                let loaded = chunks.get_mut(&key).expect("view pins loot chest");
                loaded.replace(published);
                loaded.container_changed(pos);
            })?;
        }
        Ok(Some(OpenedChest {
            snapshot: data,
            generated,
        }))
    }
}

#[test]
fn configured_vault_displays_and_ejects_datapack_rewards() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let save = Save::open(root.path())?;
    let treasure = Treasure::open(root.path(), &save)?;
    let registry = crate::registry::heightmap_registry();
    crate::datapack::tests::write_pack(root.path(), "prizes", None, &[(
        "demo/loot_table/prize.json",
        r#"{"type":"minecraft:chest","pools":[{"rolls":1,"entries":[{"type":"minecraft:item","name":"minecraft:stone"}]}]}"#,
    )])?;
    let pack = DataPackOverlay::discover(root.path(), &[], &[])?;
    let loot = crate::loot::LootTables::default().with_datapacks(&pack.overlay, &registry);
    assert!(treasure.0.loot.set(Arc::new(loot)).is_ok());
    let pos = [42, 64, 40];
    let mut random = crate::random::LegacyRandomSource::new(0);
    let item = crate::player_data::Item::new("stone", 1)?;
    assert_eq!(treasure.vault_display(&registry, "demo:prize", pos, &mut random)?, Some(item.clone()));
    assert_eq!(treasure.configured_rewards(&registry, "demo:prize", pos)?, [item]);
    assert!(treasure.configured_rewards(&registry, "demo:missing", pos)?.is_empty());
    Ok(())
}

#[test]
fn registered_container_loot_uses_destination_slots_and_preserves_metadata() -> io::Result<()> {
    use crate::nbt::{Compound, Tag};
    let root = tempfile::tempdir()?;
    let save = Save::open(root.path())?;
    let treasure = Treasure::open(root.path(), &save)?;
    let registry = crate::registry::heightmap_registry();
    let pack = root.path().join("datapacks/storage");
    let tables = pack.join("data/example/loot_table");
    std::fs::create_dir_all(&tables)?;
    std::fs::write(
        pack.join("pack.mcmeta"),
        r#"{"pack":{"description":"Storage","min_format":[121,0],"max_format":[121,1]}}"#,
    )?;
    std::fs::write(
        tables.join("supplies.json"),
        r#"{"type":"minecraft:chest","pools":[{"rolls":1,"entries":[{"type":"minecraft:item","name":"minecraft:stone"}]}]}"#,
    )?;
    let pack = DataPackOverlay::discover(root.path(), &[], &[])?;
    let loot = crate::loot::LootTables::default().with_datapacks(&pack.overlay, &registry);
    assert!(loot.contains_datapack_table("example:supplies"));
    assert!(treasure.0.loot.set(Arc::new(loot)).is_ok());
    treasure.0.barrel_rows.set(4).unwrap();

    let pos @ [x, y, z] = [42, 64, 40];
    for (block, size) in [
        ("minecraft:chest", 27),
        ("minecraft:trapped_chest", 27),
        ("minecraft:barrel", 36),
        ("minecraft:dispenser", 9),
        ("minecraft:dropper", 9),
        ("minecraft:blue_shulker_box", 27),
        ("minecraft:hopper", 5),
    ] {
        let mut data = crate::storage::flat_chunk(CENTER);
        let state = BlockState::new(block);
        let grid = StorageGrid::loot_grid(&state).unwrap();
        data.set_block(x, y, z, state).unwrap();
        let mut entity: Compound = [
            ("id", Tag::String(grid.entity_id().into())),
            ("CustomName", Tag::String("Supplies".into())),
            ("example:extra", Tag::Int(55)),
            ("LootTable", Tag::String("example:supplies".into())),
            ("LootTableSeed", Tag::Long(42)),
        ]
        .into_iter()
        .collect();
        if block == crate::chunk::HOPPER {
            entity.insert("TransferCooldown", Tag::Int(6));
        }
        data.install_template_record(pos, entity)?;
        assert!(grid.read(&data, pos, &registry).is_err());
        assert!(treasure.unpack(&mut data, pos, &registry)?, "{block}");
        assert!(!treasure.unpack(&mut data, pos, &registry)?);
        let grid = if grid.is_barrel() {
            StorageGrid::barrel(4)?
        } else {
            grid
        };
        let slots = grid.read(&data, pos, &registry)?;
        assert_eq!(slots.len(), size);
        assert_eq!(
            slots.into_iter().flatten().collect::<Vec<_>>(),
            [crate::player_data::Item::new("stone", 1)?]
        );
        assert!(grid.write(&mut data, pos, &vec![None; size], &registry)?);
        let (_, saved) = data.find_block_entity_id(pos, grid.entity_id())?.unwrap();
        assert_eq!(saved.get("example:extra"), Some(&Tag::Int(55)));
        assert_eq!(
            saved.get("CustomName"),
            Some(&Tag::String("Supplies".into()))
        );
        assert!(saved.get("LootTable").is_none() && saved.get("LootTableSeed").is_none());
        if block == crate::chunk::HOPPER {
            assert_eq!(saved.get("TransferCooldown"), Some(&Tag::Int(6)));
        }
    }
    Ok(())
}

#[test]
fn deferred_loot_edits_before_slot_allocation_and_consumes_a_cancelled_roll() -> io::Result<()> {
    use crate::nbt::{Compound, Tag};
    let root = tempfile::tempdir()?;
    let registry = RegistrySnapshot::load(crate::assets_path::resolve(crate::registry::VANILLA_SNAPSHOT))?;
    crate::datapack::tests::write_pack(root.path(), "loot", None, &[(
        "demo/loot_table/supplies.json",
        r#"{"type":"minecraft:chest","pools":[{"rolls":2,"entries":[{"type":"minecraft:item","name":"minecraft:stone"}]}]}"#,
    )])?;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let settings = crate::play::PlaySettings {
        paper_events: crate::play::PaperEvents {
            loot_generate: Some(Arc::new({
                let seen = seen.clone();
                move |event, mut items| {
                    assert_eq!(event.table, "demo:supplies");
                    assert!(event.definition.is_some());
                    assert_eq!(event.source, Some((37, 1.5)));
                    assert_eq!(event.chunk.pos(), CENTER);
                    assert_eq!(items.len(), 2);
                    assert!(items.iter().all(|item| item.id == "minecraft:stone"));
                    seen.lock().unwrap().push(event.pos);
                    if event.pos[0] == 43 {
                        return None;
                    }
                    items.pop();
                    items[0] = Item::new("barrel", 1).unwrap();
                    items.push(Item::new("torch", 1).unwrap());
                    Some(items)
                }
            })),
            ..Default::default()
        },
        ..Default::default()
    };
    let (world, executor) = World::configured(root.path(), &settings)?;
    let overlay = DataPackOverlay::discover(root.path(), &[], &[])?;
    let loot = crate::loot::LootTables::default().with_datapacks(&overlay.overlay, &registry);
    assert!(world.treasure.0.loot.set(Arc::new(loot)).is_ok());
    let grid = StorageGrid::barrel(3)?;
    let mut data = crate::storage::flat_chunk(CENTER);
    for pos @ [x, y, z] in [[42, 64, 40], [43, 64, 40]] {
        data.set_block(x, y, z, BlockState::new("minecraft:barrel")).unwrap();
        let fields: Compound = [
            ("id", Tag::String(grid.entity_id().into())),
            ("LootTable", Tag::String("demo:supplies".into())),
            ("LootTableSeed", Tag::Long(42)),
        ].into_iter().collect();
        data.install_template_record(pos, fields)?;
        assert!(world.treasure.unpack_for(&mut data, pos, &registry, Some((37, 1.5)))?);
        assert!(!world.treasure.unpack_for(&mut data, pos, &registry, Some((37, 1.5)))?);
        assert!(grid.pending_loot(&data, pos)?.is_none());
        let mut items = grid.read(&data, pos, &registry)?.into_iter().flatten().collect::<Vec<_>>();
        items.sort_by(|a, b| a.id.cmp(&b.id));
        if x == 42 {
            assert_eq!(items, [Item::new("barrel", 1)?, Item::new("torch", 1)?]);
        } else {
            assert!(items.is_empty());
        }
    }
    assert_eq!(*seen.lock().unwrap(), [[42, 64, 40], [43, 64, 40]]);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn paper_loot_refills_survive_chunk_reload_and_respect_player_history() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper-world.yml");
    std::fs::write(
        path,
        "lootables: {auto-replenish: true, refresh-min: 0s, refresh-max: 0s, max-refills: 2}\n",
    )?;
    let (world, executor) = World::configured(dir.path(), &PlaySettings::default())?;
    let registry = crate::registry::terrain_registry(&[]);
    let pos = [42, 64, 40];
    let grid = StorageGrid::SINGLE_CHEST;
    let mut data = crate::storage::flat_chunk(CENTER);
    data.set_block(pos[0], pos[1], pos[2], BlockState::new("minecraft:chest"))
        .map_err(io::Error::other)?;
    data.install_template_record(
        pos,
        [
            ("id", Tag::String(grid.entity_id().into())),
            ("Items", Tag::List(Vec::new())),
            ("LootTable", Tag::String("minecraft:empty".into())),
            ("LootTableSeed", Tag::Long(12)),
        ]
        .into_iter()
        .collect(),
    )?;
    let first = Some([1; 16]);
    let second = Some([2; 16]);
    assert!(
        world
            .treasure
            .unpack_player(&mut data, pos, &registry, None, first)?
    );
    assert!(grid.pending_loot(&data, pos)?.is_none());
    assert_eq!(grid.saved_loot(&data, pos)?.unwrap().seed, 0);
    let mut data = ChunkData::from_nbt(data.into_nbt()).map_err(io::Error::other)?;
    assert!(!world.treasure.unpack(&mut data, pos, &registry)?);
    assert!(
        !world
            .treasure
            .unpack_player(&mut data, pos, &registry, None, first)?
    );
    assert!(
        world
            .treasure
            .unpack_player(&mut data, pos, &registry, None, second)?
    );
    assert!(
        !world
            .treasure
            .unpack_player(&mut data, pos, &registry, None, Some([3; 16]))?
    );
    let saved = grid.loot_metadata(&data, pos)?.unwrap();
    assert_eq!(saved.get("numRefills"), Some(&Tag::Int(2)));
    executor.shutdown().unwrap();
    Ok(())
}
