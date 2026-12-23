//! InventoryMoveItemEvent previews. Source and destination slot contents
//! can differ from the published block entities partway through a tick.
use super::*;
use crate::chunk::ChestPair;
use crate::hopper::{Endpoint, InventorySelection, MoveCandidate};
use crate::player_data::Item;

#[derive(Clone, Copy)]
pub(super) enum Neighbor {
    Block(Pos),
    Vehicle(usize),
}

/// Both directions share the same staged contents if their selections
/// resolve to the same block, chest pair or vehicle.
#[derive(Default)]
pub(super) struct Neighbors<'a> {
    pub blocks: BTreeMap<Pos, endpoint::State<'a>>,
    pub cargo: Vec<vehicles::Cargo>,
    pub guarded: BTreeMap<ChunkPos, Arc<ChunkData>>,
}

impl<'a> Neighbors<'a> {
    pub fn add_block(&mut self, at: Pos, state: endpoint::State<'a>) -> Neighbor {
        let at = state.chest_pair().map_or(at, |pair| pair.positions()[0]);
        self.blocks.entry(at).or_insert(state);
        Neighbor::Block(at)
    }

    pub fn add_vehicle(&mut self, cargo: vehicles::Cargo) -> Neighbor {
        let index = self.cargo.iter().position(|current| {
            current.boat.id == cargo.boat.id && current.boat.uuid == cargo.boat.uuid
        });
        Neighbor::Vehicle(index.unwrap_or_else(|| {
            let index = self.cargo.len();
            self.cargo.push(cargo);
            index
        }))
    }

