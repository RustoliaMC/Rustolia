//! Target changes use immutable owner views and finish before navigation,
//! attack windup or a strike can observe the proposed identity.
use super::*;
use crate::mobs::{Target, TargetReason};
use crate::play::operators::format_uuid;
use crate::random::RandomSource;
use std::cell::OnceCell;

impl Mob {
    pub(super) fn edit_plugin_ai(&mut self, field: i32, value: i32) -> bool {
        match (field, value) {
            (24, 0..) if value != self.id => {
                self.brain.target_revision = self.brain.target_revision.wrapping_add(1);
                self.brain.prey = (value != 0).then_some(value);
                self.brain.retaliating = false;
                self.brain.unseen_ticks = 0;
                self.brain.path.clear();
                self.brain.pursuing = false;
            }
            (25, 0 | 1) => self.brain.unaware = value == 0,
            (26, 0 | 1) => self.brain.aggressive = Some(value != 0),
            _ => return false,
        }
        true
    }

    pub(super) fn merge_plugin_ai(&mut self, old: &Mob, edited: &Mob) {
        if old.brain.target_revision != edited.brain.target_revision {
            self.edit_plugin_ai(24, edited.brain.prey.unwrap_or_default());
        }
        self.brain.unaware = edited.brain.unaware;
        self.brain.aggressive = edited.brain.aggressive;
        self.brain.target_revision = edited.brain.target_revision;
    }
}

impl World {
    // A projectile shooter can be beyond the victim's view but still owned
    // by this region. Only search the wider region on a local snapshot miss.
    pub(in crate::play) fn attacker_group(
        &self,
        center: ChunkPos,
        region: crate::region::RegionId,
        uuid: [u8; 16],
    ) -> Option<Arc<Vec<Mob>>> {
        let contains = |group: &Arc<Vec<Mob>>| group.iter().any(|m| m.uuid == uuid);
        if let Some(group) = self.mob_snapshot(center).into_iter().find(contains) {
            return Some(group);
        }
        let keys = self.live.region_chunks(region);
        let state = self.mobs.get()?.state.lock().unwrap();
        keys.iter()
            .filter_map(|key| state.by_chunk.get(key))
            .find(|g| contains(g))
            .cloned()
    }
}

pub(super) struct Decisions<'a> {
    sim: &'a Simulation,
    pub(super) live: &'a TickWorld,
    pub(super) terrain: &'a HashMap<ChunkPos, Arc<ChunkData>>,
    players: &'a [Target],
    groups: &'a [(ChunkPos, Arc<Vec<Mob>>)],
    index: OnceCell<Index<'a>>,
    entities: OnceCell<HashMap<i32, &'a Mob>>,
    dead_players: OnceCell<HashSet<i32>>,
    residents: OnceCell<HashMap<ChunkPos, Vec<&'a Mob>>>,
}

fn snapshot(mob: &Mob) -> events::HitMob {
    events::HitMob {
        kind: mob.kind.id(),
        pose: mob.pose,
        uuid: mob.uuid,
        health: mob.health,
    }
}

impl<'a> Decisions<'a> {
    pub(super) fn new(
        sim: &'a Simulation,
        live: &'a TickWorld,
        terrain: &'a HashMap<ChunkPos, Arc<ChunkData>>,
        players: &'a [Target],
        groups: &'a [(ChunkPos, Arc<Vec<Mob>>)],
    ) -> Self {
        Self {
            sim,
            live,
            terrain,
            players,
            groups,
            index: OnceCell::new(),
            entities: OnceCell::new(),
            dead_players: OnceCell::new(),
            residents: OnceCell::new(),
        }
    }

    pub(super) fn entity(&self, id: i32) -> Option<&Mob> {
        if !(FIRST_ID..END_ID).contains(&id) {
            return None;
        }
        let groups = self.groups;
        self.entities
            .get_or_init(|| {
                let mut index = HashMap::with_capacity(groups.iter().map(|(_, g)| g.len()).sum());
                for (pos, group) in groups {
                    if self.live.owns(*pos) {
                        index.extend(group.iter().map(|m| (m.id, m)));
                    }
                }
                index
            })
            .get(&id)
            .copied()
    }

