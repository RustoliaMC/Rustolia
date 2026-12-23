//! Loaded school membership is resolved from one owner snapshot. Recruitment
//! updates the whole group on publication, including fish ticked earlier.
use super::*;
use crate::mobs::{FishActivity as Activity, Strike, Target};
use crate::random::RandomSource;
use crate::registry::CollisionBox;

mod axolotl;
pub(super) mod dolphin;
mod frog;
mod hunt;
mod nautilus;
mod path;
mod puff;
mod squid;
mod turtle;

type Point = [f64; 3];
type Cell = [i32; 3];

fn cell(point: Point) -> Cell {
    point.map(|v| v.floor() as i32)
}

fn center(cell: Cell) -> Point {
    cell.map(|v| f64::from(v) + 0.5)
}

fn distance(a: Point, b: Point) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum()
}

fn inflate(mut body: CollisionBox, radius: f64) -> CollisionBox {
    body.min = body.min.map(|v| v - radius);
    body.max = body.max.map(|v| v + radius);
    body
}

pub(super) struct Schools<'a> {
    sim: &'a Simulation,
    live: &'a TickWorld,
    groups: &'a [(ChunkPos, Arc<Vec<Mob>>)],
    players: &'a [Target],
    block: &'a dyn Fn(i32, i32, i32) -> Option<u32>,
    dolphin_items: &'a dolphin::Items,
    members: HashMap<i32, &'a Mob>,
    schools: HashMap<(ChunkPos, std::mem::Discriminant<Kind>), Vec<&'a Mob>>,
    leaders: HashMap<i32, i32>,
    followers: HashMap<i32, usize>,
    puffers: Vec<(ChunkPos, i32)>,
    attacks: Vec<Strike>,
    aid: Vec<(Strike, CollisionBox)>,
    tongues: Vec<(i32, i32, bool)>,
    laying: Vec<i32>,
    swimmers: Option<std::collections::HashSet<i32>>,
    turtle_nests: Vec<(i32, Cell)>,
}

impl<'a> Schools<'a> {
    pub(super) fn new(
        sim: &'a Simulation,
        live: &'a TickWorld,
        groups: &'a [(ChunkPos, Arc<Vec<Mob>>)],
        players: &'a [Target],
        block: &'a dyn Fn(i32, i32, i32) -> Option<u32>,
        dolphin_items: &'a dolphin::Items,
    ) -> Self {
        let mut schools = Self {
            sim,
            live,
            groups,
            players,
            block,
            dolphin_items,
            members: HashMap::new(),
            schools: HashMap::new(),
            leaders: HashMap::new(),
            followers: HashMap::new(),
            puffers: Vec::new(),
            attacks: Vec::new(),
            aid: Vec::new(),
            tongues: Vec::new(),
            laying: Vec::new(),
            swimmers: None,
            turtle_nests: Vec::new(),
        };
        for (key, group) in groups {
            if !schools.active(*key) {
                continue;
            }
            for mob in group.iter().filter(|m| m.kind.fish()) {
                if mob.kind == Kind::Pufferfish {
                    schools.puffers.push((*key, mob.id));
                } else if mob.kind.schooling() && mob.health > 0. {
                    schools.members.insert(mob.id, mob);
                    schools
                        .schools
                        .entry((*key, std::mem::discriminant(&mob.kind)))
                        .or_default()
                        .push(mob);
                }
            }
        }
        for &mob in schools.members.values() {
            if let Some(leader) = mob.fish.leader.and_then(|id| schools.members.get(&id))
                && leader.id != mob.id
                && leader.kind == mob.kind
                && leader.fish.leader.is_none()
                && distance(leader.pose.pos, mob.pose.pos) <= 121.
            {
                schools.leaders.insert(mob.id, leader.id);
                *schools.followers.entry(leader.id).or_default() += 1;
            }
        }
        schools
    }

    fn active(&self, key: ChunkPos) -> bool {
        self.live.owns(key)
            && self
                .live
                .chunk_state(key)
                .is_some_and(|c| c.status == FullChunkStatus::EntityTicking)
    }

    fn nearby(&self, key: ChunkPos) -> impl Iterator<Item = &Mob> {
        grid(key)
            .filter(move |p| self.active(*p))
            .filter_map(move |p| self.groups.binary_search_by_key(&p, |(k, _)| *k).ok())
            .flat_map(move |i| self.groups[i].1.iter())
            .filter(|m| m.health > 0.)
    }

    fn local_player(&self, player: &Target) -> bool {
        let [x, _, z] = cell(player.pos);
        player.vulnerable && self.live.owns(ChunkPos::new(x >> 4, z >> 4))
    }