    pub fn endpoint(&mut self, neighbor: Neighbor, ticked: bool) -> Endpoint<'_> {
        match neighbor {
            Neighbor::Block(at) => self.blocks.get_mut(&at).unwrap().endpoint(ticked),
            Neighbor::Vehicle(i) => self.cargo[i].endpoint(),
        }
    }

    pub fn location(&self, neighbor: Neighbor) -> (Pos, Option<&Boat>) {
        match neighbor {
            Neighbor::Block(at) => (at, None),
            Neighbor::Vehicle(i) => {
                let boat = &self.cargo[i].boat;
                (boat.pose.pos.map(|v| v.floor() as i32), Some(boat))
            }
        }
    }

    pub fn guard(&mut self, chunks: &Chunks, key: ChunkPos) {
        self.guarded
            .entry(key)
            .or_insert_with(|| chunks[&key].chunk.read().unwrap().clone());
    }

    pub fn current(&self, chunks: &Chunks, in_place_java: bool) -> bool {
        self.guarded.iter().all(|(key, was)| {
            chunks.get(key).is_some_and(|loaded| {
                available_in_world(loaded, in_place_java)
                    && Arc::ptr_eq(&loaded.chunk.read().unwrap(), was)
            })
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn search(
        &mut self,
        ctx: &Context<'a>,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        dirty: &Dirty,
        sim: Option<&mobs::Simulation>,
        hopper: Pos,
        cart: Option<&Boat>,
        search: Pos,
        push: bool,
        original: Option<Neighbor>,
    ) -> io::Result<Option<Neighbor>> {
        let Some(sim) = sim else { return Ok(original) };
        let Some(handler) = &sim.inventory_search_events else { return Ok(original) };
        if !self.current(chunks, ground.in_place_java) {
            return Ok(None);
        }
        let slots = original.map(|target| self.endpoint(target, false).slots().to_vec());
        let items = slots.as_deref().unwrap_or_default();
        let (pos, boat) = original.map(|key| self.location(key)).unwrap_or((search, None));
        let candidate = MoveCandidate {
            push,
            amount: 0,
            source: if push { &[] } else { items },
            destination: if push { items } else { &[] },
            slot: 0,
        };
        let Some((mut view, _)) =
            preview(&sim.owner, chunks, hopper, pos, (cart, boat), candidate)
        else {
            return Ok(None);
        };
        let search_key = chunk(search);
        let Some(search_chunk) = chunks.get(&search_key).filter(|loaded| {
            available_in_world(loaded, ground.in_place_java) && view.owner.owns(search_key)
        }) else {
            return Ok(None);
        };
        view.chunks
            .entry(search_key)
            .or_insert_with(|| search_chunk.chunk.read().unwrap().clone());
        self.guard(chunks, chunk(hopper));
        let chosen = handler(InventorySearchEvent {
            hopper,
            search,
            destination: push,
            inventory: slots.map(|_| if push { view.destination } else { view.source }),
            chunks: view.chunks,
            owner: view.owner.clone(),
        });
        if !self.current(chunks, ground.in_place_java) {
            return Ok(None);
        }
        match chosen {
            InventorySelection::Original => Ok(original),
            InventorySelection::Empty => Ok(None),
            InventorySelection::Block(at) if cart.is_some() || at != hopper => {
                let Some(loaded) = chunks.get(&chunk(at)).filter(|loaded| {
                    view.owner.owns(chunk(at)) && available_in_world(loaded, ground.in_place_java)
                }) else {
                    return Ok(None);
                };
                let [x, y, z] = at;
                let pair = loaded.chunk.read().unwrap()
                    .block(x, y, z)
                    .and_then(|state| ChestPair::from_half(at, state));
                let positions = pair.map_or([at, at], ChestPair::positions);
                if !positions.into_iter().all(|at| view.owner.owns(chunk(at))) {
                    return Ok(None);
                }
                let canonical = positions[0];
                if !self.blocks.contains_key(&canonical) {
                    let state = match endpoint::load_in_world(chunks, at, ctx, ground.in_place_java) {
                        Ok(state) => state,
                        Err(endpoint::Deferred::Busy) => None,
                        Err(loot) => {
                            if !self.current(chunks, ground.in_place_java) {
                                return Ok(None);
                            }
                            let state = loot.open(chunks, at, ctx, ground, dirty)?;
                            for key in positions.map(chunk) {
                                if let Some(data) = self.guarded.get_mut(&key) {
                                    *data = chunks[&key].chunk.read().unwrap().clone();
                                }
                            }
                            state
                        }
                    };
                    let Some(state) = state else { return Ok(None) };
                    self.add_block(at, state);
                }
                for key in positions.map(chunk) {
                    self.guard(chunks, key);
                }
                Ok(Some(Neighbor::Block(canonical)))
            }
            InventorySelection::Vehicle { id, uuid }
                if cart.is_none_or(|cart| cart.id != id) && !ground.hoppers_paused() =>
            {
                if let Some(i) = self.cargo.iter().position(|c| c.boat.id == id && c.boat.uuid == uuid)
                {
                    return Ok(Some(Neighbor::Vehicle(i)));
                }
                let cargo = vehicles::resolve(sim, &view.owner, chunks, id, uuid)?;
                Ok(cargo.map(|cargo| self.add_vehicle(cargo)))
            }
            _ => Ok(None),
        }
    }

    pub fn move_handler<'b>(
        &self,
        ctx: &'b Context<'_>,
        chunks: &'b Chunks,
        sim: Option<&'b mobs::Simulation>,
        hopper: Pos,
        cart: Option<&'b Boat>,
        neighbor: Neighbor,
    ) -> Handler<'b> {
        let (at, boat) = self.location(neighbor);
        Handler {
            events: ctx.events,
            sim,
            chunks,
            pos: hopper,
            cart,
            neighbor: at,
            boat: boat.cloned(),
        }
    }
}

pub(super) struct Handler<'a> {
    events: Option<(&'a InventoryMoveEvents, &'a Weak<TickWorld>)>,
    sim: Option<&'a mobs::Simulation>,
    chunks: &'a Chunks,
    pos: Pos,
    cart: Option<&'a Boat>,
    neighbor: Pos,
    boat: Option<Boat>,
}

