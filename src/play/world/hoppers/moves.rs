//! InventoryMoveItemEvent previews. Source and destination slot contents
//! can differ from the published block entities partway through a tick.
use super::*;
use crate::chunk::ChestPair;
use crate::hopper::MoveCandidate;
use crate::player_data::Item;

pub(super) struct Handler<'a> {
    events: Option<(&'a InventoryMoveEvents, &'a Weak<TickWorld>)>,
    sim: Option<&'a mobs::Simulation>,
    chunks: &'a Chunks,
    pos: Pos,
    pub cart: Option<&'a Boat>,
    pub output: Option<(Pos, Option<&'a Boat>)>,
    pub input: Option<(Pos, Option<&'a Boat>)>,
    pub contact: bool,
    pub denied_input: bool,
}

impl<'a> Handler<'a> {
    pub(super) fn new(
        events: Option<(&'a InventoryMoveEvents, &'a Weak<TickWorld>)>,
        sim: Option<&'a mobs::Simulation>,
        chunks: &'a Chunks,
        pos: Pos,
    ) -> Self {
        Self {
            events,
            sim,
            chunks,
            pos,
            cart: None,
            output: None,
            input: None,
            contact: false,
            denied_input: false,
        }
    }

    fn neighbor(&self, push: bool) -> Option<(Pos, Option<&Boat>)> {
        if push { self.output } else { self.input }
    }
}

impl hopper::Transfers for Handler<'_> {
    fn contact(&self) -> bool {
        self.contact
    }

    fn settings(&self) -> hopper::Settings {
        self.sim.map(|sim| sim.hopper_settings).unwrap_or_default()
    }

    fn search(&mut self, push: bool, inventory: Option<&[Option<Item>]>) -> bool {
        let Some(sim) = self.sim else { return true };
        let Some(handler) = &sim.inventory_search_events else {
            return true;
        };
        // A deferred source is searched once, after its loot is available.
        let Some((search, boat)) = self.neighbor(push) else {
            return true;
        };
        let slots = inventory.unwrap_or_default();
        let candidate = MoveCandidate {
            push,
            amount: 0,
            source: if push { &[] } else { slots },
            destination: if push { slots } else { &[] },
            slot: 0,
        };
        let Some((view, _)) = preview(
            &sim.owner,
            self.chunks,
            self.pos,
            search,
            (self.cart, boat),
            candidate,
        ) else {
            return false;
        };
        let allow = handler(InventorySearchEvent {
            hopper: self.pos,
            search,
            destination: push,
            inventory: inventory.map(|_| if push { view.destination } else { view.source }),
            chunks: view.chunks,
            owner: view.owner,
        });
        self.denied_input = !push && !allow && inventory.is_some();
        allow
    }

    fn prepare(
        &mut self,
        push: bool,
        source: &[Option<Item>],
        destination: &[Option<Item>],
    ) -> u64 {
        let Some(sim) = self.sim else { return 0 };
        let Some(handler) = &sim.inventory_prepare_events else {
            return 0;
        };
        let Some((pos, boat)) = self.neighbor(push) else {
            return u64::MAX;
        };
        let candidate = MoveCandidate {
            push,
            source,
            destination,
            slot: 0,
            amount: 0,
        };
        let Some((view, _)) = preview(
            &sim.owner,
            self.chunks,
            self.pos,
            pos,
            (self.cart, boat),
            candidate,
        ) else {
            return u64::MAX;
        };
        handler(view)
    }

    fn moved(&mut self, candidate: MoveCandidate<'_>) -> InventoryMoveReply {
        let Some((pos, boat)) = self.neighbor(candidate.push) else {
            return InventoryMoveReply::Cancel;
        };
        dispatch_for(
            self.events,
            self.chunks,
            self.pos,
            pos,
            (self.cart, boat),
            candidate,
        )
    }
}

pub(super) fn dispatch(
    events: Option<(&InventoryMoveEvents, &Weak<TickWorld>)>,
    chunks: &Chunks,
    hopper: Pos,
    neighbor: Pos,
    vehicle: Option<&Boat>,
    candidate: MoveCandidate<'_>,
) -> InventoryMoveReply {
    dispatch_for(events, chunks, hopper, neighbor, (None, vehicle), candidate)
}

pub(super) fn dispatch_for(
    events: Option<(&InventoryMoveEvents, &Weak<TickWorld>)>,
    chunks: &Chunks,
    hopper: Pos,
    neighbor: Pos,
    vehicles: (Option<&Boat>, Option<&Boat>),
    candidate: MoveCandidate<'_>,
) -> InventoryMoveReply {
    let Some((handler, owner)) = events else {
        return InventoryMoveReply::SkipRemaining;
    };
    let Some(event) = capture(owner, chunks, hopper, neighbor, vehicles, candidate, None) else {
        return InventoryMoveReply::Cancel;
    };
    // No chunk, scheduler, ground or publication mutex is held here.
    handler(event)
}

