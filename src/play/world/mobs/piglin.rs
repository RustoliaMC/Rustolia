//! ZombifiedPiglin's neutral target selector and periodic group alert.
//! Persistent anger stores a UUID and absolute game time. Runtime ids
//! and delayed sounds belong only to this loaded instance.
use super::*;
use crate::mobs::Target;
use crate::random::RandomSource;

pub(super) fn consume_crossbow_rocket(mob: &mut Mob) {
    let offhand = if let Some(slot) = mob
        .plugin_equipment
        .as_mut()
        .and_then(|slots| slots[1].as_mut())
    {
        slot
    } else if let Some(hands) = mob.protectors.as_mut().filter(|hands| hands[1].is_some()) {
        &mut hands[1]
    } else if let Some(state) = &mut mob.nether {
        &mut state.offhand
    } else {
        return;
    };
    if let Some(rocket) = offhand
        .as_mut()
        .filter(|item| item.id == crate::crafting::fireworks::ROCKET)
    {
        rocket.count = rocket.count.saturating_sub(1);
        if rocket.count == 0 {
            *offhand = None;
        }
    }
}

pub(super) fn target(mob: &mut Mob, id: i32) {
    let brain = &mut mob.brain;
    if brain.prey.is_none() {
        let mut rng = brain.rng();
        brain.piglin.sound_delay = rng.next_int_inclusive(0, 20) as u8;
        brain.piglin.alert_delay = rng.next_int_inclusive(80, 120) as u8;
        brain.random = rng.state().seed;
    }
    brain.prey = Some(id);
    brain.unseen_ticks = 0;
}

fn clear(mob: &mut Mob) {
    let brain = &mut mob.brain;
    brain.prey = None;
    brain.retaliating = false;
    brain.unseen_ticks = 0;
    brain.piglin.alert = false;
    brain.piglin.sound_delay = 0;
    brain.target = None;
    brain.pursuing = false;
}

fn forget(mob: &mut Mob) {
    clear(mob);
    mob.brain.piglin.anger_end = -1;
    mob.brain.piglin.angry_at = None;
}

impl Simulation {
    fn anger_duration(&self, mob: &mut Mob, chunks: &Chunks, target: i32) -> Option<i32> {
        let mut rng = mob.brain.rng();
        let anger = rng.next_int_inclusive(400, 780);
        mob.brain.random = rng.state().seed;
        let Some(hook) = &self.pig_zombie_anger_events else {
            return Some(anger);
        };
        let owner = self.owner.upgrade()?;
        let key = mob.pose.chunk();
        if !owner.owns(key) {
            return None;
        }
        let chunk = chunks.get(&key)?.chunk.read().unwrap().clone();
        hook(crate::play::PigZombieAngerEvent {
            id: mob.id,
            uuid: mob.uuid,
            pose: mob.pose,
            health: mob.health,
            target,
            anger,
            chunk,
            owner,
        })
    }

    pub(super) fn piglin_ai(
        &self,
        mob: &mut Mob,
        chunks: &Chunks,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        players: &[Target],
        decisions: &super::targeting::Decisions<'_>,
    ) {
        let previous = mob.brain.prey;
        let now = self.clock.game_time();
        let origin = mob.pose.pos;
        let eyes = mob.eyes();
        let distance = |p: &Target| {
            origin
                .iter()
                .zip(p.pos)
                .map(|(a, b)| (a - b).powi(2))
                .sum::<f64>()
        };
        let valid = |p: &Target| {
            p.vulnerable
                && distance(p) <= 35. * 35.
                && chunks.contains_key(&ChunkPos::new(
                    (p.pos[0].floor() as i32) >> 4,
                    (p.pos[2].floor() as i32) >> 4,
                ))
        };
        let visible = |p: &Target| {
            crate::targeting::clear_path(
                &self.registry,
                eyes,
                [p.pos[0], p.eye, p.pos[2]],
                |[x, y, z]| block(x, y, z),
            ) == Some(true)
        };
        let find = |id: i32| players.iter().find(|p| p.id == id && valid(p));
        let select = mob.ticks <= 1 || mob.ticks.wrapping_add(mob.id) & 1 == 0;
        mob.brain.piglin.alert = false;
        if mob.brain.piglin.anger_end <= now && mob.brain.prey.is_none() {
            mob.brain.piglin.angry_at = None;
            mob.brain.piglin.anger_end = -1;
        }
        if select
            && mob.hurt_ticks > 0
            && mob.brain.piglin.hurt_sequence != Some(mob.damage_sequence)
            && let Some(p) = mob.attacker.and_then(find)
        {
            mob.brain.piglin.hurt_sequence = Some(mob.damage_sequence);
            target(mob, p.id);
            mob.brain.retaliating = true;
            mob.brain.piglin.alert = true;
        }
        if let Some(id) = mob.brain.prey {
            if let Some(player) = find(id) {
                if select {
                    mob.brain.unseen_ticks = if visible(player) {
                        0
                    } else {
                        mob.brain.unseen_ticks.saturating_add(1)
                    };
                    let limit = if mob.brain.retaliating { 150 } else { 30 };
                    if mob.brain.unseen_ticks > limit {
                        clear(mob);
                    }
                }
            } else {
                clear(mob);
            }
        }
        if select && mob.brain.prey.is_none() && mob.brain.piglin.anger_end > now {
            let mut rng = mob.brain.rng();
            let acquire = rng.next_bounded(5) == 0;
            mob.brain.random = rng.state().seed;
            if acquire {
                let remembered = mob.brain.piglin.angry_at;
                let universal = remembered.is_none() && self.clock.rules().universal_anger;
                if let Some(p) = players
                    .iter()
                    .filter(|p| {
                        valid(p)
                            && (universal
                                || self
                                    .players
                                    .enderman_view(p.id)
                                    .is_some_and(|(uuid, _, _)| Some(uuid) == remembered))
                            && visible(p)
                    })
                    .min_by(|a, b| distance(a).total_cmp(&distance(b)))
                {
                    target(mob, p.id);
                }
            }
        }
        if previous != mob.brain.prey {
            let proposed = mob.brain.prey.and_then(find).copied();
            if decisions.opponent(mob, previous, proposed).is_none() {
                clear(mob);
            }
        }
        if mob.brain.piglin.anger_end > now && mob.brain.piglin.sound_delay > 0 {
            mob.brain.piglin.sound_delay -= 1;
            if mob.brain.piglin.sound_delay == 0 {
                self.voice(mob, "angry");
            }
        }
        let Some(p) = mob.brain.prey.and_then(find) else {
            return;
        };
        let Some((uuid, _, _)) = self.players.enderman_view(p.id) else {
            clear(mob);
            return;
        };
        // NeutralMob.updatePersistentAnger(level, true) restarts the timer
        // even for the same player. A plugin can veto each refresh.
        let Some(duration) = self.anger_duration(mob, chunks, p.id) else {
            forget(mob);
            return;
        };
        mob.brain.piglin.angry_at = Some(uuid);
        mob.brain.piglin.anger_end = now.saturating_add(i64::from(duration));
        if mob.brain.piglin.alert_delay == 0 {
            mob.brain.piglin.alert |= visible(p);
            let mut rng = mob.brain.rng();
            mob.brain.piglin.alert_delay = rng.next_int_inclusive(80, 120) as u8;
            mob.brain.random = rng.state().seed;
        } else {
            mob.brain.piglin.alert_delay -= 1;
        }
    }
}