impl hopper::Transfers for Handler<'_> {
    fn settings(&self) -> hopper::Settings {
        self.sim.map(|sim| sim.hopper_settings).unwrap_or_default()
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
            self.neighbor,
            (self.cart, self.boat.as_ref()),
            candidate,
        ) else {
            return u64::MAX;
        };
        handler(view)
    }

    fn moved(&mut self, candidate: MoveCandidate<'_>) -> InventoryMoveReply {
        dispatch_for(
            self.events,
            self.chunks,
            self.pos,
            self.neighbor,
            (self.cart, self.boat.as_ref()),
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
    let inventory = |at, other, slots: &[Option<crate::player_data::Item>]| {
        let (pos, partner) = if other
            && let Some([first, second]) = pair.map(ChestPair::positions)
        {
            (first, Some(second))
        } else {
            (at, None)
        };
        let vehicle = if other { vehicle } else { cart }.map(BoatInventory::from);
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
        source: inventory(from, !candidate.push, candidate.source),
        destination: inventory(into, candidate.push, candidate.destination),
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

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn hopper_search_routes_both_directions_through_the_selected_inventory() -> io::Result<()> {
    use std::sync::atomic::{AtomicBool, Ordering};

    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), TickRate::default())?;
    let roster = Roster::default();
    let hopper = [40, 70, 40];
    let above = [40, 71, 40];
    let below = [40, 69, 40];
    let replacement = [44, 70, 40];
    let empty = Arc::new(AtomicBool::new(false));
    let clear = empty.clone();
    let settings = PlaySettings {
        inventory_search_events: Some(Arc::new(move |event| {
            assert_eq!(event.hopper, hopper);
            assert_eq!(event.search, if event.destination { below } else { above });
            if clear.load(Ordering::Relaxed) {
                InventorySelection::Empty
            } else {
                InventorySelection::Block(replacement)
            }
        })),
        ..PlaySettings::default()
    };
    world.registry = Some(registry.clone());
    world.install_ground(
        dir.path(), registry.clone(), Default::default(), Default::default(),
    )?;
    world.time = Some(time::Time::start(dir.path(), &registry, &world, None)?);
    world.install_mobs(dir.path(), registry.clone(), roster.entities(), &settings, false)?;
    let (_view, _) = world.watch(CENTER)?;
    let simulation = world.mobs.clone();
    let ground = world.ground.clone();
    let owner = Arc::downgrade(&world.live);
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let put = |chunks: &Chunks, pos @ [x, y, z]: Pos, slot: Option<Item>| -> io::Result<()> {
            let loaded = &chunks[&chunk(pos)];
            let mut data = loaded.chunk.write().unwrap();
            let data = Arc::make_mut(&mut data);
            data.set_block(x, y, z, BlockState::new(HOPPER)
                .with_property("facing", "down").with_property("enabled", "true"))
                .map_err(io::Error::other)?;
            let mut state = Hopper::default();
            state.slots[0] = slot;
            data.set_hopper(x, y, z, &state, &registry)
        };
        put(chunks, hopper, Some(Item::new("stone", 2)?))?;
        put(chunks, above, Some(Item::new("emerald", 1)?))?;
        put(chunks, below, None)?;
        put(chunks, replacement, Some(Item::new("diamond", 2)?))?;
        let events: InventoryMoveEvents = Arc::new(move |event| {
            if event.push {
                assert_eq!(event.destination.pos, replacement);
            } else {
                assert_eq!(event.source.pos, replacement);
                assert_eq!(event.source.slots[1].as_ref().unwrap().id, "minecraft:stone");
            }
            InventoryMoveReply::Allow
        });
        let ctx = Context {
            registry: &registry,
            barrel_rows: 3,
            furnaces: None,
            brewing: None,
            events: Some((&events, &owner)),
            pickup_events: None,
        };
        let dirty = Dirty::default();
        let ticked = HashSet::new();
        let step = |chunks: &mut Chunks| ctx.step_visible(
            chunks, ground.get().unwrap(), &dirty, hopper, Phase::Tick(&ticked),
            simulation.get().map(|sim| (sim, None)),
        );
        let read = |chunks: &Chunks, pos @ [x, y, z]: Pos| {
            chunks[&chunk(pos)].chunk.read().unwrap().hopper(x, y, z, &registry)
        };
        step(chunks)?;
        let selected = read(chunks, replacement)?;
        assert_eq!(selected.slots[0], Some(Item::new("diamond", 1)?));
        assert_eq!(selected.slots[1], Some(Item::new("stone", 1)?));
        let result = read(chunks, hopper)?;
        assert_eq!(result.slots[0], Some(Item::new("stone", 1)?));
        assert_eq!(result.slots[1], Some(Item::new("diamond", 1)?));
        assert_eq!(read(chunks, above)?.slots[0], Some(Item::new("emerald", 1)?));
        assert!(read(chunks, below)?.slots.iter().all(Option::is_none));

        empty.store(true, Ordering::Relaxed);
        for _ in 0..result.cooldown {
            step(chunks)?;
        }
        assert_eq!(read(chunks, hopper)?.slots, result.slots);
        assert_eq!(read(chunks, replacement)?.slots, selected.slots);
        assert_eq!(read(chunks, above)?.slots[0], Some(Item::new("emerald", 1)?));
        assert!(read(chunks, below)?.slots.iter().all(Option::is_none));
        Ok(())
    })??;
    executor.shutdown().unwrap();
    Ok(())
}