pub(super) fn craft(
    events: Option<(&InventoryMoveEvents, &Weak<TickWorld>)>,
    chunks: &Chunks,
    crafter: Pos,
    neighbor: Pos,
    vehicle: Option<&Boat>,
    candidate: MoveCandidate<'_>,
    result: &crate::player_data::Item,
) -> InventoryMoveReply {
    let Some((handler, owner)) = events else {
        return InventoryMoveReply::Allow;
    };
    let Some(event) = capture(
        owner,
        chunks,
        crafter,
        neighbor,
        (None, vehicle),
        candidate,
        Some(result),
    ) else {
        return InventoryMoveReply::Cancel;
    };
    handler(event)
}

fn preview(
    owner: &Weak<TickWorld>,
    chunks: &Chunks,
    hopper: Pos,
    neighbor @ [x, y, z]: Pos,
    (cart, vehicle): (Option<&Boat>, Option<&Boat>),
    candidate: MoveCandidate<'_>,
) -> Option<(InventoryPrepareEvent, bool)> {
    let owner = owner.upgrade()?;
    let mut snapshots = HashMap::with_capacity(3);
    let mut snapshot = |at| {
        let key = chunk(at);
        if !owner.owns(key) {
            return None;
        }
        let loaded = chunks.get(&key).filter(|loaded| available(loaded))?;
        let data = loaded.chunk.read().unwrap().clone();
        snapshots.insert(key, data.clone());
        Some(data)
    };
    let [hx, hy, hz] = hopper;
    let dropper = snapshot(hopper)?
        .block(hx, hy, hz)
        .is_some_and(|s| cart.is_none() && *s.name() == "minecraft:dropper");
    let data = snapshot(neighbor)?;
    let pair = if let Some(boat) = vehicle {
        snapshot(boat.pose.pos.map(|v| v.floor() as i32))?;
        None
    } else {
        ChestPair::from_half(neighbor, data.block(x, y, z)?)
    };
    if let Some(pair) = pair {
        snapshot(pair.partner(neighbor)?)?;
    }
    let inventory = |at, slots: &[Option<crate::player_data::Item>]| {
        let (pos, partner) = if at == neighbor
            && let Some([first, second]) = pair.map(ChestPair::positions)
        {
            (first, Some(second))
        } else {
            (at, None)
        };
        let vehicle = if at == neighbor { vehicle } else { cart }.map(BoatInventory::from);
        MoveInventory {
            pos: vehicle
                .as_ref()
                .map_or(pos, |boat| boat.pose.pos.map(|v| v.floor() as i32)),
            vehicle,
            partner,
            slots: slots.to_vec(),
        }
    };
    let (from, into) = if candidate.push {
        (hopper, neighbor)
    } else {
        (neighbor, hopper)
    };
    let view = InventoryPrepareEvent {
        push: candidate.push,
        source: inventory(from, candidate.source),
        destination: inventory(into, candidate.destination),
        chunks: snapshots,
        owner,
    };
    Some((view, dropper))
}

fn capture(
    owner: &Weak<TickWorld>,
    chunks: &Chunks,
    hopper: Pos,
    neighbor: Pos,
    vehicles: (Option<&Boat>, Option<&Boat>),
    candidate: MoveCandidate<'_>,
    crafted: Option<&Item>,
) -> Option<InventoryMoveEvent> {
    let (view, dropper) = preview(owner, chunks, hopper, neighbor, vehicles, candidate)?;
    let mut source = view.source;
    // HopperBlockEntity temporarily changes the count to the offered batch.
    // DropperBlock instead sends a separate copy of a full source slot.
    let item = if let Some(result) = crafted {
        // The result is separate from all nine inputs and can have any
        // valid stack size. Inputs are still intact during this callback.
        result.clone()
    } else {
        let stack = source.slots.get_mut(candidate.slot)?.as_mut()?;
        if candidate.amount == 0 || candidate.amount > stack.count {
            return None;
        }
        if !dropper {
            stack.count = candidate.amount;
        }
        let mut item = stack.clone();
        item.count = candidate.amount;
        item
    };
    Some(InventoryMoveEvent {
        push: candidate.push,
        item,
        source,
        destination: view.destination,
        slot: candidate.slot,
        chunks: view.chunks,
        owner: view.owner,
    })
}
