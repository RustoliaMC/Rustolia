//! Player-harvest block loot. The local snapshot contains the loaded vanilla
//! tables, named predicates and item tags. Never substitute self-drops for
//! unsupported rules, missing tables or a failed tool check.

pub(crate) mod archaeology;
mod barter;
mod datapack;
pub(crate) use datapack::{CriterionActor, LiveLootLocation, LiveReward};
pub(crate) mod fishing;
pub(crate) mod gift;
mod read;
pub(crate) mod treasure;
pub(crate) mod trial;

pub(crate) use barter::piglin_barter;

use crate::chunk::{BlockState, DATA_VERSION};
use crate::chunk_wire::ChunkIds;
use crate::item_behaviors_inventory::Item as InventoryItem;
use crate::loot_tables::LootParams;
use crate::nbt::Tag;
use crate::player_data::Item;
use crate::protocol::VERSION;
use crate::random::{LegacyRandomSource, RandomSource};
use crate::registry::{BlockState as State, MiningResult, RegistrySnapshot};
use std::collections::{HashMap, HashSet};
use std::io;

pub const VANILLA_LOOT: &str = "target/registry/loot.json";

// VanillaBlockLoot.dropSelf for block entities not in older LootDump
// snapshots. Contents are ejected independently by the world owner.
fn simple_container(name: &str) -> bool {
    matches!(
        name,
        crate::chunk::JUKEBOX
            | crate::chunk::CRAFTER
            | crate::chunk::DAYLIGHT
            | crate::redstone::sulfur::ID
            | "minecraft:bell"
    ) || crate::chunk::WoodenShelf::named(name)
}

#[derive(Clone, Debug, Default)]
pub struct LootTables {
    blocks: HashMap<String, BlockTable>,
    datapacks: Option<std::sync::Arc<datapack::Tables>>,
    live: Option<crate::play::ActivePackTable<Self>>,
    item_tags: HashMap<String, HashSet<String>>,
}

#[derive(Clone, Debug, Default)]
struct BlockTable {
    pools: Vec<Pool>,
    modifiers: Vec<Modifier>,
}

#[derive(Clone, Debug)]
struct Pool {
    condition: Condition,
    entry: Entry,
    modifiers: Vec<Modifier>,
}

#[derive(Clone, Debug)]
struct Entry {
    condition: Condition,
    kind: Kind,
}

#[derive(Clone, Debug)]
enum Kind {
    Item(String, Vec<Modifier>),
    Alternatives(Vec<Entry>),
}

#[derive(Clone, Debug)]
enum Condition {
    Always,
    EntityPresent,
    SurvivesExplosion,
    State(String, Vec<(String, String)>),
    Tool(String),
    Enchantment(String, i32),
    Any(Vec<Condition>),
    All(Vec<Condition>),
    Inverted(Box<Condition>),
    Chance(f32),
    TableBonus(String, Vec<f32>),
}

#[derive(Clone, Debug)]
struct Modifier {
    condition: Condition,
    operation: Operation,
}

#[derive(Clone, Debug)]
enum Operation {
    ExplosionDecay,
    SetCount {
        add: bool,
        count: Count,
    },
    Limit {
        min: i32,
        max: i32,
    },
    Bonus {
        enchantment: String,
        formula: Formula,
    },
}

#[derive(Clone, Debug)]
enum Count {
    Constant(i32),
    Uniform(i32, i32),
    Binomial(i32, f32),
}

#[derive(Clone, Debug)]
enum Formula {
    Ore,
    Uniform(i32),
    Binomial(i32, f32),
}

struct Context<'a, R> {
    state: &'a State,
    entity_present: bool,
    tool: Option<&'a Item>,
    tags: &'a HashMap<String, HashSet<String>>,
    random: Option<&'a mut R>,
    survival: Option<f32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Harvester {
    Player,
    // /loot mine supplies THIS_ENTITY, but bypasses hasCorrectToolForDrops.
    Command,
    Other,
}

