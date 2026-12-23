//! HopperBlockEntity container transfers with per-dimension Spigot and
//! Paper settings. The standalone path uses their shipped defaults.
//! Callers stage all affected inventories together and publish on success.

use crate::brewing::{Brewing, BrewingStand};
use crate::chunk::{Hopper, Shelf};
use crate::furnace::{Furnace, Furnaces};
use crate::menu::metadata;
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use std::io;

pub(crate) mod compost;

#[cfg(test)]
mod event_comparison;

pub const TRANSFER: i32 = 8;
const DOWN: u8 = 0;
pub(crate) const UP: u8 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub transfer: i32,
    pub check: i32,
    pub amount: u8,
    pub cooldown_when_full: bool,
    pub disable_move_event: bool,
    pub ignore_occluding_blocks: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            transfer: TRANSFER,
            check: 1,
            amount: 1,
            cooldown_when_full: true,
            disable_move_event: false,
            ignore_occluding_blocks: false,
        }
    }
}

/// PaperInventoryMoveItemEvent can avoid later callbacks for the current
/// direction if neither getItem nor setItem was called.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InventoryMoveReply {
    Allow,
    SkipRemaining,
    Cancel,
    Replace(Item),
    Empty,
    MirrorEmpty(Item),
    /// In-place getItem edits affect the source independently of a later
    /// setItem replacement or event cancellation.
    Mirror {
        source: Item,
        replacement: Option<Item>,
        cancelled: bool,
    },
}

/// The endpoints retain their actual staged counts. The owner presents
/// the selected source slot at the one-item transfer amount to listeners.
#[derive(Clone, Copy)]
pub(crate) struct MoveCandidate<'a> {
    pub push: bool,
    pub amount: u8,
    pub source: &'a [Option<Item>],
    pub destination: &'a [Option<Item>],
    pub slot: usize,
}

/// The inventory selected by a hopper search listener.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InventorySelection {
    Original,
    Empty,
    Block([i32; 3]),
    Vehicle { id: i32, uuid: [u8; 16] },
}

pub(crate) trait Transfers {
    fn settings(&self) -> Settings {
        Settings::default()
    }

    fn prepare(&mut self, _push: bool, _from: &[Option<Item>], _into: &[Option<Item>]) -> u64 {
        0
    }

