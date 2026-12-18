//! ZombieVillager.mobInteract, getConversionProgress and finishConversion.
use super::*;
use crate::effects::{Details, Kind as Effect};
use crate::random::RandomSource;

impl World {
    /// CONSUME handles a golden apple without spending it when the zombie
    /// lacks Weakness. Only a committed SUCCESS_SERVER costs one apple.
    pub(in crate::play) fn cure_zombie(
        &self,
        view: &View,
        slot: &roster::Slot,
        id: i32,
    ) -> io::Result<Option<bool>> {
        if (self.copied() && !self.in_place_java())
            || self.mobs.get().is_none()
            || self.ground.get().is_none()
        {
            return Ok(None);
        }
        let center = view.center;
        let (player, uuid) = (slot.id, slot.profile_id);
        let simulation = self.mobs.clone();
        let live = self.live.clone();
        self.ground_call(view, Some(slot), move |_, chunks, claim| {
            let sim = simulation.get().unwrap();
            let Some((eye, creative)) = sim.players.chest_viewer(player, uuid) else {
                return claim.respond(None);
            };
            let Some((pos, index, mut mob)) =
                sim.target(chunks, center, id, eye, if creative { 8. } else { 6. })
            else {
                return claim.respond(None);
            };
            if mob.kind != Kind::ZombieVillager
                || (chunks[&pos].copied && !sim.in_place_java)
                || !live.owns(pos)
                || sim.players.shot_player(player, &live) != Some(uuid)
            {
                return claim.respond(None);
            }
            if mob.effects.get(Effect::Weakness).is_none() {
                return claim.respond(Some(false));
            }
            let mut rng = mob.brain.rng();
            let duration = rng.next_bounded(2401) + 3600;
            mob.brain.random = rng.state().seed;
            mob.conversion_time = Some(duration as u16);
            mob.villager.curer = Some(uuid);
            let old_effects = mob.effects.clone();
            if sim.cure_effect(chunks, &mob, Effect::Weakness, None) {
                mob.effects.remove(Effect::Weakness);
            }
            sim.conversion_buff(chunks, &mut mob, Effect::Strength, duration)?;
            claim.commit(|| {
                let mut state = sim.state.lock().unwrap();
                let Some(current) = state
                    .by_chunk
                    .get_mut(&pos)
                    .and_then(|group| Arc::make_mut(group).get_mut(index))
                    .filter(|m| {
                        m.id == id
                            && m.uuid == mob.uuid
                            && m.health > 0.
                            && m.effects == old_effects
                    })
                else {
                    return Ok(None);
                };
                current.brain.random = mob.brain.random;
                current.effects = mob.effects;
                current.conversion_time = mob.conversion_time;
                current.villager.curer = mob.villager.curer;
                current.villager.cure_sequence = current.villager.cure_sequence.wrapping_add(1);
                Ok(Some(true))
            })
        })
    }
}

impl Simulation {
    pub(super) fn conversion_buff(
        &self,
        chunks: &Chunks,
        mob: &mut Mob,
        effect: Effect,
        duration: i32,
    ) -> io::Result<()> {
        if self.cure_effect(chunks, mob, effect, Some(duration)) {
            mob.effects.give(
                effect,
                Details {
                    duration,
                    amplifier: 0,
                    ambient: false,
                    visible: true,
                    icon: true,
                },
            )?;
        }
        Ok(())
    }

    pub(super) fn finish_cure(
        &self,
        chunks: &Chunks,
        old: &Mob,
        converted: &mut Mob,
    ) -> io::Result<()> {
        converted.villager.inherit(&old.villager);
        if old.baby() {
            converted.age = -24000;
        }
        if let Some(uuid) = old.villager.curer
            && let Some(id) = self.players.current_id(uuid)
            && self
                .owner
                .upgrade()
                .is_some_and(|live| self.players.shot_player(id, &live) == Some(uuid))
        {
            // ZombieVillager.finishConversion runs this alongside the
            // reputation credit, inside the same Canvas owner check.
            self.players.cured_villager(uuid);
            converted.villager.cured_by(uuid);
        }
        self.conversion_buff(chunks, converted, Effect::Nausea, 200)
    }

    pub(super) fn cure_due(
        &self,
        mob: &mut Mob,
        read: &impl Fn(i32, i32, i32) -> Option<u32>,
    ) -> bool {
        let Some(time) = mob.conversion_time else {
            return false;
        };
        let mut rng = mob.brain.rng();
        let mut amount = 1;
        if rng.next_float() < 0.01 {
            // Intentional Java (int) casts instead of blockPosition floor.
            // Count at most 14 beds/bars in the half-open 8x8x8 search.
            let [x, y, z] = mob.pose.pos.map(|c| c as i32);
            let mut found = 0;
            'scan: for xx in x - 4..x + 4 {
                for yy in y - 4..y + 4 {
                    for zz in z - 4..z + 4 {
                        let Some(state) =
                            read(xx, yy, zz).and_then(|id| self.registry.block_state(id))
                        else {
                            continue;
                        };
                        if state.name == "minecraft:iron_bars" || state.name.ends_with("_bed") {
                            if rng.next_float() < 0.3 {
                                amount += 1;
                            }
                            found += 1;
                            if found == 14 {
                                break 'scan;
                            }
                        }
                    }
                }
            }
        }
        mob.brain.random = rng.state().seed;
        mob.conversion_time = Some(time.saturating_sub(amount));
        time <= amount
    }
}
