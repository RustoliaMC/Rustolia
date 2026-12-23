//! ContainerEntity inventory contents belong to the vehicle, not its passengers.
use super::*;

type Inventory = Vec<Option<Item>>;

impl Boat {
    pub(in crate::play::world) fn container_size(kind: &str) -> Option<usize> {
        if kind == Self::HOPPER_CART {
            Some(5)
        } else if kind.ends_with("_chest_boat")
            || matches!(kind, "minecraft:bamboo_chest_raft" | Self::CHEST_CART)
        {
            Some(crate::chunk::CHEST_SLOTS)
        } else {
            None
        }
    }

    pub fn inventory_in_range(&self, eye: [f64; 3], reach: f64) -> bool {
        game::entity_in_reach(eye, self.body(), reach)
    }
}

impl Simulation {
    /// ContainerEntity.unpackChestVehicleLootTable is shared by manual and
    /// automatic access. Publish a fresh inventory even when the roll is
    /// empty so a transfer cannot commit against the unexpanded snapshot.
    pub(in crate::play::world) fn unpack_cart(&self, boat: &mut Boat) -> io::Result<bool> {
        self.unpack_cart_for(boat, None).map(|(live, _)| live)
    }

    fn unpack_cart_for(
        &self,
        boat: &mut Boat,
        player: Option<[u8; 16]>,
    ) -> io::Result<(bool, Option<&'static str>)> {
        let Some(roll) = boat.loot.or_else(|| {
            let uuid = player?;
            let (roll, data) = boat.loot_refill.as_ref()?;
            self.treasure.can_refill(data, uuid).then_some(*roll)
        }) else {
            return Ok((true, None));
        };
        let key = boat.pose.chunk();
        if !self.owner.upgrade().is_some_and(|owner| owner.owns(key)) {
            return Ok((false, None));
        }
        // Check the published revision before advancing a loot sequence.
        let mut groups = self.boats.lock().unwrap();
        let Some(cart) = groups.get_mut(&key).and_then(|group| {
            group.iter_mut().find(|b| {
                b.id == boat.id
                    && b.uuid == boat.uuid
                    && b.pose == boat.pose
                    && b.loot == boat.loot
                    && b.loot_refill == boat.loot_refill
            })
        }) else {
            return Ok((false, None));
        };
        let settings = self.treasure.lootable_settings();
        let mut generated = roll;
        let metadata = if settings.auto_replenish {
            if settings.reset_seed {
                generated.seed = 0;
            }
            let previous = cart.loot_refill.as_ref().map(|(_, data)| (**data).clone());
            Some((
                generated,
                Arc::new(self.treasure.record_fill(settings, previous, player)?),
            ))
        } else {
            None
        };
        let pos = cart.pose.pos.map(|c| c.floor() as i32);
        let items = self.treasure.roll(generated, pos, &self.registry)?;
        if items.len() != crate::chunk::CHEST_SLOTS {
            return Err(invalid("invalid minecart loot capacity"));
        }
        if cart.loot.is_some() {
            cart.chest = Some(Arc::new(items));
        } else if let Some(chest) = &mut cart.chest {
            for (slot, item) in Arc::make_mut(chest)
                .iter_mut()
                .filter(|slot| slot.is_none())
                .zip(items.into_iter().flatten())
            {
                *slot = Some(item);
            }
        }
        cart.loot = None;
        cart.loot_refill = metadata;
        boat.chest.clone_from(&cart.chest);
        boat.loot = None;
        boat.loot_refill.clone_from(&cart.loot_refill);
        Ok((true, Some(roll.table.key())))
    }
}

impl World {
    /// MinecartChest and AbstractChestBoat notify guards and emit a
    /// vibration after openMenu succeeds. MinecartHopper inherits the
    /// plain container behavior, which does neither on open.
    pub(in crate::play) fn chest_vehicle_event(
        &self,
        view: &View,
        player: i32,
        id: i32,
        uuid: [u8; 16],
        opening: bool,
    ) -> io::Result<()> {
        if self.copied() && !self.in_place_java() {
            return Ok(());
        }
        let center = view.center;
        let mobs = self.mobs.clone();
        self.call(center, move |chunks| {
            let Some(sim) = mobs.get() else { return };
            let Some(current) = sim.find_boat(center, id) else {
                return;
            };
            if current.uuid != uuid
                || current.kind == Boat::HOPPER_CART
                || !chunks
                    .get(&current.pose.chunk())
                    .is_some_and(|loaded| sim.gameplay_editable(loaded))
            {
                return;
            }
            let event = if opening {
                "minecraft:container_open"
            } else {
                "minecraft:container_close"
            };
            sim.vehicle_event(chunks, current.pose.pos, event, player);
            if opening {
                sim.anger_piglins(chunks, player, true);
            }
        })
    }

