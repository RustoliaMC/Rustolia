//! Cooking block entities. Each owner ticks its own furnaces.
//! Stack patches override the exported per-machine fuel defaults.
mod read;
mod save;

use crate::crafting::CraftingDisplay;
use crate::loot_providers::{Evaluation, ResolvableFloat, ResolvableInt};
use crate::loot_tables::params::LootParam;
use crate::loot_tables::{LootContextParamSets, LootParams, LootRegistry, LootStack, LootWorld};
use crate::menu;
use crate::nbt::{Compound, Tag};
use crate::player_data::Item;
use crate::predicates::world::{
    BlockEntityView, BlockPos, Position, PropertyDomain, StateKind, WorldView,
};
use crate::protocol::invalid;
use crate::random::{LegacyRandomSource, RandomSource};
use crate::registry::{BlockState, RegistrySnapshot};
use std::collections::{BTreeMap, HashMap};
use std::io;
use std::sync::{Arc, LazyLock};

pub(crate) const COOKING_FUEL: &str = "minecraft:cooking_fuel";
pub(crate) const BREWING_FUEL: &str = "minecraft:brewing_fuel";

/// Accept legacy opaque stream bytes as well as persistent components.
/// New creative patches are stored as compounds for block entity saves.
pub(crate) struct FuelComponent {
    amount: ResolvableInt,
    speed: ResolvableFloat,
}

impl FuelComponent {
    fn from_json(key: &str, json: &serde_json::Value) -> io::Result<Self> {
        let field = if key == COOKING_FUEL { "burn_time" } else { "uses" };
        Ok(Self {
            amount: ResolvableInt::from_json(&json[field])?,
            speed: ResolvableFloat::from_json(&json["speed_multiplier"])?,
        })
    }

    pub(crate) fn decode(key: &str, value: &Tag) -> io::Result<Self> {
        match value {
            Tag::Compound(_) => Self::from_json(key, &crate::paper_components_moonrise::adventure::tag_as_json(value)),
            Tag::ByteArray(payload) => {
                let mut input = payload.as_slice();
                let amount = ResolvableInt::read(&mut input)?;
                let speed = ResolvableFloat::read(&mut input)?;
                if !input.is_empty() {
                    return Err(invalid("trailing fuel component bytes"));
                }
                Ok(Self { amount, speed })
            }
            _ => Err(invalid("invalid fuel component")),
        }
    }

    pub(crate) fn read_tag(key: &str, data: &[u8]) -> io::Result<Tag> {
        use crate::components::ComponentValueCodec;
        let value = Self::decode(key, &Tag::ByteArray(data.to_vec()))?;
        let field = if key == COOKING_FUEL { "burn_time" } else { "uses" };
        let json = serde_json::json!({
            (field): value.amount.to_json()?,
            "speed_multiplier": value.speed.to_json()?,
        });
        crate::components::NbtValues.decode_json(key, &json)
    }

    pub(crate) fn write(&self, bytes: &mut Vec<u8>) {
        self.amount.write(bytes);
        self.speed.write(bytes);
    }
}

#[derive(Clone, Default)]
pub(crate) struct FuelProviders(Option<Arc<LootRegistry>>);

impl std::fmt::Debug for FuelProviders {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("FuelProviders").field(&self.0.is_some()).finish()
    }
}

impl FuelProviders {
    pub(crate) fn load(overlay: &crate::datapack::DataPackOverlay) -> Self {
        use crate::components::NbtValues;
        use crate::loot_providers::{
            ContextFloatProvider, ContextIntProvider, DecodeContext, NumberProvider,
        };
        use crate::loot_tables::predicates::Condition;
        let mut data = LootRegistry::vanilla().expect("valid bundled loot predicates");
        let codecs = DecodeContext::new(&NbtValues);
        let original = (data.providers.ints.len(), data.providers.floats.len(), data.predicates.len());
        let retained = |directory, name: &str| {
            !crate::data_core::Identifier::parse(name)
                .is_ok_and(|id| overlay.filters_vanilla(directory, &id))
        };
        data.providers.ints.retain(|name, _| retained("context_int_provider", name));
        data.providers.floats.retain(|name, _| retained("context_float_provider", name));
        data.predicates.retain(|name, _| retained("predicate", name));
        let ints = overlay.registry_entries(ContextIntProvider::REGISTRY, |id| {
            data.providers.ints.contains_key(&id.to_string())
        });
        let floats = overlay.registry_entries(ContextFloatProvider::REGISTRY, |id| {
            data.providers.floats.contains_key(&id.to_string())
        });
        let predicates = overlay.custom_predicates(|id| data.predicates.contains_key(&id.to_string()));
        let remaining = (data.providers.ints.len(), data.providers.floats.len(), data.predicates.len());
        if ints.is_empty() && floats.is_empty() && predicates.is_empty() && remaining == original {
            return Self::default();
        }
        for (id, raw) in ints {
            if let Ok(provider) = ContextIntProvider::decode(raw, &codecs) {
                data.providers.ints.insert(id.to_string(), provider);
            }
        }
        for (id, raw) in floats {
            if let Ok(provider) = ContextFloatProvider::decode(raw, &codecs) {
                data.providers.floats.insert(id.to_string(), provider);
            }
        }
        for (id, raw) in predicates {
            if let Ok(predicate) = Condition::from_json(raw, &NbtValues) {
                data.predicates.insert(id.to_string(), predicate);
            }
        }
        for key in overlay.tag_keys() {
            let Some((kind, path)) = key.path().split_once('/') else { continue };
            if !matches!(kind, "block" | "predicate" | "context_int_provider" | "context_float_provider") {
                continue;
            }
            let name = format!("{}:{path}", key.namespace());
            if let Ok(Some(values)) = overlay.resolve_tag(kind, &name) {
                let tags = match kind {
                    "context_int_provider" => &mut data.providers.int_tags,
                    "context_float_provider" => &mut data.providers.float_tags,
                    _ => data.tags.entry(format!("minecraft:{kind}")).or_default(),
                };
                tags.insert(name, values.iter().map(ToString::to_string).collect());
            }
        }
        Self(Some(Arc::new(data)))
    }

