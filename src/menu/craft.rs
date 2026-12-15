//! Slot 0 is a preview, never inventory. Revalidate the grid before paying
//! out any result and consume a full set of inputs even for a right click.
use super::*;
use crate::crafting::RecipeBook;

impl Menu {
    /// Apply a validated recipe-book request to the caller's staged menu.
    /// InventoryMenu publishes a preview on every grid write. CraftingMenu
    /// suppresses those callbacks until finishPlacingRecipe.
    pub fn place_recipe(
        &mut self,
        inventory: &mut Inventory,
        recipe: &str,
        use_max: bool,
        book: &RecipeBook,
        registry: &RegistrySnapshot,
    ) -> io::Result<(Vec<Vec<u8>>, bool)> {
        if !self.is_crafting() || book.displays_for(recipe).is_empty() {
            return Err(invalid("invalid crafting menu or recipe display"));
        }
        self.validate(inventory, registry)?;
        let mut previews = Vec::new();
        let mut ghost = false;
        let personal = self.id == 0;
        let hint = book
            .hint(recipe)
            .ok_or_else(|| invalid("unknown crafting recipe"))?;
        let filled = book.arrange(
            hint,
            use_max,
            self.crafting(),
            inventory,
            self.selected,
            registry,
        )?;
        if let Some(filled) = filled {
            ghost = filled.iter().all(Option::is_none);
            for slot in 1..self.top.len() {
                self.top[slot] = None;
                if personal {
                    self.preview(book, registry)?;
                    previews.push(self.slot_sync(0, inventory, registry)?);
                }
            }
            for (i, item) in filled.into_iter().enumerate() {
                if item.is_some() {
                    self.top[i + 1] = item;
                    if personal {
                        self.preview(book, registry)?;
                        previews.push(self.slot_sync(0, inventory, registry)?);
                    }
                }
            }
        }
        if !personal {
            // Only CraftingMenu.finishPlacingRecipe passes the requested
            // holder. InventoryMenu runs ordinary grid callbacks instead.
            self.recipe_hint = Some(hint);
            self.preview(book, registry)?;
            previews.push(self.slot_sync(0, inventory, registry)?);
        }
        Ok((previews, ghost))
    }

    /// Inventory.clearOrCountMatchingItems visits the player's own 2x2
    /// inputs and the current carried stack. A station's inputs and every
    /// result slot are excluded. Run only on a staged menu.
    pub(crate) fn clear_transient(
        &mut self,
        mut clear: impl FnMut(&mut Option<Item>) -> bool,
        inventory: &Inventory,
        recipes: Option<&RecipeBook>,
        registry: &RegistrySnapshot,
    ) -> io::Result<Vec<Vec<u8>>> {
        let mut previews = Vec::new();
        if self.id == 0 {
            for i in 1..self.top.len() {
                if !clear(&mut self.top[i]) {
                    continue;
                }
                if let Some(book) = recipes {
                    self.preview(book, registry)?;
                } else {
                    self.top[0] = None;
                    self.recipe_hint = None;
                    self.scaled_map = None;
                }
                // ContainerHelper calls setItem only for an emptied stack.
                // TransientCraftingContainer then sends the intermediate
                // preview before the subsequent broadcastChanges.
                if self.top[i].is_none() {
                    previews.push(self.slot_sync(0, inventory, registry)?);
                }
            }
        }
        if clear(&mut self.cursor) {
            self.drag = None;
        }
        Ok(previews)
    }

