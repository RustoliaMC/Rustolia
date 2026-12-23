//! Vanilla player and workbench crafting. All inputs are authoritative slots,
//! excluding the result slot. Matching preserves the iteration order of the
//! patched RecipeManager. Recipes requiring unsupported stack components stay
//! unavailable rather than silently creating an unpatched result.

mod books;
mod display;
pub(crate) use display::{CookingHeader, book_award};
pub use display::{
    CraftingDisplay, PLACE_GHOST_RECIPE, RECIPE_BOOK_ADD, RECIPE_BOOK_REMOVE, book_add, book_remove,
};
pub(crate) mod dye;
mod firework_recipe;
pub mod fireworks;
mod place;
pub(crate) use place::arrange_cooking;
mod datapack;
pub(crate) mod pot;
mod read;
pub(crate) use datapack::{ActiveRecipes, ingredient_names, merge_result_patch, recipe_result};
mod unlocks;
pub use unlocks::RecipeUnlocks;
pub(crate) use unlocks::Unlock;
pub(crate) mod stew;

use crate::maps::MapStore;
use crate::menu::{self, Inventory};
use crate::player_data::{Item, MapPostProcessing};
use crate::protocol::invalid;
use crate::registry::{ItemMetadata, RegistrySnapshot};
use std::io;
use std::sync::Arc;

pub const VANILLA_RECIPES: &str = "target/registry/crafting.json";
const ITEMS: &str = "minecraft:item";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Craft {
    pub recipe: String,
    pub result: Item,
    /// The raw getRemainingItems result, aligned with the original grid.
    pub remainders: Vec<Option<Item>>,
    /// Remainders which fit neither their original slot nor the inventory.
    /// Empty for previews.
    pub dropped: Vec<Item>,
}

#[derive(Clone, Debug, Default)]
pub struct RecipeBook {
    recipes: Vec<Recipe>,
    generation: u64,
    live: Option<crate::play::ActivePackTable<Self>>,
    by_count: [Vec<usize>; 10],
    unavailable: Vec<String>,
    displays: display::Displays,
    unlocks: RecipeUnlocks,
    // These stations use dedicated menus, never the placement grid.
    stations: display::Displays,
    station_unlocks: RecipeUnlocks,
}

#[derive(Debug, Clone)]
struct Ingredient(Arc<Choices>);

#[derive(Clone, Debug)]
struct Choices {
    // Preserve HolderSet order for display and transmutation. Matching uses
    // the same sorted index as before, including for named tags.
    ids: Vec<u32>,
    sorted: Vec<u32>,
    tag: Option<String>,
    exact: Vec<Item>,
    constraint: Option<StackChoice>,
}

/// An omitted result ID keeps the input type, including in the composite
/// display. The result patch takes precedence over the source stack.
#[derive(Clone, Debug)]
struct TransmuteResult {
    target: Option<String>,
    count: u8,
    patch: Option<Item>,
}

impl TransmuteResult {
    fn apply(&self, source: &Item, extra: u8) -> io::Result<Item> {
        let mut output = source.clone();
        if let Some(name) = &self.target {
            output.id.clone_from(name);
        }
        output.count = self.count.checked_add(extra)
            .filter(|&count| count <= 99)
            .ok_or_else(|| invalid("invalid transmute count"))?;
        if let Some(patch) = &self.patch {
            output = merge_result_patch(&output, patch)?;
        }
        Ok(output)
    }
}

impl Ingredient {
    fn test(&self, id: u32) -> bool {
        self.0.sorted.binary_search(&id).is_ok()
    }

    fn test_stack(&self, id: u32, stack: &Item) -> bool {
        self.0.constraint.as_ref().map_or_else(|| self.test(id), |choice| choice.test(stack))
    }
}

pub type RecipePredicate = Arc<dyn Fn(u64, &Item) -> bool + Send + Sync>;

#[derive(Clone)]
pub(crate) struct StackChoice {
    pub(crate) examples: Arc<[Item]>,
    predicate: Option<(u64, RecipePredicate)>,
}