    pub(in crate::play) fn open_boat_contents(
        &self,
        view: &View,
        actor: &roster::Slot,
        expected: &Boat,
        eye: [f64; 3],
        reach: f64,
        spectator: bool,
    ) -> io::Result<Option<(Boat, Option<&'static str>)>> {
        let (id, uuid) = (expected.id, expected.uuid);
        let center = view.center;
        if expected.loot.is_none() && (spectator || expected.loot_refill.is_none()) {
            return Ok(self
                .find_boat(center, id)
                .filter(|boat| {
                    boat.uuid == uuid && boat.loot.is_none() && boat.inventory_in_range(eye, reach)
                })
                .map(|boat| (boat, None)));
        }
        // AbstractMinecartContainer.createMenu refuses spectators while
        // a loot table is pending, but permits inspection after discovery.
        if spectator || (self.copied() && !self.in_place_java()) || self.ground.get().is_none() {
            return Ok(None);
        }
        let simulation = self.mobs.clone();
        let player = actor.id;
        let profile = actor.profile_id;
        self.ground_call(view, Some(actor), move |_, chunks, claim| {
            let Some(sim) = simulation.get() else {
                return claim.respond(None);
            };
            let Some((eye, _)) = sim.players.chest_viewer(player, profile) else {
                return claim.respond(None);
            };
            let Some(mut boat) = sim.find_boat(center, id) else {
                return claim.respond(None);
            };
            if boat.uuid != uuid
                || !boat.inventory_in_range(eye, reach)
                || !chunks
                    .get(&boat.pose.chunk())
                    .is_some_and(|c| sim.gameplay_editable(c))
            {
                return claim.respond(None);
            }
            claim.commit(|| {
                let (live, generated) = sim.unpack_cart_for(&mut boat, Some(profile))?;
                Ok(live.then_some((boat, generated)))
            })
        })
    }

    /// Use the same attachment claim as ground pickups. If a second viewer,
    /// region transition or destruction superseded the menu, decline the entire
    /// exchange before the caller commits the paired player inventory.
    pub(in crate::play) fn write_boat_contents(
        &self,
        view: &View,
        actor: &roster::Slot,
        id: i32,
        reach: f64,
        uuid: [u8; 16],
        expected: Inventory,
        slots: Inventory,
    ) -> io::Result<bool> {
        if (self.copied() && !self.in_place_java())
            || self.ground.get().is_none()
            || slots.len() != expected.len()
        {
            return Ok(false);
        }
        let simulation = self.mobs.clone();
        let Some(sim) = simulation.get() else {
            return Ok(false);
        };
        for item in slots.iter().flatten() {
            if item.map_post_processing().is_some()
                || crate::drops::stack_limit(item, &sim.registry).is_err()
            {
                return Ok(false);
            }
        }
        let center = view.center;
        let player = actor.id;
        let profile = actor.profile_id;
        let owner = self.live.clone();
        self.ground_call(view, Some(actor), move |_, chunks, claim| {
            let sim = simulation.get().unwrap();
            let Some((eye, _)) = sim.players.chest_viewer(player, profile) else {
                return claim.respond(false);
            };
            let Some(boat) = sim.find_boat(center, id) else {
                return claim.respond(false);
            };
            let pos = boat.pose.chunk();
            if boat.uuid != uuid
                || Boat::container_size(boat.kind) != Some(slots.len())
                || !owner.owns(pos)
                || !chunks
                    .get(&pos)
                    .is_some_and(|loaded| sim.gameplay_editable(loaded))
                || !boat.inventory_in_range(eye, reach)
            {
                return claim.respond(false);
            }
            let _checkpoint = sim.rewards.read().unwrap();
            claim.commit(|| {
                let mut groups = sim.boats.lock().unwrap();
                let Some(current) = groups
                    .get_mut(&pos)
                    .and_then(|group| group.iter_mut().find(|b| b.id == id && b.uuid == uuid))
                else {
                    return Ok(false);
                };
                if current.loot.is_some() || current.chest.as_deref() != Some(&expected) {
                    return Ok(false);
                }
                current.chest = Some(Arc::new(slots));
                Ok(true)
            })
        })
    }
}