    /// Player.getSlot(499) addresses the cursor of the active menu.
    /// The personal 2x2 grid starts at 500, and each setItem forces
    /// an immediate result-slot sync before the final inventory pass.
    pub(crate) fn replace_transient(
        &mut self,
        slot: u16,
        item: Option<Item>,
        inventory: &Inventory,
        recipes: Option<&RecipeBook>,
        registry: &RegistrySnapshot,
    ) -> io::Result<Option<Vec<u8>>> {
        if slot == 499 {
            self.cursor = item;
            self.drag = None;
            return Ok(None);
        }
        if self.id != 0 || !(500..=503).contains(&slot) {
            return Err(invalid("invalid crafting input"));
        }
        self.top[usize::from(slot - 499)] = item;
        if let Some(book) = recipes {
            self.preview(book, registry)?;
        } else {
            self.top[0] = None;
            self.recipe_hint = None;
            self.scaled_map = None;
        }
        self.slot_sync(0, inventory, registry).map(Some)
    }

    pub fn workbench(id: u8) -> io::Result<Self> {
        if id == 0 {
            return Err(invalid("crafting table needs a positive container ID"));
        }
        Ok(Self {
            id,
            top: vec![None; 10],
            ..Self::inventory()
        })
    }

    pub(super) fn is_crafting(&self) -> bool {
        self.rows == 0
            && !self.is_hopper()
            && self.horse.is_none()
            && !self.is_lectern()
            && !self.is_brewing()
            && !self.is_furnace()
            && !self.is_enchanting()
            && !self.is_beacon()
            && !self.is_crafter()
            && !self.is_combiner()
    }

    pub fn is_workbench(&self) -> bool {
        self.id != 0 && self.is_crafting()
    }

    pub fn set_maps(&mut self, maps: std::sync::Arc<crate::maps::MapStore>) {
        if self
            .maps
            .as_ref()
            .is_none_or(|old| !std::sync::Arc::ptr_eq(old, &maps))
        {
            self.maps = Some(maps);
            self.scaled_map = None;
        }
    }

    /// Each personal or workbench menu belongs to one player. Recipe
    /// discoveries only add keys during its lifetime, so compare lengths
    /// before cloning a changed set. Opaque book data grants no recipes.
    pub(crate) fn crafting_limit(
        &mut self,
        limited: bool,
        known: Option<&std::collections::BTreeSet<String>>,
        book: &RecipeBook,
        registry: &RegistrySnapshot,
    ) -> io::Result<bool> {
        if !self.is_crafting()
            || self.known_recipes.as_ref().map(|keys| keys.len())
                == limited.then(|| known.map_or(0, |keys| keys.len()))
        {
            return Ok(false);
        }
        self.known_recipes =
            limited.then(|| std::sync::Arc::new(known.cloned().unwrap_or_default()));
        // A previously allocated map belongs to a special recipe. It
        // remains valid after a rule change or unrelated discovery.
        if self.scaled_map.is_some() || self.crafting().iter().all(Option::is_none) {
            return Ok(false);
        }
        let old = self.top[0].clone();
        self.preview(book, registry)?;
        Ok(old != self.top[0])
    }

    /// Recompute the result without consuming a grid or allocating a map.
    pub(super) fn preview(
        &mut self,
        recipes: &RecipeBook,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        self.top[0] = recipes
            .preview_known(
                &self.top[1..],
                registry,
                self.maps.as_deref(),
                self.known_recipes.as_deref(),
                &mut self.recipe_hint,
            )?
            .map(|c| c.result);
        self.scaled_map = None;
        Ok(())
    }

