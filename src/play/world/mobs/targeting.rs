//! Target changes use immutable owner views and finish before navigation,
//! attack windup or a strike can observe the proposed identity.
use super::*;
use crate::mobs::{Target, TargetReason};
use std::cell::OnceCell;

pub(super) struct Decisions<'a> {
    sim: &'a Simulation,
    pub(super) live: &'a TickWorld,
    terrain: &'a HashMap<ChunkPos, Arc<ChunkData>>,
    players: &'a [Target],
    groups: &'a [(ChunkPos, Arc<Vec<Mob>>)],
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
            entities: OnceCell::new(),
            dead_players: OnceCell::new(),
            residents: OnceCell::new(),
        }
    }

    fn entity(&self, id: i32) -> Option<&Mob> {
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
        if mob.no_ai {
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
