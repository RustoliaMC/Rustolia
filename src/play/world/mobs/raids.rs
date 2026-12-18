//! Raid state is shared per dimension. Only the region owning the eight
//! chunk buffer around a center may advance it or add an omen. Snapshots
//! keep the registry lock out of block reads and plugin callbacks.
use super::*;
use crate::commands::RaidResult;
use crate::level::BuiltinDimension;
use crate::mobs::RaidMember;
use crate::play::{HitMob, RaidAction, RaidBar, RaidEvent, RaidStatus};
use crate::random::RandomSource;
use std::collections::BTreeMap;

mod command;
mod saved;
mod tick;
mod wave;

type Pos = [i32; 3];
type Uuid = [u8; 16];
type Members = Vec<(i32, HitMob, i32, bool)>;

#[derive(Clone)]
struct Raid {
    id: i32,
    center: Pos,
    started: bool,
    active: bool,
    ticks: i64,
    omen: i32,
    groups: i32,
    waves: i32,
    cooldown: i32,
    post: i32,
    total: f32,
    status: RaidStatus,
    heroes: Vec<Uuid>,
    // Rebuilt from loaded raiders. These fields are not part of Raid.MAP_CODEC.
    celebration: i32,
    spawn: Option<Pos>,
    progress: f32,
    remaining: i32,
    // Ticks spent waiting on raiders that are alive in another owner's region.
    foreign_wait: i32,
}

#[derive(Clone)]
pub(super) struct Raids {
    saved: saved::Disk,
    last_id: i32,
    raids: BTreeMap<i32, Raid>,
}

impl Default for Raids {
    fn default() -> Self {
        Self {
            saved: saved::Disk::default(),
            last_id: 1,
            raids: BTreeMap::new(),
        }
    }
}

fn cell([x, _, z]: Pos) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}
fn dist(a: Pos, b: Pos) -> f64 {
    (0..3)
        .map(|i| (f64::from(a[i]) - f64::from(b[i])).powi(2))
        .sum()
}

impl Raids {
    fn nearest(&self, pos: Pos, live: Option<&TickWorld>) -> Option<&Raid> {
        self.raids
            .values()
            .filter(|r| {
                r.active
                    && r.status != RaidStatus::Stopped
                    && dist(r.center, pos) < 9216.
                    && live.is_none_or(|l| l.owns_teleport_area(cell(r.center)))
            })
            .min_by(|a, b| dist(a.center, pos).total_cmp(&dist(b.center, pos)))
    }
}

impl Raid {
    fn new(center: Pos, difficulty: Difficulty) -> Self {
        Self {
            id: -1,
            center,
            started: false,
            active: true,
            ticks: 0,
            omen: 0,
            groups: 0,
            waves: match difficulty {
                Difficulty::Peaceful => 0,
                Difficulty::Easy => 3,
                Difficulty::Normal => 5,
                Difficulty::Hard => 7,
            },
            cooldown: 300,
            post: 0,
            total: 0.,
            status: RaidStatus::Ongoing,
            heroes: Vec::new(),
            celebration: 0,
            spawn: None,
            progress: 0.,
            remaining: 0,
            foreign_wait: 0,
        }
    }

    fn more_waves(&self) -> bool {
        self.groups < self.waves + i32::from(self.omen > 1)
    }

    fn members(&self, sim: &Simulation, live: &TickWorld) -> Members {
        if !self.started {
            return vec![];
        }
        // A wave can start ninety-eight blocks from the village. Tracking
        // range is independent of a connected player's packet view radius.
        let origin = cell(self.center);
        let groups: Vec<_> = {
            let state = sim.state.lock().unwrap();
            state
                .by_chunk
                .iter()
                .filter(|(key, _)| key.x.abs_diff(origin.x) <= 8 && key.z.abs_diff(origin.z) <= 8)
                .map(|(_, m)| m.clone())
                .collect()
        };
        let mut members = Vec::new();
        for group in groups {
            for mob in group.iter() {
                let Some(member) = mob.brain.raid else {
                    continue;
                };
                if member.id == self.id && mob.health > 0. && live.owns(mob.pose.chunk()) {
                    let snapshot = HitMob {
                        uuid: mob.uuid,
                        pose: mob.pose,
                        health: mob.health,
                        kind: mob.kind.id(),
                    };
                    members.push((mob.id, snapshot, member.wave, member.leader));
                }
            }
        }
        members
    }