/// Resolve the held stack's mining rules, wear and creative permission.
pub(crate) fn stack_tool(
    registry: &RegistrySnapshot,
    item: Option<&Item>,
    block: u32,
) -> (MiningResult, u32, bool) {
    let absent = (MiningResult::default(), 0, true);
    let Some(item) = item else { return absent };
    let components = item.components();
    if let Some(Tag::ByteArray(tool)) = components.get("minecraft:tool") {
        return wire_tool(registry, tool, block).unwrap_or(absent);
    }
    if let Some(Tag::Compound(tool)) = components.get("minecraft:tool") {
        let matches_block = |entry: &Tag| {
            let Tag::String(name) = entry else {
                return false;
            };
            let name = name.to_string_lossy();
            let qualify = |id: &str| {
                if id.contains(':') {
                    id.to_owned()
                } else {
                    format!("minecraft:{id}")
                }
            };
            if let Some(tag) = name.strip_prefix('#') {
                return registry
                    .tag_ids("minecraft:block", &qualify(tag))
                    .ok()
                    .flatten()
                    .is_some_and(|ids| ids.contains(&block));
            }
            registry.id("minecraft:block", &qualify(&name)) == Some(block)
        };
        let mut speed = None;
        let mut correct = None;
        if let Some(Tag::List(rules)) = tool.get("rules") {
            for rule in rules {
                let Tag::Compound(rule) = rule else { continue };
                let matches = match rule.get("blocks") {
                    Some(Tag::List(blocks)) => blocks.iter().any(matches_block),
                    Some(entry) => matches_block(entry),
                    None => false,
                };
                if matches {
                    speed = speed.or_else(|| rule.get("speed").and_then(tool_speed));
                    if correct.is_none()
                        && let Some(Tag::Byte(flag)) = rule.get("correct_for_drops")
                    {
                        correct = Some(*flag != 0);
                    }
                    if speed.is_some() && correct.is_some() {
                        break;
                    }
                }
            }
        }
        let result = MiningResult {
            speed: speed
                .or_else(|| tool.get("default_mining_speed").and_then(tool_speed))
                .unwrap_or(1.0),
            correct_for_drops: correct.unwrap_or(false),
        };
        let wear = match tool.get("damage_per_block") {
            Some(Tag::Int(wear)) => u32::try_from(*wear).unwrap_or(0),
            _ => 1,
        };
        let creative = !matches!(
            tool.get("can_destroy_blocks_in_creative"),
            Some(Tag::Byte(0))
        );
        return (result, wear, creative);
    }
    if components.get("!minecraft:tool").is_some() {
        return absent;
    }
    registry
        .id("minecraft:item", &item.id)
        .and_then(|id| registry.mining_tool(id))
        .map_or(absent, |tool| {
            (
                tool.evaluate(block),
                tool.damage_per_block,
                tool.can_destroy_in_creative,
            )
        })
}

fn wire_tool(
    registry: &RegistrySnapshot,
    bytes: &[u8],
    block: u32,
) -> Option<(MiningResult, u32, bool)> {
    use crate::protocol_game::PacketReader;

    fn flag(input: &mut PacketReader<'_, '_>) -> Option<bool> {
        match input.take(1).ok()? {
            [0] => Some(false),
            [1] => Some(true),
            _ => None,
        }
    }
    fn speed(input: &mut PacketReader<'_, '_>) -> Option<f32> {
        Some(f32::from_be_bytes(input.take(4).ok()?.try_into().ok()?))
    }

    let mut input = PacketReader::new(bytes, None).ok()?;
    let rules = input.length(bytes.len(), 3).ok()?;
    let mut mining_speed = None;
    let mut correct = None;
    for _ in 0..rules {
        let count = input.var_int().ok()?;
        let matches = match count {
            0 => {
                let tag = input.string(32767).ok()?;
                registry
                    .tag_ids("minecraft:block", &tag)
                    .ok()
                    .flatten()
                    .is_some_and(|ids| ids.contains(&block))
            }
            1.. => {
                let mut matches = false;
                for _ in 1..count {
                    matches |= u32::try_from(input.var_int().ok()?).ok()? == block;
                }
                matches
            }
            _ => return None,
        };
        let rule_speed = if flag(&mut input)? {
            Some(speed(&mut input)?)
        } else {
            None
        };
        let rule_correct = if flag(&mut input)? {
            Some(flag(&mut input)?)
        } else {
            None
        };
        if matches {
            mining_speed = mining_speed.or(rule_speed);
            correct = correct.or(rule_correct);
        }
    }
    let default_speed = speed(&mut input)?;
    let wear = u32::try_from(input.var_int().ok()?).ok()?;
    let creative = flag(&mut input)?;
    input.finish().ok()?;
    Some((
        MiningResult {
            speed: mining_speed.unwrap_or(default_speed),
            correct_for_drops: correct.unwrap_or(false),
        },
        wear,
        creative,
    ))
}

