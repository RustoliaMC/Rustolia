//! Adjacent block inventories, staged separately from the owner's chunk.
//! The owner supplies only loaded, editable chunks.
use super::{
    BTreeMap, BlockState, ChangeEffect, ChunkPos, Chunks, ContainerChange, Context, Dirty,
    DoubleChest, Pos, available_in_world, chunk, ground, staged_chunk,
};
use crate::brewing::{Brewing, BrewingStand, STAND};
use crate::chunk::{CHEST_SLOTS, ChestPair, ChunkData, HOPPER, Hopper, SHELF, Shelf, StorageGrid};
use crate::chunk::{JUKEBOX, Jukebox};
use crate::furnace::{Furnace, FurnaceKind, Furnaces};
use crate::hopper::{Endpoint, compost};
use crate::player_data::Item;
use crate::protocol::invalid;
use std::io;
use std::sync::Arc;

#[derive(Clone)]
enum Inventory<'a> {
    Plain(StorageGrid, Vec<Option<Item>>),
    Double(ChestPair, Vec<Option<Item>>),
    Hopper(Hopper),
    Pot(Box<crate::chunk::pot::Pot>),
    Jukebox(BlockState, Box<Jukebox>),
    Composter(u8, Option<Item>, Option<u8>),
    Crafter(Box<crate::chunk::Crafter>),
    Shelf(BlockState, Box<Shelf>, bool),
    Wooden(BlockState, Box<crate::chunk::WoodenShelf>),
    Furnace(Furnace, &'a Furnaces),
    Brewing(BrewingStand, &'a Brewing),
}

impl PartialEq for Inventory<'_> {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Plain(g, a), Self::Plain(h, b)) => g == h && a == b,
            (Self::Double(g, a), Self::Double(h, b)) => g == h && a == b,
            (Self::Hopper(a), Self::Hopper(b)) => a == b,
            (Self::Pot(a), Self::Pot(b)) => a == b,
            (Self::Jukebox(old, a), Self::Jukebox(new, b)) => old == new && a == b,
            (Self::Composter(x, a, _), Self::Composter(y, b, _)) => x == y && a == b,
            (Self::Crafter(a), Self::Crafter(b)) => a == b,
            (Self::Shelf(old, a, _), Self::Shelf(new, b, _)) => old == new && a == b,
            (Self::Wooden(old, a), Self::Wooden(new, b)) => old == new && a == b,
            (Self::Furnace(a, _), Self::Furnace(b, _)) => a == b,
            (Self::Brewing(a, _), Self::Brewing(b, _)) => a == b,
            _ => false,
        }
    }
}

pub(super) struct State<'a> {
    before: Inventory<'a>,
    staged: Inventory<'a>,
}

impl State<'_> {
    pub(super) fn chest_pair(&self) -> Option<ChestPair> {
        match &self.before {
            Inventory::Double(pair, _) => Some(*pair),
            _ => None,
        }
    }

    pub(super) fn changes_block(&self) -> bool {
        matches!(
            self.before,
            Inventory::Shelf(..) | Inventory::Jukebox(..) | Inventory::Composter(..)
        )
    }

    pub(super) fn resolve_compost(
        &mut self,
        chunks: &Chunks,
        pos: Pos,
        sim: Option<&super::mobs::Simulation>,
    ) -> io::Result<bool> {
        if let Inventory::Composter(level, Some(item), next) = &mut self.staged {
            let snapshot = chunks[&chunk(pos)].chunk.read().unwrap().clone();
            *next = super::composter::layer(sim, &snapshot, pos, *level, item, None)?;
            return Ok(next.is_some());
        }
        Ok(true)
    }

    pub(super) fn changed(&self) -> bool {
        self.before != self.staged
    }

    pub(super) fn endpoint(&mut self, already_ticked: bool) -> Endpoint<'_> {
        match &mut self.staged {
            Inventory::Plain(grid, slots) => {
                if grid.is_shulker() {
                    Endpoint::Shulker(slots)
                } else {
                    Endpoint::Plain(slots)
                }
            }
            Inventory::Double(_, slots) => Endpoint::Plain(slots),
            Inventory::Pot(pot) => Endpoint::Plain(std::slice::from_mut(&mut pot.item)),
            Inventory::Jukebox(_, player) => Endpoint::Jukebox(&mut player.record),
            Inventory::Composter(level, slot, _) => Endpoint::Composter(slot, *level),
            Inventory::Crafter(grid) => Endpoint::Crafter(grid),
            Inventory::Hopper(hopper) => Endpoint::Hopper(hopper, already_ticked),
            Inventory::Shelf(_, shelf, updated) => Endpoint::Shelf(shelf, updated),
            Inventory::Wooden(_, shelf) => Endpoint::Plain(&mut shelf.slots),
            Inventory::Furnace(furnace, tables) => Endpoint::Furnace(furnace, tables),
            Inventory::Brewing(stand, tables) => Endpoint::Brewing(stand, tables),
        }
    }
}