    // Existing targets and attackers are ID lookups. Only a new search
    // visits the resident buckets, in the original chunk and member order.
    pub(super) fn candidates(
        &self,
        origin: ChunkPos,
        radius: i32,
        ids: [Option<i32>; 3],
        villagers: bool,
        golems: bool,
    ) -> impl Iterator<Item = &Mob> {
        let active = |key| {
            self.live
                .chunk_state(key)
                .is_some_and(|s| s.status == FullChunkStatus::EntityTicking)
        };
        let known = ids
            .into_iter()
            .flatten()
            .filter_map(|id| self.entity(id))
            .filter(move |m| {
                let p = m.pose.chunk();
                m.health > 0.
                    && p.x.abs_diff(origin.x) <= radius as u32
                    && p.z.abs_diff(origin.z) <= radius as u32
                    && active(p)
            });
        let residents = (villagers || golems).then(|| {
            self.residents.get_or_init(|| {
                let mut index = HashMap::<_, Vec<_>>::new();
                for (pos, group) in self.groups {
                    for mob in group.iter() {
                        if mob.health > 0.
                            && matches!(
                                mob.kind,
                                Kind::Villager | Kind::WanderingTrader | Kind::IronGolem
                            )
                        {
                            index.entry(*pos).or_default().push(mob);
                        }
                    }
                }
                index
            })
        });
        known.chain(residents.into_iter().flat_map(move |index| {
            (-radius..=radius)
                .flat_map(move |z| {
                    (-radius..=radius).map(move |x| ChunkPos::new(origin.x + x, origin.z + z))
                })
                .filter_map(move |p| index.get(&p).filter(|_| active(p)))
                .flatten()
                .copied()
                .filter(move |m| {
                    (if m.kind == Kind::IronGolem {
                        golems
                    } else {
                        villagers
                    }) && !ids.contains(&Some(m.id))
                })
        }))
    }

    fn dead(&self, id: i32) -> bool {
        if (FIRST_ID..END_ID).contains(&id) {
            self.entity(id).is_some_and(|mob| mob.health <= 0.)
        } else {
            self.dead_players
                .get_or_init(|| self.sim.players.dead_mob_targets(self.live))
                .contains(&id)
        }
    }

    pub(super) fn resolve(&self, id: i32) -> Option<Target> {
        self.local(id, true)
    }

    pub(super) fn target_uuid(&self, id: i32) -> Option<[u8; 16]> {
        self.entity(id)
            .map(|m| m.uuid)
            .or_else(|| self.sim.players.shot_player(id, self.live))
    }

    pub(super) fn allied(&self, mob: &Mob, id: i32) -> bool {
        let teams = self.sim.clock.teams();
        let Some(ours) = teams.by_member(&format_uuid(mob.uuid)) else {
            return false;
        };
        let name = self
            .entity(id)
            .map(|m| format_uuid(m.uuid))
            .or_else(|| self.sim.players.mob_target_name(id));
        name.and_then(|name| teams.by_member(&name))
            .is_some_and(|theirs| std::ptr::eq(ours, theirs))
    }

    // Hurt memory and group alerts can refer to a resident or a player.
    // Never look outside the snapshot that supplied this tick's targets.
    pub(super) fn combat_target(&self, mob: &Mob, id: i32) -> Option<Target> {
        let t = self.resolve(id)?;
        let [x, _, z] = t.pos.map(|v| v.floor() as i32);
        let key = ChunkPos::new(x >> 4, z >> 4);
        (mob.id != id
            && self.terrain.contains_key(&key)
            && self.live.owns(key)
            && (0..3)
                .map(|i| (mob.pose.pos[i] - t.pos[i]).powi(2))
                .sum::<f64>()
                <= mob.follow_range().powi(2)
            && !self.allied(mob, id))
        .then_some(t)
    }

    pub(super) fn remembered_mob(&self, mob: &Mob, uuid: [u8; 16]) -> Option<Target> {
        let range = mob.follow_range();
        let origin = mob.pose.chunk();
        let radius = (range / 16.).ceil() as u32;
        let other = self
            .groups
            .iter()
            .filter(|(p, _)| p.x.abs_diff(origin.x) <= radius && p.z.abs_diff(origin.z) <= radius)
            .flat_map(|(_, group)| group.iter())
            .find(|other| other.uuid == uuid)?;
        self.combat_target(mob, other.id)
    }

    fn local(&self, id: i32, combat: bool) -> Option<Target> {
        if (FIRST_ID..END_ID).contains(&id) {
            return self
                .entity(id)
                .filter(|mob| mob.health > 0. && (!combat || !mob.invulnerable))
                .map(illagers::target);
        }
        let player = self
            .players
            .iter()
            .find(|p| p.id == id && (!combat || p.vulnerable))?;
        self.sim.players.shot_player(id, self.live)?;
        Some(*player)
    }