fn tool_speed(value: &Tag) -> Option<f32> {
    let speed = match *value {
        Tag::Float(bits) => f32::from_bits(bits),
        Tag::Double(bits) => f64::from_bits(bits) as f32,
        Tag::Int(value) => value as f32,
        Tag::Short(value) => value as f32,
        Tag::Byte(value) => value as f32,
        Tag::Long(value) => value as f32,
        _ => return None,
    };
    speed.is_finite().then_some(speed)
}

impl LootTables {
    /// Resolve a deterministic harvest. A known empty result is `Some(vec![])`.
    /// `None` means unsupported, including branches requiring a random draw.
    pub fn drops(
        &self,
        registry: &RegistrySnapshot,
        block: &BlockState,
        tool: Option<&Item>,
    ) -> Option<Vec<Item>> {
        self.harvest::<LegacyRandomSource>(registry, block, tool, None, Harvester::Player, None)
    }

    /// Use the caller's random stream for the selected branch. Only successful
    /// evaluations can advance the stream. Pass the pre-wear tool.
    pub fn drops_with_random<R: RandomSource>(
        &self,
        registry: &RegistrySnapshot,
        block: &BlockState,
        tool: Option<&Item>,
        random: &mut R,
    ) -> Option<Vec<Item>> {
        let mut attempt = random.clone();
        let result = self.harvest(
            registry,
            block,
            tool,
            Some(&mut attempt),
            Harvester::Player,
            None,
        )?;
        *random = attempt;
        Some(result)
    }

    fn eligible(
        registry: &RegistrySnapshot,
        id: u32,
        state: &State,
        tool: Option<&Item>,
    ) -> Option<bool> {
        if registry.block_metadata(id)?.requires_correct_tool {
            let block_id = registry.id("minecraft:block", &state.name)?;
            return Some(stack_tool(registry, tool, block_id).0.correct_for_drops);
        }
        Some(true)
    }

    /// Experience uses the level stream, separate from the item loot context.
    /// An eligible Silk Touch tool still samples the provider before the
    /// enchantment sets the final award to zero.
    pub fn experience<R: RandomSource>(
        &self,
        registry: &RegistrySnapshot,
        block: &BlockState,
        tool: Option<&Item>,
        random: &mut R,
    ) -> Option<i32> {
        let id = registry.block_id(block)?;
        let state = registry.block_state(id)?;
        // SpawnerBlock drops no item. Its separate experience override
        // uses the correct-tool gate and bypasses the Silk Touch modifier.
        if state.name == "minecraft:spawner" {
            return Some(if Self::eligible(registry, id, state, tool)? {
                15 + random.next_bounded(15) + random.next_bounded(15)
            } else {
                0
            });
        }
        if crate::chunk::ChestPair::named_variant(&state.name)
            || crate::chunk::StorageGrid::dispenser_item(&state.name)
            || state.name == crate::chunk::heart::ID
            || state.name == crate::chunk::BEACON
            || crate::chunk::Campfire::named(&state.name)
            || crate::chunk::skull(block)
            || crate::chunk::brush::is_brushable(block)
            || simple_container(&state.name)
        {
            return Some(0);
        }
        self.blocks.get(&state.name)?;
        if !Self::eligible(registry, id, state, tool)? {
            return Some(0);
        }
        let ctx = Context::<R> {
            state,
            entity_present: true,
            tool,
            tags: &self.item_tags,
            random: None,
            survival: None,
        };
        let silk = ctx.level("minecraft:silk_touch")? > 0;
        let value = Self::sample_experience(state, random)?;
        Some(if silk { 0 } else { value })
    }