fn read<'a>(
    chunk: &ChunkData,
    pos @ [x, y, z]: [i32; 3],
    ctx: &Context<'a>,
) -> Option<Inventory<'a>> {
    let block = chunk.block(x, y, z)?;
    if *chunk.status() != "minecraft:full" {
        return None;
    }
    if let Some(level) = compost::level(block) {
        let output = if level == 8 {
            Some(Item::new("minecraft:bone_meal", 1).ok()?)
        } else {
            None
        };
        return Some(Inventory::Composter(level, output, None));
    }
    if !ctx.registry.chunk_metadata(block)?.has_block_entity {
        return None;
    }
    if *block.name() == crate::chunk::pot::ID {
        let pot = chunk.pot(pos, ctx.registry).ok()?;
        return pot.roll.is_none().then(|| Inventory::Pot(Box::new(pot)));
    }
    if crate::chunk::WoodenShelf::block(block) {
        let shelf = chunk.wooden_shelf(pos, ctx.registry).ok()?;
        return Some(Inventory::Wooden(block.clone(), Box::new(shelf)));
    }
    if *block.name() == SHELF {
        let shelf = chunk.shelf(x, y, z, ctx.registry).ok()?;
        return Some(Inventory::Shelf(block.clone(), Box::new(shelf), false));
    }
    if *block.name() == JUKEBOX {
        let player = chunk.jukebox(pos, ctx.registry).ok()?;
        if player.record.is_some() != block.property("has_record").is_some_and(|s| *s == "true") {
            return None;
        }
        return Some(Inventory::Jukebox(block.clone(), Box::new(player)));
    }
    if *block.name() == HOPPER {
        return Some(Inventory::Hopper(chunk.hopper(x, y, z, ctx.registry).ok()?));
    }
    if *block.name() == crate::chunk::CRAFTER {
        return Some(Inventory::Crafter(Box::new(
            chunk.crafter(pos, ctx.registry).ok()?,
        )));
    }
    if let Some(grid) = StorageGrid::for_block(block, ctx.barrel_rows) {
        // Never expose a lone chest half through the single-block path.
        if grid.is_half() {
            return None;
        }
        grid.menu_name(chunk, pos).ok()?;
        return Some(Inventory::Plain(
            grid,
            grid.read(chunk, pos, ctx.registry).ok()?,
        ));
    }
    // Reuse the strict machine readers to validate the entire record,
    // including timers, ingredient slots and outstanding recipe awards.
    if *block.name() == STAND {
        let tables = ctx.brewing?;
        let stand = chunk.transfer_brewing_stand(pos, ctx.registry, tables, true)?;
        return Some(Inventory::Brewing(stand, tables));
    }
    FurnaceKind::from_block(&block.name().to_string_lossy())?;
    let tables = ctx.furnaces?;
    let furnace = chunk.transfer_furnace(pos, ctx.registry, tables, true)?;
    Some(Inventory::Furnace(furnace, tables))
}

/// A busy endpoint defers both transfers. Loot remains unrolled until
/// the hopper queries the corresponding inventory in push/pull order.
pub(super) enum Deferred {
    Busy,
    Single(Arc<ChunkData>),
    Pair(DoubleChest),
}

impl Deferred {
    pub(super) fn open<'a>(
        self,
        chunks: &mut Chunks,
        pos: Pos,
        ctx: &Context<'a>,
        ground: &ground::Ground,
        dirty: &Dirty,
    ) -> io::Result<Option<State<'a>>> {
        let Some(treasure) = &ground.treasure else {
            return Ok(None);
        };
        let in_place_java = ground.in_place_java;
        let result = match self {
            Self::Busy => return Ok(None),
            Self::Single(mut data) => {
                let Some(loaded) = chunks
                    .get_mut(&chunk(pos))
                    .filter(|v| available_in_world(v, in_place_java))
                else {
                    return Ok(None);
                };
                if !Arc::ptr_eq(&data, &loaded.chunk.read().unwrap()) {
                    return Ok(None);
                }
                treasure
                    .unpack(Arc::make_mut(&mut data), pos, ctx.registry)
                    .inspect(|&changed| {
                        if changed {
                            *loaded.chunk.write().unwrap() = data;
                            dirty.mark(chunk(pos), loaded);
                            loaded.container_changed(pos);
                        }
                    })
            }
            Self::Pair(mut chest) => {
                if !chest.pair.positions().into_iter().all(|at| {
                    chunks
                        .get(&chunk(at))
                        .is_some_and(|v| available_in_world(v, in_place_java))
                }) {
                    return Ok(None);
                }
                chest
                    .generate_on_owner(chunks, treasure, ctx.registry, dirty)
                    .inspect(|&changed| {
                        if changed {
                            for at in chest.pair.positions() {
                                chunks.get_mut(&chunk(at)).unwrap().container_changed(at);
                            }
                        }
                    })
            }
        };
        match result {
            Ok(true) => Ok(load_in_world(chunks, pos, ctx, in_place_java)
                .ok()
                .flatten()),
            Ok(false) => Ok(None),
            Err(error) if error.kind() == io::ErrorKind::InvalidData => Ok(None),
            Err(error) => Err(error),
        }
    }
}

