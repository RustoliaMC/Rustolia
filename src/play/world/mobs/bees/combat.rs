//! Anger can persist across a login, but only an owner-local live player
//! may receive a strike. A successful hit is acknowledged by that login.
use super::*;
use crate::mobs::Target;

impl Flight<'_> {
    fn sight(&self, mob: &Mob, p: Target) -> bool {
        crate::targeting::clear_path(
            &self.sim.registry,
            mob.eyes(),
            [p.pos[0], p.eye, p.pos[2]],
            |[x, y, z]| (self.block)(x, y, z),
        ) == Some(true)
    }

    pub(super) fn enemy(
        &self,
        mob: &mut Mob,
        players: &[Target],
        live: &TickWorld,
    ) -> Option<Target> {
        mob.bee.rolling = false;
        mob.brain.retaliating = false;
        if mob.bee.stung {
            return None;
        }
        let hurt = mob.bee.attack_seen != mob.damage_sequence && mob.hurt_ticks >= 8;
        if !hurt && mob.bee.anger_end <= 0 {
            return None;
        }
        mob.bee.attack_seen = mob.damage_sequence;
        let now = self.sim.clock.game_time();
        if self.sim.difficulty() == Difficulty::Peaceful {
            mob.calm_bee();
            return None;
        }
        let valid = |p: Target| {
            let [x, y, z] = cell(p.pos);
            p.vulnerable
                && live.owns(ChunkPos::new(x >> 4, z >> 4))
                && (self.block)(x, y, z).is_some()
        };
        if hurt
            && let Some(attacker) = mob.attacker
            && let Some(&p) = players.iter().find(|p| p.id == attacker && valid(**p))
            && let Some(uuid) = self.sim.players.shot_player(attacker, live)
        {
            mob.anger_bee(attacker, uuid, now);
            mob.brain.retaliating = self.sight(mob, p);
            if self.sim.clock.rules().universal_anger {
                mob.bee.angry_at = None;
            }
        }
        if mob.bee.anger_end <= now
            || mob
                .bee
                .angry_at
                .is_some_and(|id| self.sim.players.enderman_peaceful_player(id))
        {
            mob.calm_bee();
            return None;
        }
        let wanted = mob.bee.angry_at.and_then(|id| {
            self.online
                .get_or_init(|| self.sim.players.shot_owners())
                .get(&id)
                .copied()
        });
        let universal = mob.bee.angry_at.is_none() && self.sim.clock.rules().universal_anger;
        let target = players
            .iter()
            .copied()
            .filter(|p| {
                (Some(p.id) == wanted || universal)
                    && valid(*p)
                    && distance(mob.pose.pos, p.pos) <= 256.
            })
            .min_by(|a, b| distance(mob.pose.pos, a.pos).total_cmp(&distance(mob.pose.pos, b.pos)));
        mob.brain.prey = target.map(|p| p.id);
        target
    }

    pub(super) fn attack(&self, mob: &mut Mob, target: Target) -> (Move, Option<Strike>) {
        mob.bee.rolling = distance(mob.pose.pos, target.pos) < 4.;
        mob.brain.attack_delay = (mob.brain.attack_delay - 1).max(0);
        let strike = Strike {
            dimensions: mob.dimensions(),
            kind: Kind::Bee,
            damage: (2. + mob.effects.attack_damage_modifier()).max(0.).trunc() as f32,
            target: target.id,
            source: mob.id,
            uuid: mob.uuid,
            pose: mob.pose,
            health: mob.health,
            burning: false,
            armed: false,
            trial_knockback: false,
            baby_zombie: false,
        };
        let landed =
            mob.brain.attack_delay == 0 && strike.in_reach(&target.body) && self.sight(mob, target);
        if landed {
            mob.brain.attack_delay = 20;
        }
        let mut point = target.pos;
        point[1] += 0.5 * (target.body.max[1] - target.body.min[1]);
        (self.navigate(mob, point, 1.4), landed.then_some(strike))
    }
}

impl World {
    /// A shield, plugin veto or invulnerability leaves the stinger intact.
    pub(in crate::play) fn bee_stung(
        &self,
        view: &View,
        id: i32,
        uuid: [u8; 16],
    ) -> io::Result<()> {
        let simulation = self.mobs.clone();
        let center = view.center;
        self.call(center, move |chunks| {
            let Some(sim) = simulation.get() else {
                return;
            };
            let mut state = sim.state.lock().unwrap();
            for key in grid(center) {
                if !chunks.get(&key).is_some_and(|c| c.editable) {
                    continue;
                }
                let Some(group) = state.by_chunk.get_mut(&key) else {
                    continue;
                };
                let Some(index) = group.iter().position(|m| {
                    m.id == id
                        && m.uuid == uuid
                        && m.kind == Kind::Bee
                        && !m.bee.stung
                        && m.health > 0.
                }) else {
                    continue;
                };
                let bee = &mut Arc::make_mut(group)[index];
                bee.bee.stung = true;
                bee.calm_bee();
                let point = bee.pose.pos;
                drop(state);
                sim.play_sound("minecraft:entity.bee.sting", 6, point, 1., 1.);
                break;
            }
        })
    }
}