    fn sample_experience(state: &State, random: &mut impl RandomSource) -> Option<i32> {
        Some(match state.name.strip_prefix("minecraft:")? {
            "spawner" => 15 + random.next_bounded(15) + random.next_bounded(15),
            "coal_ore" | "deepslate_coal_ore" => random.next_int_inclusive(0, 2),
            "nether_gold_ore" => random.next_int_inclusive(0, 1),
            "lapis_ore" | "deepslate_lapis_ore" | "nether_quartz_ore" => {
                random.next_int_inclusive(2, 5)
            }
            "diamond_ore" | "deepslate_diamond_ore" | "emerald_ore" | "deepslate_emerald_ore" => {
                random.next_int_inclusive(3, 7)
            }
            "redstone_ore" | "deepslate_redstone_ore" => {
                crate::blocks_extra::interactive::RedStoneOreBlock::experience(true, random, |xp| {
                    xp
                })
            }
            "sculk" => 1,
            "sculk_catalyst" | "sculk_sensor" | "calibrated_sculk_sensor" | "sculk_shrieker" => 5,
            _ => 0,
        })
    }

    /// Level.destroyBlock calls getExpDrop with an empty tool and
    /// dropExperience=true before giving BlockDestroyEvent its default XP.
    pub(crate) fn destruction_experience(
        &self,
        registry: &RegistrySnapshot,
        block: &BlockState,
        random: &mut impl RandomSource,
    ) -> Option<i32> {
        Self::sample_experience(registry.block_state(registry.block_id(block)?)?, random)
    }

    /// Level.destroyBlock drops resources with ItemStack.EMPTY. Unlike
    /// ServerPlayerGameMode.destroyBlock it does not check a player's tool.
    pub(crate) fn destroyed<R: RandomSource>(
        &self,
        registry: &RegistrySnapshot,
        block: &BlockState,
        random: &mut R,
        experience: &mut R,
    ) -> Option<(Vec<Item>, i32)> {
        let state = registry.block_state(registry.block_id(block)?)?;
        let mut attempt = random.clone();
        let result = self.harvest(
            registry,
            block,
            None,
            Some(&mut attempt),
            Harvester::Other,
            None,
        )?;
        let points = Self::sample_experience(state, experience)?;
        *random = attempt;
        Some((result, points))
    }

    /// A block explosion supplies an empty tool and no direct entity.
    /// CraftBukkit only sets EXPLOSION_RADIUS when yield is below one.
    pub(crate) fn exploded<R: RandomSource>(
        &self,
        registry: &RegistrySnapshot,
        block: &BlockState,
        random: &mut R,
        yield_fraction: f32,
    ) -> Option<Vec<Item>> {
        let survival = (yield_fraction < 1.).then(|| 1. / (1. / yield_fraction));
        self.harvest(
            registry,
            block,
            None,
            Some(random),
            Harvester::Other,
            survival,
        )
    }

    pub(crate) fn command_drops(
        &self,
        registry: &RegistrySnapshot,
        block: &BlockState,
        tool: Option<&Item>,
        random: &mut impl RandomSource,
        player: bool,
    ) -> Option<Vec<Item>> {
        let actor = if player {
            Harvester::Command
        } else {
            Harvester::Other
        };
        self.harvest(registry, block, tool, Some(random), actor, None)
    }