// ChestBlock.canvas$getContainerForHoppers ignores lid obstruction.
// Validate both snapshots before reading the RIGHT then LEFT slots.
fn double(
    chunks: &Chunks,
    pair: ChestPair,
    ctx: &Context<'_>,
    in_place_java: bool,
) -> Option<DoubleChest> {
    for at @ [x, y, z] in pair.positions() {
        let loaded = chunks
            .get(&chunk(at))
            .filter(|v| available_in_world(v, in_place_java))?;
        let data = loaded.chunk.read().unwrap();
        if *data.status() != "minecraft:full"
            || !ctx
                .registry
                .chunk_metadata(data.block(x, y, z)?)?
                .has_block_entity
        {
            return None;
        }
    }
    let chest = DoubleChest::capture(chunks, pair, ctx.registry)?;
    chest.menu_name().ok()?;
    Some(chest)
}

pub(super) fn load<'a>(
    chunks: &Chunks,
    pos: Pos,
    ctx: &Context<'a>,
) -> Result<Option<State<'a>>, Deferred> {
    load_in_world(chunks, pos, ctx, false)
}

pub(super) fn load_in_world<'a>(
    chunks: &Chunks,
    pos @ [x, y, z]: Pos,
    ctx: &Context<'a>,
    in_place_java: bool,
) -> Result<Option<State<'a>>, Deferred> {
    let Some(loaded) = chunks.get(&chunk(pos)) else {
        return Ok(None);
    };
    let data = loaded.chunk.read().unwrap();
    let before = if let Some(pair) = data
        .block(x, y, z)
        .and_then(|block| ChestPair::from_half(pos, block))
    {
        drop(data);
        let chest = double(chunks, pair, ctx, in_place_java).ok_or(Deferred::Busy)?;
        match chest.slots(ctx.registry) {
            Ok(slots) => Inventory::Double(pair, slots),
            Err(_)
                if chest
                    .rolls()
                    .is_ok_and(|rolls| rolls.iter().any(Option::is_some)) =>
            {
                return Err(Deferred::Pair(chest));
            }
            Err(_) => return Err(Deferred::Busy),
        }
    } else if let Some(before) = available_in_world(loaded, in_place_java)
        .then(|| read(&data, pos, ctx))
        .flatten()
    {
        before
    } else if data
        .block(x, y, z)
        .is_some_and(|s| *s.name() == crate::chunk::pot::ID)
    {
        if available_in_world(loaded, in_place_java)
            && *data.status() == "minecraft:full"
            && data
                .pot(pos, ctx.registry)
                .is_ok_and(|pot| pot.roll.is_some())
        {
            return Err(Deferred::Single(data.clone()));
        }
        return Err(Deferred::Busy);
    } else if data.block(x, y, z).is_some_and(|s| {
        *s.name() == SHELF
            || *s.name() == JUKEBOX
            || *s.name() == compost::ID
            || crate::chunk::WoodenShelf::block(s)
            || *s.name() == crate::chunk::CRAFTER
            || *s.name() == STAND
            || FurnaceKind::from_block(&s.name().to_string_lossy()).is_some()
    }) {
        // Never treat an unavailable or malformed container as empty air.
        return Err(Deferred::Busy);
    } else if let Some(grid) = data.block(x, y, z).and_then(StorageGrid::loot_grid) {
        if available_in_world(loaded, in_place_java)
            && *data.status() == "minecraft:full"
            && matches!(grid.chest_roll(&data, pos), Ok(Some(_)))
        {
            return Err(Deferred::Single(data.clone()));
        }
        return Err(Deferred::Busy);
    } else {
        return Ok(None);
    };
    Ok(Some(State {
        staged: before.clone(),
        before,
    }))
}