    // Live raiders of this raid standing outside the chunks the current owner
    // controls. They are only counted, never touched or reported to plugins.
    fn foreign_alive(&self, sim: &Simulation, live: &TickWorld) -> i32 {
        if !self.started {
            return 0;
        }
        let origin = cell(self.center);
        let state = sim.state.lock().unwrap();
        state
            .by_chunk
            .iter()
            .filter(|(key, _)| {
                key.x.abs_diff(origin.x) <= 8 && key.z.abs_diff(origin.z) <= 8 && !live.owns(**key)
            })
            .flat_map(|(_, group)| group.iter())
            .filter(|mob| mob.health > 0. && mob.brain.raid.is_some_and(|m| m.id == self.id))
            .count() as i32
    }

    fn dispatch(
        &self,
        sim: &Simulation,
        chunks: &Chunks,
        raiders: Members,
        action: RaidAction,
    ) -> bool {
        let Some(handle) = &sim.raid_events else {
            return true;
        };
        let Some(owner) = sim.owner.upgrade() else {
            return false;
        };
        let Some(loaded) = chunks.get(&cell(self.center)) else {
            return false;
        };
        let chunk = loaded.chunk.read().unwrap().clone();
        handle(RaidEvent {
            id: self.id,
            center: self.center,
            started: self.started,
            active_ticks: self.ticks,
            omen: self.omen,
            groups: self.groups,
            waves: self.waves,
            health: raiders.iter().map(|(_, m, ..)| m.health).sum(),
            status: self.status,
            active: self.active,
            progress: self.progress,
            remaining: self.remaining,
            viewers: sim.players.raid_viewers(&owner, self.id),
            heroes: self.heroes.clone(),
            raiders,
            action,
            chunk,
            owner,
        })
    }
}

impl World {
    pub(in crate::play) fn raid_boss(&self, pos: [f64; 3]) -> Option<RaidBar> {
        let guard = self.mobs.get()?.raids.lock().ok()?;
        let raid = guard.nearest(pos.map(|x| x.floor() as i32), None)?;
        Some(RaidBar {
            id: raid.id,
            progress: raid.progress,
            remaining: raid.remaining,
            status: raid.status,
        })
    }

    pub(in crate::play) fn village_omen(
        &self,
        view: &View,
        slot: &roster::Slot,
        pos: Pos,
    ) -> io::Result<bool> {
        if (self.copied() && !self.in_place_java())
            || self.ground.get().is_none()
            || self.mobs.get().is_none()
        {
            return Ok(false);
        }
        let simulation = self.mobs.clone();
        let live = self.live.clone();
        self.ground_call(view, Some(slot), move |_, chunks, claim| {
            let sim = simulation.get().unwrap();
            let key = cell(pos);
            if sim.difficulty() == Difficulty::Peaceful
                || !live.owns(key)
                || !chunks.get(&key).is_some_and(|c| sim.gameplay_editable(c))
            {
                return claim.respond(false);
            }
            let sites = village::occupied_sites(sim, chunks, pos);
            let eligible = village::is_village(&sites, pos)
                && sim
                    .raids
                    .lock()
                    .unwrap()
                    .nearest(pos, Some(&live))
                    .is_none_or(|r| r.omen < 5);
            claim.respond(eligible)
        })
    }

    pub(in crate::play) fn trigger_raid(
        &self,
        view: &View,
        slot: &roster::Slot,
        origin: Pos,
        level: i32,
    ) -> io::Result<()> {
        self.begin_raid(view, slot, origin, level, None).map(|_| ())
    }

