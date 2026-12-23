//! HopperBlockEntity.getEntityContainer samples one intersecting live
//! container when the block itself offers none. A vessel can cross a seam.
use super::*;
use crate::player_data::Item;
use crate::random::RandomSource;
use crate::registry::CollisionBox;

impl From<&Boat> for BoatInventory {
    fn from(boat: &Boat) -> Self {
        Self {
            id: boat.id,
            uuid: boat.uuid,
            kind: boat.kind,
            pose: boat.pose,
            passengers: boat.passengers(),
        }
    }
}

pub(super) struct Cargo {
    pub(super) boat: Boat,
    slots: Vec<Option<Item>>,
}

impl Cargo {
    pub(super) fn endpoint(&mut self) -> hopper::Endpoint<'_> {
        hopper::Endpoint::Plain(&mut self.slots)
    }

    pub(super) fn changed(&self) -> bool {
        self.boat.chest.as_deref() != Some(&self.slots)
    }
}

#[derive(Default)]
pub(super) struct Search {
    pub output: Option<Cargo>,
    pub input: Option<Cargo>,
}

impl Search {
    pub(super) fn present(&self) -> bool {
        self.output.is_some() || self.input.is_some()
    }

    pub(super) fn listeners(&self, active: bool) -> (Option<Boat>, Option<Boat>) {
        if !active {
            return (None, None);
        }
        let vehicle = |cargo: &Cargo| cargo.boat.clone();
        (
            self.output.as_ref().map(vehicle),
            self.input.as_ref().map(vehicle),
        )
    }

    fn changes(&self) -> impl Iterator<Item = &Cargo> {
        self.output
            .iter()
            .chain(self.input.iter())
            .filter(|cargo| cargo.changed())
    }

    pub(super) fn changed(&self) -> bool {
        self.changes().next().is_some()
    }

    pub(super) fn commit(&self, sim: &mobs::Simulation, ground: &ground::Ground) -> bool {
        commit(self.output.iter().chain(self.input.iter()), sim, ground)
    }
}

/// Validate every staged vehicle under one lock before updating cargo.
pub(super) fn commit<'a>(
    cargo: impl IntoIterator<Item = &'a Cargo> + Clone,
    sim: &mobs::Simulation,
    ground: &ground::Ground,
) -> bool {
    let mut groups = sim.boats.lock().unwrap();
    if ground.hoppers_paused() {
        return false;
    }
    for cargo in cargo.clone() {
        let before = &cargo.boat;
        let Some(current) = groups.get(&before.pose.chunk()).and_then(|group| {
            group.iter().find(|b| {
                b.id == before.id
                    && b.uuid == before.uuid
                    && b.pose == before.pose
                    && b.kind == before.kind
                    && b.enabled == before.enabled
            })
        }) else {
            return false;
        };
        if !matches!((&before.chest,&current.chest),(Some(a),Some(b)) if Arc::ptr_eq(a,b)) {
            return false;
        }
    }
    for cargo in cargo.into_iter().filter(|cargo| cargo.changed()) {
        let before = &cargo.boat;
        let current = groups
            .get_mut(&before.pose.chunk())
            .unwrap()
            .iter_mut()
            .find(|b| b.id == before.id)
            .unwrap();
        current.chest = Some(Arc::new(cargo.slots.clone()));
    }
    true
}

pub(super) fn resolve(
    sim: &mobs::Simulation,
    live: &TickWorld,
    chunks: &Chunks,
    id: i32,
    uuid: [u8; 16],
) -> io::Result<Option<Cargo>> {
    let boat = sim.boats.lock().unwrap().iter().find_map(|(&key, group)| {
        if !live.owns(key) || !chunks.get(&key).is_some_and(available) {
            return None;
        }
        group.iter().find(|boat| boat.id == id && boat.uuid == uuid && boat.chest.is_some()).cloned()
    });
    match boat {
        Some(boat) => load_cargo(sim, chunks, boat),
        None => Ok(None),
    }
}

pub(super) fn find(
    sim: &mobs::Simulation,
    live: &TickWorld,
    chunks: &Chunks,
    registry: &RegistrySnapshot,
    pos: Pos,
) -> io::Result<Option<Cargo>> {
    let center = pos.map(|c| f64::from(c) + 0.5);
    find_near(sim, live, chunks, registry, center, None, true)
}