pub(super) fn write(
    chunks: &Chunks,
    staged: &mut BTreeMap<ChunkPos, ChunkData>,
    signals: &mut Vec<Pos>,
    changes: &mut Vec<ContainerChange>,
    pos @ [x, y, z]: Pos,
    state: &State<'_>,
    ctx: &Context<'_>,
) -> io::Result<()> {
    if let (Inventory::Double(pair, before), Inventory::Double(_, after)) =
        (&state.before, &state.staged)
    {
        for (i, at @ [x, y, z]) in pair.positions().into_iter().enumerate() {
            let slots = i * CHEST_SLOTS..(i + 1) * CHEST_SLOTS;
            let old = &before[slots.clone()];
            let new = &after[slots];
            if old != new {
                let data = staged_chunk(chunks, staged, at);
                let grid = pair.grid(true);
                if data
                    .block(x, y, z)
                    .and_then(|s| ChestPair::from_half(at, s))
                    != Some(*pair)
                    || grid.read(data, at, ctx.registry)? != old
                    || !grid.write(data, at, new, ctx.registry)?
                {
                    return Err(invalid("hopper chest pair changed during transfer"));
                }
            }
        }
        // CompoundContainer.setChanged notifies both comparator inputs.
        signals.extend(pair.positions());
        return Ok(());
    }
    signals.push(pos);
    let chunk = staged_chunk(chunks, staged, pos);
    // The setters can also create entities. A transfer may only update
    // the same inventory it originally read, never recreate a lost one.
    if read(chunk, pos, ctx).as_ref() != Some(&state.before) {
        return Err(invalid("hopper endpoint changed during transfer"));
    }
    match &state.staged {
        Inventory::Plain(grid, slots) => {
            if !grid.write(chunk, pos, slots, ctx.registry)? {
                return Err(invalid("hopper transfer did not change storage slots"));
            }
            Ok(())
        }
        Inventory::Double(..) => Err(invalid("hopper endpoint type changed during transfer")),
        Inventory::Hopper(hopper) => chunk.update_hopper(pos, hopper, ctx.registry),
        Inventory::Crafter(grid) => chunk.set_crafter(pos, grid, ctx.registry),
        Inventory::Pot(pot) => chunk.set_pot(pos, pot, ctx.registry),
        Inventory::Composter(level, slot, next) => {
            let next = match (*level, slot, next) {
                (8, None, _) => 0,
                (0..=6, Some(_), Some(value)) => *value,
                _ => return Err(invalid("invalid composter transfer")),
            };
            let old = compost::state(*level);
            let state = compost::state(next);
            if *level != next {
                chunk
                    .set_block(x, y, z, state.clone())
                    .map_err(io::Error::other)?;
            }
            changes.push(ContainerChange {
                pos,
                old,
                state,
                revision: chunk.block_revision(),
                effect: ChangeEffect::Compost,
            });
            Ok(())
        }
        Inventory::Jukebox(previous, player) => {
            let insert = player.record.is_some();
            if insert
                == previous
                    .property("has_record")
                    .is_some_and(|s| *s == "true")
            {
                return Err(invalid("jukebox transfer did not change occupancy"));
            }
            let mut next = (**player).clone();
            next.ticks = insert.then_some(0);
            chunk.set_jukebox(pos, &next, ctx.registry)?;
            let state = BlockState::new(JUKEBOX)
                .with_property("has_record", if insert { "true" } else { "false" });
            if ctx.registry.chunk_metadata(&state).is_none() {
                return Err(invalid("unregistered jukebox state"));
            }
            let old = chunk
                .set_block(x, y, z, state.clone())
                .map_err(io::Error::other)?;
            let playback = match next.song(ctx.registry) {
                Some(song) => super::jukebox::Playback::Start(song.id),
                None if player.ticks.is_some() => super::jukebox::Playback::Stop,
                None => super::jukebox::Playback::Silent,
            };
            changes.push(ContainerChange {
                pos,
                old,
                state,
                revision: chunk.block_revision(),
                effect: ChangeEffect::Song(playback),
            });
            Ok(())
        }
        Inventory::Wooden(state, shelf) => {
            chunk.update_wooden_shelf(pos, shelf, ctx.registry)?;
            changes.push(ContainerChange {
                pos,
                old: state.clone(),
                state: state.clone(),
                revision: chunk.block_revision(),
                effect: ChangeEffect::WoodenShelf,
            });
            Ok(())
        }
        Inventory::Shelf(previous, shelf, updated) => {
            let facing = previous.property("facing").map(|v| v.to_string_lossy());
            let state = shelf.state(facing.as_deref().unwrap_or("north"));
            if ctx.registry.chunk_metadata(&state).is_none() {
                return Err(invalid("unregistered shelf state"));
            }
            if *updated && &state != previous {
                let old = chunk
                    .set_block(x, y, z, state.clone())
                    .map_err(io::Error::other)?;
                changes.push(ContainerChange {
                    pos,
                    old,
                    state,
                    revision: chunk.block_revision(),
                    effect: ChangeEffect::Shelf,
                });
            }
            chunk.set_shelf(x, y, z, shelf, ctx.registry)
        }
        Inventory::Furnace(furnace, _) => chunk.set_furnace(x, y, z, furnace, ctx.registry),
        Inventory::Brewing(stand, _) => chunk.set_brewing_stand(x, y, z, stand, ctx.registry),
    }
}
