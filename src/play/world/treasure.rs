//! The owner resolves a generated single chest before its slots are observed.
//! Opening and breaking share the roll, but the break commits the table
//! removal and the block edit in the same transaction.
use super::*;
use crate::loot::treasure::{
    ChestRoll, ChestTable, buried, city_with_random, dungeon, stronghold_with_random,
};

mod command;
mod maps;
mod sequence;

const TRIAL_EQUIPMENT: [&str; 2] = [
    "minecraft:equipment/trial_chamber_melee",
    "minecraft:equipment/trial_chamber_ranged",
];
const OMINOUS_ITEMS: &str = "minecraft:spawners/trial_chamber/items_to_drop_when_ominous";

pub(super) struct Treasure(sequence::Sequence);

impl Treasure {
    pub(super) fn open(root: &Path, save: &Save) -> io::Result<Self> {
        sequence::Sequence::load(
            root,
            save.seed.unwrap_or_default(),
            save.is_copy() && !save.in_place_java(),
        )
        .map(Self)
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

    /// VaultBlockEntity.getRandomDisplayItemFromLootTable passes the
    /// level random explicitly. Previews never advance the reward stream.
    pub(super) fn vault_display(
        &self,
        registry: &RegistrySnapshot,
        ominous: bool,
        random: &mut impl crate::random::RandomSource,
    ) -> io::Result<crate::player_data::Item> {
        let enchant = self
            .0
            .enchantments
            .get()
            .ok_or_else(|| invalid("missing vault enchantments"))?;
        let mut choices = crate::loot::trial::vault::rewards(random, registry, enchant, ominous)?;
        let index = random.next_bounded(choices.len() as i32) as usize;
        Ok(choices.swap_remove(index))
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

    pub(super) fn trades(
        &self,
        tables: &crate::trading::Trading,
        job: &'static str,
        level: i32,
        biome: &str,
        context: crate::trading::Context<'_>,
    ) -> io::Result<Vec<crate::trading::Offer>> {
        let Some(random) = self.0.trades(job, level)? else {
            return Ok(Vec::new());
        };
        tables.roll(job, level, biome, random, context)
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
        pos: [i32; 3],
        registry: &RegistrySnapshot,
    ) -> io::Result<bool> {
        let Some(roll) = pot.roll else {
            return Ok(false);
        };
        let [stack]: [Option<crate::player_data::Item>; 1] = self
            .roll(roll, pos, registry)?
            .try_into()
            .map_err(|_| invalid("unexpected decorated pot loot capacity"))?;
        pot.item = stack;
        pot.roll = None;
        Ok(true)
    }

    pub(super) fn unpack(
        &self,
        data: &mut ChunkData,
        pos: [i32; 3],
        registry: &RegistrySnapshot,
    ) -> io::Result<bool> {
        let [x, y, z] = pos;
        if data
            .block(x, y, z)
            .is_some_and(|s| *s.name() == crate::chunk::pot::ID)
        {
            let mut pot = data.pot(pos, registry)?;
            if !self.unpack_pot(&mut pot, pos, registry)? {
                return Ok(false);
            }
            data.set_pot(pos, &pot, registry)?;
            return Ok(true);
        }
        let Some(grid) = data.block(x, y, z).and_then(StorageGrid::loot_grid) else {
            return Ok(false);
        };
        let Some(roll) = grid.chest_roll(data, pos)? else {
            return Ok(false);
        };
        let grid = if grid.is_barrel() {
            StorageGrid::barrel(self.0.barrel_rows.get().copied().unwrap_or(3))?
        } else {
            grid
        };
        let slots = self.roll(roll, pos, registry)?;
        grid.unpack_loot(data, pos, roll, &slots, registry)
    }
}

/// The published revision and the table consumed by this opener. A
/// competing player can receive the same contents without generating loot.
pub(in crate::play) struct OpenedChest {
    pub snapshot: Arc<ChunkData>,
    pub generated: Option<ChestTable>,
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

    pub(in crate::play) fn unpack_loot(
        &self,
        view: &View,
        pos @ [x, y, z]: [i32; 3],
        expected: Arc<ChunkData>,
    ) -> io::Result<Option<OpenedChest>> {
        let key = ChunkPos::new(x >> 4, z >> 4);
        let Some(grid) = expected.block(x, y, z).and_then(StorageGrid::loot_grid) else {
            return Ok(None);
        };
        if grid.is_half()
            || !self.supports_chests()
            || !visible(view.center, key)
            || expected.pos() != key
        {
            return Ok(None);
        }
        let Ok(Some(roll)) = grid.chest_roll(&expected, pos) else {
            return Ok(None);
        };
        // Serialize both racing visitors with the same file stripe as slot
        // changes and block removal. The tick worker never waits on disk.
        let _guard = self.files[stripe(key)].lock().unwrap();
        let registry = self.registry.clone().unwrap();
        let treasure = self.treasure.clone();
        let candidate = self.call(view.center, move |chunks| -> io::Result<_> {
            let Some(loaded) = chunks.get_mut(&key) else {
                return Ok(None);
            };
            if !loaded.editable || loaded.copied || loaded.writing.strong_count() != 0 {
                return Ok(None);
            }
            let current = loaded.chunk.read().unwrap().clone();
            if current.block(x, y, z) != expected.block(x, y, z) {
                return Ok(None);
            }
            match grid.chest_roll(&current, pos) {
                Ok(Some(now)) if now == roll => {}
                // A previous opener won the race. Always send the *current*
                // slots, even if that player has already taken some items.
                Ok(None) if grid.read(&current, pos, &registry).is_ok() => {
                    return Ok(Some((current, None)));
                }
                _ => return Ok(None),
            }
            let mut edited = (*current).clone();
            match treasure.unpack(&mut edited, pos, &registry) {
                Ok(true) => Ok(Some((Arc::new(edited), Some(loaded.begin_write())))),
                Ok(false) => Ok(None),
                Err(error) if error.kind() == io::ErrorKind::InvalidData => Ok(None),
                Err(error) => Err(error),
            }
        })??;
        let Some((data, token)) = candidate else {
            return Ok(None);
        };
        let generated = token.is_some().then_some(roll.table);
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