    pub(crate) fn resolve(
        &self,
        item: &Item,
        machine: &str,
        key: &str,
        default: Option<(i32, f32)>,
        site: Option<&FuelSite<'_>>,
        slots: &[Option<Item>],
    ) -> Option<(i32, f32)> {
        static VANILLA: LazyLock<LootRegistry> = LazyLock::new(|| {
            LootRegistry::vanilla().expect("valid bundled loot predicates")
        });
        let patch = item.components();
        let removed = if key == COOKING_FUEL { "!minecraft:cooking_fuel" } else { "!minecraft:brewing_fuel" };
        if patch.get(removed).is_some() {
            return None;
        }
        let component = if let Some(value) = patch.get(key) {
            FuelComponent::decode(key, value).ok()?
        } else if self.0.is_some() && default.is_some() {
            // A pack can override the provider referenced by an unpatched item.
            let json = crate::item_behaviors_inventory::Items::by_name(&item.id)?.component(key)?;
            FuelComponent::from_json(key, &serde_json::from_str(json).ok()?).ok()?
        } else {
            return default;
        };
        let data = self.0.as_deref().unwrap_or_else(|| &VANILLA);
        let world = FuelContext::new(machine, site, data);
        let contents: Vec<_> = slots.iter().map(|slot| {
            slot.as_ref().map_or_else(|| LootStack::new("minecraft:air", 0), |item| {
                let mut stack = LootStack::new(item.id.clone(), i32::from(item.count));
                stack.components = crate::components::DataComponentPatch::from_nbt(
                    item.components(), &crate::components::NbtValues,
                ).unwrap_or_default();
                stack
            })
        }).collect();
        let params = LootParams::builder(&world, data)
            .with(LootParam::BlockState(&world.state))
            .with(LootParam::BlockEntity(&world))
            .with(LootParam::Container(&contents))
            .with(LootParam::Origin(world.pos.map(|n| f64::from(n) + 0.5)))
            .build(LootContextParamSets::CONTAINER_PROCESS).ok()?;
        let mut random = LegacyRandomSource::new(getrandom::u64().unwrap_or_default() as i64);
        let mut eval = Evaluation::new(&mut random, &params, &data.providers);
        let amount = component.amount.get(&mut eval, 0).unwrap_or(0);
        let speed = component.speed.get(&mut eval, 1.).unwrap_or(1.);
        speed.is_finite().then_some((amount, speed.max(0.)))
    }
}

// Only pin a chunk for the duration of a provider evaluation. Most ticks
// never need a context, and no chunk lock may be held across a plugin event.
pub(crate) struct FuelSite<'a> {
    pub pos: BlockPos,
    pub dimension: &'static str,
    pub registry: &'a RegistrySnapshot,
    pub snapshot: &'a dyn Fn() -> Arc<crate::chunk::ChunkData>,
}

struct FuelContext<'a> {
    data: &'a LootRegistry,
    registry: Option<&'a RegistrySnapshot>,
    chunk: Option<Arc<crate::chunk::ChunkData>>,
    state: BlockState,
    pos: BlockPos,
    dimension: &'static str,
    biome: String,
    entity: Compound,
    components: Compound,
}

impl<'a> FuelContext<'a> {
    fn new(machine: &str, site: Option<&FuelSite<'a>>, data: &'a LootRegistry) -> Self {
        use crate::chunk_wire::ChunkIds;
        let pos @ [x, y, z] = site.map_or([0; 3], |s| s.pos);
        let chunk = site.map(|s| (s.snapshot)());
        let registry = site.map(|s| s.registry);
        let state = registry.and_then(|r| {
            let block = chunk.as_ref()?.block(x, y, z)?;
            let id = r.block_id(block).or_else(|| r.default_block_state(machine))?;
            r.block_state(id).cloned()
        }).unwrap_or_else(|| BlockState { name: machine.into(), properties: Vec::new() });
        let biome = chunk.as_ref().and_then(|c| c.biome(x, y, z))
            .map(|name| name.to_string_lossy()).unwrap_or_default();
        let entity = chunk.as_ref().and_then(|c| c.block_entities().ok())
            .and_then(|entities| entities.iter().find_map(|tag| {
                let Tag::Compound(fields) = tag else { return None };
                (fields.get("x") == Some(&Tag::Int(x))
                    && fields.get("y") == Some(&Tag::Int(y))
                    && fields.get("z") == Some(&Tag::Int(z))).then(|| fields.clone())
            })).unwrap_or_default();
        let components = match entity.get("components") {
            Some(Tag::Compound(fields)) => fields.clone(),
            _ => Compound::new(),
        };
        Self {
            data, registry, chunk, state, pos, biome, entity, components,
            dimension: site.map_or("", |s| s.dimension),
        }
    }
}

impl BlockEntityView for FuelContext<'_> {
    fn save_with_full_metadata(&self) -> Compound {
        self.entity.clone()
    }
    fn components(&self) -> &dyn crate::components::DataComponentGetter {
        &self.components
    }
}

impl crate::components::predicates::PredicateContext for FuelContext<'_> {
    fn in_tag(&self, registry: &str, tag: &str, value: &str) -> bool {
        if let Some(members) = self.data.tag(registry, tag) {
            return members.iter().any(|id| id == value);
        }
        self.registry.is_some_and(|r| {
            r.id(registry, value).is_some_and(|id| {
                r.tag_ids(registry, tag).ok().flatten().is_some_and(|ids| ids.contains(&id))
            })
        })
    }
}

impl LootWorld for FuelContext<'_> {
    fn entity_context(&self, origin: Option<Position>) -> crate::predicates::entity::EntityContext<'_> {
        crate::predicates::entity::EntityContext { world: self, components: self, origin }
    }
}