    pub(super) fn decide(
        &self,
        mob: &Mob,
        previous: Option<i32>,
        proposed: Option<Target>,
        mut reason: TargetReason,
    ) -> Option<Option<Target>> {
        if mob.no_ai || mob.brain.unaware {
            return Some(None);
        }
        let id = proposed.map(|t| t.id);
        let combat = reason != TargetReason::Tempt;
        if combat && id == previous {
            return Some(proposed);
        }
        if let Some(id) = id {
            if id == mob.id {
                return None;
            }
            self.local(id, combat)?;
        }
        let Some(handler) = self.sim.target_events.as_ref() else {
            return Some(proposed);
        };
        if reason == TargetReason::ForgotTarget
            && let Some(old) = previous
        {
            if self.dead(old) {
                reason = TargetReason::TargetDied;
            } else if self.resolve(old).is_none() {
                reason = TargetReason::TargetInvalid;
            }
        } else if reason == TargetReason::ClosestPlayer
            && id.is_some_and(|i| (FIRST_ID..END_ID).contains(&i))
        {
            reason = TargetReason::ClosestEntity;
        }
        let chunk = mob.pose.chunk();
        if !self.live.owns(chunk) {
            return None;
        }
        let previous_mob = previous.and_then(|i| self.entity(i));
        let target_mob = id.and_then(|i| self.entity(i));
        let selected = handler(events::TargetEvent {
            creaking: [Some(mob), previous_mob, target_mob].map(|actor| {
                let actor = actor?;
                (actor.kind == crate::mobs::Kind::Creaking)
                    .then_some((actor.creaking_home, actor.brain.creaking.active))
            }),
            source: snapshot(mob),
            source_id: mob.id,
            previous,
            previous_mob: previous_mob.map(snapshot),
            proposed: id,
            target_mob: target_mob.map(snapshot),
            target_item: None,
            reason,
            chunk: self.terrain.get(&chunk)?.clone(),
            owner: self.sim.owner.upgrade()?,
        })?;
        match selected {
            Some(id) if id == mob.id => None,
            Some(id) => Some(self.local(id, combat)),
            None => Some(None),
        }
    }

    pub(super) fn base_tick(&self, mob: &mut Mob) {
        if !self.sim.reload.get(self.sim.vanilla_fixes.mc183990, |s| {
            s.vanilla_fixes.mc183990
        }) {
            return;
        }
        let Some(previous) = mob.brain.prey else {
            return;
        };
        if self.dead(previous)
            && let Some(next) = self.decide(mob, Some(previous), None, TargetReason::TargetDied)
        {
            mob.brain.prey = next.map(|t| t.id);
            mob.brain.retaliating = false;
            mob.brain.unseen_ticks = 0;
        }
    }

