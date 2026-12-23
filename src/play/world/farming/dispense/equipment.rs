//! EquipmentDispenseItemBehavior. Player inventory lives on the connection,
//! so an offer is conditional on the original dispenser still being current.
use super::*;
use crate::play::PlateEntity;
use crate::registry::CollisionBox;

const CHEST: &str = "minecraft:chest";

pub(super) fn can_dispense(stack: &Item, registry: &RegistrySnapshot) -> bool {
    stack.id == CHEST
        || stack.equippable(registry).is_some_and(|gear| gear.dispensable)
}

#[derive(Clone)]
pub(in crate::play) struct Wear {
    pub item: Item,
    replacement: Option<Item>,
    detached: bool,
    pub ordinal: usize,
    pub bounds: CollisionBox,
    pub pos: Pos,
    face: usize,
    slot: usize,
    source: Weak<ChunkData>,
    created: Instant,
}

impl Wear {
    pub(in crate::play) fn worn(&self) -> &Item {
        self.replacement.as_ref().unwrap_or(&self.item)
    }

    pub(in crate::play) fn replaced(&self) -> bool {
        self.replacement.is_some()
    }

    pub(in crate::play::world) fn debit(
        &self,
        sim: &mobs::Simulation,
        chunks: &Chunks,
        live: &TickWorld,
    ) -> io::Result<Option<Arc<ChunkData>>> {
        let in_place_java = sim
            .circuit
            .upgrade()
            .is_some_and(|circuit| circuit.get().is_some_and(|power| power.in_place_java));
        for key in [cell(self.pos), cell(offset(self.pos, self.face))] {
            if !live.owns(key)
                || chunks.get(&key).is_none_or(|l| {
                    (l.copied && !in_place_java) || !l.editable || l.writing.strong_count() != 0
                })
            {
                return Ok(None);
            }
        }
        let Some(mut stage) = self.source.upgrade() else {
            return Ok(None);
        };
        if !Arc::ptr_eq(&stage, &chunks[&cell(self.pos)].chunk.read().unwrap()) {
            return Ok(None);
        }
        if self.detached {
            return Ok(Some(stage));
        }
        let grid = StorageGrid::DISPENSER;
        let mut slots = grid.read(&stage, self.pos, &sim.registry)?;
        let Some(stack) = slots[self.slot].as_mut() else {
            return Ok(None);
        };
        if stack.id != self.item.id
            || stack.components() != self.item.components()
            || stack.count == 0
        {
            return Ok(None);
        }
        if self.replaced() {
            return Ok(Some(stage));
        }
        stack.count -= 1;
        if stack.count == 0 {
            slots[self.slot] = None;
        }
        Ok(grid
            .write(Arc::make_mut(&mut stage), self.pos, &slots, &sim.registry)?
            .then_some(stage))
    }

    pub(in crate::play::world) fn commit(
        &self,
        sim: &mobs::Simulation,
        chunks: &mut Chunks,
        stage: Arc<ChunkData>,
    ) {
        let key = cell(self.pos);
        let loaded = chunks.get_mut(&key).unwrap();
        if !self.replaced() && !self.detached {
            *loaded.chunk.write().unwrap() = stage;
            sim.dirty.mark(key, loaded);
            loaded.container_changed(self.pos);
        }
        loaded.effects.level_event(self.pos, 1000);
        loaded
            .effects
            .level_event_data(self.pos, 2000, self.face as u32);
    }
}

fn same_handler(before: &Item, after: &Item, registry: &RegistrySnapshot) -> bool {
    let special = |item: &Item| matches!(item.id.as_str(), CHEST | PUMPKIN | SKULL);
    after.count > 0
        && ((before.id == after.id && special(before))
            || (!special(before)
                && !special(after)
                && !super::registered_behavior(after)
                && after.equippable(registry).is_some()))
}

