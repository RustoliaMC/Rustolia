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
    boat: Boat,
    slots: Vec<Option<Item>>,
}

impl Cargo {
    pub(super) fn endpoint(&mut self) -> hopper::Endpoint<'_> {
        hopper::Endpoint::Plain(&mut self.slots)
    }

    fn changed(&self) -> bool {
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

    pub(super) fn shared(&self) -> bool {
        matches!((&self.output,&self.input), (Some(a), Some(b)) if a.boat.id == b.boat.id)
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

    /// Match save_ground_and_chunks: either our vehicle update precedes
    /// the boat snapshot and Dirty waits for this owner to finish, or
    /// the checkpoint pause defers both halves. Ground pickup may already
    /// hold its item mutex here. Do not enter callbacks or take reward locks.
    pub(super) fn commit(&self, sim: &mobs::Simulation, ground: &ground::Ground) -> bool {
        let mut groups = sim.boats.lock().unwrap();
        if ground.hoppers_paused() {
            return false;
        }
        for cargo in self.output.iter().chain(self.input.iter()) {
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
        for cargo in self.changes() {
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
    let mut boat = candidates.swap_remove(index);
    if !sim.unpack_cart(&mut boat)? {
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
        let mut source = match endpoint::load(chunks, above, self) {
            Ok(value) => value,
            Err(waiting) => {
                let Some(state) = waiting.open(chunks, above, self, ground, dirty)? else {
                    return Ok(());
                };
                Some(state)
            }
        };
        let before = chunks[&key].chunk.read().unwrap().clone();
        let mut input = if source.is_none() {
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
        let other = input
            .as_ref()
            .map(|c| &c.boat)
            .filter(|_| {
                self.events.is_some()
                    || sim.inventory_search_events.is_some()
                    || sim.inventory_prepare_events.is_some()
            })
            .cloned();
        let mut handler = moves::Handler::new(self.events, Some(sim), chunks, pos);
        handler.cart = Some(&cart);
        handler.input = Some((above, other.as_ref()));
        let from = source
            .as_mut()
            .map(|v| v.endpoint(false))
            .or_else(|| input.as_mut().map(Cargo::endpoint));
        let allow = handler.search(false, from.as_ref().map(hopper::Endpoint::slots));
        let open = open || handler.denied_input;
        if allow && let Some(from) = from {
            let consumed = hopper::cart_pull(from, &mut next.slots, self.registry, &mut handler)?;
            let mut staged = BTreeMap::new();
            let mut signals = Vec::new();
            let mut changes = Vec::new();
            if !chunks
                .get(&key)
                .is_some_and(|v| available(v) && Arc::ptr_eq(&before, &v.chunk.read().unwrap()))
            {
                return Ok(());
            }
            if let Some(block) = source.as_ref().filter(|s| s.changed()) {
                endpoint::write(
                    chunks,
                    &mut staged,
                    &mut signals,
                    &mut changes,
                    above,
                    block,
                    self,
                )?;
            }
            let transfer = Search {
                output: Some(Cargo {
                    boat: cart.clone(),
                    slots: next.slots.to_vec(),
                }),
                input,
            };
            if transfer.changed() || !staged.is_empty() {
                if !transfer.commit(sim, ground) {
                    return Ok(());
                }
                publish(chunks, dirty, staged, &signals, &changes);
                // A listener may mutate a source on a refused pull. Never
                // reuse a pre-change vehicle snapshot to debit another item.
                if transfer.output.as_ref().is_some_and(Cargo::changed) {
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
