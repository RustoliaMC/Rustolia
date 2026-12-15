//! VillagerFood, SimpleContainer, and the pinned villager item tags.
//! The eight slots and FoodLevel use InventoryCarrier's existing save path.
use super::{Item, Villager};

const FARMER: &str = "minecraft:farmer";
const WHEAT: &str = "minecraft:wheat";
const BREAD: &str = "minecraft:bread";

fn nutrition(item: &Item) -> i32 {
    match item.id.as_str() {
        BREAD => 4,
        "minecraft:carrot" | "minecraft:potato" | "minecraft:beetroot" => 1,
        _ => 0,
    }
}

fn requested(name: &str) -> bool {
    matches!(
        name,
        WHEAT | "minecraft:beetroot_seeds" | "minecraft:wheat_seeds" | "minecraft:bone_meal"
    )
}

impl Villager {
    pub(crate) fn crop(item: &Item) -> Option<&'static str> {
        Some(match item.id.as_str() {
            "minecraft:wheat_seeds" => "minecraft:wheat",
            "minecraft:beetroot_seeds" => "minecraft:beetroots",
            "minecraft:potato" => "minecraft:potatoes",
            "minecraft:carrot" => "minecraft:carrots",
            "minecraft:torchflower_seeds" => "minecraft:torchflower_crop",
            "minecraft:pitcher_pod" => "minecraft:pitcher_crop",
            _ => return None,
        })
    }

    fn points(&self) -> i32 {
        self.inventory
            .iter()
            .flatten()
            .map(|i| nutrition(i) * i32::from(i.count))
            .sum()
    }

    pub(crate) fn food_count(&self) -> i32 {
        self.food + self.points()
    }

    pub(crate) fn consume_food(&mut self) {
        for slot in &mut self.inventory {
            if self.food >= 12 {
                break;
            }
            let Some(item) = slot else { continue };
            let n = nutrition(item);
            if n > 0 {
                let remove = ((12 - self.food + n - 1) / n).min(i32::from(item.count));
                self.food += remove * n;
                item.count -= remove as u8;
                if item.count == 0 {
                    *slot = None;
                }
            }
        }
        self.food -= 12;
    }

    /// InventoryCarrier stores a compact list without slot indexes.
    /// SimpleContainer.fromItemList calls addItem on each saved stack.
    /// Preserve unrelated items in their own slots without inferring limits.
    pub(crate) fn restore_item(&mut self, stack: Item) -> bool {
        if Self::crop(&stack).is_some() || nutrition(&stack) > 0 || requested(&stack.id) {
            stack.stack_size(64).is_some_and(|max| stack.count <= max)
                && Self::add_food(&mut self.inventory, stack).is_none()
        } else if let Some(free) = self.inventory.iter_mut().find(|s| s.is_none()) {
            *free = Some(stack);
            true
        } else {
            false
        }
    }

    pub(crate) fn wants_item(&self, item: &Item) -> bool {
        (Self::crop(item).is_some()
            || nutrition(item) > 0
            || item.id == WHEAT
            || self.profession == FARMER && requested(&item.id))
            && self.inventory.iter().any(|slot| {
                slot.as_ref().is_none_or(|s| {
                    s.id == item.id
                        && s.components() == item.components()
                        && s.stack_size(64).is_some_and(|max| s.count < max)
                })
            })
    }

    /// The supported crops and foods have a prototype count limit of 64.
    /// Fill partial stacks before the first empty slot, in inventory order.
    pub(crate) fn add_food(inventory: &mut [Option<Item>], mut stack: Item) -> Option<Item> {
        let Some(maximum) = stack.stack_size(64) else {
            return Some(stack);
        };
        if stack.count > maximum {
            return Some(stack);
        }
        for held in inventory.iter_mut().flatten() {
            if held.id == stack.id && held.components() == stack.components() {
                let n = stack.count.min(maximum.saturating_sub(held.count));
                held.count += n;
                stack.count -= n;
                if stack.count == 0 {
                    return None;
                }
            }
        }
        if let Some(free) = inventory.iter_mut().find(|s| s.is_none()) {
            *free = Some(stack);
            None
        } else {
            Some(stack)
        }
    }

    fn count(&self, name: &str) -> i32 {
        self.inventory
            .iter()
            .flatten()
            .filter(|i| i.id == name)
            .map(|i| i32::from(i.count))
            .sum()
    }

    pub(crate) fn bake_bread(&mut self) -> std::io::Result<Option<Item>> {
        if self.count(BREAD) > 36 {
            return Ok(None);
        }
        let amount = (self.count(WHEAT) / 3).min(3) as u8;
        if amount == 0 {
            return Ok(None);
        }
        let bread = Item::new(BREAD, amount)?;
        let mut needed = 3 * amount;
        // SimpleContainer.removeItemType starts at the last slot.
        for slot in self.inventory.iter_mut().rev() {
            if let Some(item) = slot
                && item.id == WHEAT
            {
                let n = needed.min(item.count);
                item.count -= n;
                needed -= n;
                if item.count == 0 {
                    *slot = None;
                }
                if needed == 0 {
                    break;
                }
            }
        }
        Ok(Self::add_food(&mut self.inventory, bread))
    }

    pub(crate) fn can_share(&self) -> bool {
        self.inventory
            .iter()
            .flatten()
            .any(|i| i.count > 24 && (nutrition(i) > 0 || requested(&i.id)))
    }

    pub(crate) fn share_food(&mut self, other: &Self) -> Vec<Item> {
        let farmer = self.profession == FARMER;
        let mut offers = Vec::new();
        if self.points() >= 24 && (farmer || other.points() < 12) {
            self.split_offer(&mut offers, |i| nutrition(i) > 0);
        }
        if farmer && self.count(WHEAT) > 32 {
            self.split_offer(&mut offers, |i| i.id == WHEAT);
        }
        if !farmer && other.profession == FARMER {
            self.split_offer(&mut offers, |i| requested(&i.id));
        }
        offers
    }

    fn split_offer(&mut self, offers: &mut Vec<Item>, filter: impl Fn(&Item) -> bool) {
        if let Some(item) = self
            .inventory
            .iter_mut()
            .flatten()
            .find(|i| i.count > 24 && filter(i))
        {
            let mut offered = item.clone();
            offered.count = if item.count > 32 {
                item.count / 2
            } else {
                item.count - 24
            };
            item.count -= offered.count;
            offers.push(offered);
        }
    }
}
