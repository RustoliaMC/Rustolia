//! Placement for learned crafting recipes. A successful placement only
//! moves items; the result still has to pass the ordinary take path.
use super::*;
use crate::nbt::Tag;

struct Stock {
    id: u32,
    count: usize,
    max: u8,
    exact: Option<Item>,
    // A bit for each compatible nonempty ingredient in placement order.
    accepts: u16,
}

// Inventory.isUsableForCrafting applies to material choices. Exact
// choices may deliberately require otherwise excluded component patches.
fn usable(item: &Item) -> bool {
    item.damage() == 0
        && item.components().get("minecraft:custom_name").is_none()
        && !matches!(item.components().get(crate::enchantments::ACTIVE), Some(Tag::Compound(levels)) if !levels.is_empty())
}

fn stock(
    grid: &[Option<Item>],
    inventory: &Inventory,
    registry: &RegistrySnapshot,
    exact: bool,
    accepted: impl Fn(&Item, u32) -> u16,
) -> io::Result<Vec<Stock>> {
    let mut types = Vec::<Stock>::new();
    // StackedItemContents combines main inventory and grid only. Keep
    // inventory order as a deterministic tie-break for interchangeable items.
    for item in inventory[..36]
        .iter()
        .chain(grid)
        .flatten()
        .filter(|item| exact || usable(item))
    {
        let (id, meta) = metadata(registry, item)?;
        let accepts = accepted(item, id);
        if accepts == 0 {
            continue;
        }
        if let Some(entry) = types.iter_mut().find(|entry| {
            entry.id == id && entry.accepts == accepts
                && entry.exact.as_ref().is_none_or(|key| same(key, item))
        }) {
            entry.count += usize::from(item.count);
        } else {
            types.push(Stock {
                id,
                count: usize::from(item.count),
                max: meta.max_stack_size,
                exact: exact.then(|| item.clone()),
                accepts,
            });
        }
    }
    Ok(types)
}

// StackedContents.RecipePicker uses an augmenting path. An item already
// assigned to a flexible ingredient can move aside for a stricter match.
fn assign(types: &[Stock], item: usize, slots: &mut [Option<usize>], seen: &mut u16) -> bool {
    for i in 0..slots.len() {
        let bit = 1 << i;
        if types[item].accepts & bit == 0 || *seen & bit != 0 || slots[i] == Some(item) {
            continue;
        }
        *seen |= bit;
        if slots[i].is_none_or(|old| assign(types, old, slots, seen)) {
            slots[i] = Some(item);
            return true;
        }
    }
    false
}

fn pick(types: &[Stock], size: usize, amount: usize) -> Option<Vec<usize>> {
    let mut slots = [None; 9];
    for (i, item) in types.iter().enumerate() {
        for _ in 0..item.count / amount {
            if !assign(types, i, &mut slots[..size], &mut 0) {
                break;
            }
        }
    }
    slots[..size].iter().copied().collect()
}

pub(super) fn matches_shapeless(input: &Input<'_>, ingredients: &[Ingredient]) -> bool {
    let types = input.occupied().map(|(id, stack)| {
        let mut accepts = 0;
        for (index, ingredient) in ingredients.iter().enumerate() {
            if ingredient.test_stack(id, stack) {
                accepts |= 1 << index;
            }
        }
        Stock { id, count: 1, max: 1, exact: None, accepts }
    }).collect::<Vec<_>>();
    pick(&types, ingredients.len(), 1).is_some()
}

impl Rule {
    fn cells(&self, width: usize) -> Option<Vec<(usize, &Ingredient)>> {
        let ingredients = match self {
            Self::Shaped { pattern, .. } => {
                if pattern.width > width || pattern.height > width {
                    return None;
                }
                // PlaceRecipeHelper centers dimensions strictly smaller than
                // half of the available space, e.g. sticks in a 3x3 grid.
                let left = usize::from(2 * pattern.width < width);
                let top = usize::from(2 * pattern.height < width);
                return Some(
                    pattern
                        .slots
                        .iter()
                        .enumerate()
                        .filter_map(|(i, ingredient)| {
                            let slot = (top + i / pattern.width) * width + left + i % pattern.width;
                            Some((slot, ingredient.as_ref()?))
                        })
                        .collect(),
                );
            }
            Self::Shapeless { ingredients, .. } => ingredients.iter().collect(),
            Self::Dye { target, dye, .. } => vec![target, dye],
            Self::Imbue {
                source, material, ..
            } => {
                let mut ingredients = vec![material; 9];
                ingredients[4] = source;
                ingredients
            }
            Self::Transmute {
                input,
                material,
                max,
                ..
            } => {
                let mut ingredients = vec![material; max + 1];
                ingredients[0] = input;
                ingredients
            }
            _ => return None,
        };
        (ingredients.len() <= width * width).then(|| ingredients.into_iter().enumerate().collect())
    }
}

fn extract(inventory: &mut Inventory, id: &str, amount: u8, exact: Option<&Item>) -> Option<Item> {
    let mut moved: Option<Item> = None;
    for slot in &mut inventory[..36] {
        let Some(item) = slot else {
            continue;
        };
        if item.id != id || !exact.map_or_else(|| usable(item), |key| same(key, item))
            || moved.as_ref().is_some_and(|first| !same(first, item))
        {
            continue;
        }
        let target = moved.get_or_insert_with(|| {
            let mut stack = item.clone();
            stack.count = 0;
            stack
        });
        let take = item.count.min(amount - target.count);
        target.count += take;
        item.count -= take;
        if item.count == 0 {
            *slot = None;
        }
        if target.count == amount {
            return moved;
        }
    }
    None
}