    /// TransientCraftingContainer notifies the menu from setItem and
    /// removeItem, even if the output did not change. A count-only shift
    /// merge calls setChanged instead, which is empty for this container.
    pub(super) fn input_updates(
        &mut self,
        old: &Menu,
        click: &Click,
        book: &RecipeBook,
        registry: &RegistrySnapshot,
        changes: &mut Changes,
    ) -> io::Result<()> {
        let mut slots: Vec<_> = (1..self.top.len())
            .filter(|&i| self.top[i] != old.top[i])
            .collect();
        if slots.is_empty() {
            // Number keys can write the very same item back to the grid.
            if click.input == ContainerInput::Swap
                && matches!(click.button, 0..=8 | 40)
                && old.drag.is_none()
                && (1..self.top.len()).contains(&(click.slot as usize))
                && self.top[click.slot as usize].is_some()
            {
                self.preview(book, registry)?;
                changes.crafting_previews.push(self.top[0].clone());
            }
            return Ok(());
        }
        if click.input == ContainerInput::PickupAll {
            // Partial stacks first, then full stacks in the same direction.
            slots.sort_by_key(|&i| {
                let full = old.top[i].as_ref().is_some_and(|item| {
                    metadata(registry, item).is_ok_and(|meta| item.count == meta.max_stack_size)
                });
                (
                    full,
                    if click.button == 0 {
                        i
                    } else {
                        self.top.len() - i
                    },
                )
            });
        } else if click.input == ContainerInput::QuickCraft {
            // CraftBukkit applies the drag through Int2ObjectOpenHashMap.
            // Grid slots 1..9 have distinct buckets in the initial table.
            slots.sort_by_key(|&i| {
                let mix = (i as u32).wrapping_mul(0x9e37_79b9);
                std::cmp::Reverse((mix ^ (mix >> 16)) & 31)
            });
        }
        let mut grid = old.crafting().to_vec();
        for i in slots {
            grid[i - 1].clone_from(&self.top[i]);
            if click.input == ContainerInput::QuickMove
                && self.top[i].is_some()
                && old.top[i].is_some()
            {
                continue;
            }
            self.top[0] = book
                .preview_known(
                    &grid,
                    registry,
                    self.maps.as_deref(),
                    self.known_recipes.as_deref(),
                    &mut self.recipe_hint,
                )?
                .map(|c| c.result);
            self.scaled_map = None;
            changes.crafting_previews.push(self.top[0].clone());
            // Slot.tryRemove also calls setByPlayer(EMPTY) on depletion.
            if self.top[i].is_none()
                && matches!(
                    click.input,
                    ContainerInput::Pickup | ContainerInput::PickupAll | ContainerInput::Throw
                )
            {
                changes.crafting_previews.push(self.top[0].clone());
            }
        }
        Ok(())
    }

