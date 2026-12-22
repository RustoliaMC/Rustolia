//! A fatal hit is still a proposal until the owner has dispatched the
//! resurrection event. Never call the listener under a group or chunk lock.
use super::*;
use crate::consumption::custom::{self, Step};
use crate::random::RandomSource;

impl Simulation {
    pub(super) fn check_mob_protection(&self, chunks: &Chunks, mob: &mut Mob) -> bool {
        if !std::mem::take(&mut mob.brain.pending_protection) || mob.health > 0. {
            return false;
        }
        let protection = (0..2).find_map(|hand| {
            let item = mob.hand_item(hand)?;
            let effects = custom::death_protection(item, &self.registry)?;
            Some((hand, item.clone(), effects))
        });
        let mut approved = protection.is_some();
        if let Some(callback) = &self.mob_resurrect_events
            && let Some(owner) = self.owner.upgrade()
            && owner.owns(mob.pose.chunk())
            && let Some(loaded) = chunks
                .get(&mob.pose.chunk())
                .filter(|c| c.editable && !c.copied)
        {
            let chunk = loaded.chunk.read().unwrap().clone();
            approved = callback(events::MobResurrectEvent {
                entity: mob.id,
                mob: events::HitMob {
                    uuid: mob.uuid,
                    kind: mob.kind.id(),
                    pose: mob.pose,
                    health: mob.health,
                },
                hand: protection.as_ref().map(|(hand, ..)| *hand as u32),
                item: protection.as_ref().map(|(_, item, _)| item.clone()),
                chunk,
                owner,
            });
        }
        if !approved {
            return false;
        }
        let steps = if let Some((hand, item, steps)) = protection {
            mob.consume_protector(hand);
            if custom::use_vibrations(&item) {
                self.mob_event(mob, "minecraft:item_interact_finish");
            }
            steps
        } else {
            custom::totem_effects()
        };
        mob.health = 1.0_f32.min(mob.max_health());
        mob.brain.ghast.killed_by_fireball = false;
        let mut rng = mob.brain.rng();
        for step in steps {
            match step {
                Step::Clear => {
                    let _ = mob.effects.clear();
                }
                Step::Remove(kinds) => {
                    for kind in kinds {
                        let _ = mob.effects.remove(kind);
                    }
                }
                Step::Apply(effects, probability) => {
                    if rng.next_float() < probability {
                        for effect in effects {
                            if splash::can_affect(mob.kind, effect.kind.name()) {
                                // The component reader already validated duration
                                // and type. addEffect uses the timed path here.
                                let _ = mob.effects.give(effect.kind, effect.current());
                            }
                        }
                    }
                }
                Step::Sound(key) => {
                    let category = if mob.kind.hostile() { 5 } else { 6 };
                    self.play_sound(
                        &key,
                        category,
                        mob.pose.pos.map(|n| n.floor() + 0.5),
                        1.,
                        1.,
                    );
                }
                Step::Teleport(diameter, directional) => {
                    self.protection_teleport(chunks, mob, &mut rng, diameter, directional);
                }
            }
        }
        mob.brain.random = rng.state().seed;
        mob.health = mob.health.min(mob.max_health());
        mob.brain.revived_hit = true;
        mob.brain.resurrection_sequence = mob.brain.resurrection_sequence.wrapping_add(1);
        true
    }

    fn protection_teleport(
        &self,
        chunks: &Chunks,
        mob: &mut Mob,
        random: &mut impl RandomSource,
        diameter: f32,
        directional: bool,
    ) {
        use crate::consumption::chorus::Search;
        let Some(rules) = self.animal_foods.as_ref().and_then(|table| table.chorus()) else {
            return;
        };
        let Some(live) = self.owner.upgrade() else {
            return;
        };
        let key = mob.pose.chunk();
        if mob.brain.cart.is_some()
            || mob.brain.mob_mount.is_some()
            || mob.brain.rider.upgrade().is_some()
            || !live.owns(key)
        {
            return;
        }
        let Some(loaded) = chunks.get(&key) else {
            return;
        };
        let mut snapshots = HashMap::new();
        let origin = mob.pose.pos;
        // A pending impact owns a particular group index. Only same-group
        // destinations can be committed without crossing a publication seam.
        let Some(to) = rules.find(
            Search {
                registry: &self.registry,
                dimension: self.dimension,
                border: self.border.at(self.clock.game_time()),
                border_limit: self.border.limit,
                diameter,
            },
            std::iter::repeat_n(origin, 16),
            random,
            |p| mob.body(p),
            |x, z| key == ChunkPos::new(x, z) && live.owns_teleport_area(key),
            |[x, y, z]| {
                let pos = ChunkPos::new(x >> 4, z >> 4);
                let snapshot = snapshots
                    .entry(pos)
                    .or_insert_with(|| {
                        if !live.owns(pos) {
                            return None;
                        }
                        let c = chunks.get(&pos).filter(|c| c.editable && !c.copied)?;
                        Some(c.chunk.read().unwrap().clone())
                    })
                    .as_ref()?;
                self.registry.block_id(snapshot.block(x, y, z)?)
            },
        ) else {
            return;
        };
        self.mob_event(mob, "minecraft:teleport");
        mob.pose.pos = to;
        mob.fall_distance = 0.;
        mob.brain.path.clear();
        mob.brain.protection_teleport = mob.brain.protection_teleport.wrapping_add(1);
        if mob.kind == Kind::Fox {
            self.play_sound("minecraft:entity.fox.teleport", 6, to, 1., 1.);
        } else {
            self.play_sound("minecraft:item.chorus_fruit.teleport", 7, to, 1., 1.);
        }
        if directional {
            let start = origin.map(|v| v.floor() as i32);
            let mut data = 0u32;
            for (a, b) in start.into_iter().zip(to) {
                let delta = (b.floor() as i32).saturating_sub(a).clamp(-127, 127);
                data = data << 8 | (delta + 127) as u32;
            }
            loaded.effects.level_event_data(start, 2017, data);
        }
    }
}