impl WorldView for FuelContext<'_> {
    fn advancement_dimension(&self) -> &str { self.dimension }
    fn is_loaded(&self, pos: BlockPos) -> bool {
        self.chunk.as_ref().is_some_and(|chunk| chunk.block(pos[0], pos[1], pos[2]).is_some())
    }
    fn block_state(&self, [x, y, z]: BlockPos) -> &BlockState {
        use crate::chunk_wire::ChunkIds;
        self.registry.and_then(|r| {
            r.block_state(r.block_id(self.chunk.as_ref()?.block(x, y, z)?)?)
        }).unwrap_or(&self.state)
    }
    fn fluid_state(&self, [x, y, z]: BlockPos) -> &BlockState {
        use crate::chunk_wire::ChunkIds;
        self.registry.and_then(|registry| {
            let fluid = self.chunk.as_ref()
                .and_then(|chunk| chunk.block(x, y, z))
                .and_then(|state| registry.block_id(state))
                .and_then(|id| registry.block_metadata(id))
                .map_or(0, |meta| meta.fluid_state);
            registry.fluid_state(fluid)
        }).unwrap_or(&self.state)
    }
    fn block_entity(&self, pos: BlockPos) -> Option<&dyn BlockEntityView> {
        (pos == self.pos).then_some(self)
    }
    fn biome(&self, _: BlockPos) -> &str { &self.biome }
    fn has_structure_piece(&self, pos: BlockPos, structures: &crate::components::predicates::HolderSet) -> bool {
        let Some(chunk) = &self.chunk else { return false };
        let contains = |id: &str| {
            id == "minecraft:trial_chambers" && chunk.trial_piece_contains(pos)
                || chunk.structure_start_boxes(id).is_some_and(|pieces| {
                    pieces.iter().any(|bounds| {
                        (0..3).all(|i| (bounds[i]..=bounds[i + 3]).contains(&pos[i]))
                    })
                })
        };
        use crate::components::predicates::HolderSet;
        match structures {
            HolderSet::Direct(ids) => ids.iter().any(|id| contains(id)),
            HolderSet::Tag(name) => self.registry.is_some_and(|registry| {
                let key = "minecraft:worldgen/structure";
                registry.tag_ids(key, name).ok().flatten().is_some_and(|ids| {
                    ids.into_iter().filter_map(|id| registry.name(key, id)).any(contains)
                })
            }),
        }
    }
    fn is_smokey(&self, [x, y, z]: BlockPos) -> bool {
        let Some(chunk) = &self.chunk else { return false };
        let mut blocked = false;
        for depth in 1..=6 {
            let pos = [x, y.saturating_sub(depth), z];
            let state = self.block_state(pos);
            if matches!(state.name.as_str(), "minecraft:campfire" | "minecraft:soul_campfire")
                && state.pairs().any(|(k, v)| k == "lit" && v == "true")
            {
                return depth <= 5 || blocked;
            }
            if blocked {
                return false;
            }
            let post = crate::registry::CollisionBox {
                min: [0.375, 0., 0.375],
                max: [0.625, 1., 0.625],
            };
            blocked = chunk.block(x, pos[1], z)
                .and_then(|block| self.registry?.chunk_metadata(block))
                .is_some_and(|meta| meta.collision.iter().any(|shape| post.intersects(shape)));
        }
        false
    }
    fn raw_brightness(&self, [x, y, z]: BlockPos) -> i32 {
        self.chunk.as_ref().map_or(0, |chunk| {
            let sky = chunk.sky_light(x, y, z).unwrap_or(0);
            i32::from(chunk.block_light(x, y, z).unwrap_or(0).max(sky))
        })
    }
    fn can_see_sky(&self, [x, y, z]: BlockPos) -> bool {
        self.chunk.as_ref().is_some_and(|chunk| chunk.sky_light(x, y, z) == Some(15))
    }
    fn property_domain(&self, _: StateKind, _: &BlockState, name: &str) -> Option<PropertyDomain<'_>> {
        match name {
            "lit" | "has_bottle_0" | "has_bottle_1" | "has_bottle_2" => Some(PropertyDomain::Boolean),
            "facing" => Some(PropertyDomain::Enum(&["north", "south", "west", "east"])),
            _ => None,
        }
    }
}

pub(crate) fn fuel_remainder(item: &Item) -> Option<Item> {
    let remainder = crate::item_behaviors_inventory::Items::by_name(&item.id)?.crafting_remainder?;
    Item::new(remainder.item().name, 1).ok()
}