    pub(super) fn take_result(
        &mut self,
        inventory: &mut Inventory,
        click: &Click,
        book: &RecipeBook,
        registry: &RegistrySnapshot,
        changes: &mut Changes,
    ) -> io::Result<()> {
        if self.drag.take().is_some() {
            return Ok(());
        }
        let Some(first) = self.top[0].clone() else {
            return Ok(());
        };
        let max = metadata(registry, &first)?.max_stack_size;
        let button = click.button;
        while let Some(preview) = self.top[0].as_ref() {
            if preview.id != first.id {
                break;
            }
            // Validate the destination before allocating an ID. The Java
            // quick-move path checks capacity only after onCraftedBy.
            let repeat = match click.input {
                ContainerInput::Pickup
                    if matches!(button, 0 | 1)
                        && self.cursor.as_ref().is_none_or(|held| {
                            held.id == preview.id
                                && held.components() == preview.components()
                                && preview.count <= max.saturating_sub(held.count)
                        }) =>
                {
                    false
                }
                ContainerInput::QuickMove if matches!(button, 0 | 1) => true,
                ContainerInput::Swap
                    if matches!(button, 0..=8 | 40) && inventory[button as usize].is_none() =>
                {
                    false
                }
                ContainerInput::Throw if matches!(button, 0 | 1) && self.cursor.is_none() => {
                    button == 1
                }
                ContainerInput::Clone if self.cursor.is_none() => false,
                _ => break,
            };
            let maps = self.maps.as_deref();
            let known = self.known_recipes.as_deref();
            let mut hint = self.recipe_hint;
            let Some(mut taken) =
                book.preview_known(self.crafting(), registry, maps, known, &mut hint)?
            else {
                break;
            };
            if let Some((source, id)) = self.scaled_map {
                if taken.result.map_id() != Some(source)
                    || taken.result.map_post_processing()
                        != Some(crate::player_data::MapPostProcessing::Scale)
                {
                    break;
                }
                taken.result.set_map_post_processing(None)?;
                taken.result.set_map_id(id)?;
            }
            if taken.result != *preview || !taken.process_map(maps)? {
                break;
            }
            let output = &taken.result;
            let mut next = inventory.clone();
            let mut cursor = self.cursor.clone();
            let mut overflow = Vec::new();
            match click.input {
                ContainerInput::Pickup => {
                    if let Some(held) = &mut cursor {
                        held.count += output.count;
                    } else {
                        cursor = Some(output.clone());
                    }
                }
                ContainerInput::QuickMove => {
                    let mut remaining = Some(output.clone());
                    let first_slot = if self.is_workbench() { 10 } else { 9 };
                    for empty in [false, true] {
                        for i in (first_slot..first_slot + 36).rev() {
                            let to = &mut next[self.player_index(i).unwrap()];
                            if to.is_none() == empty {
                                action::insert(&mut remaining, to, max, max);
                            }
                            if remaining.is_none() {
                                break;
                            }
                        }
                    }
                    if remaining
                        .as_ref()
                        .is_some_and(|item| item.count == output.count)
                    {
                        if output != preview {
                            self.scaled_map = preview.map_id().zip(output.map_id());
                            self.top[0] = Some(taken.result);
                        }
                        break;
                    }
                    // Like CraftingMenu.quickMoveStack, drop an output remainder
                    // only if part of this craft reached the player's inventory.
                    overflow.extend(remaining);
                }
                ContainerInput::Swap => {
                    next[button as usize] = Some(output.clone());
                }
                ContainerInput::Throw => overflow.push(output.clone()),
                ContainerInput::Clone => {
                    // ResultSlot.safeClone processes a separate creative
                    // stack, leaving both preview and ingredients alone.
                    taken.result.count = max;
                    self.cursor = Some(taken.result);
                    break;
                }
                _ => unreachable!(),
            }
            let mut grid = self.crafting().to_vec();
            let before = changes.crafting_previews.len();
            taken.consume(&mut grid, &mut next, self.selected, registry, |current| {
                let preview = book
                    .preview_known(current, registry, maps, known, &mut hint)?
                    .map(|c| c.result);
                changes.crafting_previews.push(preview);
                Ok(())
            })?;
            if grid == self.crafting() {
                changes.crafting_previews.truncate(before);
                break;
            }
            *changes
                .crafted_items
                .entry(taken.result.id.clone())
                .or_default() += i32::from(taken.result.count);
            if changes
                .crafted
                .last()
                .is_none_or(|(_, name)| name != &taken.recipe)
            {
                changes.crafted.push((before, taken.recipe));
            }
            self.top[1..].clone_from_slice(&grid);
            self.recipe_hint = hint;
            self.cursor = cursor;
            *inventory = next;
            changes.dropped.extend(taken.dropped);
            changes.dropped.extend(overflow);
            self.top[0].clone_from(changes.crafting_previews.last().expect("paid ingredients"));
            self.scaled_map = None;
            if !repeat {
                break;
            }
        }
        Ok(())
    }
}

#[test]
#[ignore = "requires vanilla crafting and registry snapshots"]
fn shift_crafting_refreshes_slot_zero_for_removals_and_replacements() -> io::Result<()> {
    let registry = &RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let book = RecipeBook::load(crate::crafting::VANILLA_RECIPES, registry)?;
    let mut inventory: Inventory = std::array::from_fn(|_| None);
    let mut menu = Menu::inventory();
    inventory[0] = Some(Item::new("honey_bottle", 3)?);
    let place = Click::new(0, 0, 1, 0, ContainerInput::Swap);
    let preview = menu.click_with_recipes(&mut inventory, &place, false, registry, Some(&book))?;
    let sugar = Some(Item::new("sugar", 3)?);
    assert_eq!(
        preview.crafting_previews.as_slice(),
        std::slice::from_ref(&sugar)
    );
    assert_eq!(preview.corrections, [1, 36]);
    let take = Click::new(0, 0, 0, 0, ContainerInput::QuickMove);
    let result = menu.click_with_recipes(&mut inventory, &take, false, registry, Some(&book))?;
    assert!(result.craft_event && result.corrections.is_empty());
    assert_eq!(result.crafting_previews, [sugar.clone(), sugar, None, None]);
    assert_eq!(menu.top[1], Some(Item::new("glass_bottle", 1)?));
    assert_eq!(inventory[0], Some(Item::new("glass_bottle", 2)?));
    assert_eq!(inventory[8], Some(Item::new("sugar", 9)?));
    assert!(result.dropped.is_empty());
    Ok(())
}

