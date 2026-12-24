//! Owner-local villager memories. Reconstruct the reservations from the
//! same entity snapshots that survive chunk unload, before any new search.
//! Keep the immutable terrain index separate from those transient counts.
use super::*;
use crate::auxiliary::PoiType;
use crate::mobs::Villager;
use crate::random::RandomSource;

mod acquire;
pub(super) use acquire::PoiLoads;
mod activity;
mod bell;
pub(super) use bell::{apply_glow, bell_reveals};
mod birth;
mod competition;
mod defense;
mod doors;
mod farmer;
mod food;
mod gifts;
mod raid;
mod rest;

type Pos = [i32; 3];
type Point = [f64; 3];
type Read<'a> = dyn Fn(i32, i32, i32) -> Option<u32> + 'a;
const HOME: &str = "minecraft:home";
const MEETING: &str = "minecraft:meeting";
const NONE: &str = "minecraft:none";
const NITWIT: &str = "minecraft:nitwit";

fn key([x, _, z]: Pos) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}
fn center(p: Pos) -> Point {
    p.map(|v| f64::from(v) + 0.5)
}
fn distance(a: Point, b: Pos) -> f64 {
    a.into_iter()
        .zip(center(b))
        .map(|(u, v)| (u - v).powi(2))
        .sum()
}

#[derive(Clone, Copy)]
struct Site {
    pos: Pos,
    kind: PoiType,
    occupied: bool,
}

#[derive(Default)]
pub(in crate::play::world) struct Sites {
    revision: Option<u64>,
    points: Vec<Site>,
    rings: Vec<(Pos, i64)>,
    resonances: Vec<bell::Resonance>,
}

impl Sites {
    fn refresh(&mut self, published: &Snapshot) {
        if self.revision == Some(published.revision()) {
            return;
        }
        let chunk = published.read().unwrap();
        self.revision = Some(published.revision());
        self.points.clear();
        PoiType::visit(&chunk, true, |pos, kind, occupied| {
            self.points.push(Site {
                pos,
                kind,
                occupied,
            });
        });
    }
}

type Group = (ChunkPos, Arc<Vec<Mob>>);

pub(super) fn memory_tickets<'a>(mobs: impl Iterator<Item = &'a Mob>) -> HashMap<Pos, i32> {
    let mut used = HashMap::<Pos, i32>::new();
    for mob in mobs
        .filter(|m| m.kind == Kind::Villager && (m.health > 0. || m.villager.ai.sleeping.is_some()))
    {
        let v = &mob.villager;
        for p in [v.home, v.meeting, v.potential_job, v.job]
            .into_iter()
            .flatten()
        {
            *used.entry(p).or_default() += 1;
        }
    }
    used
}

pub(super) fn reservations(chunks: &Chunks, groups: &[Group]) -> HashMap<Pos, i32> {
    let mut used = memory_tickets(groups.iter().flat_map(|(_, group)| group.iter()));
    // A saved ticket may correspond to the memory just counted. Never
    // debit both the external record and its loaded villager twice.
    for loaded in chunks.claims.iter().filter_map(|key| chunks.get(key)) {
        let data = loaded.chunk.read().unwrap();
        for claim in &loaded.village_claims {
            let [x, y, z] = claim.pos;
            if data.block(x, y, z).and_then(PoiType::for_block) == Some(claim.kind) {
                let tickets = used.entry(claim.pos).or_default();
                *tickets = (*tickets).max(claim.count);
            }
        }
    }
    used
}

/// WanderingTraderSpawner asks for ANY meeting POI, including an
/// unclaimed bell. Resolve only columns on this owner.
pub(super) fn meeting(chunks: &mut Chunks, origin: Pos) -> Option<Pos> {
    let mut best = None;
    let center = key(origin);
    for cell in
        (-3..=3).flat_map(|dx| (-3..=3).map(move |dz| ChunkPos::new(center.x + dx, center.z + dz)))
    {
        let Some(loaded) = chunks.get_mut(&cell) else {
            continue;
        };
        if !loaded.editable || loaded.copied {
            continue;
        }
        loaded.village_sites.refresh(&loaded.chunk);
        for site in &loaded.village_sites.points {
            if site.kind.id != MEETING {
                continue;
            }
            let d = site
                .pos
                .into_iter()
                .zip(origin)
                .map(|(x, y)| (i64::from(x) - i64::from(y)).pow(2))
                .sum::<i64>();
            if d <= 48 * 48 && best.is_none_or(|prior| (d, site.pos) < prior) {
                best = Some((d, site.pos));
            }
        }
    }
    best.map(|(_, pos)| pos)
}

