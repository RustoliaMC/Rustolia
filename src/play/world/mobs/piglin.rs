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
    ) -> Option<Target> {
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
        let visible = |p: &Target| {
            crate::targeting::clear_path(
                &self.registry,
                eyes,
                [p.pos[0], p.eye, p.pos[2]],
                |[x, y, z]| block(x, y, z),
            ) == Some(true)
        };
        let find = |mob: &Mob, id| decisions.combat_target(mob, id);
        let select = mob.ticks <= 1 || mob.ticks.wrapping_add(mob.id) & 1 == 0;
        mob.brain.piglin.alert = false;
        if mob.brain.piglin.anger_end <= now && mob.brain.prey.is_none() {
            mob.brain.piglin.angry_at = None;
            mob.brain.piglin.anger_end = -1;
        }
        if select
            && mob.hurt_ticks > 0
            && mob.brain.piglin.hurt_sequence != Some(mob.damage_sequence)
            && let Some(p) = mob.attacker.and_then(|id| find(mob, id))
        {
            mob.brain.piglin.hurt_sequence = Some(mob.damage_sequence);
            target(mob, p.id);
            mob.brain.retaliating = true;
            mob.brain.piglin.alert = true;
        }
        if let Some(id) = mob.brain.prey {
            if let Some(foe) = find(mob, id) {
                if select {
                    mob.brain.unseen_ticks = if visible(&foe) {
                        0
                    } else {
                        mob.brain.unseen_ticks.saturating_add(1)
                    };
                    let limit = if mob.brain.retaliating { 150 } else { 30 };
                    if mob.brain.unseen_ticks > limit {
                        clear(mob);
                    }
                }
            } else if decisions.entity(id).is_some_and(|m| m.health <= 0.) {
                forget(mob);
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
                let player = players
                    .iter()
                    .filter(|p| universal || decisions.target_uuid(p.id) == remembered)
                    .filter_map(|p| find(mob, p.id))
                    .filter(visible)
                    .min_by(|a, b| distance(a).total_cmp(&distance(b)));
                let remembered_mob = || decisions.remembered_mob(mob, remembered?).filter(visible);
                if let Some(p) = player.or_else(remembered_mob) {
                    target(mob, p.id);
                }
            }
        }
        if previous != mob.brain.prey {
            let proposed = mob.brain.prey.and_then(|id| find(mob, id));
            let chosen = decisions.opponent(mob, previous, proposed);
            if chosen.is_none() || chosen.map(|t| t.id) != proposed.map(|t| t.id) {
                clear(mob);
                if let Some(foe) = chosen.and_then(|t| find(mob, t.id)) {
                    target(mob, foe.id);
                }
            }
        }
        if mob.brain.piglin.anger_end > now && mob.brain.piglin.sound_delay > 0 {
            mob.brain.piglin.sound_delay -= 1;
            if mob.brain.piglin.sound_delay == 0 {
                self.voice(mob, "angry");
            }
        }
        let p = find(mob, mob.brain.prey?)?;
        let Some(uuid) = decisions.target_uuid(p.id) else {
            clear(mob);
            return None;
        };
        // NeutralMob.updatePersistentAnger(level, true) restarts the timer
        // even for the same target. A plugin can veto each refresh.
        let Some(duration) = self.anger_duration(mob, chunks, p.id) else {
            forget(mob);
            return None;
        };
        mob.brain.piglin.angry_at = Some(uuid);
        mob.brain.piglin.anger_end = now.saturating_add(i64::from(duration));
        if mob.brain.piglin.alert_delay == 0 {
            mob.brain.piglin.alert |= visible(&p);
            let mut rng = mob.brain.rng();
            mob.brain.piglin.alert_delay = rng.next_int_inclusive(80, 120) as u8;
            mob.brain.random = rng.state().seed;
        } else {
            mob.brain.piglin.alert_delay -= 1;
        }
        Some(p)
    }
}

#[test]
fn mob_damage_shares_anger_and_preserves_the_attackers_uuid() -> io::Result<()> {
    alerts::with_owner(|sim, live, chunks, key| {
        let terrain = HashMap::from([(key, chunks[&key].chunk.read().unwrap().clone())]);
        let air = sim.registry.default_block_state("minecraft:air");
        let block = |_, _, _| air;
        for kind in [Kind::Skeleton, Kind::IronGolem] {
            let attacker = sim.spawn(kind, [41., 64., 40.], false)?;
            let groups = [(key, Arc::new(vec![attacker.clone()]))];
            let decisions = targeting::Decisions::new(sim, live, &terrain, &[], &groups);
            let mut pig = sim.spawn(Kind::ZombifiedPiglin, [40., 64., 40.], false)?;
            let prior = pig.clone();
            pig.hurt_ticks = 9;
            pig.attacker = Some(attacker.id);
            let selected = sim.piglin_ai(&mut pig, chunks, &block, &[], &decisions);
            assert_eq!(selected.map(|t| t.id), Some(attacker.id));
            assert!(pig.brain.piglin.alert);
            pig.pose.grounded = true;
            let stone = sim.registry.default_block_state("minecraft:stone");
            let flat = |_, y, _| if y < 64 { stone } else { air };
            let mut strikes = Vec::new();
            for tick in 0..25 {
                pig.ticks = tick;
                if let Some(hit) = pig.steer(&sim.registry, &flat, selected.as_slice(), None).2 {
                    strikes.push(hit);
                    break;
                }
            }
            assert_eq!(strikes.len(), 1);
            let mut combat = HashMap::from([(key, vec![pig.clone(), attacker.clone()])]);
            alerts::resolve_melee(
                sim,
                chunks,
                &mut combat,
                &mut strikes,
                &mut Vec::new(),
                &mut Vec::new(),
            )?;
            assert!(strikes.is_empty());
            assert!(combat[&key][1].health < attacker.health);
            assert_eq!(combat[&key][1].attacker, Some(pig.id));
            assert!((400..=780).contains(&(pig.brain.piglin.anger_end - sim.clock.game_time())));
            assert!((79..=119).contains(&pig.brain.piglin.alert_delay));
            let mut batch = alerts::Batch::default();
            batch.observe(&prior, &pig);
            let mut next = HashMap::from([(
                key,
                vec![sim.spawn(Kind::ZombifiedPiglin, [39., 64., 40.], false)?],
            )]);
            batch.publish(sim, &mut next, &decisions, &block);
            let ally = &mut next.get_mut(&key).unwrap()[0];
            assert_eq!(ally.brain.prey, Some(attacker.id));
            sim.piglin_ai(ally, chunks, &block, &[], &decisions);
            assert!(!ally.brain.piglin.alert);
            assert_eq!(ally.brain.piglin.angry_at, Some(attacker.uuid));
            let mut restored = Mob::load(ally.id, &ally.save())?;
            for _ in 0..100 {
                if sim
                    .piglin_ai(&mut restored, chunks, &block, &[], &decisions)
                    .is_some()
                {
                    break;
                }
            }
            assert_eq!(restored.brain.prey, Some(attacker.id));
        }
        Ok(())
    })
}
