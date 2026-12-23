//! Gameplay loot contexts for LootCommand. Only the source table is evaluated.
//! Read a loaded, immutable snapshot and release its region before routing
//! the result to a player, block holder or the world item owner.
use super::*;
use crate::commands::data::Candidate;
use crate::loot::{archaeology, fishing, gift::Gift, trial};
use crate::player_data::Item;

fn no_table(id: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("Unknown loot table {id}"),
    )
}

impl World {
    fn loot_snapshot(&self, [x, y, z]: [i32; 3]) -> io::Result<Arc<ChunkData>> {
        if !(-30_000_000..30_000_000).contains(&x)
            || !(-30_000_000..30_000_000).contains(&z)
            || !self.dimension().build_range().contains(&y)
        {
            return Err(invalid("That position is out of this world"));
        }
        let key = ChunkPos::new(x >> 4, z >> 4);
        let live = self.live.clone();
        self.dispatch(key, RequestMode::Resident, move |chunks| {
            chunks
                .get(&key)
                .filter(|_| {
                    live.owns(key)
                        && live
                            .chunk_state(key)
                            .is_some_and(|s| s.status != FullChunkStatus::Inaccessible)
                })
                .map(|loaded| loaded.chunk.read().unwrap().clone())
                .ok_or_else(|| invalid("That position is not loaded"))
        })?
    }

    /// Pair the active tables with the registry from the same reload.
    /// Release the pack lock before querying the executing entity or chunk.
    pub(in crate::play) fn command_loot_tables(
        &self,
    ) -> Option<(Arc<crate::loot::LootTables>, Arc<RegistrySnapshot>)> {
        let packs = self.current_datapacks().read().unwrap();
        let tables = packs.tables.loot.clone().or_else(|| self.loot.clone())?;
        let registry = packs
            .client
            .as_ref()
            .map(|p| p.registry.clone())
            .or_else(|| self.registry.clone())?;
        Some((tables, registry))
    }

    pub(in crate::play) fn roll_named_loot(
        &self,
        source: &crate::commands::loot::Table,
        pos: [i32; 3],
        fish: bool,
    ) -> io::Result<Vec<Item>> {
        let registry = self
            .registry
            .as_deref()
            .ok_or_else(|| invalid("Missing item registry"))?;
        // The fish form requires a loaded block even when its table does
        // not actually inspect the fishing location.
        let location = fish.then(|| self.loot_snapshot(pos)).transpose()?;
        let treasure = &self.treasure;
        use crate::commands::loot::Table;
        let table = match source {
            Table::Named(id) => id.as_str(),
            Table::Inline(inline) => {
                if self.staged_copy() {
                    return Err(invalid("cannot roll copied world loot"));
                }
                if let Some(id) = &inline.sequence {
                    return treasure.0.by_key(id, |rng| inline.roll(rng, registry));
                }
                let mut stream = treasure.0.anonymous.lock().unwrap();
                let mut attempt = stream.clone();
                let items = inline.roll(&mut attempt, registry)?;
                *stream = attempt;
                return Ok(items);
            }
        };
        if let Some(table) = ChestTable::all().find(|entry| entry.key() == table) {
            return treasure.0.command_items(table, pos, registry);
        }
        if let Some(name) = table
            .strip_prefix("minecraft:gameplay/hero_of_the_village/")
            .and_then(|s| s.strip_suffix("_gift"))
            && let Some(gift) = Gift::all().find(|g| g.0 == name)
        {
            return treasure.0.gift(gift, registry);
        }
        if let Some(key) = archaeology::TABLES.into_iter().find(|&id| id == table) {
            return treasure
                .archaeology(key, 0, registry)
                .map(|item| vec![item]);
        }
        match table {
            "minecraft:empty" => Ok(vec![]),
            trial::vault::NORMAL | trial::vault::OMINOUS => {
                treasure.vault_rewards(registry, table == trial::vault::OMINOUS)
            }
            OMINOUS_ITEMS => treasure.ominous_items(0, registry),
            name if trial::SPAWNER_TABLES.contains(&name) => treasure.trial_spawner(name, registry),
            "minecraft:gameplay/piglin_bartering" => treasure.piglin_barter(registry),
            "minecraft:gameplay/panda_sneeze" => {
                if treasure.panda_sneeze()? {
                    Ok(vec![Item::new("slime_ball", 1)?])
                } else {
                    Ok(vec![])
                }
            }
            "minecraft:gameplay/fishing"
            | "minecraft:gameplay/fishing/fish"
            | "minecraft:gameplay/fishing/junk"
            | "minecraft:gameplay/fishing/treasure" => {
                let [x, y, z] = pos;
                let biome = if let Some(maps) = treasure.0.maps.get() {
                    Some(maps.biome(pos)?)
                } else {
                    location
                        .as_deref()
                        .and_then(|c| c.biome(x, y, z))
                        .map(|id| id.to_string_lossy())
                };
                let jungle = matches!(
                    biome.as_deref(),
                    Some(
                        "minecraft:jungle" | "minecraft:sparse_jungle" | "minecraft:bamboo_jungle"
                    )
                );
                // THIS_ENTITY is the command source, not a fishing hook.
                // It cannot satisfy the open-water predicate and none of
                // the rod's Luck of the Sea is added to the context.
                if table == "minecraft:gameplay/fishing" {
                    return treasure.fish(registry, false, jungle, 0.);
                }
                let enchanting = treasure
                    .0
                    .enchantments
                    .get()
                    .ok_or_else(|| invalid("missing fishing enchantments"))?;
                treasure.0.by_key(table, |rng| {
                    fishing::category(
                        table,
                        rng,
                        fishing::Context {
                            registry,
                            enchanting,
                            open_water: false,
                            jungle,
                            luck: 0.,
                        },
                    )
                })
            }
            _ => Err(no_table(table)),
        }
    }