    fn recruit(&mut self, mob: &mut Mob) {
        if self.leaders.contains_key(&mob.id) || self.followers.contains_key(&mob.id) {
            return;
        }
        if mob.fish.school_delay > 0 {
            mob.fish.school_delay -= 1;
            return;
        }
        let mut rng = mob.brain.rng();
        mob.fish.reset_school_delay(&mut rng);
        mob.brain.random = rng.state().seed;
        let capacity = if mob.kind == Kind::Salmon { 5 } else { 8 };
        let area = inflate(mob.body(mob.pose.pos), 8.);
        let mut leader = mob.id;
        let mut available = [0; 8];
        let mut count = 0;
        // Keep the original chunk/member order for leader and follower selection.
        let kind = std::mem::discriminant(&mob.kind);
        for other in grid(mob.pose.chunk())
            .filter_map(|p| self.schools.get(&(p, kind)))
            .flatten()
        {
            if other.kind != mob.kind
                || self.leaders.contains_key(&other.id)
                || !area.intersects_entity(&other.body(other.pose.pos))
            {
                continue;
            }
            if let Some(&followers) = self.followers.get(&other.id) {
                if leader == mob.id && followers + 1 < capacity {
                    leader = other.id;
                }
            } else if count < capacity {
                available[count] = other.id;
                count += 1;
            }
            if count == capacity && leader != mob.id {
                break;
            }
        }
        let used = self.followers.get(&leader).copied().unwrap_or(0) + 1;
        for id in available
            .into_iter()
            .take(count)
            .filter(|&id| id != leader)
            .take(capacity - used)
        {
            self.leaders.insert(id, leader);
            *self.followers.entry(leader).or_default() += 1;
        }
    }

    pub(super) fn steer(
        &mut self,
        mob: &mut Mob,
        chunks: &Chunks,
        goal: Option<(Point, Point)>,
        decisions: &targeting::Decisions<'_>,
    ) -> ([f32; 2], bool, Option<Strike>) {
        let select = mob.ticks <= 1 || mob.ticks.wrapping_add(mob.id) & 1 == 0;
        if mob.kind.nautilus() {
            return self.nautilus(mob, goal, select);
        }
        if mob.kind.squid() {
            self.squid(mob, select);
            return ([0.; 2], false, None);
        }
        if mob.kind == Kind::Dolphin {
            return self.dolphin(mob, chunks, select, decisions);
        }
        if mob.kind == Kind::Axolotl {
            return self.axolotl(mob, goal, select);
        }
        if mob.kind == Kind::Pufferfish {
            self.puff(mob, chunks, select);
        } else if mob.kind.schooling() && select {
            self.recruit(mob);
        }
        let [water, _] = mob.immersion(&self.sim.registry, self.block);
        if mob.kind == Kind::Tadpole {
            mob.fish.in_water = water > 0.;
            if mob.fish.in_water {
                mob.pose.motion[1] += 0.005;
                let pace = if mob.brain.tempted.is_some() {
                    1.25
                } else {
                    0.5
                };
                let waypoint = self.waypoint(mob, goal.map(|g| g.0), select);
                return (mob.swim_axolotl(waypoint, pace), false, None);
            }
        }
        if water == 0. {
            mob.brain.path.clear();
            mob.fish.activity = Activity::Idle;
            mob.fish.speed = 0.;
            if mob.pose.grounded {
                let mut random = mob.brain.rng();
                for axis in [0, 2] {
                    mob.pose.motion[axis] += f64::from((random.next_float() * 2. - 1.) * 0.05);
                }
                mob.brain.random = random.state().seed;
                mob.pose.motion[1] += f64::from(0.4f32);
                mob.pose.grounded = false;
                mob.brain.impulse_revision = mob.brain.impulse_revision.wrapping_add(1);
                self.sim.voice(mob, "flop");
            }
            return ([0.; 2], false, None);
        }
        let leader = self
            .leaders
            .get(&mob.id)
            .and_then(|id| self.members.get(id))
            .map(|m| m.pose.pos);
        let (goal, pace) = self.navigate(mob, leader, select);
        let [x, y, z] = cell(mob.eyes());
        let eyes = (self.block)(x, y, z)
            .and_then(|id| self.sim.registry.block_metadata(id))
            .and_then(|m| self.sim.registry.fluid_properties(m).ok().flatten())
            .is_some_and(|(name, h)| {
                name == "water" && f64::from(y) + f64::from(h) > mob.eyes()[1]
            });
        (mob.swim_fish(goal, pace, eyes), false, None)
    }

    pub(super) fn resolve(
        self,
        chunks: &Chunks,
        next: &mut HashMap<ChunkPos, Vec<Mob>>,
        strikes: &mut Vec<Strike>,
        deaths: &mut Vec<Mob>,
        silverfish: &mut Vec<Mob>,
    ) -> io::Result<()> {
        if !self.members.is_empty() {
            for mob in next
                .values_mut()
                .flatten()
                .filter(|m| self.members.contains_key(&m.id))
            {
                mob.fish.leader = self.leaders.get(&mob.id).copied();
            }
        }
        self.sting(chunks, next, strikes, deaths, silverfish)?;
        self.catch(chunks, next, deaths, silverfish)?;
        self.resolve_hunts(chunks, next, deaths, silverfish)
    }
}