#[test]
#[ignore = "requires vanilla crafting and registry snapshots"]
fn map_extension_reuses_failed_quick_move_but_scales_each_paid_result() -> io::Result<()> {
    use crate::maps::MapStore;
    use crate::player_data::MapPostProcessing;
    use std::sync::Arc;

    let dir = tempfile::tempdir()?;
    std::fs::write(
        dir.path().join("rustolia.flat"),
        b"Rustolia disposable flat world v1\n",
    )?;
    let maps = Arc::new(MapStore::open(dir.path())?);
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let book = RecipeBook::load(crate::crafting::VANILLA_RECIPES, &registry)?;
    let mut map = Item::new("filled_map", 2)?;
    map.set_map_id(maps.create(0, 0)?)?;
    let mut menu = Menu::workbench(1)?;
    menu.set_maps(maps.clone());
    menu.top[1..].fill(Some(Item::new("paper", 2)?));
    menu.top[5] = Some(map);
    let grid = menu.crafting().to_vec();
    assert!(book.resolve(&grid, &registry)?.is_none());
    for _ in 0..2 {
        menu.preview(&book, &registry)?;
        assert_eq!(
            menu.top[0].as_ref().unwrap().map_post_processing(),
            Some(MapPostProcessing::Scale)
        );
    }
    let mut inventory: Inventory = std::array::from_fn(|_| None);
    inventory[..36].fill(Some(Item::new("stone", 64)?));
    let click = |menu: &mut Menu, inv: &mut Inventory, input, button| {
        let click = Click::new(menu.id(), 0, 0, button, input);
        menu.click_with_recipes(
            inv,
            &click,
            input == ContainerInput::Clone,
            &registry,
            Some(&book),
        )
    };
    click(&mut menu, &mut inventory, ContainerInput::Swap, 1)?;
    assert!(maps.loaded(1).is_none());
    let mut creative = menu.clone();
    click(&mut creative, &mut inventory, ContainerInput::Clone, 2)?;
    let clone = creative.cursor().unwrap();
    assert_eq!(
        (clone.count, clone.map_id(), clone.map_post_processing()),
        (64, Some(1), None)
    );
    assert_eq!(creative.top, menu.top);
    for _ in 0..2 {
        click(&mut menu, &mut inventory, ContainerInput::QuickMove, 0)?;
        assert_eq!(menu.crafting(), grid);
        let waiting = menu.top[0].as_ref().unwrap();
        assert_eq!(
            (waiting.map_id(), waiting.map_post_processing()),
            (Some(2), None)
        );
        assert!(maps.loaded(3).is_none());
    }
    inventory[7..=8].fill(None);
    click(&mut menu, &mut inventory, ContainerInput::QuickMove, 0)?;
    assert!(menu.top.iter().all(Option::is_none));
    for (slot, id) in [(8, 2), (7, 3)] {
        let stack = inventory[slot].as_ref().unwrap();
        assert_eq!(
            (stack.map_id(), stack.map_post_processing()),
            (Some(id), None)
        );
        assert_eq!(maps.loaded(id).unwrap().scale, 1);
    }
    assert!(maps.loaded(4).is_none());
    Ok(())
}