    pub(in crate::play) fn roll_mob_loot(
        &self,
        target: Candidate,
        player: bool,
        looting: u8,
    ) -> io::Result<(String, Vec<Item>)> {
        let mob = self.access_attributes(target, false, |mob| Ok(mob.clone()))?;
        let id = mob.kind.id().trim_start_matches("minecraft:");
        let table = format!("minecraft:entities/{id}");
        let drops = self
            .treasure
            .0
            .by_key(&table, |rng| mob.command_loot(rng, player, looting))?;
        Ok((table, drops))
    }

    pub(in crate::play) fn roll_block_loot(
        &self,
        pos: [i32; 3],
        tool: Option<&Item>,
        player: bool,
    ) -> io::Result<(String, Vec<Item>)> {
        let chunk = self.loot_snapshot(pos)?;
        self.block_loot_from_snapshot(&chunk, pos, tool, player)
    }

    pub(in crate::play::world) fn block_loot_from_snapshot(
        &self,
        chunk: &ChunkData,
        pos @ [x, y, z]: [i32; 3],
        tool: Option<&Item>,
        player: bool,
    ) -> io::Result<(String, Vec<Item>)> {
        let registry = self
            .registry
            .as_deref()
            .ok_or_else(|| invalid("Missing item registry"))?;
        let state = chunk
            .block(x, y, z)
            .ok_or_else(|| invalid("That position is not loaded"))?;
        let name = state.name().to_string_lossy();
        let path = name
            .strip_prefix("minecraft:")
            .ok_or_else(|| no_table(&name))?;
        let table = format!("minecraft:blocks/{path}");
        let mut items = if crate::chunk::skull(state) {
            vec![chunk.pick_skull(pos)?]
        } else if matches!(path, "bee_nest" | "beehive") {
            if tool.is_some_and(|t| t.enchantment("minecraft:silk_touch") != 0) {
                let mut item = Item::new(&name, 1)?;
                let honey = state
                    .property("honey_level")
                    .and_then(|n| n.to_string_lossy().parse().ok())
                    .ok_or_else(|| invalid("invalid hive honey level"))?;
                item.set_hive(&chunk.hive(x, y, z)?, honey)?;
                vec![item]
            } else if path == "beehive" {
                vec![Item::new(&name, 1)?]
            } else {
                vec![]
            }
        } else if path == "shulker_box" || path.ends_with("_shulker_box") {
            let mut item = Item::new(&name, 1)?;
            item.set_container_items(&chunk.filled_slots(pos, registry, self.barrel_rows)?)?;
            vec![item]
        } else if path == "decorated_pot" {
            chunk
                .pot(pos, registry)?
                .harvest(state.property("cracked").is_some_and(|v| *v == "true"))?
        } else {
            let tables = self
                .loot
                .as_deref()
                .ok_or_else(|| invalid("Missing block loot tables"))?;
            self.treasure.0.by_key(&table, |rng| {
                tables
                    .command_drops(registry, state, tool, rng, player)
                    .ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::InvalidData,
                            format!("Block {name} has no loot table"),
                        )
                    })
            })?
        };
        if items.len() == 1 && items[0].id == name {
            let label = if let Some(grid) = StorageGrid::for_block(state, self.barrel_rows) {
                grid.menu_name(chunk, pos)?
            } else if ChunkData::nameable_machine(&name) {
                chunk.machine_name(pos)?
            } else {
                None
            };
            if let Some(label) = label {
                items[0].set_custom_name(Some(&label))?;
            }
        }
        Ok((table, items))
    }

    pub(in crate::play) fn spawn_loot(&self, pos: [f64; 3], items: Vec<Item>) -> io::Result<()> {
        if self.staged_copy() {
            return Err(invalid("Cannot spawn items in a copied world"));
        }
        if pos.iter().any(|v| !v.is_finite())
            || pos[0].abs() >= 30_000_000.
            || pos[2].abs() >= 30_000_000.
            || !self
                .dimension()
                .build_range()
                .contains(&(pos[1].floor() as i32))
        {
            return Err(invalid("That position is out of this world"));
        }
        let key = ChunkPos::new(pos[0].floor() as i32 >> 4, pos[2].floor() as i32 >> 4);
        let live = self.live.clone();
        let ground = self.ground.clone();
        self.dispatch(key, RequestMode::Resident, move |chunks| {
            if !live.owns(key)
                || !live
                    .chunk_state(key)
                    .is_some_and(|s| s.status == FullChunkStatus::EntityTicking)
            {
                return Err(invalid("That position is not loaded"));
            }
            let owner = ground
                .get()
                .ok_or_else(|| invalid("Ground storage unavailable"))?;
            // This source preserves the exact coordinates and sets the
            // default pickup delay used by LootCommand.dropInWorld.
            let drops = owner.prepare(chunks, ground::Source::Mob(pos), items)?;
            if !owner.dispense(drops) {
                return Err(invalid("Ground storage busy"));
            }
            Ok(())
        })?
    }
}