impl std::fmt::Debug for StackChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StackChoice")
            .field("examples", &self.examples)
            .field("predicate_id", &self.predicate.as_ref().map(|(id, _)| id))
            .finish()
    }
}

impl StackChoice {
    pub(crate) fn test(&self, stack: &Item) -> bool {
        if let Some((id, predicate)) = &self.predicate {
            predicate(*id, stack)
        } else {
            self.examples.iter().any(|example| same(example, stack))
        }
    }

    pub(crate) fn is_predicate(&self) -> bool {
        self.predicate.is_some()
    }
}

#[derive(Clone, Debug)]
struct Pattern {
    width: usize,
    height: usize,
    slots: Vec<Option<Ingredient>>,
}

#[derive(Clone, Debug)]
struct Recipe {
    name: String,
    rule: Rule,
}

/// A menu's last matching holder within its immutable recipe book. This
/// is an index in the manager's order, separate from recipe display IDs.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RecipeHint(u64, usize);

#[derive(Clone, Debug)]
enum Rule {
    Shaped {
        pattern: Pattern,
        result: Item,
    },
    Pot {
        sides: [Ingredient; 4],
        result: Item,
    },
    Dye {
        target: Ingredient,
        dye: Ingredient,
        result: Item,
    },
    BannerDuplicate {
        banner: Ingredient,
        result: Item,
    },
    BookCloning {
        source: Ingredient,
        material: Ingredient,
        allowed: std::ops::RangeInclusive<u8>,
        result: Item,
    },
    ShieldDecoration {
        banner: Ingredient,
        target: Ingredient,
        result: Item,
    },
    Shapeless {
        ingredients: Vec<Ingredient>,
        result: Item,
        runtime: bool,
    },
    Imbue {
        source: Ingredient,
        material: Ingredient,
        result: Item,
    },
    ExtendMap {
        map: Ingredient,
        material: Ingredient,
        result: TransmuteResult,
    },
    Transmute {
        input: Ingredient,
        material: Ingredient,
        min: usize,
        max: usize,
        result: TransmuteResult,
        add_material: bool,
    },
    Repair,
    Star(firework_recipe::Star),
    Fade {
        target: Ingredient,
        dye: Ingredient,
        result: Item,
    },
    Rocket {
        shell: Ingredient,
        fuel: Ingredient,
        star: Ingredient,
        result: Item,
    },
}

fn metadata(registry: &RegistrySnapshot, item: &Item) -> io::Result<(u32, ItemMetadata)> {
    let id = registry
        .id(ITEMS, &item.id)
        .ok_or_else(|| invalid("unknown crafting item"))?;
    let meta = item
        .metadata(registry)
        .ok_or_else(|| invalid("missing crafting metadata"))?;
    if !meta.enabled
        || item.id == "minecraft:air"
        || !(1..=meta.max_stack_size).contains(&item.count)
        || !menu::supported_with_registry(item, registry)
        || (item.components().get("minecraft:damage").is_some()
            && (meta.max_damage == 0 || item.damage() > meta.max_damage))
    {
        return Err(invalid("unsupported crafting stack"));
    }
    Ok((id, meta))
}

// CraftingInput.ofPositioned shrinks only the outer empty rows and columns.
// Keep each item's original index for ResultSlot.onTake and its remainders.
struct Input<'a> {
    grid: &'a [Option<Item>],
    ids: [Option<u32>; 9],
    side: usize,
    origin: usize,
    width: usize,
    height: usize,
    count: usize,
}

impl<'a> Input<'a> {
    fn read(grid: &'a [Option<Item>], registry: &RegistrySnapshot) -> io::Result<Self> {
        let side = match grid.len() {
            4 => 2,
            9 => 3,
            _ => return Err(invalid("expected four or nine crafting inputs")),
        };
        let mut ids = [None; 9];
        let (mut left, mut top, mut right, mut bottom) = (side, side, 0, 0);
        let mut count = 0;
        for (index, item) in grid.iter().enumerate() {
            if let Some(item) = item {
                if item.map_post_processing().is_some() {
                    return Err(invalid("pending map operation in crafting input"));
                }
                ids[index] = Some(metadata(registry, item)?.0);
                count += 1;
                let (x, y) = (index % side, index / side);
                left = left.min(x);
                top = top.min(y);
                right = right.max(x + 1);
                bottom = bottom.max(y + 1);
            }
        }
        Ok(Self {
            grid,
            ids,
            side,
            origin: left + top * side,
            width: right.saturating_sub(left),
            height: bottom.saturating_sub(top),
            count,
        })
    }