    /// The village defense selector can install a mob before player
    /// acquisition runs. Dispatch once at the boundary between the two.
    pub(super) fn opponent(
        &self,
        mob: &mut Mob,
        previous: Option<i32>,
        target: Option<Target>,
    ) -> Option<Target> {
        let reason = mob.brain.acquisition_reason.take();
        if previous == mob.brain.prey || mob.brain.prey != target.map(|t| t.id) {
            return target;
        }
        let reason = if target.is_none() {
            TargetReason::ForgotTarget
        } else if let Some(reason) = reason {
            reason
        } else if mob.brain.retaliating || mob.hurt_ticks >= 8 && mob.attacker == mob.brain.prey {
            TargetReason::TargetAttackedEntity
        } else {
            TargetReason::ClosestPlayer
        };
        match self.decide(mob, previous, target, reason) {
            Some(next) => {
                mob.brain.prey = next.map(|t| t.id);
                next
            }
            None => {
                mob.brain.prey = previous;
                previous.and_then(|id| self.resolve(id))
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Goal {
    Villager,
    Golem,
    Turtle,
    Piglin,
    Axolotl,
    Wolf,
    Armadillo,
    Llama,
    Enemy,
}

impl Goal {
    fn of(mob: &Mob) -> Option<Self> {
        match mob.kind {
            Kind::Villager | Kind::WanderingTrader => Some(Self::Villager),
            Kind::IronGolem => Some(Self::Golem),
            Kind::Turtle if mob.baby() && !mob.fish.in_water => Some(Self::Turtle),
            Kind::Piglin | Kind::PiglinBrute => Some(Self::Piglin),
            Kind::Axolotl => Some(Self::Axolotl),
            Kind::Wolf => Some(Self::Wolf),
            Kind::Armadillo if !mob.in_shell() => Some(Self::Armadillo),
            kind if kind.llama() => Some(Self::Llama),
            _ => None,
        }
    }

    fn targets(mob: &Mob) -> &'static [Self] {
        use Goal::*;
        match mob.kind {
            Kind::WitherSkeleton => &[Piglin, Golem, Turtle],
            kind if kind.skeleton_family() => &[Golem, Turtle],
            Kind::Drowned => &[Villager, Golem, Axolotl, Turtle],
            Kind::Husk | Kind::Zombie | Kind::ZombieVillager => &[Villager, Golem, Turtle],
            Kind::Slime(_) | Kind::MagmaCube(_) | Kind::Spider | Kind::CaveSpider => &[Golem],
            Kind::Rabbit if mob.rabbit.variant == 99 => &[Wolf],
            Kind::Shulker => &[Enemy],
            _ => &[],
        }
    }

    fn threat(mob: &Mob) -> Option<(Self, f64)> {
        match mob.kind {
            kind if kind.skeleton_family() => Some((Self::Wolf, 6.)),
            kind if kind.spider() => Some((Self::Armadillo, 6.)),
            Kind::Wolf if mob.wolf.owner.is_none() => Some((Self::Llama, 24.)),
            _ => None,
        }
    }
}

// Keep rare targets out of the much denser general population. The input
// groups already contain only columns ticking on this owner.
#[derive(Default)]
struct Index<'a>(HashMap<Goal, nearby::Cells<&'a Mob>>);

impl<'a> Index<'a> {
    fn collect(mobs: impl Iterator<Item = &'a Mob>) -> Self {
        let mut index = Self::default();
        for mob in mobs.filter(|m| m.health > 0. && !m.invulnerable) {
            if let Some(goal) = Goal::of(mob) {
                index.0.entry(goal).or_default().insert(mob.pose.pos, mob);
            }
            if mob.kind.hostile() {
                index
                    .0
                    .entry(Goal::Enemy)
                    .or_default()
                    .insert(mob.pose.pos, mob);
            }
        }
        index
    }

    fn nearest(
        &self,
        mob: &Mob,
        goal: Goal,
        range: f64,
        mut allowed: impl FnMut(&Mob) -> bool,
    ) -> Option<&'a Mob> {
        let mut area = mob.body(mob.pose.pos);
        let mut inflate = [range, 4., range];
        if goal == Goal::Enemy {
            // Defense searches the plane perpendicular to the attachment.
            inflate = [range; 3];
            inflate[match mob.brain.shulker_face {
                0 | 1 => 1,
                2 | 3 => 2,
                _ => 0,
            }] = 4.;
        } else if matches!(goal, Goal::Armadillo | Goal::Llama)
            || goal == Goal::Wolf && mob.kind.skeleton_family()
        {
            inflate[1] = 3.;
        }
        for (i, by) in inflate.into_iter().enumerate() {
            area.min[i] -= by;
            area.max[i] += by;
        }
        let mut best: Option<(f64, &Mob)> = None;
        for &other in self.0.get(&goal)?.around(mob.pose.pos, range) {
            let d = distance(mob, other);
            if d > range * range
                || other.id == mob.id
                || best.is_some_and(|(old, m)| old < d || old == d && m.id <= other.id)
                || !area.intersects_entity(&other.body(other.pose.pos))
                || !allowed(other)
            {
                continue;
            }
            best = Some((d, other));
        }
        best.map(|(_, m)| m)
    }
}

fn distance(a: &Mob, b: &Mob) -> f64 {
    (0..3)
        .map(|i| (a.pose.pos[i] - b.pose.pos[i]).powi(2))
        .sum()
}

// The Creaking and Guardian AvoidEntityGoals share the eight-block
// targeting range and the shorter vertical search margin.
pub(super) fn avoid_threat<'a>(
    sim: &Simulation,
    mob: &Mob,
    nearby: impl Iterator<Item = &'a Mob>,
    block: &dyn Fn(i32, i32, i32) -> Option<u32>,
) -> Option<&'a Mob> {
    let mut area = mob.body(mob.pose.pos);
    for (axis, by) in [8., 3., 8.].into_iter().enumerate() {
        area.min[axis] -= by;
        area.max[axis] += by;
    }
    let teams = sim.clock.teams();
    let team = teams.by_member(&format_uuid(mob.uuid));
    nearby
        .filter(|other| {
            !other.invulnerable
                && distance(mob, other) <= 64.
                && area.intersects_entity(&other.body(other.pose.pos))
                && !team.is_some_and(|ours| {
                    teams
                        .by_member(&format_uuid(other.uuid))
                        .is_some_and(|theirs| std::ptr::eq(ours, theirs))
                })
                && crate::targeting::clear_path(
                    &sim.registry,
                    mob.eyes(),
                    other.eyes(),
                    |[x, y, z]| block(x, y, z),
                ) == Some(true)
        })
        .min_by(|a, b| distance(mob, a).total_cmp(&distance(mob, b)))
}

/// TargetingConditions applies visibility when starting a player goal.
pub(super) fn combat_players<'a>(
    mob: &Mob,
    players: &'a [Target],
    visibility: &HashMap<i32, crate::mobs::PlayerVisibility>,
) -> std::borrow::Cow<'a, [Target]> {
    let eligible = |target: &Target| {
        Some(target.id) == mob.brain.prey
            || (mob.hurt_ticks >= 8 && Some(target.id) == mob.attacker)
            || visibility.get(&target.id).is_none_or(|profile| {
                let range = profile.range(mob.kind, mob.follow_range());
                (0..3)
                    .map(|i| (mob.pose.pos[i] - target.pos[i]).powi(2))
                    .sum::<f64>()
                    <= range * range
            })
    };
    if visibility.is_empty() || players.iter().all(eligible) {
        std::borrow::Cow::Borrowed(players)
    } else {
        std::borrow::Cow::Owned(players.iter().copied().filter(eligible).collect())
    }
}