// Resolve tickets against current blocks before exposing occupied POIs to
// the siege spawner, raid manager, cat population cap or a player carrying omen.
fn occupied(sim: &Simulation, chunks: &Chunks, point: Pos) -> Vec<(Pos, PoiType)> {
    let groups: Vec<_> = {
        let state = sim.state.lock().unwrap();
        state
            .by_chunk
            .iter()
            .filter(|(key, _)| chunks.contains_key(key))
            .map(|(&key, group)| (key, group.clone()))
            .collect()
    };
    let mut sites = Vec::new();
    for p @ [x, y, z] in reservations(chunks, &groups).into_keys() {
        if (0..3).any(|i| (p[i] >> 4).abs_diff(point[i] >> 4) > 8) {
            continue;
        }
        let Some(loaded) = chunks.get(&key(p)) else {
            continue;
        };
        let Some(kind) = loaded
            .chunk
            .read()
            .unwrap()
            .block(x, y, z)
            .and_then(PoiType::for_block)
        else {
            continue;
        };
        if kind.max_tickets == 0 {
            continue;
        }
        sites.push((p, kind));
    }
    sites
}

pub(super) fn occupied_sites(sim: &Simulation, chunks: &Chunks, origin: Pos) -> Vec<Pos> {
    occupied(sim, chunks, origin)
        .into_iter()
        .map(|(p, _)| p)
        .collect()
}

pub(super) fn is_village(sites: &[Pos], pos: Pos) -> bool {
    sites
        .iter()
        .any(|p| (0..3).all(|i| (p[i] >> 4).abs_diff(pos[i] >> 4) <= 1))
}

/// CatSpawner uses both the section distance to an occupied village POI
/// and the number of occupied beds inside a 48-block sphere.
pub(super) fn population(sim: &Simulation, chunks: &Chunks, point: Pos) -> (bool, usize) {
    let mut close = false;
    let mut homes = 0;
    for (p, kind) in occupied(sim, chunks, point) {
        close |= (0..3).all(|i| (p[i] >> 4).abs_diff(point[i] >> 4) <= 2);
        if kind.id == HOME && distance(center(point), p) <= 48. * 48. {
            homes += 1
        }
    }
    (close, homes)
}

#[derive(Default)]
pub(super) struct Village {
    now: i64,
    day: i64,
    tickets: HashMap<Pos, i32>,
    changes: HashMap<i32, competition::Change>,
    meals: food::Meals,
    players: Vec<crate::play::roster::VillagePlayer>,
    beds: Vec<(ChunkPos, i32)>,
    rings: Vec<(Pos, i64)>,
    doors: Vec<doors::Step>,
    defense: defense::Defense,
}

impl Village {
    /// PathfindToRaidGoal ends at an occupied village section or one of
    /// its neighbors. RaiderMoveThroughVillageGoal then queries HOME with
    /// Occupancy.ANY, so an unclaimed bed is still a valid search target.
    pub(super) fn raid_search(
        &self,
        chunks: &Chunks,
        at: Pos,
        visited: &[Pos],
        random: &mut impl RandomSource,
    ) -> (bool, Option<Pos>) {
        let origin = key(at);
        let mut village = false;
        let mut homes = Vec::new();
        for dz in -3..=3 {
            for dx in -3..=3 {
                let cell = ChunkPos::new(origin.x + dx, origin.z + dz);
                let Some(loaded) = chunks.get(&cell).filter(|l| l.editable && !l.copied) else {
                    continue;
                };
                for site in &loaded.village_sites.points {
                    let pos = site.pos;
                    if site.kind.max_tickets > 0
                        && self.tickets.get(&pos).is_some_and(|n| *n > 0)
                        && is_village(&[pos], at)
                    {
                        village = true;
                    }
                    if site.kind.id == HOME
                        && !visited.contains(&pos)
                        && (0..3)
                            .map(|i| (i64::from(pos[i]) - i64::from(at[i])).pow(2))
                            .sum::<i64>()
                            <= 48 * 48
                    {
                        homes.push(pos);
                    }
                }
            }
        }
        let home = (village && !homes.is_empty())
            .then(|| homes[random.next_bounded(homes.len() as i32) as usize]);
        (village, home)
    }