    fn occupied(&self) -> impl Iterator<Item = (u32, &Item)> {
        self.ids
            .iter()
            .zip(self.grid)
            .filter_map(|(&id, item)| id.zip(item.as_ref()))
    }

    /// Both map extending and imbuing require an exact 3x3 ring.
    fn surrounded(&self, source: &Ingredient, material: &Ingredient) -> Option<&Item> {
        for (index, id) in self.ids.iter().enumerate() {
            let ingredient = if index == 4 { source } else { material };
            if !ingredient.test((*id)?) {
                return None;
            }
        }
        self.grid[4].as_ref()
    }

    fn remainders(
        &self,
        registry: &RegistrySnapshot,
        rule: &Rule,
    ) -> io::Result<Vec<Option<Item>>> {
        let mut remainders = vec![None; self.grid.len()];
        let cloning = matches!(rule, Rule::BookCloning { .. });
        for (slot, stack) in self.grid.iter().enumerate() {
            let Some(stack) = stack else { continue };
            if let Some((id, count)) = self.ids[slot]
                .and_then(|id| registry.item_metadata(id))
                .and_then(|m| m.crafting_remainder)
            {
                let name = registry
                    .name(ITEMS, id)
                    .ok_or_else(|| invalid("unknown crafting remainder"))?;
                let item = Item::new(name, count)?;
                metadata(registry, &item)?;
                remainders[slot] = Some(item);
            } else if (cloning
                && stack
                    .components()
                    .get(crate::books::WRITTEN_CONTENT)
                    .is_some())
                || (matches!(rule, Rule::BannerDuplicate { .. })
                    && !stack.banner_patterns()?.is_empty())
            {
                // ResultSlot removes one item before merging this single
                // source copy back into its original stack.
                let mut source = stack.clone();
                source.count = 1;
                remainders[slot] = Some(source);
                if cloning {
                    break;
                }
            }
        }
        Ok(remainders)
    }
}

impl Pattern {
    fn matches(&self, input: &Input<'_>, mirror: bool) -> bool {
        if self.width != input.width || self.height != input.height {
            return false;
        }
        self.slots.iter().enumerate().all(|(index, slot)| {
            let x = index % self.width;
            let col = if mirror { self.width - 1 - x } else { x };
            let at = input.origin + col + index / self.width * input.side;
            match (slot, input.ids[at]) {
                (Some(ingredient), Some(id)) => input.grid[at].as_ref()
                    .is_some_and(|stack| ingredient.test_stack(id, stack)),
                (None, None) => true,
                _ => false,
            }
        })
    }
}

impl Rule {
    fn counts(&self) -> std::ops::RangeInclusive<usize> {
        let count = match self {
            Self::Shaped { pattern, .. } => pattern.slots.iter().flatten().count(),
            Self::Pot { .. } => 4,
            Self::Shapeless { ingredients, .. } => ingredients.len(),
            Self::Imbue { .. } | Self::ExtendMap { .. } => 9,
            Self::Transmute { min, max, .. } => return min + 1..=max + 1,
            Self::Repair | Self::BannerDuplicate { .. } | Self::ShieldDecoration { .. } => 2,
            Self::BookCloning { .. }
            | Self::Star(_)
            | Self::Fade { .. }
            | Self::Rocket { .. }
            | Self::Dye { .. } => return 2..=9,
        };
        count..=count
    }