impl Decisions<'_> {
    fn index(&self) -> &Index<'_> {
        self.index.get_or_init(|| {
            Index::collect(
                self.groups
                    .iter()
                    .filter(|(pos, _)| self.terrain.contains_key(pos) && self.live.owns(*pos))
                    .flat_map(|(_, group)| group.iter()),
            )
        })
    }

    fn nearest(
        &self,
        mob: &Mob,
        goal: Goal,
        range: f64,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
    ) -> Option<&Mob> {
        let index = self.index();
        if !index.0.contains_key(&goal) {
            return None;
        }
        let teams = self.sim.clock.teams();
        let team = teams.by_member(&format_uuid(mob.uuid));
        if goal == Goal::Enemy && team.is_none() {
            return None;
        }
        index.nearest(mob, goal, range, |other| {
            !team.is_some_and(|ours| {
                teams
                    .by_member(&format_uuid(other.uuid))
                    .is_some_and(|theirs| std::ptr::eq(ours, theirs))
            }) && (goal == Goal::Villager
                || crate::targeting::clear_path(
                    &self.sim.registry,
                    mob.eyes(),
                    other.eyes(),
                    |[x, y, z]| block(x, y, z),
                ) == Some(true))
        })
    }

    pub(super) fn unseen_resident(&self, mob: &Mob) -> Option<i32> {
        if mob.brain.retaliating
            || !self.sim.zombie_aggressive_towards_villager
            || !Goal::targets(mob).contains(&Goal::Villager)
        {
            return None;
        }
        let target = self.entity(mob.brain.prey?)?;
        (target.kind == Kind::Villager).then_some(target.id)
    }

    pub(super) fn prey(
        &self,
        mob: &Mob,
        id: Option<i32>,
        random: &mut impl RandomSource,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
    ) -> Option<Target> {
        let goals = Goal::targets(mob);
        if goals.is_empty() {
            return None;
        }
        let range = mob.follow_range();
        if let Some(id) = id {
            let other = self.entity(id)?;
            if other.health <= 0.
                || other.invulnerable
                || other.id == mob.id
                || !self.terrain.contains_key(&other.pose.chunk())
                || distance(mob, other) > range * range
                || mob.kind == Kind::Shulker && other.kind == Kind::Shulker
                || mob.kind == Kind::Drowned && other.kind == Kind::Drowned
                || other.kind == Kind::Turtle
                    && !mob.brain.retaliating
                    && mob.attacker != Some(id)
                    && Goal::of(other) != Some(Goal::Turtle)
            {
                return None;
            }
            return Some(illagers::target(other));
        }
        for &goal in goals {
            if goal == Goal::Villager && !self.sim.zombie_aggressive_towards_villager {
                continue;
            }
            if (mob.kind.cube_size().is_some() || random.next_bounded(5) == 0)
                && let Some(other) = self.nearest(mob, goal, range, block)
            {
                return Some(illagers::target(other));
            }
        }
        None
    }

    pub(super) fn avoid(&self, mob: &mut Mob, block: &dyn Fn(i32, i32, i32) -> Option<u32>) {
        if mob.kind == Kind::Wolf && mob.wolf.owner.is_some() && mob.brain.avoiding {
            mob.brain.avoiding = false;
            mob.brain.avoid_target = None;
            mob.brain.path.clear();
            mob.brain.target = None;
        }
        let Some((goal, range)) = Goal::threat(mob) else {
            return;
        };
        if mob.brain.avoiding && !mob.brain.path.is_empty() {
            return;
        }
        mob.brain.avoiding = false;
        mob.brain.avoid_target = None;
        if mob.brain.panic > 0 || mob.ticks > 1 && mob.ticks.wrapping_add(mob.id) & 1 != 0 {
            return;
        }
        let Some(other) = self.nearest(mob, goal, range, block) else {
            return;
        };
        if goal == Goal::Llama {
            let mut rng = mob.brain.rng();
            let flee = avoids_llama(other.horse.strength, rng.next_bounded(5));
            mob.brain.random = rng.state().seed;
            if !flee {
                return;
            }
        }
        mob.start_avoidance(&self.sim.registry, block, other.pose.pos);
    }
}

// WolfAvoidEntityGoal compares strength to a zero-based roll, inclusively.
fn avoids_llama(strength: u8, roll: i32) -> bool {
    i32::from(strength) >= roll
}

// CaveSpider overrides finalizeSpawn and skips SpiderEffectsGroupData.
pub(super) fn spider_effect(
    difficulty: Difficulty,
    effective: f32,
    rng: &mut impl RandomSource,
) -> Option<crate::effects::Kind> {
    use crate::effects::Kind::*;
    let special = ((effective - 2.) / 2.).clamp(0., 1.);
    if difficulty != Difficulty::Hard || rng.next_float() >= 0.1 * special {
        return None;
    }
    Some(match rng.next_bounded(5) {
        0 | 1 => Speed,
        2 => Strength,
        3 => Regeneration,
        _ => Invisibility,
    })
}

