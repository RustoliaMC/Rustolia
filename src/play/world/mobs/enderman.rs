//! EndermanLookForPlayerGoal, EndermanFreezeWhenLookedAt and persistent
//! anger. Only resolved targets enter the shared movement and melee goal.
use super::*;
use crate::mobs::{Strike, Target};
use crate::random::RandomSource;

mod prey;
pub(super) use prey::Hunt;
mod teleport;

type ReadBlock<'a> = dyn Fn(i32, i32, i32) -> Option<u32> + 'a;

fn distance_sq(a: [f64; 3], b: [f64; 3]) -> f64 {
    let [x, y, z] = std::array::from_fn(|i| a[i] - b[i]);
    x * x + y * y + z * z
}

fn clear_target(mob: &mut Mob) {
    let brain = &mut mob.brain;
    brain.prey = None;
    brain.enderman.pending = None;
    brain.enderman.stared_at = false;
    brain.enderman.freeze = false;
    brain.enderman.mite = false;
    brain.unseen_ticks = 0;
    brain.enderman.target_change_time = 0;
    brain.enderman.pursuit_delay = 0;
    brain.retaliating = false;
    brain.pursuing = false;
    brain.path.clear();
    brain.target = None;
}

fn anger(mob: &mut Mob, now: i64, target: Option<[u8; 16]>) {
    let mut rng = mob.brain.rng();
    mob.brain.enderman.angry_at = target;
    mob.brain.enderman.anger_end = now.saturating_add(i64::from(rng.next_int_inclusive(400, 780)));
    mob.brain.random = rng.state().seed;
}

struct Look<'a> {
    sim: &'a Simulation,
    chunks: &'a Chunks,
    live: &'a TickWorld,
    block: &'a ReadBlock<'a>,
}

impl Look<'_> {
    fn reachable(&self, mob: &Mob, p: Target) -> bool {
        let [x, y, z] = p.pos.map(|v| v.floor() as i32);
        p.vulnerable
            && distance_sq(mob.pose.pos, p.pos) <= 4096.
            && self.live.owns(ChunkPos::new(x >> 4, z >> 4))
            && (self.block)(x, y, z).is_some()
    }

    fn staring(&self, mob: &Mob, p: Target, acquiring: bool) -> bool {
        let Some((uuid, rotation, masked)) = self.sim.players.enderman_view(p.id) else {
            return false;
        };
        let from = [p.pos[0], p.eye, p.pos[2]];
        let eyes = mob.eyes();
        let look = crate::targeting::view_vector(rotation);
        let d = distance_sq(eyes, from).sqrt();
        let n = distance_sq(look, [0.; 3]).sqrt();
        let dot = (0..3)
            .map(|i| look[i] / n * (eyes[i] - from[i]) / d)
            .sum::<f64>();
        let aligned = !masked && dot > 1. - 0.025 / d;
        // Paper allows a listener to lift the default cancellation for
        // a disguise or averted eyes. Start conditions still require sight.
        let visible = std::cell::LazyCell::new(|| {
            crate::targeting::clear_path(&self.sim.registry, from, eyes, |[x, y, z]| {
                (self.block)(x, y, z)
            }) == Some(true)
        });
        let mut stare = aligned && *visible;
        if let Some(handler) = &self.sim.enderman_attack_events {
            let (Some(owner), Some(loaded)) =
                (self.sim.owner.upgrade(), self.chunks.get(&mob.pose.chunk()))
            else {
                return false;
            };
            let chunk = loaded.chunk.read().unwrap().clone();
            stare = handler(crate::play::EndermanAttackPlayerEvent {
                id: mob.id,
                uuid: mob.uuid,
                pose: mob.pose,
                health: mob.health,
                player: p.id,
                player_uuid: uuid,
                default_cancelled: !stare,
                chunk,
                owner,
            });
        }
        if !acquiring {
            return stare;
        }
        let mind = &mob.brain.enderman;
        let provoked = stare
            || (mind.anger_end > 0
                && mind.anger_end > self.sim.clock.game_time()
                && (mind.angry_at == Some(uuid)
                    || (mind.angry_at.is_none() && self.sim.clock.rules().universal_anger)));
        provoked && *visible
    }

    fn select(&self, mob: &mut Mob, players: &[Target]) -> Option<Target> {
        let find = |mob: &Mob, id| {
            players
                .iter()
                .copied()
                .find(|p| Some(p.id) == id && self.reachable(mob, *p))
        };
        if let Some(active) = find(mob, mob.brain.prey) {
            return Some(active);
        }
        if mob.brain.prey.is_some() && !mob.brain.enderman.mite {
            clear_target(mob);
        }
        let pending = mob.brain.enderman.pending;
        let candidate = if let Some(id) = pending {
            let Some(p) = find(mob, Some(id)).filter(|p| self.staring(mob, *p, true)) else {
                clear_target(mob);
                return None;
            };
            mob.face_player(p, true);
            p
        } else {
            let p = players
                .iter()
                .copied()
                .filter(|&p| self.reachable(mob, p) && self.staring(mob, p, true))
                .min_by(|a, b| {
                    distance_sq(mob.pose.pos, a.pos).total_cmp(&distance_sq(mob.pose.pos, b.pos))
                })?;
            clear_target(mob);
            mob.brain.enderman.pending = Some(p.id);
            mob.brain.enderman.stared_at = true;
            mob.brain.enderman.aggro_delay = 3;
            p
        };
        mob.brain.enderman.aggro_delay -= 1;
        if mob.brain.enderman.aggro_delay != 0 {
            return None;
        }
        mob.brain.enderman.pending = None;
        mob.brain.prey = Some(candidate.id);
        mob.brain.enderman.target_change_time = mob.ticks;
        Some(candidate)
    }
}