    fn assemble(&self, grid: &Input<'_>, registry: &RegistrySnapshot) -> Option<Item> {
        match self {
            Self::Shaped { pattern, result } => {
                if !pattern.matches(grid, true) && !pattern.matches(grid, false) {
                    return None;
                }
                Some(result.clone())
            }
            Self::Pot { sides, result } => {
                // DecoratedPotRecipe never mirrors. Four occupied slots
                // leave the corners and center empty after this match.
                if grid.width != 3 || grid.height != 3 {
                    return None;
                }
                let [Some(back), Some(left), Some(right), Some(front)] =
                    [1, 3, 5, 7].map(|i| grid.grid[i].as_ref())
                else {
                    return None;
                };
                for (ingredient, index) in sides.iter().zip([1, 3, 5, 7]) {
                    if !ingredient.test(grid.ids[index]?) {
                        return None;
                    }
                }
                let mut output = result.clone();
                output
                    .set_pot_decorations([back, left, right, front])
                    .ok()?;
                Some(output)
            }
            Self::Dye {
                target,
                dye,
                result,
            } => dye::assemble(grid, target, dye, result),
            Self::BookCloning {
                source,
                material,
                allowed,
                result,
            } => books::assemble(grid, source, material, allowed, result),
            Self::BannerDuplicate { banner, result } => {
                let mut stacks = grid.occupied();
                let (id, first) = stacks.next()?;
                let (other, second) = stacks.next()?;
                // Each vanilla BannerItem represents exactly one base color.
                if id != other || !banner.test(id) || !crate::player_data::is_banner(&first.id) {
                    return None;
                }
                let source = match (
                    first.banner_patterns().ok()?.len(),
                    second.banner_patterns().ok()?.len(),
                ) {
                    (1..=6, 0) => first,
                    (0, 1..=6) => second,
                    _ => return None,
                };
                let mut output = merge_result_patch(source, result).ok()?;
                output.id.clone_from(&result.id);
                output.count = result.count;
                Some(output)
            }
            Self::ShieldDecoration {
                banner,
                target,
                result,
            } => {
                let (mut design, mut shield) = (None, None);
                for (id, stack) in grid.occupied() {
                    if banner.test(id) && crate::player_data::is_banner(&stack.id) {
                        design = Some(stack);
                    } else if target.test(id) && stack.id == "minecraft:shield" {
                        shield = Some(stack);
                    }
                }
                let design = design?;
                let shield = shield?;
                // A base color alone can be replaced. Only existing layers
                // block decoration, and the banner has no six-layer limit.
                if !shield.banner_patterns().ok()?.is_empty() {
                    return None;
                }
                let color = design
                    .id
                    .strip_prefix("minecraft:")?
                    .strip_suffix("_banner")?;
                let mut output = merge_result_patch(shield, result).ok()?;
                output.id.clone_from(&result.id);
                output.count = result.count;
                output
                    .set_banner_patterns(&design.banner_patterns().ok()?)
                    .ok()?;
                output.set_base_color(Some(color)).ok()?;
                Some(output)
            }
            Self::ExtendMap {
                map,
                material,
                result,
            } => {
                let mut output = result.apply(grid.surrounded(map, material)?, 0).ok()?;
                output.map_id()?;
                output
                    .set_map_post_processing(Some(MapPostProcessing::Scale))
                    .ok()?;
                Some(output)
            }
            Self::Imbue {
                source,
                material,
                result,
            } => {
                let center = grid.surrounded(source, material)?;
                let mut output = result.clone();
                // ImbueRecipe transfers the complete PotionContents value.
                // The tipped arrow keeps its own duration multiplier.
                if let Some(tag) = center.components().get(crate::brewing::CONTENTS) {
                    let crate::nbt::Tag::Compound(data) = tag else {
                        return None;
                    };
                    let bottle = crate::consumption::drink::Bottle::parse(data, Some(registry))?;
                    output.set_use_component(crate::brewing::CONTENTS, bottle.fields());
                }
                Some(output)
            }
            Self::Shapeless {
                ingredients,
                result,
                runtime,
            } => {
                if *runtime || ingredients.iter().any(|ingredient| !ingredient.0.exact.is_empty()) {
                    return place::matches_shapeless(grid, ingredients).then(|| result.clone());
                }
                // Canvas's Pufferfish path removes the first matching
                // ingredient in recipe order for each occupied input.
                let mut used = 0u16;
                for id in grid.ids.into_iter().flatten() {
                    let index = ingredients
                        .iter()
                        .enumerate()
                        .position(|(i, entry)| used & (1 << i) == 0 && entry.test(id))?;
                    used |= 1 << index;
                }
                Some(result.clone())
            }
            Self::Transmute {
                input,
                material,
                result,
                add_material,
                ..
            } => {
                let mut source = None;
                for (id, stack) in grid.occupied() {
                    if input.test_stack(id, stack) {
                        if source.replace(stack).is_some() {
                            return None;
                        }
                    } else if !material.test_stack(id, stack) {
                        return None;
                    }
                }
                let source = source?;
                let extra = if *add_material { grid.count as u8 - 1 } else { 0 };
                let result = result.apply(source, extra).ok()?;
                if result.count == 1 && result.id == source.id && result.components() == source.components() {
                    return None;
                }
                Some(result)
            }
            Self::Repair => {
                let mut items = grid.occupied();
                let (first_id, a) = items.next()?;
                let (second_id, b) = items.next()?;
                if first_id != second_id || a.count != 1 || b.count != 1 {
                    return None;
                }
                // RepairItemRecipe creates a fresh stack, resetting repair cost.
                let mut result = Item::new(&a.id, 1).ok()?;
                result.merge_durability(a, b, registry)?;
                let curses = crate::grindstone::Curses::read(registry).ok()?;
                let mut retained = crate::nbt::Compound::new();
                for item in [a, b] {
                    let Some(crate::nbt::Tag::Compound(levels)) =
                        item.components().get(crate::enchantments::ACTIVE)
                    else {
                        continue;
                    };
                    for (name, level) in levels.iter() {
                        let key = name.to_string_lossy();
                        if curses.contains(registry, &key)
                            && matches!(level, crate::nbt::Tag::Int(n @ 1..=255) if
                                !matches!(retained.get(&key), Some(crate::nbt::Tag::Int(old)) if old >= n))
                        {
                            retained.insert(name.clone(), level.clone());
                        }
                    }
                }
                result.set_levels(crate::enchantments::ACTIVE, retained);
                Some(result)
            }
            Self::Star(star) => star.assemble(grid),
            Self::Fade {
                target,
                dye,
                result,
            } => firework_recipe::fade(grid, target, dye, result),
            Self::Rocket {
                shell,
                fuel,
                star,
                result,
            } => firework_recipe::rocket(grid, shell, fuel, star, result),
        }
    }
}

