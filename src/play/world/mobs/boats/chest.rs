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

    pub fn inventory_in_range(&self, eye: [f64; 3], creative: bool) -> bool {
        let body = self.body();
        let distance = (0..3)
            .map(|i| {
                let d = eye[i] - eye[i].clamp(body.min[i], body.max[i]);
                d * d
            })
            .sum::<f64>();
        // ContainerEntity.isChestVehicleStillValid adds four to normal entity reach.
        let reach = if creative { 9. } else { 7. };
        distance < reach * reach
    }
}

impl Simulation {
    /// ContainerEntity.unpackChestVehicleLootTable is shared by manual and
    /// automatic access. Publish a fresh inventory even when the roll is
    /// empty so a transfer cannot commit against the unexpanded snapshot.
    pub(in crate::play::world) fn unpack_cart(&self, boat: &mut Boat) -> io::Result<bool> {
        let Some(roll) = boat.loot else {
            return Ok(true);
        };
        let key = boat.pose.chunk();
        if !self.owner.upgrade().is_some_and(|owner| owner.owns(key)) {
            return Ok(false);
        }
        // Only the cart owner can enter here. The template consumes no
        // world reads or event callbacks. Check the id, seed and position
        // before advancing even the rare zero-seed named sequence.
        let mut groups = self.boats.lock().unwrap();
        let Some(cart) = groups.get_mut(&key).and_then(|group| {
            group.iter_mut().find(|b| {
                b.id == boat.id
                    && b.uuid == boat.uuid
                    && b.pose == boat.pose
                    && b.loot == Some(roll)
            })
        }) else {
            return Ok(false);
        };
        let pos = cart.pose.pos.map(|c| c.floor() as i32);
        let items = self.treasure.roll(roll, pos, &self.registry)?;
        if items.len() != crate::chunk::CHEST_SLOTS {
            return Err(invalid("invalid minecart loot capacity"));
        }
        cart.chest = Some(Arc::new(items));
        cart.loot = None;
        boat.chest.clone_from(&cart.chest);
        boat.loot = None;
        Ok(true)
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
        spectator: bool,
    ) -> io::Result<Option<(Boat, Option<&'static str>)>> {
        let (id, uuid) = (expected.id, expected.uuid);
        let center = view.center;
        if expected.loot.is_none() {
            return Ok(self
                .find_boat(center, id)
                .filter(|boat| boat.uuid == uuid && boat.loot.is_none())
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
            let Some((eye, creative)) = sim.players.chest_viewer(player, profile) else {
                return claim.respond(None);
            };
            let Some(mut boat) = sim.find_boat(center, id) else {
                return claim.respond(None);
            };
            if boat.uuid != uuid
                || !boat.inventory_in_range(eye, creative)
                || !chunks
                    .get(&boat.pose.chunk())
                    .is_some_and(|c| sim.gameplay_editable(c))
            {
                return claim.respond(None);
            }
            claim.commit(|| {
                let generated = boat.loot.map(|roll| roll.table.key());
                Ok(sim.unpack_cart(&mut boat)?.then_some((boat, generated)))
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
            let Some((eye, creative)) = sim.players.chest_viewer(player, profile) else {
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
                || !boat.inventory_in_range(eye, creative)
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