pub(super) fn find_near(
    sim: &mobs::Simulation,
    live: &TickWorld,
    chunks: &Chunks,
    registry: &RegistrySnapshot,
    center: [f64; 3],
    except: Option<i32>,
    optimize_entities: bool,
) -> io::Result<Option<Cargo>> {
    let pos @ [x, y, z] = center.map(|c| c.floor() as i32);
    let Some(loaded) = chunks.get(&chunk(pos)).filter(|entry| available(entry)) else {
        return Ok(None);
    };
    {
        let data = loaded.chunk.read().unwrap();
        let Some(block) = data.block(x, y, z) else {
            return Ok(None);
        };
        // Never bypass a protected or unsupported block inventory.
        if *block.name() == "minecraft:composter"
            || registry
                .chunk_metadata(block)
                .is_none_or(|meta| meta.has_block_entity)
        {
            return Ok(None);
        }
        // CraftBlockType.isOccluding consults the default state's
        // conductor flag. Paper only optimizes attached-container lookups.
        if optimize_entities
            && sim.hopper_settings.ignore_occluding_blocks
            && registry
                .default_block_state(&block.name().to_string_lossy())
                .and_then(|id| registry.block_metadata(id))
                .is_some_and(|meta| meta.redstone_conductor)
        {
            return Ok(None);
        }
    }
    let area = CollisionBox {
        min: center.map(|v| v - 0.5),
        max: center.map(|v| v + 0.5),
    };
    // A moving hopper can be offset from the center of its cell.
    let range = |v: i32| (v.saturating_sub(2) >> 4)..=(v.saturating_add(2) >> 4);
    let mut candidates = Vec::new();
    {
        let groups = sim.boats.lock().unwrap();
        for cz in range(z) {
            for cx in range(x) {
                let key = ChunkPos::new(cx, cz);
                let Some(group) = groups.get(&key) else {
                    continue;
                };
                if live.owns(key) && chunks.get(&key).is_some_and(available) {
                    candidates.extend(
                        group
                            .iter()
                            .filter(|boat| {
                                Some(boat.id) != except
                                    && boat.chest.is_some()
                                    && boat.body().intersects_entity(&area)
                            })
                            .cloned(),
                    );
                }
            }
        }
    }
    let index = match candidates.len() {
        0 => return Ok(None),
        1 => 0,
        count => reward_random()?.next_bounded(count as i32) as usize,
    };
    load_cargo(sim, chunks, candidates.swap_remove(index))
}

fn load_cargo(sim: &mobs::Simulation, chunks: &Chunks, mut boat: Boat) -> io::Result<Option<Cargo>> {
    if !sim.unpack_cart(chunks, &mut boat)? {
        return Ok(None);
    }
    let slots = boat.chest.as_deref().unwrap().clone();
    Ok(Some(Cargo { boat, slots }))
}