    // A manual start still runs createOrExtendRaid, including trigger veto
    // and absorption of an existing Raid Omen, before overriding its level.
    fn begin_raid(
        &self,
        view: &View,
        slot: &roster::Slot,
        origin: Pos,
        level: i32,
        command: Option<i32>,
    ) -> io::Result<RaidResult> {
        if (self.copied() && !self.in_place_java())
            || self.ground.get().is_none()
            || self.mobs.get().is_none()
        {
            return Ok(RaidResult::Failed);
        }
        let simulation = self.mobs.clone();
        let live = self.live.clone();
        let player = slot.id;
        let profile = slot.profile_id;
        let current = view.center;
        self.ground_call(view, Some(slot), move |_, chunks, claim| {
            let sim = simulation.get().unwrap();
            if command.is_some() {
                if sim
                    .raids
                    .lock()
                    .unwrap()
                    .nearest(origin, Some(&live))
                    .is_some()
                {
                    return claim.respond(RaidResult::Already);
                }
                if sim
                    .players
                    .state(player)
                    .is_none_or(|s| s.mode == crate::properties::GameMode::Spectator)
                {
                    return claim.respond(RaidResult::Failed);
                }
            }
            if !sim.clock.rules().raids
                || sim.dimension != BuiltinDimension::Overworld
                || !live.owns_teleport_area(current)
                || !live.owns_teleport_area(cell(origin))
            {
                return claim.respond(RaidResult::Failed);
            }
            // Raids.createOrExtendRaid uses a sphere, not a section box.
            // The arithmetic mean is floored, including negative coordinates.
            let mut sum = [0i64; 3];
            let mut count = 0;
            for point in village::occupied_sites(sim, chunks, origin)
                .into_iter()
                .filter(|p| dist(*p, origin) <= 4096.)
            {
                for i in 0..3 {
                    sum[i] += i64::from(point[i]);
                }
                count += 1;
            }
            let center = if count == 0 {
                origin
            } else {
                sum.map(|s| s.div_euclid(count) as i32)
            };
            let key = cell(center);
            if !live.owns_teleport_area(key)
                || !chunks.get(&key).is_some_and(|c| sim.gameplay_editable(c))
            {
                return claim.respond(RaidResult::Failed);
            }
            let mut raid = sim
                .raids
                .lock()
                .unwrap()
                .nearest(center, Some(&live))
                .cloned()
                .unwrap_or_else(|| Raid::new(center, sim.difficulty()));
            let absorb = !raid.started || (raid.status == RaidStatus::Ongoing && raid.omen < 5);
            if !absorb && command.is_none() {
                return claim.respond(RaidResult::Failed);
            }
            if absorb
                && !raid.dispatch(
                    sim,
                    chunks,
                    raid.members(sim, &live),
                    RaidAction::Trigger(player),
                )
            {
                return claim.respond(RaidResult::Vetoed);
            }
            let first = absorb && level > 0 && raid.groups == 0;
            raid.omen = command.unwrap_or_else(|| raid.omen.saturating_add(level).clamp(0, 5));
            claim.commit(|| {
                let mut all = sim.raids.lock().unwrap();
                if raid.id < 0 {
                    all.last_id = all
                        .last_id
                        .checked_add(1)
                        .ok_or_else(|| invalid("raid id space exhausted"))?;
                    raid.id = all.last_id;
                }
                all.raids.insert(raid.id, raid);
                Ok(RaidResult::Started)
            })?;
            if first {
                sim.players.raid_trigger(profile);
            }
            Ok(())
        })
    }
}

impl Simulation {
    pub(super) fn nearby_raid(&self, pos: Pos) -> Option<(RaidStatus, bool)> {
        let owner = self.owner.upgrade()?;
        let all = self.raids.lock().unwrap();
        let raid = all.nearest(pos, Some(&owner))?;
        Some((
            raid.status,
            raid.groups > 0 && !(raid.remaining == 0 && raid.cooldown > 0),
        ))
    }

    pub(super) fn raid_destination(&self, member: RaidMember) -> Option<(Pos, bool)> {
        let all = self.raids.lock().unwrap();
        let raid = all.raids.get(&member.id)?;
        match raid.status {
            RaidStatus::Ongoing | RaidStatus::Loss if raid.active => {
                Some((raid.center, raid.status == RaidStatus::Loss))
            }
            _ => None,
        }
    }

    pub(super) fn raid_credit(&self, member: RaidMember, uuid: Uuid) {
        if member.leader {
            self.players.raid_captain(uuid);
        }
        if let Some(raid) = self.raids.lock().unwrap().raids.get_mut(&member.id)
            && raid.status == RaidStatus::Ongoing
            && !raid.heroes.contains(&uuid)
        {
            raid.heroes.push(uuid);
        }
    }
}