    fn harvest<R: RandomSource>(
        &self,
        registry: &RegistrySnapshot,
        block: &BlockState,
        tool: Option<&Item>,
        random: Option<&mut R>,
        actor: Harvester,
        survival: Option<f32>,
    ) -> Option<Vec<Item>> {
        if let Some(active) = self.live.as_ref().and_then(|table| table.get()) {
            return active.harvest(registry, block, tool, random, actor, survival);
        }
        if registry.protocol_version() != VERSION || registry.data_version() != DATA_VERSION as u32
        {
            return None;
        }
        let id = registry.block_id(block)?;
        let state = registry.block_state(id)?;
        let (namespace, path) = state.name.split_once(':')?;
        let table = format!("{namespace}:blocks/{path}");
        if let Some(datapacks) = &self.datapacks
            && datapacks.has_table(&table)
        {
            if actor == Harvester::Player && !Self::eligible(registry, id, state, tool)? {
                return Some(Vec::new());
            }
            return datapacks
                .roll(&table, registry, random?, Some(state), tool, survival, None)
                .ok();
        }
        if state.name == "minecraft:spawner" || crate::chunk::brush::is_brushable(block) {
            return Some(Vec::new());
        }
        // VanillaBlockLoot excludes skulls from explosion loss. Actual block
        // entity removals copy their components via ChunkData::remove_skull.
        if crate::chunk::skull(block) {
            if actor == Harvester::Player && !Self::eligible(registry, id, state, tool)? {
                return Some(Vec::new());
            }
            let stack = Item::new(&state.name.replace("_wall_", "_"), 1).ok()?;
            return stack.metadata(registry)?.enabled.then_some(vec![stack]);
        }
        if state.name == crate::chunk::heart::ID {
            if actor == Harvester::Player && !Self::eligible(registry, id, state, tool)? {
                return Some(Vec::new());
            }
            if tool.is_some_and(|t| t.enchantment("minecraft:silk_touch") > 0) {
                return Some(vec![Item::new(crate::chunk::heart::ID, 1).ok()?]);
            }
            // VanillaBlockLoot rolls a uniform bonus, caps at nine, then
            // applies explosion decay to each clump separately.
            let rng = random?;
            let fortune = tool.map_or(0, |i| i.enchantment("minecraft:fortune"));
            let count =
                (rng.next_int_inclusive(1, 3) + rng.next_bounded(i32::from(fortune) + 1)).min(9);
            let count = if let Some(chance) = survival {
                (0..count).filter(|_| rng.next_float() <= chance).count() as i32
            } else {
                count
            };
            return if count == 0 {
                Some(Vec::new())
            } else {
                Some(vec![Item::new("minecraft:resin_clump", count as u8).ok()?])
            };
        }
        // VanillaBlockLoot.createSilkTouchDispatchTable protects the
        // intact item. Only the fallback ingredient rolls explosion loss.
        if crate::chunk::Campfire::named(&state.name) && !self.blocks.contains_key(&state.name) {
            if actor == Harvester::Player && !Self::eligible(registry, id, state, tool)? {
                return Some(Vec::new());
            }
            let silk = tool.is_some_and(|t| t.enchantment("minecraft:silk_touch") > 0);
            let (item, count) = if silk {
                (state.name.as_str(), 1)
            } else {
                if let Some(chance) = survival
                    && random?.next_float() >= chance
                {
                    return Some(Vec::new());
                }
                if state.name == crate::chunk::Campfire::SOUL {
                    ("minecraft:soul_soil", 1)
                } else {
                    ("minecraft:charcoal", 2)
                }
            };
            let stack = Item::new(item, count).ok()?;
            return stack.metadata(registry)?.enabled.then_some(vec![stack]);
        }
        // VanillaBlockLoot.createNameableBlockEntityTable generates the
        // same rule for chests, dispensers and droppers. Older exports
        // only contain the wooden chest. Test tools on the actual block.
        let named_storage = (state.name == crate::chunk::BEACON
            || crate::chunk::ChestPair::named_variant(&state.name)
            || crate::chunk::StorageGrid::dispenser_item(&state.name))
            && !self.blocks.contains_key(&state.name);
        let simple = simple_container(&state.name) && !self.blocks.contains_key(&state.name);
        let table = self.blocks.get(if simple {
            "minecraft:crafting_table"
        } else if named_storage {
            "minecraft:chest"
        } else {
            state.name.as_str()
        })?;
        if actor == Harvester::Player && !Self::eligible(registry, id, state, tool)? {
            return Some(Vec::new());
        }
        let mut ctx = Context {
            state,
            entity_present: actor != Harvester::Other,
            tool,
            tags: &self.item_tags,
            random,
            // The beacon's nameable table omits survivesExplosion.
            survival: if state.name == crate::chunk::BEACON {
                None
            } else {
                survival
            },
        };
        let mut drops = Vec::new();
        for pool in &table.pools {
            if !ctx.matches(&pool.condition)? {
                continue;
            }
            let Some((name, modifiers)) = ctx.select(&pool.entry)? else {
                continue;
            };
            let mut count = 1;
            for modifier in modifiers
                .iter()
                .chain(&pool.modifiers)
                .chain(&table.modifiers)
            {
                if ctx.matches(&modifier.condition)? {
                    count = ctx.modify(count, &modifier.operation)?;
                }
            }
            let name = if (named_storage && name == "minecraft:chest")
                || (simple && name == "minecraft:crafting_table")
            {
                state.name.as_str()
            } else {
                name
            };
            let metadata = registry.item_metadata(registry.id("minecraft:item", name)?)?;
            if count > 0 && metadata.enabled {
                // Preserve pool order, including duplicate stacks. Do not
                // guess the server setting for overstacked loot.
                let count = u8::try_from(count).ok()?;
                if count > metadata.max_stack_size {
                    return None;
                }
                drops.push(Item::new(name, count).ok()?);
            }
        }
        Some(drops)
    }
}