impl RecipeBook {
    /// Recipes with at least one supported result.
    pub fn len(&self) -> usize {
        self.recipes.len()
    }
    pub fn is_empty(&self) -> bool {
        self.recipes.is_empty()
    }
    /// IDs whose results require unsupported components or saved world data.
    pub fn unavailable(&self) -> &[String] {
        &self.unavailable
    }

    pub fn resolve(
        &self,
        grid: &[Option<Item>],
        registry: &RegistrySnapshot,
    ) -> io::Result<Option<Craft>> {
        self.preview(grid, registry, None)
    }

    /// A map preview retains its original ID and a transient SCALE marker.
    pub fn resolve_with_maps(
        &self,
        grid: &[Option<Item>],
        registry: &RegistrySnapshot,
        maps: &MapStore,
    ) -> io::Result<Option<Craft>> {
        self.preview(grid, registry, Some(maps))
    }

    pub(crate) fn preview(
        &self,
        grid: &[Option<Item>],
        registry: &RegistrySnapshot,
        maps: Option<&MapStore>,
    ) -> io::Result<Option<Craft>> {
        self.preview_known(grid, registry, maps, None, &mut None)
    }

    pub(crate) fn hint(&self, name: &str) -> Option<RecipeHint> {
        if let Some(active) = self.live.as_ref().and_then(|table| table.get()) {
            return active.hint(name);
        }
        self.recipes
            .iter()
            .position(|recipe| recipe.name == name)
            .map(|index| RecipeHint(self.generation, index))
    }