impl Context<'_> {
    /// Run once on the owner after vehicle movement. Taking a fresh snapshot
    /// per id lets two carts in the same column observe the previous transfer.
    pub(super) fn tick_carts(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        sim: &mobs::Simulation,
        ground: &ground::Ground,
        dirty: &Dirty,
    ) -> io::Result<()> {
        if ground.hoppers_paused() {
            return Ok(());
        }
        let mut work = Vec::new();
        {
            let groups = sim.boats.lock().unwrap();
            for (&key, group) in groups.iter() {
                if !chunks.get(&key).is_some_and(available)
                    || !live.owns(key)
                    || !live
                        .chunk_state(key)
                        .is_some_and(|s| s.status == FullChunkStatus::EntityTicking)
                {
                    continue;
                }
                for b in group {
                    if b.kind == Boat::HOPPER_CART && b.enabled {
                        work.push((b.id, key, b.uuid));
                    }
                }
            }
        }
        work.sort_unstable_by_key(|entry| entry.0);
        for (id, key, uuid) in work {
            let cart = sim.boats.lock().unwrap().get(&key).and_then(|group| {
                group
                    .iter()
                    .find(|b| b.id == id && b.uuid == uuid && b.enabled)
                    .cloned()
            });
            if let Some(cart) = cart
                && let Err(err) = self.suck(chunks, live, sim, ground, dirty, cart)
                && err.kind() != io::ErrorKind::WouldBlock
            {
                return Err(err);
            }
        }
        Ok(())
    }

    fn suck(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        sim: &mobs::Simulation,
        ground: &ground::Ground,
        dirty: &Dirty,
        cart: Boat,
    ) -> io::Result<()> {
        let Some(slots) = cart.chest.as_deref().filter(|slots| slots.len() == 5) else {
            return Ok(());
        };
        let [x, y, z] = cart.pose.pos;
        let pos = [x, y + 0.5, z].map(|v| v.floor() as i32);
        let center = [x, y + 1.5, z];
        let above @ [ax, ay, az] = center.map(|v| v.floor() as i32);
        let key = cart.pose.chunk();
        if !chunks.get(&key).is_some_and(available) {
            return Ok(());
        }
        let source = match endpoint::load(chunks, above, self) {
            Ok(value) => value,
            Err(waiting) => {
                let Some(state) = waiting.open(chunks, above, self, ground, dirty)? else {
                    return Ok(());
                };
                Some(state)
            }
        };
        let before = chunks[&key].chunk.read().unwrap().clone();
        let input = if source.is_none() {
            find_near(
                sim,
                live,
                chunks,
                self.registry,
                center,
                Some(cart.id),
                false,
            )?
        } else {
            None
        };
        let open = source.is_none()
            && input.is_none()
            && before.block(ax, ay, az).is_none_or(|state| {
                *state.name() != "minecraft:composter"
                    && self
                        .registry
                        .chunk_metadata(state)
                        .is_some_and(|meta| !meta.has_block_entity)
            });
        let mut next = Hopper::default();
        next.slots.clone_from_slice(slots);
        let mut inventories = moves::Neighbors::default();
        inventories.guarded.insert(key, before);
        let original = source.map(|state| inventories.add_block(above, state))
            .or_else(|| input.map(|cargo| inventories.add_vehicle(cargo)));
        let neighbor = inventories.search(
            self, chunks, ground, dirty, Some(sim), pos, Some(&cart), above, false, original,
        )?;
        let open = open || original.is_some() && neighbor.is_none();
        if let Some(neighbor) = neighbor {
            let mut handler = inventories.move_handler(self, chunks, Some(sim), pos, Some(&cart), neighbor);
            let from = inventories.endpoint(neighbor, false);
            let consumed = hopper::cart_pull(from, &mut next.slots, self.registry, &mut handler)?;
            if !inventories.current(chunks, ground.in_place_java) {
                return Ok(());
            }
            let mut staged = BTreeMap::new();
            let mut signals = Vec::new();
            let mut changes = Vec::new();
            if let moves::Neighbor::Block(at) = neighbor
                && let Some(block) = inventories.blocks.get(&at).filter(|s| s.changed())
            {
                endpoint::write(chunks, &mut staged, &mut signals, &mut changes, at, block, self)?;
            }
            let cart_after = Cargo { boat: cart.clone(), slots: next.slots.to_vec() };
            let cargo = inventories.cargo.iter().chain(std::iter::once(&cart_after));
            if cargo.clone().any(Cargo::changed) || !staged.is_empty() {
                if !commit(cargo, sim, ground) {
                    return Ok(());
                }
                publish(chunks, dirty, staged, &signals, &changes);
                if cart_after.changed() {
                    return Ok(());
                }
            }
            if consumed {
                return Ok(());
            }
        }
        // In Java a failed pull still scans the inflated minecart hull.
        // The additional area above is used only if there's no container.
        ground.pickup_area(
            chunks,
            ground::HopperPickup::Cart(&cart, open),
            &mut next,
            self.pickup_events,
            |chunks, after| {
                if !chunks.get(&key).is_some_and(available) {
                    return Err(io::ErrorKind::WouldBlock.into());
                }
                let transfer = Search {
                    output: Some(Cargo {
                        boat: cart.clone(),
                        slots: after.slots.to_vec(),
                    }),
                    input: None,
                };
                if transfer.commit(sim, ground) {
                    Ok(())
                } else {
                    Err(io::ErrorKind::WouldBlock.into())
                }
            },
        )?;
        Ok(())
    }
}