impl<R: RandomSource> Context<'_, R> {
    fn level(&self, enchantment: &str) -> Option<i32> {
        let Some(patch) = self
            .tool
            .and_then(|item| item.components().get("minecraft:enchantments"))
        else {
            return Some(0);
        };
        let Tag::Compound(levels) = patch else {
            return None;
        };
        match levels.get(enchantment) {
            None => Some(0),
            Some(&Tag::Int(level @ 1..=255)) => Some(level),
            _ => None,
        }
    }

    fn matches(&mut self, condition: &Condition) -> Option<bool> {
        Some(match condition {
            Condition::Always => true,
            Condition::EntityPresent => self.entity_present,
            Condition::SurvivesExplosion => match self.survival {
                None => true,
                Some(p) => self.random.as_mut()?.next_float() < p,
            },
            Condition::State(name, properties) => {
                self.state.name == *name
                    && properties.iter().all(|p| self.state.properties.contains(p))
            }
            Condition::Tool(id) => {
                let Some(item) = self.tool else {
                    return Some(false);
                };
                if id.starts_with('#') {
                    self.tags.get(id)?.contains(&item.id)
                } else {
                    &item.id == id
                }
            }
            Condition::Enchantment(id, min) => self.level(id)? >= *min,
            Condition::Any(terms) => {
                for term in terms {
                    if self.matches(term)? {
                        return Some(true);
                    }
                }
                false
            }
            Condition::All(terms) => {
                for term in terms {
                    if !self.matches(term)? {
                        return Some(false);
                    }
                }
                true
            }
            Condition::Inverted(term) => !self.matches(term)?,
            Condition::Chance(chance) => self.random.as_mut()?.next_float() < *chance,
            Condition::TableBonus(id, chances) => {
                let index = (self.level(id)? as usize).min(chances.len() - 1);
                self.random.as_mut()?.next_float() < chances[index]
            }
        })
    }

    // An eligible entry with a zero count still wins its alternatives list.
    fn select<'a>(&mut self, entry: &'a Entry) -> Option<Option<(&'a str, &'a [Modifier])>> {
        if !self.matches(&entry.condition)? {
            return Some(None);
        }
        match &entry.kind {
            Kind::Item(name, modifiers) => Some(Some((name, modifiers))),
            Kind::Alternatives(children) => {
                for child in children {
                    if let Some(selected) = self.select(child)? {
                        return Some(Some(selected));
                    }
                }
                Some(None)
            }
        }
    }

    fn binomial(&mut self, trials: i32, chance: f32) -> Option<i32> {
        let random = self.random.as_mut()?;
        Some((0..trials).filter(|_| random.next_float() < chance).count() as i32)
    }

    fn modify(&mut self, count: i32, operation: &Operation) -> Option<i32> {
        match operation {
            Operation::ExplosionDecay => {
                let Some(p) = self.survival else {
                    return Some(count);
                };
                let random = self.random.as_mut()?;
                // ApplyExplosionDecay uses an inclusive boundary. The
                // pool-level ExplosionCondition above is strict.
                Some((0..count).filter(|_| random.next_float() <= p).count() as i32)
            }
            Operation::SetCount { add, count: value } => {
                let value = match *value {
                    Count::Constant(value) => value,
                    Count::Uniform(min, max) if min == max => min,
                    Count::Uniform(min, max) => self.random.as_mut()?.next_int_inclusive(min, max),
                    Count::Binomial(n, p) => self.binomial(n, p)?,
                };
                if *add {
                    count.checked_add(value)
                } else {
                    Some(value)
                }
            }
            Operation::Limit { min, max } => Some(count.clamp(*min, *max)),
            Operation::Bonus {
                enchantment,
                formula,
            } => {
                let level = self.level(enchantment)?;
                match *formula {
                    Formula::Ore if level == 0 => Some(count),
                    Formula::Ore => {
                        let multiplier = self.random.as_mut()?.next_bounded(level + 2).max(1);
                        count.checked_mul(multiplier)
                    }
                    Formula::Uniform(multiplier) => {
                        let bound = multiplier.checked_mul(level)?.checked_add(1)?;
                        count.checked_add(self.random.as_mut()?.next_bounded(bound))
                    }
                    Formula::Binomial(extra, p) => {
                        count.checked_add(self.binomial(extra + level, p)?)
                    }
                }
            }
        }
    }
}

