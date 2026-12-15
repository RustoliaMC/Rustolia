//! TamableAnimal goals use the owner tick snapshot. A UUID survives
//! reconnects, while an old entity ID is never followed into a new session.
use super::*;
use crate::mobs::Target;
use crate::random::RandomSource;
use std::cell::OnceCell;

mod armadillo;
mod goat;
mod llama;
mod cat;
mod combat;
mod rest;
mod snow_golem;
mod wild;
pub(super) use combat::calm;
pub(super) use llama::Caravans;

type Point = [f64; 3];
fn distance(a: Point, b: Point) -> f64 {
    let [x, y, z] = std::array::from_fn(|i| a[i] - b[i]);
    x * x + y * y + z * z
}

pub(super) struct Pack<'a> {
    sim: &'a Simulation,
    chunks: &'a Chunks,
    live: &'a TickWorld,
    block: &'a dyn Fn(i32, i32, i32) -> Option<u32>,
    players: &'a [Target],
    online: OnceCell<HashMap<[u8; 16], i32>>,
    groups: &'a [(ChunkPos, Arc<Vec<Mob>>)],
}

impl<'a> Pack<'a> {
    pub(super) fn new(
        sim: &'a Simulation,
        chunks: &'a Chunks,
        live: &'a TickWorld,
        block: &'a dyn Fn(i32, i32, i32) -> Option<u32>,
        players: &'a [Target],
        groups: &'a [(ChunkPos, Arc<Vec<Mob>>)],
    ) -> Self {
        Self {
            sim,
            chunks,
            live,
            block,
            players,
            online: OnceCell::new(),
            groups,
        }
    }

    fn local(&self, p: Target) -> bool {
        let [x, y, z] = p.pos.map(|n| n.floor() as i32);
        self.live.owns(ChunkPos::new(x >> 4, z >> 4)) && (self.block)(x, y, z).is_some()
    }

    fn owner(&self, mob: &Mob) -> Option<Target> {
        let id = self
            .online
            .get_or_init(|| self.sim.players.shot_owners())
            .get(&mob.wolf.owner?)?;
        self.players
            .iter()
            .copied()
            .find(|p| p.id == *id && self.local(*p))
    }

    fn landing(&self, mob: &Mob, to: Point) -> bool {
        self.sim
            .wolf_landing(self.chunks, self.live, self.block, mob, to)
    }

    fn propose(&self, mob: &Mob, to: Point) -> Option<Point> {
        if !self.landing(mob, to) {
            return None;
        }
        let Some(handler) = &self.sim.entity_teleport_events else {
            return Some(to);
        };
        let [x, _, z] = to.map(|v| v.floor() as i32);
        let mut chunks = HashMap::new();
        for pos in [mob.pose.chunk(), ChunkPos::new(x >> 4, z >> 4)] {
            let loaded = self.chunks.get(&pos)?;
            if !loaded.editable || loaded.copied || !self.live.owns(pos) {
                return None;
            }
            chunks.insert(pos, loaded.chunk.read().unwrap().clone());
        }
        let owner = self.sim.owner.upgrade()?;
        let revised = handler(crate::play::EntityTeleportEvent {
            id: mob.id,
            uuid: mob.uuid,
            kind: mob.kind.id(),
            pose: mob.pose,
            health: mob.health,
            to,
            chunks,
            owner,
        })?;
        (revised == to || self.landing(mob, revised)).then_some(revised)
    }

    fn teleport(&self, mob: &mut Mob, owner: Target) {
        let [x, y, z] = owner.pos.map(f64::floor);
        let mut random = mob.brain.rng();
        for _ in 0..10 {
            let dx = random.next_int_inclusive(-3, 3);
            let dz = random.next_int_inclusive(-3, 3);
            if dx.abs() < 2 && dz.abs() < 2 {
                continue;
            }
            let dy = random.next_int_inclusive(-1, 1);
            let to = [
                x + f64::from(dx) + 0.5,
                y + f64::from(dy),
                z + f64::from(dz) + 0.5,
            ];
            if let Some(dest) = self.propose(mob, to) {
                mob.wolf.teleport = Some(dest);
                mob.brain.path.clear();
                mob.brain.target = None;
                break;
            }
        }
        mob.brain.random = random.state().seed;
    }