impl Simulation {
    pub(super) fn natural_spider(&self, mob: &mut Mob) -> io::Result<()> {
        if mob.spawn_origin != Some(crate::mobs::SpawnOrigin::Natural) {
            return Ok(());
        }
        if let Some(kind) = mob.brain.spider_effect.take() {
            mob.effects.give(
                kind,
                crate::effects::Details {
                    duration: -1,
                    amplifier: 0,
                    ambient: false,
                    visible: true,
                    icon: true,
                },
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn actor(id: i32, kind: Kind, x: f64) -> Mob {
        let mut mob = Mob::new(
            FIRST_ID + id,
            kind,
            EntityPose {
                pos: [x, 64., 0.5],
                grounded: true,
                ..Default::default()
            },
            false,
        )
        .unwrap();
        mob.brain.random = 12345;
        mob
    }

    #[test]
    fn plugin_target_and_awareness_survive_ai_publication() {
        let old = actor(1, Kind::Zombie, 0.);
        let mut published = old.clone();
        let mut ticking = old.clone();
        let third = FIRST_ID + 3;
        assert!(!published.edit_plugin_ai(24, old.id));
        assert!(published.edit_plugin_ai(24, third));
        assert!(published.edit_plugin_ai(25, 0));
        assert!(published.edit_plugin_ai(26, 1));
        ticking.brain.prey = Some(FIRST_ID + 2);
        ticking.merge_plugin_ai(&old, &published);
        assert_eq!(ticking.brain.prey, Some(third));
        assert!(ticking.brain.unaware && !ticking.no_ai && ticking.aggressive());
        let restored = Mob::load(FIRST_ID + 9, &ticking.save()).unwrap();
        assert!(restored.brain.unaware && !restored.no_ai);
        assert!(ticking.edit_plugin_ai(24, 0));
        assert!(ticking.brain.prey.is_none());
        assert!(ticking.edit_plugin_ai(25, 1));
        assert!(!ticking.brain.unaware);
    }

    fn flat(_: i32, y: i32, _: i32) -> Option<u32> {
        Some(u32::from(y < 64))
    }

    fn target(mob: &Mob, other: &Mob) -> Option<Target> {
        let index = Index::collect([other].into_iter());
        Goal::targets(mob)
            .iter()
            .find_map(|&goal| index.nearest(mob, goal, mob.follow_range(), |_| true))
            .map(illagers::target)
    }

    fn avoids(mob: &Mob, other: &Mob) -> bool {
        let Some((goal, range)) = Goal::threat(mob) else {
            return false;
        };
        Index::collect([other].into_iter())
            .nearest(mob, goal, range, |_| true)
            .is_some()
    }

    #[test]
    fn sneaking_invisibility_armor_and_heads_scale_new_combat_targets() {
        use crate::mobs::PlayerVisibility;

        let x = 0.5;
        let mob = actor(1, Kind::Skeleton, x);
        let candidate = |distance| illagers::target(&actor(2, Kind::Zombie, x + distance));
        let range = mob.follow_range();
        let check = |mob: &Mob, profile, distance: f64| {
            let players = [candidate(distance)];
            !combat_players(mob, &players, &HashMap::from([(players[0].id, profile)])).is_empty()
        };
        let sneak = PlayerVisibility::new(2, 0, None);
        assert!(check(&mob, sneak, range * 0.79));
        assert!(!check(&mob, sneak, range * 0.81));
        let invisible = PlayerVisibility::new(32, 0, None);
        assert!(check(&mob, invisible, 2.));
        assert!(!check(&mob, invisible, range * 0.5));
        let armored = PlayerVisibility::new(32, 4, None);
        assert!(check(&mob, armored, range * 0.69));
        assert!(!check(&mob, armored, range * 0.71));
        let skull = PlayerVisibility::new(2, 1, Some("minecraft:skeleton_skull"));
        assert!(check(&mob, skull, range * 0.39));
        assert!(!check(&mob, skull, range * 0.41));
        assert!(check(&actor(1, Kind::Stray, x), skull, range * 0.41));

        let mut tracking = mob;
        tracking.brain.prey = Some(candidate(range * 0.75).id);
        assert!(check(&tracking, invisible, range * 0.75));
    }

    #[test]
    fn zombie_villager_target_survives_unseen_memory_expiry() -> io::Result<()> {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let stone = registry.default_block_state("minecraft:stone").unwrap();
        let air = registry.default_block_state("minecraft:air").unwrap();
        let terrain = |x, y, _| Some(if y < 64 || x == 2 { stone } else { air });
        let villager = actor(2, Kind::Villager, 4.5);
        let mut zombie = actor(1, Kind::Zombie, 0.5);
        zombie.brain.prey = Some(villager.id);
        zombie.brain.unseen_ticks = 30;
        let seek = |mob: &Mob, id, _: &mut crate::random::LegacyRandomSource| {
            (id == Some(villager.id))
                .then(|| target(mob, &villager))
                .flatten()
        };
        for _ in 0..80 {
            let (_, _, strike) = zombie.steer_residents(
                &registry,
                &terrain,
                &[],
                None,
                &|_, _, next, _| Some(next),
                &seek,
                Some(villager.id),
            );
            assert!(strike.is_none());
            assert_eq!(zombie.brain.prey, Some(villager.id));
            assert_eq!(zombie.brain.unseen_ticks, 0);
        }
        Ok(())
    }

    #[test]
    fn skeleton_family_flees_wolves_and_hunts_land_hatchlings_golems_and_piglins() {
        let mut wolf = actor(2, Kind::Wolf, 17.);
        let golem = actor(3, Kind::IronGolem, 17.);
        let mut turtle = actor(4, Kind::Turtle, 17.);
        let piglin = actor(5, Kind::Piglin, 17.);
        let brute = actor(6, Kind::PiglinBrute, 17.);
        for kind in [
            Kind::Skeleton,
            Kind::Stray,
            Kind::Bogged,
            Kind::Parched,
            Kind::WitherSkeleton,
        ] {
            let mob = actor(1, kind, 15.5);
            wolf.wolf.owner = None;
            assert!(avoids(&mob, &wolf));
            wolf.wolf.owner = Some([1; 16]);
            assert!(avoids(&mob, &wolf));
            assert_eq!(target(&mob, &golem).unwrap().id, golem.id);
            turtle.age = 0;
            turtle.fish.in_water = false;
            assert!(target(&mob, &turtle).is_none());
            turtle.age = -100;
            assert!(target(&mob, &turtle).is_some());
            turtle.fish.in_water = true;
            assert!(target(&mob, &turtle).is_none());
            for enemy in [&piglin, &brute] {
                assert_eq!(target(&mob, enemy).is_some(), kind == Kind::WitherSkeleton);
            }
        }
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn skeleton_bow_respects_target_veto_and_releases_at_resident() {
        let reg = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT).unwrap();
        let air = reg.default_block_state("minecraft:air").unwrap();
        let stone = reg.default_block_state("minecraft:stone").unwrap();
        let flat = |_: i32, y: i32, _: i32| Some(if y < 64 { stone } else { air });
        let mut bow = actor(1, Kind::Skeleton, 0.5);
        let golem = actor(2, Kind::IronGolem, 6.5);
        let query = |m: &Mob, _, _: &mut crate::random::LegacyRandomSource| target(m, &golem);
        let veto = |_: &Mob, _, proposed: Option<Target>, _| {
            assert_eq!(proposed.unwrap().id, golem.id);
            None
        };
        assert!(
            bow.bow_attack(&reg, &flat, &[], true, &veto, &query)
                .1
                .is_none()
        );
        assert_eq!(bow.brain.prey, None);
        assert_eq!(bow.brain.bow.drawing, 0);
        let mut shots = Vec::new();
        for tick in 1..=21 {
            bow.ticks = tick;
            if let Some(shot) = bow
                .bow_attack(&reg, &flat, &[], true, &|_, _, next, _| Some(next), &query)
                .1
            {
                shots.push((tick, shot.id));
            }
        }
        assert_eq!(shots, [(21, golem.id)]);
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn contact_attacks_and_avoidance_use_real_collision_shapes() {
        let reg = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT).unwrap();
        let air = reg.default_block_state("minecraft:air").unwrap();
        let stone = reg.default_block_state("minecraft:stone").unwrap();
        let flat = |_: i32, y: i32, _: i32| Some(if y < 64 { stone } else { air });
        for kind in [Kind::Slime(2), Kind::MagmaCube(2), Kind::Rabbit] {
            let mut mob = actor(1, kind, 0.5);
            mob.rabbit.variant = 99;
            let other = actor(
                2,
                if kind == Kind::Rabbit {
                    Kind::Wolf
                } else {
                    Kind::IronGolem
                },
                1.,
            );
            let (_, _, hit) = mob.steer_residents(
                &reg,
                &flat,
                &[],
                None,
                &|_, _, next, _| Some(next),
                &|m, _, _| target(m, &other),
                None,
            );
            assert_eq!(hit.unwrap().target, other.id);
        }
        for kind in [
            Kind::Wolf,
            Kind::Spider,
            Kind::CaveSpider,
            Kind::Skeleton,
            Kind::WitherSkeleton,
        ] {
            let mut mob = actor(1, kind, 0.5);
            mob.brain.pursuing = true;
            let threat = [3.5, 64., 0.5];
            assert!((0..50).any(|_| mob.start_avoidance(&reg, &flat, threat)));
            assert!(mob.brain.avoiding && !mob.brain.pursuing);
            assert!(!mob.brain.path.is_empty());
            let end = mob.brain.target.unwrap();
            assert!((end[0] - threat[0]).hypot(end[2] - threat[2]) > 3.);
        }
    }

    #[test]
    fn zombie_family_hunts_hatchlings_and_only_drowned_hunts_axolotls() {
        let mut turtle = actor(2, Kind::Turtle, 2.);
        turtle.age = -20;
        let axolotl = actor(3, Kind::Axolotl, 2.);
        for kind in [
            Kind::Zombie,
            Kind::ZombieVillager,
            Kind::Husk,
            Kind::Drowned,
        ] {
            let mob = actor(1, kind, 0.);
            assert!(target(&mob, &turtle).is_some());
            assert_eq!(target(&mob, &axolotl).is_some(), kind == Kind::Drowned);
        }
    }

    #[test]
    fn slime_and_magma_cube_hop_toward_golem() {
        let reg = crate::registry::terrain_registry(&["minecraft:stone"]);
        let golem = actor(2, Kind::IronGolem, 1.);
        for kind in [Kind::Slime(2), Kind::MagmaCube(2)] {
            let mut cube = actor(1, kind, 0.5);
            let (_, jump, _) = cube.steer_residents(
                &reg,
                &flat,
                &[],
                None,
                &|_, _, next, _| Some(next),
                &|m, _, _| target(m, &golem),
                None,
            );
            assert!(jump);

            assert_eq!(cube.brain.prey, Some(golem.id));
        }
    }

    #[test]
    fn spider_avoids_only_unrolled_armadillos_and_needs_dark_for_golems() {
        let reg = crate::registry::terrain_registry(&["minecraft:stone"]);
        let golem = actor(2, Kind::IronGolem, 2.);
        for kind in [Kind::Spider, Kind::CaveSpider] {
            let mut mob = actor(1, kind, 0.5);
            let mut armadillo = actor(3, Kind::Armadillo, 3.);
            assert!(avoids(&mob, &armadillo));
            armadillo
                .armadillo
                .as_mut()
                .unwrap()
                .switch(crate::mobs::Shell::Scared);
            assert!(!avoids(&mob, &armadillo));
            for dark in [false, true] {
                mob.brain.spider_dark = dark;
                mob.steer_residents(
                    &reg,
                    &flat,
                    &[],
                    None,
                    &|_, _, next, _| Some(next),
                    &|m, _, _| target(m, &golem),
                    None,
                );
                assert_eq!(mob.brain.prey, dark.then_some(golem.id));
            }
        }
    }

    #[test]
    fn spider_effect_roll_requires_hard_and_scales_with_local_difficulty() {
        let mut rng = crate::random::LegacyRandomSource::new(1234);
        let mut counts = [0; 4];
        for _ in 0..10000 {
            assert!(spider_effect(Difficulty::Normal, 4., &mut rng).is_none());
            assert!(spider_effect(Difficulty::Hard, 2., &mut rng).is_none());
            if let Some(effect) = spider_effect(Difficulty::Hard, 4., &mut rng) {
                use crate::effects::Kind::*;
                counts[match effect {
                    Speed => 0,
                    Strength => 1,
                    Regeneration => 2,
                    Invisibility => 3,
                    _ => panic!(),
                }] += 1;
            }
        }
        assert!((350..450).contains(&counts[0]));
        assert!(counts[1..].iter().all(|n| (150..250).contains(n)));
    }

    #[test]
    fn wolf_avoids_llamas_only_when_wild_and_shakes_on_dry_ground() {
        let mut wolf = actor(1, Kind::Wolf, 0.5);
        assert!(!avoids_llama(1, 4));
        assert!(avoids_llama(4, 4));
        assert!(avoids_llama(5, 4));
        let llama = actor(2, Kind::Llama, 23.);
        assert!(avoids(&wolf, &llama));
        wolf.wolf.owner = Some([1; 16]);
        assert!(!avoids(&wolf, &llama));
        assert_eq!(wolf.wolf_wetness(true), None);
        wolf.pose.grounded = false;
        assert_eq!(wolf.wolf_wetness(false), None);
        wolf.pose.grounded = true;
        wolf.brain.path.push([1, 64, 1]);
        assert_eq!(wolf.wolf_wetness(false), None);
        wolf.brain.path.clear();
        assert_eq!(wolf.wolf_wetness(false), Some(8));
        assert_eq!(wolf.wolf_wetness(true), Some(56));
        assert_eq!(wolf.wolf_wetness(false), Some(8));
        for _ in 0..45 {
            assert_eq!(wolf.wolf_wetness(false), None);
        }
        assert_eq!(wolf.wolf_wetness(true), None);
    }

    #[test]
    fn killer_rabbit_targets_wolf_and_shulker_retaliates_against_non_player() {
        let reg = crate::registry::terrain_registry(&["minecraft:stone"]);
        let wolf = actor(2, Kind::Wolf, 1.);
        let mut rabbit = actor(1, Kind::Rabbit, 0.5);
        assert!(target(&rabbit, &wolf).is_none());
        rabbit.rabbit.variant = 99;
        rabbit.steer_residents(
            &reg,
            &flat,
            &[],
            None,
            &|_, _, next, _| Some(next),
            &|m, _, _| target(m, &wolf),
            None,
        );
        assert_eq!(rabbit.brain.prey, Some(wolf.id));
        let mut sentry = actor(3, Kind::Shulker, 2.);
        sentry.attacker = Some(wolf.id);
        sentry.hurt_ticks = 9;
        let selected = sentry.shulker_target(
            &reg,
            &flat,
            &[],
            true,
            &|_, _, next, reason| {
                assert_eq!(reason, TargetReason::TargetAttackedEntity);
                Some(next)
            },
            &|_, id, _| (id == Some(wolf.id)).then(|| illagers::target(&wolf)),
        );
        assert_eq!(selected.unwrap().id, wolf.id);
        assert!(sentry.brain.retaliating);
        assert!(target(&sentry, &actor(4, Kind::Zombie, 3.)).is_some());
    }
}