/// Evaluate a registry loot table and turn the results into live inventory items.
/// The caller owns the loot context and random stream.
pub fn generate_items(
    table: &str,
    params: &LootParams<'_>,
    registry: &RegistrySnapshot,
    random: &mut impl RandomSource,
) -> io::Result<Vec<Item>> {
    loot_items(params.registry.generate(table, params, random)?, registry)
}

fn loot_items(
    stacks: Vec<crate::loot_tables::LootStack>,
    registry: &RegistrySnapshot,
) -> io::Result<Vec<Item>> {
    stacks
        .into_iter()
        .map(|stack| {
            let id = registry
                .id("minecraft:item", &stack.id)
                .ok_or_else(|| crate::protocol::invalid("loot item missing from live registry"))?;
            if !registry.item_metadata(id).is_some_and(|meta| meta.enabled) {
                return Err(crate::protocol::invalid("loot item is disabled"));
            }
            if stack.count > i32::from(InventoryItem::ABSOLUTE_MAX_STACK_SIZE) {
                return Err(crate::protocol::invalid(
                    "loot count exceeds inventory limit",
                ));
            }
            let item = Item::parse(&stack.to_nbt(registry)?)?;
            if !item
                .metadata(registry)
                .is_some_and(|meta| item.count <= meta.max_stack_size)
            {
                return Err(crate::protocol::invalid(
                    "invalid loot stack for live inventory",
                ));
            }
            Ok(item)
        })
        .collect()
}

#[test]
fn lane_b_explicit_stack_tool_overrides_default_mining_properties() -> io::Result<()> {
    use crate::nbt::Compound;

    let registry = crate::registry::component_test_registry();
    let mut stack = Item::new("minecraft:stone", 1)?;
    let fields: Compound = [
        ("rules", Tag::List(Vec::new())),
        ("default_mining_speed", Tag::Float(5.0f32.to_bits())),
        ("damage_per_block", Tag::Int(3)),
        ("can_destroy_blocks_in_creative", Tag::Byte(0)),
    ]
    .into_iter()
    .collect();
    stack.insert_patch_component("minecraft:tool", Tag::Compound(fields));
    assert_eq!(
        stack_tool(&registry, Some(&stack), 1),
        (
            MiningResult {
                speed: 5.0,
                correct_for_drops: false
            },
            3,
            false
        ),
    );
    let mut stack = Item::new("minecraft:stone", 1)?;
    stack.insert_patch_component("!minecraft:tool", Tag::Compound(Compound::new()));
    assert_eq!(
        stack_tool(&registry, Some(&stack), 1),
        (MiningResult::default(), 0, true)
    );
    Ok(())
}

#[test]
fn lane_b_wire_tool_resolves_speed_and_correct_tool_independently() -> io::Result<()> {
    let registry = crate::registry::component_test_registry();
    let mut stack = Item::new("minecraft:stone", 1)?;
    let mut payload = vec![
        3, // Three rules.
        2, 1, 0, 1, 0, // Deny drops for block 1.
        2, 1, 1, // Set block 1 speed.
    ];
    payload.extend(9.0f32.to_be_bytes());
    payload.extend([1, 1, 2, 2, 0, 1, 1]); // Allow drops for blocks 1 and 2.
    payload.extend(2.0f32.to_be_bytes());
    payload.extend([3, 1]);
    stack.insert_patch_component("minecraft:tool", Tag::ByteArray(payload));
    for (block, speed, correct_for_drops) in [(1, 9.0, false), (2, 2.0, true), (3, 2.0, false)] {
        assert_eq!(
            stack_tool(&registry, Some(&stack), block),
            (
                MiningResult {
                    speed,
                    correct_for_drops
                },
                3,
                true
            ),
        );
    }
    Ok(())
}