    pub(super) fn begin(
        sim: &Simulation,
        chunks: &mut Chunks,
        groups: &[Group],
        ground: &ground::Ground,
    ) -> io::Result<Self> {
        if sim.dimension != crate::level::BuiltinDimension::Overworld
            || !groups.iter().any(|(_, group)| {
                group.iter().any(|m| {
                    m.kind == Kind::Villager && (m.health > 0. || m.villager.ai.sleeping.is_some())
                })
            })
        {
            let mut village = Self::default();
            if sim.dimension == crate::level::BuiltinDimension::Overworld
                && groups
                    .iter()
                    .flat_map(|(_, group)| group.iter())
                    .any(|mob| mob.kind == Kind::CopperGolem && mob.health > 0.)
            {
                village.day = sim
                    .clock
                    .query_clock(crate::clocks::OVERWORLD, crate::commands::TimeQuery::Time)?;
                village.defense = defense::Defense::observe(groups);
            }
            return Ok(village);
        }
        let now = sim.clock.game_time();
        let mut rings = Vec::new();
        let changed = std::mem::take(&mut chunks.terrain.lock().unwrap().sites);
        for key in changed {
            let Some(loaded) = chunks
                .visible
                .get_mut(&key)
                .filter(|l| l.editable && !l.copied)
            else {
                continue;
            };
            loaded.village_sites.refresh(&loaded.chunk);
            // No historical rings for newly loaded villagers.
            rings.extend(
                loaded
                    .village_sites
                    .rings
                    .drain(..)
                    .filter(|(_, heard)| now.saturating_sub(*heard) <= 1),
            );
        }
        Ok(Self {
            rings,
            now,
            day: sim
                .clock
                .query_clock(crate::clocks::OVERWORLD, crate::commands::TimeQuery::Time)?,
            tickets: reservations(chunks, groups),
            changes: HashMap::new(),
            meals: food::Meals::new(sim, chunks, ground),
            players: sim
                .players
                .village_players()
                .into_iter()
                .filter(|p| chunks.contains_key(&key(p.pos.map(|n| n.floor() as i32))))
                .collect(),
            beds: Vec::new(),
            doors: Vec::new(),
            defense: defense::Defense::observe(groups),
        })
    }

    fn release(&mut self, pos: Pos) {
        if let Some(n) = self.tickets.get_mut(&pos) {
            *n = (*n - 1).max(0);
        }
    }

    fn career(
        sim: &Simulation,
        chunks: &Chunks,
        mob: &mut Mob,
        kind: &'static str,
        next: &'static str,
    ) {
        let data = &mob.villager;
        let selected = if let Some(handler) = &sim.career_events {
            let Some(owner) = sim.owner.upgrade() else {
                return;
            };
            let key = mob.pose.chunk();
            if !owner.owns(key) {
                return;
            }
            let Some(c) = chunks.get(&key) else { return };
            let chunk = c.chunk.read().unwrap().clone();
            let response = handler(events::CareerEvent {
                entity: mob.id,
                mob: events::HitMob {
                    uuid: mob.uuid,
                    kind: mob.kind.id(),
                    pose: mob.pose,
                    health: mob.health,
                },
                biome: data.biome,
                profession: data.profession,
                level: data.level,
                kind,
                next,
                chunk,
                owner,
            });
            let Some(approved) = response.as_deref().and_then(Villager::profession) else {
                return;
            };
            approved
        } else {
            next
        };
        if selected != mob.villager.profession {
            mob.villager.trades.clear();
            mob.villager.profession = selected;
        }
    }
}