    pub(crate) fn recipe_name(&self, hint: RecipeHint) -> Option<String> {
        if let Some(active) = self.live.as_ref().and_then(|table| table.get()) {
            return active.recipe_name(hint);
        }
        if hint.0 != self.generation {
            return None;
        }
        self.recipes.get(hint.1).map(|recipe| recipe.name.clone())
    }

    pub(crate) fn preview_known(
        &self,
        grid: &[Option<Item>],
        registry: &RegistrySnapshot,
        maps: Option<&MapStore>,
        known: Option<&std::collections::BTreeSet<String>>,
        current: &mut Option<RecipeHint>,
    ) -> io::Result<Option<Craft>> {
        if let Some(active) = self.live.as_ref().and_then(|table| table.get()) {
            return active.preview_known(grid, registry, maps, known, current);
        }
        let input = Input::read(grid, registry)?;
        // RecipeManager.getRecipeFor first tries the supplied holder, then
        // scans in normal order. A workbench placement of decorated_pot_simple
        // or firework_rocket_simple can win over an earlier special recipe.
        let first = current
            .take()
            .filter(|hint| hint.0 == self.generation)
            .map(|hint| hint.1)
            .filter(|&i| {
                self.recipes
                    .get(i)
                    .is_some_and(|r| r.rule.counts().contains(&input.count))
            });
        let others = self.by_count[input.count]
            .iter()
            .copied()
            .filter(|i| Some(*i) != first);
        for index in first.into_iter().chain(others) {
            let recipe = &self.recipes[index];
            if let Some(result) = recipe.rule.assemble(&input, registry) {
                if matches!(recipe.rule, Rule::ExtendMap { .. }) {
                    let Some((maps, id)) = maps.zip(result.map_id()) else {
                        continue;
                    };
                    // MapExtendingRecipe tests only the saved scale, even
                    // for locked maps. Scaling creates a fresh unlocked map.
                    if maps.get(id)?.is_none_or(|data| data.scale >= 4) {
                        continue;
                    }
                }
                // CraftingMenu stores the current holder even before the
                // recipe book permits the player to take the result.
                *current = Some(RecipeHint(self.generation, index));
                // RecipeCraftingHolder.setRecipeUsed checks the winner,
                // without searching for a second matching recipe. These
                // are the NormalCraftingRecipe types, even on snapshots
                // predating recipe-book display metadata.
                if let Some(known) = known
                    && matches!(
                        recipe.rule,
                        Rule::Shaped { .. }
                            | Rule::Shapeless { .. }
                            | Rule::Transmute { .. }
                            | Rule::Dye { .. }
                            | Rule::Imbue { .. }
                    )
                    && !known.contains(&recipe.name)
                {
                    return Ok(None);
                }
                metadata(registry, &result)?;
                return Ok(Some(Craft {
                    recipe: recipe.name.clone(),
                    result,
                    remainders: input.remainders(registry, &recipe.rule)?,
                    dropped: Vec::new(),
                }));
            }
        }
        Ok(None)
    }

    /// Consume one result after the caller has checked destination capacity.
    /// Re-evaluate the current grid before changing anything. The caller owns
    /// placement of the result and spawning any overflow drops.
    pub fn take(
        &self,
        grid: &mut [Option<Item>],
        inventory: &mut Inventory,
        selected: usize,
        registry: &RegistrySnapshot,
    ) -> io::Result<Option<Craft>> {
        self.take_inner(grid, inventory, selected, registry, None)
    }

    /// Consume a complete recipe, including any server-side map processing.
    pub fn take_with_maps(
        &self,
        grid: &mut [Option<Item>],
        inventory: &mut Inventory,
        selected: usize,
        registry: &RegistrySnapshot,
        maps: &MapStore,
    ) -> io::Result<Option<Craft>> {
        self.take_inner(grid, inventory, selected, registry, Some(maps))
    }

    fn take_inner(
        &self,
        grid: &mut [Option<Item>],
        inventory: &mut Inventory,
        selected: usize,
        registry: &RegistrySnapshot,
        maps: Option<&MapStore>,
    ) -> io::Result<Option<Craft>> {
        if selected >= 9 {
            return Err(invalid("invalid crafting hotbar selection"));
        }
        let Some(mut craft) = self.preview(grid, registry, maps)? else {
            return Ok(None);
        };
        if !craft.process_map(maps)? {
            return Ok(None);
        }
        craft.consume(grid, inventory, selected, registry, |_| Ok(()))?;
        Ok(Some(craft))
    }
}

