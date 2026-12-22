//! Cooking block entities. Each owner ticks its own furnaces. Contextual fuel
//! durations and speed multipliers come from the loaded vanilla server data.
mod read;
mod save;

use crate::crafting::CraftingDisplay;
use crate::menu;
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::random::RandomSource;
use crate::registry::RegistrySnapshot;
use std::collections::{BTreeMap, HashMap};
use std::io;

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
    unlocks: crate::crafting::RecipeUnlocks,
}

#[derive(Clone, Debug, Default)]
struct KindData {
    fuels: HashMap<String, Fuel>,
    campfire: std::sync::Arc<HashMap<String, Recipe>>,
    live: Option<crate::play::ActivePackTable<Furnaces>>,
    recipes: HashMap<String, Recipe>,
    experience: HashMap<String, f32>,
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
}

impl Furnaces {
    pub fn unlocks(&self) -> &crate::crafting::RecipeUnlocks {
        &self.unlocks
    }

    pub(crate) fn supports_placement(&self, kind: FurnaceKind, recipe: &str) -> bool {
        self.display_index.contains_key(recipe)
            && self.kinds[kind as usize].experience.contains_key(recipe)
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

    pub fn fuel(&self, kind: FurnaceKind, item: &Item) -> Option<&Fuel> {
        self.kinds[kind as usize].fuels.get(&item.id)
    }
    pub fn recipe(&self, kind: FurnaceKind, item: &Item) -> Option<Recipe> {
        if let Some(active) = self.active_datapacks() {
            return active.recipe(kind, item);
        }
        self.kinds[kind as usize].recipes.get(&item.id).cloned()
    }

    pub fn campfire_recipe(&self, item: &Item) -> Option<Recipe> {
        if let Some(active) = self.active_datapacks() {
            return active.campfire_recipe(item);
        }
        self.kinds[0].campfire.get(&item.id).cloned()
    }

    fn active_datapacks(&self) -> Option<std::sync::Arc<Self>> {
        self.kinds[0].live.as_ref()?.get()
    }

    pub(crate) fn attach_datapacks(&mut self, active: crate::play::ActivePackTable<Self>) {
        self.kinds[0].live = Some(active);
    }

    pub(crate) fn campfire_table(&self) -> std::sync::Arc<HashMap<String, Recipe>> {
        self.kinds[0].campfire.clone()
    }

    pub(crate) fn campfire_recipes(
        overlay: &crate::datapack::DataPackOverlay,
        registry: &RegistrySnapshot,
    ) -> HashMap<String, Recipe> {
        let mut recipes = HashMap::new();
        for (id, raw) in overlay.campfire_recipes() {
            match Self::parse_cooking(id, raw, 600, overlay, registry) {
                Ok((names, recipe)) => {
                    for name in names {
                        recipes.entry(name).or_insert_with(|| recipe.clone());
                    }
                }
                Err(error) => eprintln!("Ignoring cooking recipe {id}: {error}"),
            }
        }
        recipes
    }

    fn parse_cooking(
        id: &crate::data_core::Identifier,
        raw: &serde_json::Value,
        default_ticks: i64,
        overlay: &crate::datapack::DataPackOverlay,
        registry: &RegistrySnapshot,
    ) -> io::Result<(Vec<String>, Recipe)> {
        use crate::crafting::{ingredient_names, recipe_result};
        let inputs = ingredient_names(&raw["ingredient"], overlay, registry)?;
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
            },
        ))
    }

    pub fn with_datapacks(
        &self,
        overlay: &crate::datapack::DataPackOverlay,
        registry: &RegistrySnapshot,
    ) -> Self {
        use crate::crafting::recipe_retained;
        let mut next = self.clone();
        next.kinds[0].live = None;
        next.kinds[0].campfire = Self::campfire_recipes(overlay, registry).into();
        let definitions = overlay.custom_recipes();
        let keep = |name: &str| {
            let replaced = crate::data_core::Identifier::parse(name)
                .is_ok_and(|id| definitions.contains_key(&id));
            recipe_retained(overlay, name, replaced)
        };
        next.displays.retain(|entry| keep(&entry.recipe));
        next.display_index = next
            .displays
            .iter()
            .enumerate()
            .map(|(i, entry)| (entry.recipe.clone(), i))
            .collect();
        next.unlocks.retain(keep);
        for kind in &mut next.kinds {
            kind.recipes.retain(|_, recipe| keep(&recipe.id));
            kind.experience.retain(|id, _| keep(id));
        }
        let mut custom: [Vec<_>; 3] = Default::default();
        for (id, raw) in definitions {
            let (index, default_ticks) = match raw["type"].as_str() {
                Some("minecraft:smelting") => (0, 200),
                Some("minecraft:blasting") => (1, 100),
                Some("minecraft:smoking") => (2, 100),
                _ => continue,
            };
            match Self::parse_cooking(id, raw, default_ticks, overlay, registry) {
                Ok(recipe) => custom[index].push(recipe),
                Err(error) => eprintln!("Ignoring cooking recipe {id}: {error}"),
            }
        }
        for (table, custom) in next.kinds.iter_mut().zip(custom) {
            let mut overridden = HashMap::new();
            for (names, recipe) in custom {
                table
                    .experience
                    .insert(recipe.id.clone(), recipe.experience);
                for name in names {
                    overridden.entry(name).or_insert_with(|| recipe.clone());
                }
            }
            table.recipes.extend(overridden);
        }
        next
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
                                .and_then(|item| tables.fuel(self.kind, item));
                            let mut burn =
                                MachineChange::new(fuel.map_or(0, |f| f.ticks), &self.slots[1..2]);
                            if let Some(item) = &self.slots[1]
                                && !allow(ContainerAction::FurnaceBurn, &item.id, &mut burn)
                            {
                                update.lit_changed = was_lit;
                                return update;
                            }
                            self.light(&recipe, fuel, &burn, &mut update);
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
