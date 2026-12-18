//! EquipmentDispenseItemBehavior. Player inventory lives on the connection,
//! so an offer is conditional on the original dispenser still being current.
use super::*;
use crate::play::PlateEntity;
use crate::registry::CollisionBox;

const CHEST: &str = "minecraft:chest";

pub(super) fn can_dispense(stack: &Item, registry: &RegistrySnapshot) -> bool {
    stack.id == CHEST
        || registry
            .id("minecraft:item", &stack.id)
            .and_then(|id| registry.item_metadata(id))
            .is_some_and(|meta| meta.equipment_slot.is_some())
}

#[derive(Clone)]
pub(in crate::play) struct Wear {
    pub item: Item,
    pub ordinal: usize,
    pub bounds: CollisionBox,
    pub pos: Pos,
    face: usize,
    slot: usize,
    source: Weak<ChunkData>,
    created: Instant,
}

impl Wear {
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
        *loaded.chunk.write().unwrap() = stage;
        sim.dirty.mark(key, loaded);
        loaded.container_changed(self.pos);
        loaded.effects.level_event(self.pos, 1000);
        loaded
            .effects
            .level_event_data(self.pos, 2000, self.face as u32);
    }
}

impl Device<'_> {
    pub(super) fn equip(
        &self,
        sim: &mobs::Simulation,
        chunks: &mut Chunks,
        live: &Arc<TickWorld>,
    ) -> io::Result<Outcome> {
        let mut item = self.slots[self.slot].as_ref().unwrap().clone();
        item.count = 1;
        let min = offset(self.pos, self.face).map(f64::from);
        let ordinal = crate::menu::metadata(&sim.registry, &item)?
            .equipment_slot
            .map_or(usize::MAX, usize::from);
        let request = Wear {
            item,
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
        let allow = |action| {
            sim.dispense_events.as_ref().is_none_or(|callback| {
                matches!(
                    callback(DispenseEvent {
                        pos: self.pos,
                        owner: live.clone(),
                        chunk: self.source.clone(),
                        action
                    }),
                    DispenseReply::Allow
                )
            })
        };
        let player = if request.item.id == CHEST {
            None
        } else {
            sim.players.offer_equipment(live, &request, |id| {
                allow(DispenseAction::Equip {
                    item: request.item.clone(),
                    target: PlateEntity::Player(id),
                })
            })
        };
        let outcome = if player.is_some() {
            player
        } else {
            sim.equip_local(chunks, live, &request, allow)?
        };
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