impl Device<'_> {
    fn chain_default(
        &self,
        sim: &mobs::Simulation,
        chunks: &Chunks,
        ground: &ground::Ground,
        live: &Arc<TickWorld>,
        mut item: Item,
        effects: u8,
    ) -> io::Result<()> {
        let source = &chunks[&cell(self.pos)];
        let current = || Arc::ptr_eq(&source.chunk.read().unwrap(), self.source);
        if !current() {
            return Ok(());
        }
        if item.count == 0 {
            self.effects(chunks, true);
            return Ok(());
        }
        let (start, velocity) = motion(self.pos, self.face)?;
        let key = cell(start.map(|value| value.floor() as i32));
        if !live.owns(key)
            || chunks.get(&key).is_none_or(|loaded| !loaded.editable)
            || !ground.writable_entities(key)
        {
            return Ok(());
        }
        item.count = 1;
        let reply = sim
            .dispense_events
            .as_ref()
            .map_or(DispenseReply::Allow, |event| {
                event(DispenseEvent {
                    pos: self.pos,
                    owner: live.clone(),
                    chunk: self.source.clone(),
                    action: DispenseAction::Dispense {
                        item: item.clone(),
                        velocity,
                    },
                })
            });
        let drop = match reply {
            DispenseReply::Allow => Some((item, velocity)),
            DispenseReply::Replace { item, velocity }
                if item.count == 1
                    && item.map_post_processing().is_none()
                    && item.equippable(&sim.registry).is_none()
                    && !super::supported(&item, &sim.registry)
                    && velocity.iter().all(|v| v.is_finite() && v.abs() <= 16.) =>
            {
                Some((item, velocity))
            }
            _ => None,
        };
        if let Some((item, velocity)) = drop
            && current()
        {
            let mut drops = ground.prepare(chunks, ground::Source::Mob(start), vec![item])?;
            drops[0].dispensed(velocity);
            let _ = ground.dispense(drops);
        }
        for _ in 0..effects {
            self.effects(chunks, true);
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn equip(
        &self,
        farm: Scheduled<'_>,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        power: &circuit::Simulation,
        live: &Arc<TickWorld>,
        stack: &Item,
        chain_depth: u8,
    ) -> io::Result<Outcome> {
        let sim = farm.sim;
        let mut item = stack.clone();
        item.count = 1;
        let min = offset(self.pos, self.face).map(f64::from);
        let ordinal = crate::menu::metadata(&sim.registry, &item)?
            .equipment_slot
            .map_or(usize::MAX, usize::from);
        let request = Wear {
            item,
            replacement: None,
            detached: chain_depth != 0,
            ordinal,
            bounds: CollisionBox {
                min,
                max: min.map(|v| v + 1.),
            },
            pos: self.pos,
            face: self.face,
            slot: self.slot,
            source: Arc::downgrade(self.source),
            created: Instant::now(),
        };
        let mut chained = None;
        let mut approve = |action| {
            let reply = sim
                .dispense_events
                .as_ref()
                .map_or(DispenseReply::Allow, |callback| {
                    callback(DispenseEvent {
                        pos: self.pos,
                        owner: live.clone(),
                        chunk: self.source.clone(),
                        action,
                    })
                });
            match reply {
                DispenseReply::Allow => Some(request.clone()),
                DispenseReply::Replace { item, .. } if item == request.item => {
                    Some(request.clone())
                }
                DispenseReply::Replace { item, .. } => {
                    if same_handler(&request.item, &item, &sim.registry) {
                        let mut approved = request.clone();
                        approved.replacement = Some(item);
                        Some(approved)
                    } else {
                        chained = Some(item);
                        None
                    }
                }
                _ => None,
            }
        };
        let player =
            if request.item.id == CHEST || request.item.player_equipment(&sim.registry).is_none() {
                None
            } else {
                sim.players.offer_equipment(live, &request, |id| {
                    approve(DispenseAction::Equip {
                        item: request.item.clone(),
                        target: PlateEntity::Player(id),
                    })
                })
            };
        let outcome = if player.is_some() {
            player
        } else {
            sim.equip_local(chunks, live, &request, approve)?
        };
        if let Some(item) = chained {
            // A listener can produce a cycle of equipment handlers.
            if chain_depth >= 8
                || !Arc::ptr_eq(&chunks[&cell(self.pos)].chunk.read().unwrap(), self.source)
            {
                return Ok(Outcome::Handled);
            }
            if item.count != 0 && super::supported(&item, &sim.registry) {
                match self.run_stack(farm, chunks, ground, power, live, &item, chain_depth + 1)? {
                    Outcome::Handled => {}
                    Outcome::Retry => return Ok(Outcome::Retry),
                    Outcome::Fallback(times) => {
                        self.chain_default(sim, chunks, ground, live, item, times)?;
                    }
                }
            } else {
                self.chain_default(sim, chunks, ground, live, item, 1)?;
            }
            self.effects_for(chunks, true, stack);
            return Ok(Outcome::Handled);
        }
        if outcome == Some(true) {
            return Ok(Outcome::Handled);
        }
        // Optional behaviors for skulls and pumpkins never eject. A chest
        // ejects when there is no suitable mount, but not on an event veto.
        if matches!(request.item.id.as_str(), SKULL | PUMPKIN)
            || (request.item.id == CHEST && outcome == Some(false))
        {
            self.effects(chunks, false);
            Ok(Outcome::Handled)
        } else {
            Ok(Outcome::Fallback(1))
        }
    }
}

impl World {
    pub(in crate::play) fn dispenser_equip(
        &self,
        view: &View,
        slot: &roster::Slot,
        request: Wear,
    ) -> io::Result<bool> {
        let simulation = self.mobs.clone();
        let live = self.live.clone();
        let player = slot.id;
        let uuid = slot.profile_id;
        self.ground_call(view, Some(slot), move |_, chunks, claim| {
            let Some(sim) = simulation.get() else {
                return claim.respond(false);
            };
            if request.created.elapsed() > Duration::from_secs(2)
                || sim.players.shot_player(player, &live) != Some(uuid)
            {
                return claim.respond(false);
            }
            let Some(stage) = request.debit(sim, chunks, &live)? else {
                return claim.respond(false);
            };
            claim.commit(|| {
                request.commit(sim, chunks, stage);
                Ok(true)
            })
        })
    }
}

#[test]
fn dispenser_equips_replacement_components_without_consuming_the_original() -> io::Result<()> {
    let mut replacement = Item::new("diamond_helmet", 1)?;
    replacement.set_custom_name(Some("Dispensed helmet"))?;
    armor_replacement(replacement, true, 1)
}

#[test]
fn dispenser_routes_armor_replacements_through_default_ejection() -> io::Result<()> {
    armor_replacement(Item::new("stone", 1)?, false, 1)
}

#[test]
fn dispenser_chains_armor_replacement_to_armor_stand_placement() -> io::Result<()> {
    armor_replacement(Item::new("armor_stand", 1)?, false, 2)
}

#[cfg(test)]
fn armor_replacement(replacement: Item, equips: bool, stand_count: usize) -> io::Result<()> {
    use super::tests::{SOURCE, TARGET, init, world};
    use crate::play::{CENTER, PlaySettings};

    let root = tempfile::tempdir()?;
    let edited = replacement.clone();
    let (send, events) = std::sync::mpsc::channel();
    let settings = PlaySettings {
        dispense_events: Some(Arc::new(move |event| match event.action {
            DispenseAction::EquipStand { .. } => DispenseReply::Replace {
                item: edited.clone(),
                velocity: [0.; 3],
            },
            DispenseAction::Dispense { item, .. } => {
                send.send(item).unwrap();
                DispenseReply::Allow
            }
            _ => DispenseReply::Allow,
        })),
        ..PlaySettings::default()
    };
    let (world, executor, _, registry) = world(root.path(), settings)?;
    let (_view, _) = world.watch(CENTER)?;
    let mobs = world.mobs.clone();
    let ground = world.ground.clone();
    let circuit = world.circuit.clone();
    let live = world.live.clone();
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let sim = mobs.get().unwrap();
        let mut helmet = Item::new("iron_helmet", 1)?;
        helmet.insert_patch_component(
            Item::EQUIPPABLE,
            crate::nbt::Tag::Compound(
                [("slot", crate::nbt::Tag::String("head".into()))]
                    .into_iter()
                    .collect(),
            ),
        );
        init(chunks, &registry, helmet)?;
        let stand = sim
            .dispensed_stand(TARGET, 5, &Item::new("armor_stand", 1)?)?
            .unwrap();
        sim.publish_dispensed_stand(stand);
        let source = chunks[&CENTER].chunk.read().unwrap().clone();
        let slots = StorageGrid::DISPENSER.read(&source, SOURCE, &registry)?;
        let outcome = (Device {
            pos: SOURCE,
            face: 5,
            source: &source,
            slots: &slots,
            slot: 0,
        })
        .run(
            Scheduled { sim, flow: None },
            chunks,
            ground.get().unwrap(),
            circuit.get().unwrap(),
            &live,
        )?;
        assert!(matches!(outcome, Outcome::Handled));
        assert!(Arc::ptr_eq(&chunks[&CENTER].chunk.read().unwrap(), &source));
        Ok(())
    })??;
    let stands = world.armor_stands(CENTER.into());
    assert_eq!(stands.len(), stand_count);
    assert_eq!(
        stands
            .iter()
            .any(|stand| stand.equipment.contains(&Some(replacement.clone()))),
        equips,
    );
    let drops = world.ground.get().unwrap().hook_items(CENTER);
    assert_eq!(
        drops
            .iter()
            .flat_map(|group| group.iter())
            .any(|drop| drop.item() == Some(&replacement)),
        !equips && stand_count == 1,
    );
    assert_eq!(
        events.try_iter().collect::<Vec<_>>(),
        if equips {
            Vec::new()
        } else {
            vec![replacement]
        },
    );
    executor.shutdown().unwrap();
    Ok(())
}
