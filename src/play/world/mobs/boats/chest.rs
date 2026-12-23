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
    pub(in crate::play::world) fn unpack_cart(&self, chunks: &Chunks, boat: &mut Boat) -> io::Result<bool> {
        self.unpack_cart_for(chunks, boat, None, true).map(|(live, _)| live)
    }

    pub(super) fn prepare_cargo_drop(&self, chunks: &Chunks, boat: &mut Boat) -> io::Result<bool> {
        self.unpack_cart_for(chunks, boat, None, false).map(|(live, _)| live)
    }

    fn unpack_cart_for(
        &self,
        chunks: &Chunks,
        boat: &mut Boat,
        player: Option<(i32, [u8; 16])>,
        publish: bool,
    ) -> io::Result<(bool, Option<String>)> {
        let Some(roll) = boat.loot.as_ref().or_else(|| {
            let (_, uuid) = player?;
            let (roll, data) = boat.loot_refill.as_ref()?;
            self.treasure.can_refill(data, uuid).then_some(roll)
        }) else {
            return Ok((true, None));
        };
        let key = boat.pose.chunk();
        if !self.owner.upgrade().is_some_and(|owner| owner.owns(key)) {
            return Ok((false, None));
        }
        let Some(data) = chunks.get(&key).map(|loaded| loaded.chunk.read().unwrap().clone()) else {
            return Ok((false, None));
        };
        let matches = |b: &Boat| {
            b.id == boat.id && b.uuid == boat.uuid && (!publish || b.pose == boat.pose)
                && b.loot == boat.loot && b.loot_refill == boat.loot_refill
                && b.chest.as_ref().zip(boat.chest.as_ref())
                    .is_some_and(|(a, b)| Arc::ptr_eq(a, b))
        };
        // A hull can reach a neighboring column during a tick before its
        // published snapshot moves. Only staged drops may use that snapshot.
        let published = {
            let groups = self.boats.lock().unwrap();
            if groups.get(&key).is_some_and(|group| group.iter().any(&matches)) {
                Some(key)
            } else if !publish {
                groups.iter().find_map(|(&column, group)| group.iter().any(&matches).then_some(column))
            } else {
                None
            }
        };
        let Some(published) = published else {
            return Ok((false, None));
        };
        let settings = self.treasure.lootable_settings();
        let mut generated = roll.clone();
        let metadata = if settings.auto_replenish {
            if settings.reset_seed {
                generated.seed = 0;
            }
            let previous = boat.loot_refill.as_ref().map(|(_, data)| (**data).clone());
            Some((
                generated.clone(),
                Arc::new(self.treasure.record_fill(settings, previous, player.map(|(_, uuid)| uuid))?),
            ))
        } else {
            None
        };
        let holder = crate::play::MoveInventory {
            pos: boat.pose.pos.map(|c| c.floor() as i32),
            partner: None,
            slots: boat.chest.as_ref().unwrap().as_ref().clone(),
            vehicle: Some(crate::play::BoatInventory {
                id: boat.id,
                uuid: boat.uuid,
                kind: boat.kind,
                pose: boat.pose,
                passengers: boat.passengers(),
            }),
        };
        let opener = player.and_then(|(id, uuid)| self.players.loot_player(uuid).filter(|p| p.id == id));
        let source = player.map(|(id, _)| (id, opener.as_ref().map_or(0., |p| p.luck)));
        let items = self.treasure.vehicle_slots(
            &data,
            &generated,
            &self.registry,
            source,
            treasure::VehicleLoot {
                holder: &holder,
                opener: opener.as_ref(),
                dimension: self.dimension.id(),
            },
        )?;
        let mut groups = self.boats.lock().unwrap();
        let Some(cart) = groups.get_mut(&published).and_then(|group| group.iter_mut().find(|b| matches(b))) else {
            return Ok((false, None));
        };
        let chest = Arc::make_mut(boat.chest.as_mut().unwrap());
        for (slot, item) in chest.iter_mut().filter(|slot| slot.is_none()).zip(items) {
            *slot = item;
        }
        let table = roll.table.clone();
        boat.loot = None;
        boat.loot_refill = metadata;
        if publish {
            cart.chest.clone_from(&boat.chest);
            cart.loot = None;
            cart.loot_refill.clone_from(&boat.loot_refill);
        }
        Ok((true, Some(table)))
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
    ) -> io::Result<Option<(Boat, Option<String>)>> {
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
                let (live, generated) = sim.unpack_cart_for(chunks, &mut boat, Some((player, profile)), true)?;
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

#[test]
fn deferred_vehicle_loot_applies_edits_and_cancellation_once_at_real_capacity() -> io::Result<()> {
    use super::super::live_loot_tests::{COLUMN, world};
    use crate::loot::treasure::{ChestRoll, ChestTable};
    let root = tempfile::tempdir()?;
    crate::datapack::tests::write_pack(root.path(), "cargo", None, &[(
        "test/loot_table/cargo.json",
        r#"{"type":"minecraft:chest","pools":[{"rolls":1,"entries":[{"type":"minecraft:item","name":"minecraft:diamond"}]}]}"#,
    )])?;
    let (mut world, executor, _roster) = world(root.path(), &[], PlaySettings::default())?;
    world.loot = world.mobs.get().unwrap().loot.clone();
    assert!(world.loot.as_ref().unwrap().contains_datapack_table("test:cargo"));
    world.install_chest_enchantments(world.registry.as_ref().unwrap())?;
    let calls = Arc::new(Mutex::new(Vec::new()));
    world.treasure.install_loot_event(&world.live, &world.datapacks, Arc::new({
        let calls = calls.clone();
        move |event, items| {
            let inventory = event.vehicle.unwrap();
            let vehicle = inventory.vehicle.as_ref().unwrap();
            if vehicle.kind == Boat::HOPPER_CART {
                assert_eq!(event.table, "test:cargo");
                assert!(event.definition.is_some());
                assert_eq!(items, vec![Item::new("diamond", 1).unwrap()]);
            } else {
                assert_eq!(event.table, ChestTable::Dungeon.key());
            }
            assert_eq!(event.pos, vehicle.pose.pos.map(|axis| axis.floor() as i32));
            assert_eq!(event.source, None);
            assert_eq!(inventory.slots.len(), Boat::container_size(vehicle.kind).unwrap());
            assert!(inventory.slots.iter().all(Option::is_none));
            assert!(!items.is_empty());
            calls.lock().unwrap().push(vehicle.kind);
            (vehicle.kind != Boat::CHEST_CART).then(|| vec![Item::new("emerald", 1).unwrap()])
        }
    }));
    let (view, _) = world.watch(COLUMN)?;
    let residents = world.mobs.clone();
    world.call(COLUMN, move |chunks| -> io::Result<()> {
        let sim = residents.get().unwrap();
        for (index, kind) in ["minecraft:oak_chest_boat", Boat::CHEST_CART, Boat::HOPPER_CART].into_iter().enumerate() {
            let pose = EntityPose { pos: [2.5 + index as f64, 65., 8.5], ..Default::default() };
            let mut uuid = [index as u8; 16];
            uuid[6] = 0x40;
            uuid[8] = 0x80;
            let mut boat = Boat::new(sim.allocate()?, uuid, kind, pose);
            let table = if kind == Boat::HOPPER_CART { "test:cargo" } else { ChestTable::Dungeon.key() };
            boat.loot = Some(ChestRoll { table: table.into(), seed: 42 });
            let saved = boat.saved_vehicle()?;
            boat = Boat::from_record(boat.id, &saved, false)?;
            assert_eq!(boat.loot.as_ref().unwrap().table, table);
            sim.boats.lock().unwrap().entry(COLUMN).or_default().push(boat.clone());
            assert!(sim.unpack_cart(chunks, &mut boat)?);
            let live = sim.find_boat(COLUMN, boat.id).unwrap();
            assert!(live.loot.is_none());
            assert_eq!(live.chest.as_ref().unwrap().len(), Boat::container_size(kind).unwrap());
            let want = if kind == Boat::CHEST_CART { vec![] } else { vec![Item::new("emerald", 1)?] };
            assert_eq!(live.chest.unwrap().iter().flatten().cloned().collect::<Vec<_>>(), want);
            assert!(sim.unpack_cart(chunks, &mut boat)?);
        }
        Ok(())
    })??;
    assert_eq!(*calls.lock().unwrap(), ["minecraft:oak_chest_boat", Boat::CHEST_CART, Boat::HOPPER_CART]);
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}