    fn moved(&mut self, candidate: MoveCandidate<'_>) -> InventoryMoveReply;
}

impl<F: FnMut(MoveCandidate<'_>) -> InventoryMoveReply> Transfers for F {
    fn moved(&mut self, candidate: MoveCandidate<'_>) -> InventoryMoveReply {
        self(candidate)
    }
}

pub enum Endpoint<'a> {
    Plain(&'a mut [Option<Item>]),
    Shulker(&'a mut [Option<Item>]),
    Jukebox(&'a mut Option<Item>),
    /// A transient slot, input below level seven or output at level eight.
    Composter(&'a mut Option<Item>, u8),
    Crafter(&'a mut crate::chunk::Crafter),
    /// Set the flag when updateState runs. A merged pull can remove a
    /// book without changing the shelf block state or comparator output.
    Shelf(&'a mut Shelf, &'a mut bool),
    /// True if this hopper has already ticked at the sender's redstone time.
    Hopper(&'a mut Hopper, bool),
    Furnace(&'a mut Furnace, &'a Furnaces),
    Brewing(&'a mut BrewingStand, &'a Brewing),
}

impl Endpoint<'_> {
    pub(crate) fn slots(&self) -> &[Option<Item>] {
        match self {
            Self::Plain(slots) | Self::Shulker(slots) => slots,
            Self::Composter(_, 7) => &[],
            Self::Jukebox(record) | Self::Composter(record, _) => std::slice::from_ref(*record),
            Self::Crafter(grid) => &grid.slots,
            Self::Shelf(shelf, _) => &shelf.slots,
            Self::Hopper(hopper, _) => &hopper.slots,
            Self::Furnace(furnace, _) => furnace.slots(),
            Self::Brewing(stand, _) => stand.slots(),
        }
    }

    fn indices(&self, face: u8) -> impl Iterator<Item = usize> + use<> {
        let order: Option<&'static [usize]> = match self {
            Self::Composter(_, level) => Some(match (*level, face) {
                (0..=6, UP) | (8, DOWN) => &[0],
                _ => &[],
            }),
            Self::Furnace(..) => Some(Furnace::slots_for_face(face)),
            Self::Brewing(..) => Some(match face {
                DOWN => &[0, 1, 2, 3],
                UP => &[3],
                _ => &[0, 1, 2, 4],
            }),
            _ => None,
        };
        let len = order.map_or_else(|| self.slots().len(), <[usize]>::len);
        (0..len).map(move |i| order.map_or(i, |slots| slots[i]))
    }

    fn accepts(&self, slot: usize, item: &Item, registry: &RegistrySnapshot) -> bool {
        match self {
            // ListBackedContainer accepts one book per empty slot, on
            // every face. isFullContainer still checks the item's limit.
            Self::Shulker(_) => !item.is_shulker_box(),
            Self::Jukebox(record) => record.is_none() && registry.jukebox_song(&item.id).is_some(),
            Self::Composter(slot, level) => {
                *level < 7 && slot.is_none() && compost::chance(&item.id).is_some()
            }
            Self::Crafter(grid) => grid.can_place(slot, registry),
            Self::Shelf(shelf, _) => shelf.can_place(slot, item, registry),
            Self::Furnace(furnace, tables) => furnace.can_place(slot, item, tables),
            Self::Brewing(stand, tables) => match slot {
                3 => tables.is_reagent(item),
                4 => tables.is_fuel(item),
                _ => stand.slots()[slot].is_none() && tables.is_bottle(item),
            },
            _ => true,
        }
    }

    fn extractable(&self, slot: usize, item: &Item) -> bool {
        match self {
            Self::Composter(_, level) => *level == 8 && item.id == "minecraft:bone_meal",
            Self::Furnace(furnace, _) => furnace.can_take_through(slot, DOWN),
            Self::Brewing(..) => slot != 3 || item.id == "minecraft:glass_bottle",
            _ => true,
        }
    }

    fn mirror(&mut self, slot: usize, item: &Item, registry: &RegistrySnapshot) -> bool {
        let current = self.slots()[slot].as_ref().unwrap();
        // Restore the full original count even on cancellation or refusal.
        // A type change must fit the original stack and its machine slot.
        let mut changed = item.clone();
        changed.count = current.count;
        if metadata(registry, &changed).is_err()
            || matches!(self, Self::Shulker(_)) && changed.is_shulker_box()
            || matches!(self, Self::Jukebox(_) | Self::Composter(..)) && current.id != changed.id
        {
            return false;
        }
        if let Self::Shelf(shelf, _) = self {
            // getItem() is a mirror. In-place edits don't call setItem,
            // so cancellation must preserve the last interacted slot.
            if !Shelf::accepts(&changed, registry) {
                return false;
            }
            shelf.slots[slot] = Some(changed);
            return true;
        }
        self.slots()[slot].as_ref() == Some(&changed)
            || self
                .edit(slot, registry, |entry| *entry = Some(changed))
                .is_ok()
    }

    // Machine setters also maintain the active cooking/brewing state.
    fn edit(
        &mut self,
        slot: usize,
        registry: &RegistrySnapshot,
        change: impl FnOnce(&mut Option<Item>),
    ) -> io::Result<()> {
        match self {
            Self::Plain(slots) | Self::Shulker(slots) => change(&mut slots[slot]),
            Self::Jukebox(record) | Self::Composter(record, _) => change(record),
            Self::Crafter(grid) => change(&mut grid.slots[slot]),
            Self::Shelf(shelf, updated) => {
                let mut item = shelf.slots[slot].clone();
                change(&mut item);
                if !shelf.set_item(slot, item, registry)? {
                    return Err(invalid("hopper transfer left bookshelf unchanged"));
                }
                **updated = true;
            }
            Self::Hopper(hopper, _) => change(&mut hopper.slots[slot]),
            Self::Furnace(furnace, tables) => {
                let mut slots = furnace.slots().clone();
                change(&mut slots[slot]);
                if !furnace.set_slots(&slots, tables, registry)? {
                    return Err(invalid("hopper transfer left furnace unchanged"));
                }
            }
            Self::Brewing(stand, tables) => {
                let mut slots = stand.slots().clone();
                change(&mut slots[slot]);
                if !stand.set_slots(&slots, tables, registry)? {
                    return Err(invalid("hopper transfer left brewing stand unchanged"));
                }
            }
        }
        Ok(())
    }
}

fn has_space<'a>(
    slots: impl Iterator<Item = &'a Option<Item>>,
    registry: &RegistrySnapshot,
) -> io::Result<bool> {
    for slot in slots {
        let Some(item) = slot else { return Ok(true) };
        if item.count < metadata(registry, item)?.max_stack_size {
            return Ok(true);
        }
    }
    Ok(false)
}

/// After an eligible push, this is also the gate for item-entity suction
/// when the source lookup found no container.
pub fn can_pull(hopper: &Hopper, registry: &RegistrySnapshot) -> io::Result<bool> {
    has_space(hopper.slots.iter(), registry)
}

fn space(slot: &Option<Item>, item: &Item, limit: u8) -> u8 {
    match slot {
        None => limit,
        Some(old) if old.id == item.id && old.components() == item.components() => {
            limit.saturating_sub(old.count)
        }
        _ => 0,
    }
}

fn add(slot: &mut Option<Item>, item: &Item, count: u8) {
    if let Some(old) = slot {
        old.count += count;
    } else {
        let mut copy = item.clone();
        copy.count = count;
        *slot = Some(copy);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Attempt {
    Skipped,
    Rejected,
    Cancelled,
    Moved,
}

/// HopperBlockEntity.tryMoveInItem visits slots once, preferring an
/// earlier empty slot over a matching partial stack. Return the accepted
/// count and whether the last insertion merged into a stack.
fn insert_batch(
    into: &mut Endpoint<'_>,
    item: &Item,
    amount: u8,
    face: u8,
    registry: &RegistrySnapshot,
    hopper_source: bool,
    transfer: i32,
) -> io::Result<(u8, bool)> {
    let mut limit = metadata(registry, item)?.max_stack_size;
    if matches!(
        into,
        Endpoint::Composter(..) | Endpoint::Shelf(..) | Endpoint::Jukebox(_)
    ) {
        limit = 1;
    }
    let mut offered = item.clone();
    offered.count = amount;
    let mut merged = false;
    for slot in into.indices(face) {
        if offered.count == 0 {
            break;
        }
        if !into.accepts(slot, &offered, registry) {
            continue;
        }
        let moved = offered
            .count
            .min(space(&into.slots()[slot], &offered, limit));
        if moved == 0 {
            continue;
        }
        // isOnCustomCooldown compares with eight even with a custom delay.
        if let Endpoint::Hopper(hopper, ticked) = into
            && hopper.cooldown <= TRANSFER
            && hopper.slots.iter().all(Option::is_none)
        {
            hopper.cooldown = transfer.wrapping_sub(i32::from(*ticked && hopper_source));
        }
        merged = into.slots()[slot].is_some();
        into.edit(slot, registry, |entry| add(entry, &offered, moved))?;
        offered.count -= moved;
    }
    Ok((amount - offered.count, merged))
}

/// CrafterBlock.dispenseItem rechecks slot eligibility after each single
/// transfer into another crafter. The caller ejects any unaccepted tail.
pub(crate) fn insert_stack(
    into: &mut Endpoint<'_>,
    stack: &mut Item,
    face: u8,
    registry: &RegistrySnapshot,
    transfer: i32,
) -> io::Result<()> {
    while stack.count != 0 && insert_batch(into, stack, 1, face, registry, false, transfer)?.0 != 0
    {
        stack.count -= 1;
    }
    Ok(())
}

/// DropperBlock pushes a one-item copy, even when the destination is
/// full. A successful listener replacement consumes the original only
/// when it equals the event's (possibly mutated) original copy.
pub(crate) fn dropper(
    source: &[Option<Item>],
    slot: usize,
    mut into: Endpoint<'_>,
    face: u8,
    registry: &RegistrySnapshot,
    transfer: i32,
    dispatch: impl FnOnce(MoveCandidate<'_>) -> InventoryMoveReply,
) -> io::Result<Option<bool>> {
    let Some(mut initial) = source.get(slot).cloned().flatten() else {
        return Ok(None);
    };
    initial.count = 1;
    let result = dispatch(MoveCandidate {
        push: true,
        amount: 1,
        source,
        destination: into.slots(),
        slot,
    });
    let (original, replacement) = match result {
        InventoryMoveReply::Allow | InventoryMoveReply::SkipRemaining => (initial, None),
        InventoryMoveReply::Replace(replacement) => (initial, Some(replacement)),
        InventoryMoveReply::Mirror {
            source,
            replacement,
            cancelled: false,
        } => (source, replacement),
        _ => return Ok(None),
    };
    let item = replacement.as_ref().unwrap_or(&original);
    if item.count != 1 || item.map_post_processing().is_some() || metadata(registry, item).is_err()
    {
        return Ok(None);
    }
    let (moved, _) = insert_batch(&mut into, item, 1, face, registry, false, transfer)?;
    Ok((moved != 0).then_some(item == &original))
}

fn transfer(
    from: &mut Endpoint<'_>,
    into: &mut Endpoint<'_>,
    face: u8,
    registry: &RegistrySnapshot,
    push: bool,
    dispatch: &mut impl Transfers,
) -> io::Result<Attempt> {
    if from.slots().iter().all(Option::is_none) {
        return Ok(Attempt::Skipped);
    }
    let settings = dispatch.settings();
    let disallowed = if settings.disable_move_event {
        0
    } else {
        dispatch.prepare(push, from.slots(), into.slots())
    };
    let mut result = Attempt::Skipped;
    let mut skip_events = settings.disable_move_event;
    for i in from.indices(DOWN) {
        // Paper indexes the actual source slot, not its index on this face.
        if disallowed & (1u64 << (i & 63)) != 0 {
            continue;
        }
        let Some(item) = &from.slots()[i] else {
            continue;
        };
        if !from.extractable(i, item) {
            continue;
        }
        // JukeboxBlockEntity.canTakeItem requires an empty destination
        // slot, even if a compatible stack would otherwise have room.
        if matches!(from, Endpoint::Jukebox(_)) && !into.slots().iter().any(Option::is_none) {
            continue;
        }
        // ChiseledBookShelfBlockEntity.canTakeItem checks the original
        // stack against the receiving hopper before the move event. No
        // compatible slot means skip this book without a failed cooldown.
        if matches!(from, Endpoint::Shelf(..)) {
            let limit = metadata(registry, item)?.max_stack_size;
            if !into
                .slots()
                .iter()
                .any(|slot| space(slot, item, limit) >= item.count)
            {
                continue;
            }
        }
        result = Attempt::Rejected;
        let amount = item.count.min(settings.amount);
        if amount == 0 {
            continue;
        }
        // Java fires before searching the destination for a matching slot.
        // A direct getItem mutation also changes the staged source slot.
        let reply = if skip_events {
            InventoryMoveReply::Allow
        } else {
            dispatch.moved(MoveCandidate {
                push,
                amount,
                source: from.slots(),
                destination: into.slots(),
                slot: i,
            })
        };
        let valid = |stack: &Item| {
            stack.map_post_processing().is_none() && metadata(registry, stack).is_ok()
        };
        let (proposal, empty, mirrored) = match &reply {
            InventoryMoveReply::Allow => (None, false, None),
            InventoryMoveReply::SkipRemaining => {
                skip_events = true;
                (None, false, None)
            }
            InventoryMoveReply::Cancel => return Ok(Attempt::Cancelled),
            InventoryMoveReply::Replace(stack) => {
                if !valid(stack) {
                    return Ok(Attempt::Cancelled);
                }
                (Some(stack), false, None)
            }
            InventoryMoveReply::Empty => (None, true, None),
            InventoryMoveReply::MirrorEmpty(source) => {
                if !valid(source) || !from.mirror(i, source, registry) {
                    return Ok(Attempt::Cancelled);
                }
                (None, true, None)
            }
            InventoryMoveReply::Mirror {
                source,
                replacement,
                cancelled,
            } => {
                if replacement.as_ref().is_some_and(|stack| !valid(stack))
                    || !valid(source)
                    || !from.mirror(i, source, registry)
                    || *cancelled
                {
                    return Ok(Attempt::Cancelled);
                }
                (replacement.as_ref(), false, Some(source.count))
            }
        };
        let item = proposal.unwrap_or_else(|| from.slots()[i].as_ref().unwrap());
        let offered = if empty {
            0
        } else {
            proposal.map_or_else(|| mirrored.unwrap_or(amount), |item| item.count)
        };
        let (moved, merged) = if empty {
            (0, false)
        } else {
            insert_batch(
                into,
                item,
                offered,
                face,
                registry,
                matches!(from, Endpoint::Hopper(..)),
                settings.transfer,
            )?
        };
        // Paper debits the staged amount minus the returned remainder.
        // A replacement's offered count need not equal the staged count.
        let remaining = offered - moved;
        if remaining == amount {
            continue;
        }
        let merged_source = proposal.is_none() && !empty && merged;
        if merged_source && let Endpoint::Shelf(shelf, _) = from {
            // tryMoveInItem shrinks the source itself during a merge.
            // removeItem sees an empty stack and skips updateState. An
            // explicit event replacement is a separate stack.
            shelf.slots[i] = None;
            return Ok(Attempt::Moved);
        }
        let source = from.slots()[i].as_ref().unwrap();
        let count = (u16::from(source.count) - u16::from(amount) + u16::from(remaining))
            .min(u16::from(metadata(registry, source)?.max_stack_size)) as u8;
        from.edit(i, registry, |slot| {
            if count == 0 {
                *slot = None;
            } else {
                slot.as_mut().unwrap().count = count;
            }
        })?;
        return Ok(Attempt::Moved);
    }
    Ok(result)
}

/// One block-entity tick. Facing is the hopper's output in protocol face
/// order. A false result can still change the cooldown. Discard staged
/// inventories on error.
pub fn tick(
    hopper: &mut Hopper,
    enabled: bool,
    facing: u8,
    destination: Option<Endpoint<'_>>,
    source: Option<Endpoint<'_>>,
    registry: &RegistrySnapshot,
) -> io::Result<bool> {
    tick_with_events(
        hopper,
        enabled,
        facing,
        destination,
        source,
        registry,
        |_| InventoryMoveReply::SkipRemaining,
    )
}

/// An event cancellation stops only the current direction. A push veto
/// still permits a pull when the hopper has space. Paper reports a vetoed
/// pull as a successful tick even though no inventory content changed.
pub(crate) fn tick_with_events(
    hopper: &mut Hopper,
    enabled: bool,
    facing: u8,
    destination: Option<Endpoint<'_>>,
    source: Option<Endpoint<'_>>,
    registry: &RegistrySnapshot,
    mut dispatch: impl FnMut(MoveCandidate<'_>) -> InventoryMoveReply,
) -> io::Result<bool> {
    let (mut destination, mut source) = (destination, source);
    tick_transfers(
        hopper,
        enabled,
        facing,
        false,
        Settings::default(),
        registry,
        |hopper, push, face| {
            let neighbor = if push { &mut destination } else { &mut source };
            attempt_transfer(hopper, push, face, neighbor.as_mut(), registry, &mut dispatch)
        },
    )
}

/// Age the hopper before searching, and search for a source only after
/// the ejection attempt. The owner stages the endpoint selected each time.
pub(crate) fn tick_transfers(
    hopper: &mut Hopper,
    enabled: bool,
    facing: u8,
    contact: bool,
    settings: Settings,
    registry: &RegistrySnapshot,
    mut attempt: impl FnMut(&mut Hopper, bool, u8) -> io::Result<Attempt>,
) -> io::Result<bool> {
    if !matches!(facing, DOWN | 2..=5) {
        return Err(invalid("invalid hopper facing"));
    }
    if !contact {
        hopper.cooldown = hopper.cooldown.wrapping_sub(1).max(0);
    }
    if hopper.cooldown > 0 || !enabled {
        return Ok(false);
    }
    let room = can_pull(hopper, registry)?;
    let pushed = if hopper.slots.iter().any(Option::is_some) {
        attempt(hopper, true, facing ^ 1)?
    } else {
        Attempt::Skipped
    };
    let pulled = if !contact && (pushed == Attempt::Moved || room) {
        let result = attempt(hopper, false, UP)?;
        finish_pull(hopper, result, settings)
    } else {
        false
    };
    if matches!(pushed, Attempt::Moved | Attempt::Cancelled)
        || pushed == Attempt::Rejected && settings.cooldown_when_full
    {
        hopper.cooldown = settings.transfer;
    }
    Ok(pushed == Attempt::Moved || pulled)
}

pub(crate) fn attempt_transfer(
    hopper: &mut Hopper,
    push: bool,
    face: u8,
    neighbor: Option<&mut Endpoint<'_>>,
    registry: &RegistrySnapshot,
    dispatch: &mut impl Transfers,
) -> io::Result<Attempt> {
    let Some(neighbor) = neighbor else { return Ok(Attempt::Skipped) };
    let mut hopper = Endpoint::Hopper(hopper, true);
    if push {
        // ejectItems skips a full face before hopperPush can apply
        // cooldownWhenFull to a refused transfer.
        if !has_space(neighbor.indices(face).map(|i| &neighbor.slots()[i]), registry)? {
            return Ok(Attempt::Skipped);
        }
        transfer(&mut hopper, neighbor, face, registry, true, dispatch)
    } else {
        transfer(neighbor, &mut hopper, face, registry, false, dispatch)
    }
}

pub(crate) fn finish_pull(hopper: &mut Hopper, result: Attempt, settings: Settings) -> bool {
    if matches!(result, Attempt::Moved | Attempt::Cancelled)
        || result == Attempt::Rejected && settings.cooldown_when_full
    {
        hopper.cooldown = settings.transfer;
    }
    matches!(result, Attempt::Moved | Attempt::Cancelled)
}

/// A cart calls suckInItems directly. It never ejects through a face
/// and has no block hopper transfer cooldown. A veto consumes this frame.
pub(crate) fn cart_pull(
    mut source: Endpoint<'_>,
    slots: &mut [Option<Item>],
    registry: &RegistrySnapshot,
    dispatch: &mut impl Transfers,
) -> io::Result<bool> {
    let result = transfer(
        &mut source,
        &mut Endpoint::Plain(slots),
        UP,
        registry,
        false,
        dispatch,
    )?;
    Ok(matches!(result, Attempt::Moved | Attempt::Cancelled))
}

/// HopperBlockEntity.addItem consumes as much of an item entity as fits.
/// Only full consumption stops the entity search and sets transfer cooldown.
pub fn pickup(
    hopper: &mut Hopper,
    item: &mut Option<Item>,
    registry: &RegistrySnapshot,
) -> io::Result<bool> {
    let Some(stack) = item else { return Ok(false) };
    let limit = metadata(registry, stack)?.max_stack_size;
    for slot in &mut hopper.slots {
        let moved = space(slot, stack, limit).min(stack.count);
        if moved == 0 {
            continue;
        }
        add(slot, stack, moved);
        stack.count -= moved;
        if stack.count == 0 {
            *item = None;
            hopper.cooldown = TRANSFER;
            return Ok(true);
        }
    }
    Ok(false)
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn hopper_move_event_skips_only_this_direction_and_veto_stops_search() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let mut hopper = Hopper::default();
    hopper.slots[0] = Some(Item::new("stone", 2)?);
    hopper.slots[1] = Some(Item::new("diamond", 2)?);
    let mut dest = [Some(Item::new("diamond", 63)?)];
    let mut source = [
        Some(Item::new("coal", 3)?),
        Some(Item::new("gold_ingot", 2)?),
    ];
    let before = source.clone();
    let mut calls = Vec::new();
    assert!(tick_with_events(
        &mut hopper,
        true,
        DOWN,
        Some(Endpoint::Plain(&mut dest)),
        Some(Endpoint::Plain(&mut source)),
        &registry,
        |candidate| {
            calls.push((candidate.push, candidate.slot));
            if candidate.push {
                InventoryMoveReply::SkipRemaining
            } else {
                InventoryMoveReply::Cancel
            }
        }
    )?);
    assert_eq!(calls, [(true, 0), (false, 0)]);
    assert_eq!(dest, [Some(Item::new("diamond", 64)?)]);
    assert_eq!(source, before);
    assert_eq!(hopper.slots[0], Some(Item::new("stone", 2)?));
    assert_eq!(hopper.slots[1], Some(Item::new("diamond", 1)?));
    assert_eq!(hopper.cooldown, TRANSFER);
    Ok(())
}

#[test]
fn hopper_replacements_transfer_edited_components_and_use_the_returned_remainder() -> io::Result<()>
{
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    for (replacement_count, space, source_count, destination_count) in
        [(1, 0, 4, 64), (5, 4, 4, 64), (5, 5, 3, 64), (5, 2, 6, 64)]
    {
        let mut replacement = Item::new("diamond", replacement_count)?;
        replacement.set_custom_name(Some("Routed diamond"))?;
        let mut destination = replacement.clone();
        destination.count = 64 - space;
        let mut dest = [Some(destination), Some(Item::new("dirt", 1)?)];
        let mut hopper = Hopper::default();
        hopper.slots[0] = Some(Item::new("stone", 4)?);
        let transferred = tick_with_events(
            &mut hopper,
            true,
            DOWN,
            Some(Endpoint::Plain(&mut dest)),
            None,
            &registry,
            |_| InventoryMoveReply::Replace(replacement.clone()),
        )?;
        assert_eq!(transferred, source_count != 4);
        assert_eq!(hopper.slots[0].as_ref().unwrap().count, source_count);
        replacement.count = destination_count;
        assert_eq!(dest[0], Some(replacement));
    }
    Ok(())
}