pub const VANILLA_FURNACES: &str = "target/registry/furnace.json";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FurnaceKind {
    Furnace,
    BlastFurnace,
    Smoker,
}
impl FurnaceKind {
    pub fn from_block(name: &str) -> Option<Self> {
        match name {
            "minecraft:furnace" => Some(Self::Furnace),
            "minecraft:blast_furnace" => Some(Self::BlastFurnace),
            "minecraft:smoker" => Some(Self::Smoker),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Furnace => "minecraft:furnace",
            Self::BlastFurnace => "minecraft:blast_furnace",
            Self::Smoker => "minecraft:smoker",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Furnaces {
    kinds: [KindData; 3],
    displays: Vec<CraftingDisplay>,
    display_index: HashMap<String, usize>,
    pub(crate) unlocks: crate::crafting::RecipeUnlocks,
}

#[derive(Clone, Debug, Default)]
struct KindData {
    fuels: HashMap<String, Fuel>,
    providers: FuelProviders,
    campfire: Arc<CampfireRecipes>,
    live: Option<crate::play::ActivePackTable<Furnaces>>,
    recipes: HashMap<String, Recipe>,
    constrained: Vec<Recipe>,
    experience: HashMap<String, f32>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct CampfireRecipes {
    ordinary: HashMap<String, Recipe>,
    constrained: Vec<Recipe>,
}

impl CampfireRecipes {
    pub(crate) fn resolve(&self, item: &Item) -> Option<Recipe> {
        constrained_recipe(&self.constrained, item).or_else(|| self.ordinary.get(&item.id).cloned())
    }
}

fn constrained_recipe(recipes: &[Recipe], item: &Item) -> Option<Recipe> {
    recipes.iter().rev().find(|recipe| recipe.choice.as_ref().is_some_and(|choice| choice.test(item))).cloned()
}

#[derive(Clone, Debug)]
pub struct Fuel {
    pub ticks: i32,
    pub speed: f32,
    pub remainder: Option<Item>,
}

#[derive(Clone, Debug)]
pub struct Recipe {
    pub id: String,
    pub output: Item,
    pub ticks: i32,
    pub experience: f32,
    limit: u8,
    choice: Option<crate::crafting::StackChoice>,
}

impl Recipe {
    pub(crate) fn has_predicate(&self) -> bool {
        self.choice.as_ref().is_some_and(crate::crafting::StackChoice::is_predicate)
    }
}

impl Furnaces {
    pub fn unlocks(&self) -> &crate::crafting::RecipeUnlocks {
        &self.unlocks
    }

    pub(crate) fn supports_placement(&self, kind: FurnaceKind, recipe: &str) -> bool {
        if let Some(active) = self.active_datapacks() {
            return active.supports_placement(kind, recipe);
        }
        self.display_index.contains_key(recipe)
            && self.kinds[kind as usize].experience.contains_key(recipe)
    }

    pub(crate) fn stack_sensitive(&self, kind: FurnaceKind, recipe: &str) -> bool {
        if let Some(active) = self.active_datapacks() {
            return active.stack_sensitive(kind, recipe);
        }
        self.kinds[kind as usize].constrained.iter().any(|entry| entry.id == recipe)
    }

    /// In global RecipeManager order. Older exports have no client displays.
    pub fn displays(&self) -> &[CraftingDisplay] {
        &self.displays
    }

    pub fn display(&self, id: u32) -> Option<&CraftingDisplay> {
        let index = self
            .displays
            .binary_search_by_key(&id, |entry| entry.id)
            .ok()?;
        Some(&self.displays[index])
    }

    pub fn displays_for(&self, recipe: &str) -> &[CraftingDisplay] {
        self.display_index
            .get(recipe)
            .map_or(&[], |&index| std::slice::from_ref(&self.displays[index]))
    }

    pub fn fuel(&self, kind: FurnaceKind, item: &Item) -> Option<Fuel> {
        if let Some(active) = self.active_datapacks() {
            return active.fuel(kind, item);
        }
        self.fuel_at(kind, item, None, &[])
    }

    fn fuel_at(
        &self,
        kind: FurnaceKind,
        item: &Item,
        site: Option<&FuelSite<'_>>,
        slots: &[Option<Item>],
    ) -> Option<Fuel> {
        let default = self.kinds[kind as usize].fuels.get(&item.id);
        let (ticks, speed) = self.kinds[0].providers.resolve(
            item, kind.name(), COOKING_FUEL, default.map(|f| (f.ticks, f.speed)), site, slots,
        )?;
        let remainder = default.map_or_else(|| fuel_remainder(item), |f| f.remainder.clone());
        Some(Fuel { ticks, speed, remainder })
    }
    pub fn recipe(&self, kind: FurnaceKind, item: &Item) -> Option<Recipe> {
        if let Some(active) = self.active_datapacks() {
            return active.recipe(kind, item);
        }
        let kind = &self.kinds[kind as usize];
        constrained_recipe(&kind.constrained, item).or_else(|| kind.recipes.get(&item.id).cloned())
    }

    pub fn campfire_recipe(&self, item: &Item) -> Option<Recipe> {
        if let Some(active) = self.active_datapacks() {
            return active.campfire_recipe(item);
        }
        self.kinds[0].campfire.resolve(item)
    }

    fn active_datapacks(&self) -> Option<std::sync::Arc<Self>> {
        self.kinds[0].live.as_ref()?.get()
    }

    pub(crate) fn attach_datapacks(&mut self, active: crate::play::ActivePackTable<Self>) {
        self.kinds[0].live = Some(active);
    }

    pub(crate) fn with_campfire(&self, recipes: Arc<CampfireRecipes>) -> Self {
        let mut next = self.clone();
        next.kinds[0].campfire = recipes;
        next
    }

    pub(crate) fn campfire_table(&self) -> std::sync::Arc<CampfireRecipes> {
        self.kinds[0].campfire.clone()
    }

    pub(crate) fn campfire_recipes(
        overlay: &crate::datapack::DataPackOverlay,
        registry: &RegistrySnapshot,
    ) -> CampfireRecipes {
        let mut tables = Self::default();
        for (id, raw) in overlay.campfire_recipes() {
            match Self::parse_cooking(id, raw, 600, overlay, registry, None) {
                Ok((names, recipe)) => tables.add_recipe(None, names, recipe),
                Err(error) => eprintln!("Ignoring cooking recipe {id}: {error}"),
            }
        }
        Arc::unwrap_or_clone(std::mem::take(&mut tables.kinds[0].campfire))
    }

    pub(crate) fn parse_cooking(
        id: &crate::data_core::Identifier,
        raw: &serde_json::Value,
        default_ticks: i64,
        overlay: &crate::datapack::DataPackOverlay,
        registry: &RegistrySnapshot,
        predicate: Option<&crate::crafting::RecipePredicate>,
    ) -> io::Result<(Vec<String>, Recipe)> {
        use crate::crafting::{ingredient_names, recipe_result};
        let choice = crate::crafting::StackChoice::read(&raw["ingredient"], registry, predicate)?;
        let inputs = match &choice {
            Some(choice) => choice.input_names(),
            None => ingredient_names(&raw["ingredient"], overlay, registry)?,
        };
        let output = recipe_result(&raw["result"], registry)?;
        let ticks = raw
            .get("cookingtime")
            .map_or(Some(default_ticks), serde_json::Value::as_i64)
            .and_then(|ticks| i32::try_from(ticks).ok())
            .filter(|ticks| *ticks > 0)
            .ok_or_else(|| invalid("invalid cooking time"))?;
        let experience = raw
            .get("experience")
            .map_or(Some(0.0), serde_json::Value::as_f64)
            .map(|xp| xp as f32)
            .filter(|xp| xp.is_finite() && *xp >= 0.0)
            .ok_or_else(|| invalid("invalid cooking experience"))?;
        let limit = stack_limit(&output, registry)?;
        Ok((
            inputs,
            Recipe {
                id: id.to_string(),
                output,
                ticks,
                experience,
                limit,
                choice,
            },
        ))
    }

    pub fn with_datapacks(
        &self,
        overlay: &crate::datapack::DataPackOverlay,
        registry: &RegistrySnapshot,
    ) -> Self {
        let mut next = crate::crafting::ActiveRecipes::build(overlay, registry).cooking;
        next.copy_fuels(self, FuelProviders::load(overlay));
        next
    }

    pub(crate) fn copy_fuels(&mut self, base: &Self, providers: FuelProviders) {
        self.kinds[0].providers = providers;
        for (table, original) in self.kinds.iter_mut().zip(&base.kinds) {
            table.fuels.clone_from(&original.fuels);
        }
    }

    pub(crate) fn add_recipe(
        &mut self,
        display: Option<(FurnaceKind, CraftingDisplay)>,
        inputs: Vec<String>,
        recipe: Recipe,
    ) {
        let (recipes, constrained) = if let Some((kind, display)) = display {
            self.display_index.insert(recipe.id.clone(), self.displays.len());
            self.displays.push(display);
            let table = &mut self.kinds[kind as usize];
            table.experience.insert(recipe.id.clone(), recipe.experience);
            (&mut table.recipes, &mut table.constrained)
        } else {
            let table = Arc::make_mut(&mut self.kinds[0].campfire);
            (&mut table.ordinary, &mut table.constrained)
        };
        if recipe.choice.is_some() {
            constrained.push(recipe);
            return;
        }
        for input in inputs {
            recipes.entry(input).or_insert_with(|| recipe.clone());
        }
    }

    pub fn recipe_count(&self, kind: FurnaceKind) -> usize {
        if let Some(active) = self.active_datapacks() {
            return active.recipe_count(kind);
        }
        self.kinds[kind as usize].experience.len()
    }
    pub fn fuel_count(&self, kind: FurnaceKind) -> usize {
        self.kinds[kind as usize].fuels.len()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Furnace {
    kind: FurnaceKind,
    slots: [Option<Item>; 3],
    lit_remaining: i32,
    lit_total: i32,
    cooking: i32,
    cooking_total: i32,
    speed: f32,
    paper_speed: f64,
    used: BTreeMap<String, i32>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Tick {
    pub lit_changed: bool,
    pub slots_changed: bool,
    pub cooked: bool,
    pub sleeping: bool,
    /// Fuel remainders which did not fit in the fuel slot.
    pub dropped: Vec<Item>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ResultAwards {
    // Orb payouts omit zeroes. Extraction listeners still see one roll per recipe.
    pub(crate) rolls: Vec<i32>,
    pub points: Vec<i32>,
    pub recipes: Vec<String>,
}

pub(crate) fn stack_limit(item: &Item, registry: &RegistrySnapshot) -> io::Result<u8> {
    let metadata = item
        .metadata(registry)
        .ok_or_else(|| invalid("unknown furnace stack"))?;
    if item.id == "minecraft:air"
        || !metadata.enabled
        || !(1..=metadata.max_stack_size).contains(&item.count)
        || !menu::supported_with_registry(item, registry)
        || (item.components().get("minecraft:damage").is_some()
            && (metadata.max_damage == 0 || item.damage() > metadata.max_damage))
    {
        return Err(invalid("unsupported furnace stack"));
    }
    Ok(metadata.max_stack_size)
}

fn same(a: &Item, b: &Item) -> bool {
    a.id == b.id && a.components() == b.components()
}

fn consume(slot: &mut Option<Item>) {
    if let Some(item) = slot {
        item.count -= 1;
        if item.count == 0 {
            *slot = None;
        }
    }
}

/// Proposed machine state, committed only after all synchronous listeners approve.
pub struct MachineChange {
    pub value: i32,
    pub total: i32,
    pub consuming: bool,
    pub burning: bool,
    pub inputs: Vec<Option<Item>>,
    pub results: Vec<Option<Item>>,
    pub(crate) limit: u8,
}

impl Default for MachineChange {
    fn default() -> Self {
        Self {
            value: 0,
            total: 0,
            consuming: true,
            burning: true,
            inputs: Vec::new(),
            results: Vec::new(),
            limit: 64,
        }
    }
}

impl MachineChange {
    pub(crate) fn new(value: i32, inputs: &[Option<Item>]) -> Self {
        Self {
            value,
            total: value,
            inputs: inputs.to_vec(),
            ..Self::default()
        }
    }
}

impl Furnace {
    pub fn new(kind: FurnaceKind) -> Self {
        Self {
            kind,
            slots: Default::default(),
            lit_remaining: 0,
            lit_total: 0,
            cooking: 0,
            cooking_total: 0,
            speed: 1.,
            paper_speed: 1.,
            used: BTreeMap::new(),
        }
    }
    pub fn kind(&self) -> FurnaceKind {
        self.kind
    }
    pub fn slots(&self) -> &[Option<Item>; 3] {
        &self.slots
    }
    /// ContainerData values in network index order.
    pub fn data(&self) -> [i32; 4] {
        [
            self.lit_remaining,
            self.lit_total,
            self.cooking,
            self.cooking_total,
        ]
    }
    pub fn is_lit(&self) -> bool {
        self.lit_remaining > 0
    }
    pub(crate) fn normalize_java_timers(&mut self) {
        self.lit_total = self.lit_total.max(self.lit_remaining);
        if self.cooking >= self.cooking_total {
            self.cooking = 0;
        }
    }

    pub fn recipes_used(&self) -> &BTreeMap<String, i32> {
        &self.used
    }
    pub fn cook_speed_multiplier(&self) -> f64 {
        self.paper_speed
    }
    /// Set the Paper field directly. At zero Java's double-to-int conversion
    /// makes the new cooking time Integer.MAX_VALUE.
    pub fn set_cook_speed_multiplier(&mut self, speed: f64) -> io::Result<()> {
        if !(0.0..=200.0).contains(&speed) {
            return Err(invalid("invalid Paper cook speed multiplier"));
        }
        self.paper_speed = speed;
        Ok(())
    }
    /// CraftFurnace.setCookSpeedMultiplier also refreshes the current total.
    pub fn adjust_cook_speed(&mut self, speed: f64, tables: &Furnaces) -> io::Result<()> {
        self.set_cook_speed_multiplier(speed)?;
        self.cooking_total = self.slots[0]
            .as_ref()
            .and_then(|item| tables.recipe(self.kind, item))
            .map_or(200, |recipe| self.total(&recipe));
        Ok(())
    }
    pub fn set_slots(
        &mut self,
        slots: &[Option<Item>],
        tables: &Furnaces,
        registry: &RegistrySnapshot,
    ) -> io::Result<bool> {
        let slots: &[Option<Item>; 3] = slots
            .try_into()
            .map_err(|_| invalid("expected three furnace slots"))?;
        if slots == &self.slots {
            return Ok(false);
        }
        for item in slots.iter().flatten() {
            stack_limit(item, registry)?;
        }
        if self.slots[0] != slots[0]
            && !self.slots[0]
                .as_ref()
                .zip(slots[0].as_ref())
                .is_some_and(|(a, b)| same(a, b))
        {
            self.cooking = 0;
            self.cooking_total = slots[0]
                .as_ref()
                .and_then(|item| tables.recipe(self.kind, item))
                .map_or(200, |recipe| self.total(&recipe));
        }
        self.slots.clone_from(slots);
        Ok(true)
    }

    /// ServerPlaceRecipe clears the input before writing its replacement.
    /// This resets progress even when adding another copy of the same item.
    pub fn set_recipe_slots(
        &mut self,
        slots: &[Option<Item>],
        tables: &Furnaces,
        registry: &RegistrySnapshot,
    ) -> io::Result<bool> {
        if slots.len() != 3 || self.slots[1] != slots[1] || slots[2].is_some() {
            return Err(invalid("invalid cooking placement slots"));
        }
        if !self.set_slots(slots, tables, registry)? {
            return Ok(false);
        }
        self.cooking = 0;
        self.adjust_cook_speed(self.paper_speed, tables)?;
        Ok(true)
    }

    fn total(&self, recipe: &Recipe) -> i32 {
        let base = if self.speed > 0. {
            (recipe.ticks as f32 / self.speed).ceil() as i32
        } else {
            recipe.ticks
        };
        (f64::from(base) / self.paper_speed).ceil() as i32
    }

    fn can_burn(&self, recipe: &Recipe) -> bool {
        self.slots[2].as_ref().is_none_or(|existing| {
            same(existing, &recipe.output)
                && u16::from(existing.count) + u16::from(recipe.output.count)
                    <= u16::from(recipe.limit)
        })
    }

    fn light(
        &mut self,
        recipe: &Recipe,
        fuel: Option<&Fuel>,
        change: &MachineChange,
        update: &mut Tick,
    ) {
        self.lit_remaining = change.value.max(0);
        self.lit_total = self.lit_remaining;
        self.speed = fuel.map_or(1., |value| value.speed);
        if self.cooking_total > 0 && self.cooking < self.cooking_total {
            let ratio = self.cooking as f32 / self.cooking_total as f32;
            self.cooking_total = self.total(recipe);
            self.cooking = (ratio * self.cooking_total as f32).ceil() as i32;
        }
        if self.is_lit() && change.burning && change.consuming {
            consume(&mut self.slots[1]);
            if let Some(remainder) = fuel.and_then(|value| value.remainder.as_ref()) {
                if self.slots[1].is_none() {
                    self.slots[1] = Some(remainder.clone());
                } else {
                    update.dropped.push(remainder.clone());
                }
            }
            update.slots_changed = true;
        }
    }

    fn cook(&mut self, recipe: &Recipe, mut change: MachineChange) -> bool {
        if change.results.len() != 1 {
            return false;
        }
        if let Some(result) = change.results.pop().flatten() {
            if let Some(output) = &mut self.slots[2] {
                if !same(output, &result)
                    || u16::from(output.count) + u16::from(result.count) > u16::from(change.limit)
                {
                    return false;
                }
                output.count += result.count;
            } else {
                self.slots[2] = Some(result);
            }
        }
        if self.slots[0]
            .as_ref()
            .is_some_and(|item| item.id == "minecraft:wet_sponge")
            && self.slots[1]
                .as_ref()
                .is_some_and(|item| item.id == "minecraft:bucket")
        {
            self.slots[1] = Some(Item::new("water_bucket", 1).expect("valid water bucket"));
        }
        consume(&mut self.slots[0]);
        let uses = self.used.entry(recipe.id.clone()).or_default();
        *uses = uses.saturating_add(1);
        true
    }

    /// AbstractFurnaceBlockEntity.serverTick with default event outcomes.
    /// Canvas permits sleeping when unlit and cooled. Wake on slot changes.
    pub fn tick(&mut self, tables: &Furnaces) -> Tick {
        self.tick_with_events(tables, |_, _, _| true)
    }

    pub(crate) fn tick_with_events(
        &mut self,
        tables: &Furnaces,
        allow: impl FnMut(crate::play::ContainerAction, &str, &mut MachineChange) -> bool,
    ) -> Tick {
        self.tick_at(tables, None, allow)
    }

    pub(crate) fn tick_at(
        &mut self,
        tables: &Furnaces,
        site: Option<&FuelSite<'_>>,
        mut allow: impl FnMut(crate::play::ContainerAction, &str, &mut MachineChange) -> bool,
    ) -> Tick {
        use crate::play::ContainerAction;
        let active = tables.active_datapacks();
        let tables = active.as_deref().unwrap_or(tables);
        let mut update = Tick::default();
        let was_lit = self.is_lit();
        if was_lit {
            self.lit_remaining -= 1;
        }
        if self.is_lit() || self.slots[1].is_some() && self.slots[0].is_some() {
            if let Some(input) = &self.slots[0] {
                if let Some(recipe) = tables.recipe(self.kind, input) {
                    if self.can_burn(&recipe) {
                        if !self.is_lit() {
                            let fuel = self.slots[1]
                                .as_ref()
                                .and_then(|item| tables.fuel_at(self.kind, item, site, &self.slots));
                            let mut burn =
                                MachineChange::new(fuel.as_ref().map_or(0, |f| f.ticks), &self.slots[1..2]);
                            if let Some(item) = &self.slots[1]
                                && !allow(ContainerAction::FurnaceBurn, &item.id, &mut burn)
                            {
                                update.lit_changed = was_lit;
                                return update;
                            }
                            self.light(&recipe, fuel.as_ref(), &burn, &mut update);
                            if !burn.burning || !self.is_lit() {
                                self.cooking = 0;
                                update.lit_changed = was_lit != self.is_lit();
                                return update;
                            }
                        }
                        if self.is_lit() {
                            if self.cooking == 0 {
                                let mut start =
                                    MachineChange::new(self.total(&recipe), &self.slots[..1]);
                                if allow(ContainerAction::FurnaceStart, &recipe.id, &mut start) {
                                    self.cooking_total = start.value.max(0);
                                } else {
                                    self.cooking_total = self.total(&recipe);
                                }
                            }
                            self.cooking = self.cooking.saturating_add(1);
                            if self.cooking >= self.cooking_total {
                                self.cooking = 0;
                                self.cooking_total = self.total(&recipe);
                                let mut change = MachineChange::new(recipe.ticks, &self.slots[..1]);
                                change.results.push(Some(recipe.output.clone()));
                                change.limit = recipe.limit;
                                if allow(ContainerAction::FurnaceSmelt, &recipe.id, &mut change)
                                    && self.cook(&recipe, change)
                                {
                                    update.cooked = true;
                                    update.slots_changed = true;
                                }
                            }
                        } else {
                            self.cooking = 0;
                        }
                    } else {
                        self.cooking = 0;
                    }
                }
            } else {
                self.cooking = 0;
            }
        } else if self.cooking > 0 {
            self.cooking = (self.cooking - 2).clamp(0, self.cooking_total);
        }
        update.lit_changed = was_lit != self.is_lit();
        update.sleeping = !self.is_lit() && self.cooking == 0;
        update
    }

    /// AbstractFurnaceBlockEntity.awardUsedRecipesAndPopExperience. Even a
    /// partial result take awards every recorded recipe once. A fractional
    /// XP roll can produce no orbs without suppressing recipe discovery.
    pub fn take_result_awards(
        &mut self,
        tables: &Furnaces,
        random: &mut impl RandomSource,
    ) -> ResultAwards {
        let active = tables.active_datapacks();
        let tables = active.as_deref().unwrap_or(tables);
        let recipes = tables
            .displays
            .iter()
            .filter(|entry| {
                self.used.contains_key(&entry.recipe)
                    && tables.kinds[self.kind as usize]
                        .experience
                        .contains_key(&entry.recipe)
            })
            .map(|entry| entry.recipe.clone())
            .collect();
        let rolls = self.roll_experience(tables, random);
        ResultAwards {
            recipes,
            points: rolls.iter().copied().filter(|&xp| xp > 0).collect(),
            rolls,
        }
    }

    /// Award all accrued experience on a player's result take or block break.
    /// Hopper extraction leaves this ledger untouched.
    pub fn take_experience(&mut self, tables: &Furnaces, random: &mut impl RandomSource) -> i32 {
        self.take_experience_awards(tables, random)
            .into_iter()
            .fold(0, i32::saturating_add)
    }

    /// Java awards each distinct recipe separately before selecting orb
    /// denominations. This affects grouping and Canvas's fast orbs.
    pub fn take_experience_awards(
        &mut self,
        tables: &Furnaces,
        random: &mut impl RandomSource,
    ) -> Vec<i32> {
        let mut points = self.roll_experience(tables, random);
        points.retain(|&xp| xp > 0);
        points
    }

    fn roll_experience(&mut self, tables: &Furnaces, random: &mut impl RandomSource) -> Vec<i32> {
        let active = tables.active_datapacks();
        let tables = active.as_deref().unwrap_or(tables);
        let mut xp = Vec::new();
        let recipes = &tables.kinds[self.kind as usize].experience;
        for (id, count) in std::mem::take(&mut self.used) {
            if let Some(amount) = recipes.get(&id) {
                let value = count as f32 * amount;
                let mut earned = value.floor() as i32;
                if value.fract() != 0. && random.next_float() < value.fract() {
                    earned = earned.saturating_add(1);
                }
                xp.push(earned);
            }
        }
        xp
    }

    /// Up, down and side access in protocol face order.
    pub fn slots_for_face(face: u8) -> &'static [usize] {
        match face {
            0 => &[2, 1],
            1 => &[0],
            2..=5 => &[1],
            _ => &[],
        }
    }
    pub fn can_place(&self, slot: usize, item: &Item, tables: &Furnaces) -> bool {
        match slot {
            0 => true,
            1 => {
                tables.fuel(self.kind, item).is_some()
                    || item.id == "minecraft:bucket"
                        && self.slots[1]
                            .as_ref()
                            .is_none_or(|current| current.id != "minecraft:bucket")
            }
            _ => false,
        }
    }
    pub fn can_take_through(&self, slot: usize, face: u8) -> bool {
        Self::slots_for_face(face).contains(&slot)
            && self.slots[slot].as_ref().is_some_and(|item| {
                face != 0
                    || slot != 1
                    || matches!(
                        item.id.as_str(),
                        "minecraft:bucket" | "minecraft:water_bucket"
                    )
            })
    }
}

#[test]
fn container_events_veto_furnace_ignition_and_smelting() -> io::Result<()> {
    use crate::play::ContainerAction;

    let mut tables = Furnaces::default();
    let kind = FurnaceKind::Furnace;
    let input = Item::new("raw_iron", 1)?;
    let fuel = Item::new("coal", 1)?;
    let output = Item::new("iron_ingot", 1)?;
    tables.kinds[0].recipes.insert(
        input.id.clone(),
        Recipe {
            id: "minecraft:iron_ingot".into(),
            output: output.clone(),
            ticks: 1,
            experience: 0.,
            limit: 64,
            choice: None,
        },
    );
    tables.kinds[0].fuels.insert(
        fuel.id.clone(),
        Fuel {
            ticks: 4,
            speed: 1.,
            remainder: None,
        },
    );
    let mut furnace = Furnace::new(kind);
    furnace.slots = [Some(input.clone()), Some(fuel.clone()), None];
    let mut calls = Vec::new();
    furnace.tick_with_events(&tables, |action, item, amount| {
        calls.push((action, item.to_owned(), amount.value));
        false
    });
    assert_eq!(calls, [(ContainerAction::FurnaceBurn, fuel.id.clone(), 4)]);
    assert_eq!(
        furnace.slots(),
        &[Some(input.clone()), Some(fuel.clone()), None]
    );
    assert!(!furnace.is_lit());

    calls.clear();
    let tick = furnace.tick_with_events(&tables, |action, item, amount| {
        calls.push((action, item.to_owned(), amount.value));
        action == ContainerAction::FurnaceBurn
    });
    assert_eq!(
        calls,
        [
            (ContainerAction::FurnaceBurn, fuel.id, 4),
            (
                ContainerAction::FurnaceStart,
                "minecraft:iron_ingot".into(),
                1
            ),
            (
                ContainerAction::FurnaceSmelt,
                "minecraft:iron_ingot".into(),
                1
            )
        ]
    );
    assert!(!tick.cooked);
    assert_eq!(furnace.slots(), &[Some(input), None, None]);
    assert!(furnace.tick(&tables).cooked);
    assert_eq!(furnace.slots(), &[None, None, Some(output)]);
    Ok(())
}

#[test]
fn burn_start_and_smelt_edits_commit_once_without_consuming_fuel() -> io::Result<()> {
    use crate::play::ContainerAction::*;
    let mut tables = Furnaces::default();
    let mut furnace = Furnace::new(FurnaceKind::Furnace);
    let input = Item::new("raw_iron", 2)?;
    let fuel = Item::new("coal", 4)?;
    let output = Item::new("iron_ingot", 1)?;
    let edited = Item::new("gold_ingot", 3)?;
    tables.kinds[0].recipes.insert(
        input.id.clone(),
        Recipe {
            id: "minecraft:iron_ingot".into(),
            output: output.clone(),
            ticks: 200,
            experience: 0.,
            limit: 64,
            choice: None,
        },
    );
    tables.kinds[0].fuels.insert(
        fuel.id.clone(),
        Fuel {
            ticks: 1600,
            speed: 1.,
            remainder: None,
        },
    );
    furnace.slots = [Some(input.clone()), Some(fuel.clone()), None];
    let tick = furnace.tick_with_events(&tables, |action, _, change| {
        match action {
            FurnaceBurn => {
                assert_eq!(change.inputs[0].as_ref(), Some(&fuel));
                change.value = 12;
                change.consuming = false;
            }
            FurnaceStart => {
                assert_eq!(change.inputs[0].as_ref(), Some(&input));
                change.value = 1;
            }
            FurnaceSmelt => {
                assert_eq!(change.results[0].as_ref(), Some(&output));
                change.results[0] = Some(edited.clone());
            }
            _ => unreachable!(),
        }
        true
    });
    assert!(tick.cooked);
    assert_eq!(furnace.data()[..2], [12, 12]);
    assert_eq!(
        furnace.slots(),
        &[Some(Item::new("raw_iron", 1)?), Some(fuel), Some(edited)]
    );
    assert_eq!(furnace.recipes_used()["minecraft:iron_ingot"], 1);
    tables.kinds[0]
        .experience
        .insert("minecraft:iron_ingot".into(), 0.);
    let mut random = crate::random::LegacyRandomSource::new(777);
    let award = furnace.take_result_awards(&tables, &mut random);
    assert_eq!(award.rolls, [0]);
    assert!(award.points.is_empty());
    Ok(())
}

#[test]
fn patched_fuel_admission_and_tick_share_the_stack_value() -> io::Result<()> {
    let registry = crate::registry::component_test_registry();
    let stone = Item::new("stone", 1)?;
    let mut tables = Furnaces::default();
    tables.kinds[0].recipes.insert(stone.id.clone(), Recipe {
        id: "test:smelt".into(),
        output: stone.clone(),
        ticks: 40,
        experience: 0.,
        limit: 64,
        choice: None,
    });
    let mut furnace = Furnace::new(FurnaceKind::Furnace);
    assert!(!furnace.can_place(1, &stone, &tables));
    let fuel = crate::crafting::recipe_result(&serde_json::json!({
        "id": "stone",
        "components": {"minecraft:cooking_fuel": {"burn_time": 15, "speed_multiplier": 2.0}}
    }), &registry)?;
    assert!(furnace.can_place(1, &fuel, &tables));
    furnace.set_slots(&[Some(stone), Some(fuel), None], &tables, &registry)?;
    assert!(furnace.tick(&tables).lit_changed);
    assert_eq!(furnace.data(), [15, 15, 1, 20]);
    assert!(furnace.slots()[1].is_none());
    let saved = furnace.to_nbt([0, 64, 0], &registry)?;
    let restored = Furnace::from_nbt(&saved, &registry)?;
    assert!(restored.compatible_copy(&tables));
    assert_eq!(restored.data(), furnace.data());
    Ok(())
}