impl Craft {
    /// MapItem.onCraftedPostProcess runs on the transferred stack. Ordinary
    /// recipes and already processed outputs require no saved-data access.
    pub(crate) fn process_map(&mut self, maps: Option<&MapStore>) -> io::Result<bool> {
        match self.result.map_post_processing() {
            None => return Ok(true),
            Some(MapPostProcessing::Lock) => return Ok(false),
            Some(MapPostProcessing::Scale) => {}
        }
        let Some((maps, id)) = maps.zip(self.result.map_id()) else {
            return Ok(false);
        };
        let Some(scaled) = maps.scale(id)? else {
            return Ok(false);
        };
        self.result.set_map_post_processing(None)?;
        self.result.set_map_id(scaled)?;
        Ok(true)
    }

    pub(crate) fn consume(
        &mut self,
        grid: &mut [Option<Item>],
        inventory: &mut Inventory,
        selected: usize,
        registry: &RegistrySnapshot,
        mut changed: impl FnMut(&[Option<Item>]) -> io::Result<()>,
    ) -> io::Result<()> {
        for (i, remainder) in self.remainders.iter().enumerate() {
            if let Some(current) = &mut grid[i] {
                current.count -= 1;
                if current.count == 0 {
                    grid[i] = None;
                }
                // ResultSlot.onTake removes each ingredient before restoring
                // its remainder. Both operations can update the preview.
                changed(grid)?;
            }
            let Some(remainder) = remainder else {
                continue;
            };
            match &mut grid[i] {
                None => grid[i] = Some(remainder.clone()),
                Some(current) if same(current, remainder) => current.count += remainder.count,
                _ => {
                    let limit = remainder
                        .metadata(registry)
                        .expect("validated crafting remainder")
                        .max_stack_size;
                    if let Some(drop) =
                        return_to_inventory(inventory, selected, remainder.clone(), limit)
                    {
                        self.dropped.push(drop);
                    }
                    continue;
                }
            }
            changed(grid)?;
        }
        Ok(())
    }
}

fn same(a: &Item, b: &Item) -> bool {
    a.id == b.id && a.components() == b.components()
}

fn return_to_inventory(
    inventory: &mut Inventory,
    selected: usize,
    mut item: Item,
    limit: u8,
) -> Option<Item> {
    for index in [selected, 40].into_iter().chain(0..36) {
        if let Some(existing) = &mut inventory[index]
            && same(existing, &item)
        {
            let moved = limit.saturating_sub(existing.count).min(item.count);
            existing.count += moved;
            item.count -= moved;
            if item.count == 0 {
                return None;
            }
        }
    }
    if let Some(slot) = inventory[..36].iter_mut().find(|slot| slot.is_none()) {
        *slot = Some(item);
        None
    } else {
        Some(item)
    }
}

#[test]
fn grid_repair_keeps_the_highest_level_of_an_active_curse() -> io::Result<()> {
    let registry = crate::grindstone::repair_test_registry(0, 21)?;
    let mut first = Item::new("diamond_sword", 1)?;
    first.set_damage(80)?;
    first.set_enchantment("sharpness", 2, &registry)?;
    first.set_enchantment("binding_curse", 1, &registry)?;
    first.set_repair_cost(15)?;
    let mut second = first.clone();
    second.set_enchantment("sharpness", 4, &registry)?;
    for (a, b) in [(first.clone(), second.clone()), (second, first)] {
        let inputs = [Some(a), Some(b), None, None];
        let input = Input::read(&inputs, &registry)?;
        let result = Rule::Repair.assemble(&input, &registry).unwrap();
        assert_eq!(result.enchantment("sharpness"), 4);
        assert_eq!(result.enchantment("binding_curse"), 0);
        assert_eq!(result.damage(), 55);
        assert_eq!(result.repair_cost(), 0);
    }
    Ok(())
}