/// AbstractFurnaceMenu.handlePlacement treats this as a one-slot grid.
/// Paper counts input and result, excluding fuel. Returning slot 2 here
/// does not call FurnaceResultSlot.onTake or claim the XP ledger.
pub(crate) fn arrange_cooking(
    slots: &mut [Option<Item>],
    inventory: &mut Inventory,
    selected: usize,
    use_max: bool,
    registry: &RegistrySnapshot,
    stack_sensitive: bool,
    accepts: impl Fn(&Item) -> bool,
) -> io::Result<bool> {
    let grid = [slots[0].clone(), slots[2].clone()];
    let types = stock(&grid, inventory, registry, stack_sensitive, |item, _| {
        u16::from(accepts(item))
    })?;
    let biggest = types.iter().map(|item| item.count).max().unwrap_or(0);
    let matching = slots[0].as_ref().filter(|item| accepts(item));
    if biggest > 0
        && let Some(current) = matching
    {
        let limit = usize::from(metadata(registry, current)?.1.max_stack_size);
        if usize::from(current.count) >= biggest.min(limit) {
            return Ok(false);
        }
    }
    let mut next = inventory.clone();
    for item in grid.into_iter().flatten() {
        let limit = metadata(registry, &item)?.1.max_stack_size;
        if return_to_inventory(&mut next, selected, item, limit).is_some() {
            return Ok(false);
        }
    }
    let replacement = if biggest == 0 {
        None
    } else {
        let amount = if use_max {
            biggest
        } else {
            matching.map_or(1, |s| usize::from(s.count) + 1)
        };
        let kind = types
            .iter()
            .find(|item| item.count >= amount)
            .expect("available cooking input");
        let id = registry.name(ITEMS, kind.id).expect("validated stock");
        let Some(stack) = extract(
            &mut next, id, amount.min(usize::from(kind.max)) as u8, kind.exact.as_ref(),
        ).filter(|stack| !stack_sensitive || accepts(stack)) else {
            return Ok(false);
        };
        Some(stack)
    };
    slots[0] = replacement;
    slots[2] = None;
    *inventory = next;
    Ok(biggest == 0)
}

impl RecipeBook {
    /// None leaves the grid intact. An empty returned grid requests a ghost.
    pub(crate) fn arrange(
        &self,
        hint: RecipeHint,
        use_max: bool,
        grid: &[Option<Item>],
        inventory: &mut Inventory,
        selected: usize,
        registry: &RegistrySnapshot,
    ) -> io::Result<Option<Vec<Option<Item>>>> {
        if let Some(active) = self.live.as_ref().and_then(|table| table.get()) {
            return active.arrange(hint, use_max, grid, inventory, selected, registry);
        }
        if hint.0 != self.generation {
            return Ok(None);
        }
        let Some(recipe) = self.recipes.get(hint.1) else {
            return Ok(None);
        };
        let input = Input::read(grid, registry)?;
        let Some(cells) = recipe.rule.cells(input.side) else {
            return Ok(None);
        };
        let exact = cells.iter().any(|(_, ingredient)| !ingredient.0.exact.is_empty());
        let types = stock(grid, inventory, registry, exact, |stack, id| {
            let mut accepts = 0;
            for (i, (_, ingredient)) in cells.iter().enumerate() {
                if (usable(stack) || !ingredient.0.exact.is_empty()) && ingredient.test_stack(id, stack) {
                    accepts |= 1 << i;
                }
            }
            accepts
        })?;
        let choices = |amount| pick(&types, cells.len(), amount);
        let mut biggest = 0;
        let mut end = types.iter().map(|item| item.count).sum::<usize>() / cells.len() + 1;
        while biggest + 1 < end {
            let mid = (biggest + end) / 2;
            if choices(mid).is_some() {
                biggest = mid;
            } else {
                end = mid;
            }
        }

        // Preflight the real returns, including a possible offhand merge.
        // Never discard a component variant or force drops on a full pack.
        let mut next = inventory.clone();
        let mut smallest = biggest;
        let matches = biggest > 0
            && recipe.rule.counts().contains(&input.count)
            && recipe.rule.assemble(&input, registry).is_some();
        for stack in grid.iter().flatten() {
            let max = metadata(registry, stack)?.1.max_stack_size;
            if matches && usize::from(stack.count) >= biggest.min(usize::from(max)) {
                return Ok(None);
            }
            smallest = smallest.min(usize::from(stack.count));
            if return_to_inventory(&mut next, selected, stack.clone(), max).is_some() {
                return Ok(None);
            }
        }

        let mut filled = vec![None; grid.len()];
        if biggest > 0 {
            let amount = if use_max {
                biggest
            } else if matches {
                smallest + 1
            } else {
                1
            };
            let Some(mut picked) = choices(amount) else {
                return Ok(None);
            };
            let limit = picked
                .iter()
                .fold(amount, |limit, &n| limit.min(usize::from(types[n].max)));
            if amount != limit {
                let Some(reduced) = choices(limit) else {
                    return Ok(None);
                };
                picked = reduced;
            }
            for ((slot, ingredient), index) in cells.into_iter().zip(picked) {
                let id = registry
                    .name(ITEMS, types[index].id)
                    .expect("validated stock");
                let Some(item) = extract(&mut next, id, limit as u8, types[index].exact.as_ref()) else {
                    // Different component patches cannot share one grid stack.
                    return Ok(None);
                };
                if ingredient.0.constraint.as_ref().is_some_and(StackChoice::is_predicate)
                    && !ingredient.test_stack(types[index].id, &item)
                {
                    return Ok(None);
                }
                filled[slot] = Some(item);
            }
        }
        *inventory = next;
        Ok(Some(filled))
    }
}