impl Simulation {
    #[expect(
        clippy::too_many_arguments,
        reason = "Keep owner-local state and inputs explicit at the simulation call site"
    )]
    pub(super) fn enderman_ai(
        &self,
        mob: &mut Mob,
        chunks: &Chunks,
        live: &TickWorld,
        block: &ReadBlock<'_>,
        hunt: &Hunt<'_>,
        light: f32,
        decisions: &super::targeting::Decisions<'_>,
    ) -> ([f32; 2], bool, Option<Strike>) {
        let previous = mob.brain.prey;
        let look = Look {
            sim: self,
            chunks,
            live,
            block,
        };
        if let Some(reason) = mob.brain.enderman.escape.take()
            && look.escape_allowed(mob, reason)
        {
            for _ in 0..if reason == "INDIRECT" { 64 } else { 1 } {
                if look.teleport(mob, None) {
                    break;
                }
            }
        }
        let now = self.clock.game_time();
        if let Some(uuid) = mob.brain.enderman.angry_at
            && self.players.enderman_peaceful_player(uuid)
        {
            clear_target(mob);
            mob.brain.enderman.anger_end = -1;
        }
        if mob.brain.enderman.anger_end <= now {
            mob.brain.enderman.angry_at = None;
            mob.brain.enderman.anger_end = -1;
        }
        let select = mob.ticks <= 1 || mob.ticks.wrapping_add(mob.id) & 1 == 0;
        let players = hunt.players;
        let find = |mob: &Mob, id| {
            players
                .iter()
                .copied()
                .find(|p| Some(p.id) == id && look.reachable(mob, *p))
        };
        let mut active = if select {
            look.select(mob, players)
        } else {
            find(mob, mob.brain.prey)
        };
        // The stare selector has priority over retaliation. Under universal
        // anger, the reset goal makes any player a candidate instead.
        if select
            && mob.hurt_ticks >= 8
            && mob.brain.enderman.anger_hit != mob.damage_sequence
            && let Some(attacker) = find(mob, mob.attacker)
        {
            mob.brain.enderman.anger_hit = mob.damage_sequence;
            if self.clock.rules().universal_anger {
                clear_target(mob);
                active = None;
                anger(mob, now, None);
            } else if active.is_none() && mob.brain.enderman.pending.is_none() {
                clear_target(mob);
                mob.brain.prey = Some(attacker.id);
                mob.brain.retaliating = true;
                mob.brain.enderman.target_change_time = mob.ticks;
                active = Some(attacker);
            }
        }
        if active.is_some() || !mob.brain.enderman.mite {
            active = decisions.opponent(mob, previous, active);
            if active.is_none() && mob.brain.prey.is_none() && mob.brain.enderman.pending.is_none()
            {
                mob.brain.enderman.stared_at = false;
                mob.brain.enderman.freeze = false;
            }
        }
        let mut mite = None;
        if let Some(p) = active {
            let d = distance_sq(mob.pose.pos, p.pos);
            if select {
                let watching = look.staring(mob, p, false);
                mob.brain.enderman.freeze = watching && d <= 256.;
                if watching {
                    if d < 16. && look.escape_allowed(mob, "STARE") && look.teleport(mob, None) {
                        mob.brain.enderman.freeze = distance_sq(mob.pose.pos, p.pos) <= 256.;
                    }
                    mob.brain.enderman.pursuit_delay = 0;
                } else if d > 256. {
                    let delay = mob.brain.enderman.pursuit_delay;
                    mob.brain.enderman.pursuit_delay = delay.saturating_add(1);
                    if delay >= 15 && look.teleport(mob, Some(p)) {
                        mob.brain.enderman.pursuit_delay = 0;
                    }
                }
            }
            if let Some((uuid, _, _)) = self.players.enderman_view(p.id) {
                anger(mob, now, Some(uuid));
            }
        } else if mob.brain.enderman.pending.is_none() {
            let previous = mob.brain.prey;
            let target = if select {
                hunt.select(&look, mob)
            } else {
                hunt.mite(mob.brain.prey)
            };
            let selected = decisions.opponent(mob, previous, target.map(|(t, _)| t));
            if let Some(selected) = selected {
                if let Some((target, uuid)) = hunt.mite(Some(selected.id)) {
                    mob.brain.enderman.mite = true;
                    mite = Some(target);
                    anger(mob, now, Some(uuid));
                } else {
                    mob.brain.enderman.mite = false;
                    active = Some(selected);
                }
            } else {
                mob.brain.enderman.mite = false;
            }
        }
        if light > 0.5 {
            let mut rng = mob.brain.rng();
            let escape = rng.next_float() * 30. < (light - 0.4) * 2.;
            mob.brain.random = rng.state().seed;
            if escape && look.escape_allowed(mob, "RUNAWAY") {
                clear_target(mob);
                look.teleport(mob, None);
                mite = None;
            }
        }
        if mob.brain.enderman.freeze
            && let Some(p) = active
        {
            mob.brain.pursuing = false;
            mob.brain.path.clear();
            mob.brain.target = None;
            mob.face_player(p, false);
            return ([0.; 2], false, None);
        }
        if let Some(target) = mite {
            return mob.steer(&self.registry, block, &[target], None);
        }
        mob.steer(&self.registry, block, players, None)
    }
}