    // BegGoal looks at the nearest player first, and only then checks both
    // hands. This goal never moves a wolf toward the item holder.
    fn beg(&self, mob: &mut Mob) {
        let now = mob.wolf.begging.take();
        mob.wolf.interested = false;
        if mob.brain.mate.is_some() || mob.brain.prey.is_some() || mob.wolf.following {
            return;
        }
        let choice = if let Some((id, time)) = now
            && time != 0
        {
            self.players
                .iter()
                .copied()
                .find(|p| p.id == id && self.local(*p) && distance(p.pos, mob.pose.pos) <= 64.)
                .map(|p| (p, time))
        } else {
            let eyes = mob.eyes();
            self.players
                .iter()
                .copied()
                .filter(|p| {
                    self.local(*p)
                        && distance(p.pos, mob.pose.pos) <= (p.tempt_range * 0.8).max(2.).powi(2)
                        && crate::targeting::clear_path(
                            &self.sim.registry,
                            eyes,
                            [p.pos[0], p.eye, p.pos[2]],
                            |[x, y, z]| (self.block)(x, y, z),
                        ) == Some(true)
                })
                .min_by(|a, b| {
                    distance(a.pos, mob.pose.pos).total_cmp(&distance(b.pos, mob.pose.pos))
                })
                .map(|p| (p, 0))
        };
        if let Some((target, mut remaining)) = choice
            && target.lures & tempt::WOLF_INTEREST != 0
        {
            if remaining == 0 {
                let mut rng = mob.brain.rng();
                remaining = 40 + rng.next_bounded(40) as u8;
                mob.brain.random = rng.state().seed;
            }
            mob.wolf.begging = Some((target.id, remaining - 1));
            mob.wolf.interested = true;
            if mob.wolf.sit_goal == Some(true) {
                mob.face_player(target, false);
            } else {
                mob.brain.look_target = Some([target.pos[0], target.eye, target.pos[2]]);
                mob.brain.look_ticks = 2;
                mob.brain.looking_around = false;
            }
        }
    }

    pub(super) fn goal(
        &self,
        mob: &mut Mob,
        opponent: &mut Option<Target>,
    ) -> Option<(Point, Point)> {
        let owner = self.owner(mob);
        let free = !mob.wolf.sitting && !mob.has_leash() && mob.passenger().is_none();
        // Folia defers an accepted teleport for one entity task tick. Do not
        // reuse a prior decision after logout, a new order, or ownership loss.
        if let Some(to) = mob.wolf.teleport.take()
            && owner.is_some()
            && free
            && self.landing(mob, to)
        {
            mob.pose.pos = to;
            mob.pose.motion = [0.; 3];
            mob.pose.grounded = true;
            mob.fall_distance = 0.;
            mob.wolf.teleports = mob.wolf.teleports.wrapping_add(1);
        }
        let [water, lava] = mob.immersion(&self.sim.registry, self.block);
        let sit = mob.brain.panic == 0
            && water == 0.
            && lava == 0.
            && ((mob.wolf.sit_goal == Some(true) && mob.wolf.sitting)
                || mob.pose.grounded
                    && (mob.wolf.sitting || mob.wolf.owner.is_some() && owner.is_none()));
        if mob.wolf.sit_goal != Some(sit) {
            mob.wolf.sit_goal = Some(sit);
            if mob.wolf.seated != sit && self.sim.wolf_sit(self.chunks, mob) {
                mob.wolf.seated = sit;
            }
            if sit {
                mob.brain.prey = None;
                mob.brain.target = None;
                mob.brain.path.clear();
                mob.brain.pursuing = false;
            }
        }
        let cat = mob.kind == Kind::Cat;
        if mob.kind == Kind::Parrot {
            let player = owner.filter(|p| {
                let d = distance(p.pos, mob.pose.pos);
                free && !sit && mob.brain.panic == 0 && (d >= 25. || mob.wolf.following && d > 1.)
            });
            mob.wolf.following = player.is_some();
            let player = player?;
            if distance(player.pos, mob.pose.pos) >= 144. {
                mob.wolf.follow_delay = mob.wolf.follow_delay.saturating_sub(1);
                if mob.wolf.follow_delay == 0 {
                    mob.wolf.follow_delay = 10;
                    self.teleport(mob, player);
                }
            }
            return Some((player.pos, [player.pos[0], player.eye, player.pos[2]]));
        }
        if cat {
            if mob.wolf.owner.is_none() {
                return self.stray(mob, free && !sit);
            }
            cat::clear_wild(mob);
        } else if !sit {
            *opponent = self.opponent(mob, owner);
        }
        let stop_distance = if cat { 25. } else { 4. };
        let follow = owner.filter(|p| {
            let d = distance(p.pos, mob.pose.pos);
            free && !sit
                && mob.brain.panic == 0
                && mob.brain.prey.is_none()
                && (d >= 100.
                    || mob.wolf.following && d > stop_distance && !mob.brain.path.is_empty())
        });
        if cat {
            let available = free && !sit && mob.brain.panic == 0 && mob.hurt_ticks != 9;
            let rest = self.rest(mob, owner, available, follow.is_some());
            if rest.is_some() {
                mob.wolf.following = false;
                mob.wolf.follow_delay = 0;
                return rest;
            }
        }
        if follow.is_none() && mob.wolf.following {
            mob.brain.path.clear();
            mob.brain.target = None;
            mob.wolf.follow_delay = 0;
        }
        mob.wolf.following = follow.is_some();
        if !cat {
            self.beg(mob);
        }
        let player = follow?;
        let far = distance(player.pos, mob.pose.pos) >= 144.;
        mob.wolf.follow_delay = mob.wolf.follow_delay.saturating_sub(1);
        if !far {
            mob.brain.look_ticks = 2;
            mob.brain.looking_around = false;
            mob.brain.look_target = Some([player.pos[0], player.eye, player.pos[2]]);
        }
        if mob.wolf.follow_delay > 0 {
            return None;
        }
        mob.wolf.follow_delay = 10;
        if far {
            self.teleport(mob, player);
            None
        } else {
            Some((player.pos, [player.pos[0], player.eye, player.pos[2]]))
        }
    }
}
