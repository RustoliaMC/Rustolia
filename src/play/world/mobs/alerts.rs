//! HurtByTargetGoal.setAlertOthers, using only this owner’s active groups.
use super::*;
use crate::registry::CollisionBox;

#[derive(Default)]
pub(super) struct Batch(Vec<Alert>);

type Alert = (Kind, i32, EntityPose, i32, Option<[u8; 16]>);

impl Batch {
    pub(super) fn observe(&mut self, prior: &Mob, mob: &Mob) {
        if matches!(mob.kind, Kind::Piglin | Kind::PiglinBrute | Kind::Hoglin)
            && mob.hurt_ticks == 9
            && let Some(attacker) = mob.attacker
        {
            self.0.push((mob.kind, mob.id, mob.pose, attacker, None));
        }
        if mob.kind == Kind::ZombifiedPiglin {
            if mob.brain.piglin.alert
                && let Some(target) = mob.brain.prey
            {
                self.0.push((mob.kind, mob.id, mob.pose, target, None));
            }
            return;
        }
        if matches!(
            mob.kind,
            Kind::Silverfish | Kind::Endermite | Kind::Bee | Kind::Wolf
        ) && mob.brain.retaliating
            && (!prior.brain.retaliating || prior.brain.prey != mob.brain.prey)
            && let Some(attacker) = mob.brain.prey
        {
            self.0
                .push((mob.kind, mob.id, mob.pose, attacker, mob.wolf.owner));
        }
    }

    pub(super) fn publish(
        self,
        sim: &Simulation,
        next: &mut HashMap<ChunkPos, Vec<Mob>>,
        decisions: &super::targeting::Decisions<'_>,
    ) {
        for (kind, id, pose, attacker, owner) in self.0 {
            let Some(candidate) = decisions.resolve(attacker) else {
                continue;
            };
            let Some(name) = sim.players.mob_target_name(attacker) else {
                continue;
            };
            let bee_target = if kind == Kind::Bee {
                let Some(uuid) = sim
                    .players
                    .shot_owners()
                    .into_iter()
                    .find_map(|(uuid, id)| (id == attacker).then_some(uuid))
                else {
                    continue;
                };
                Some((uuid, sim.clock.game_time()))
            } else {
                None
            };
            let teams = sim.clock.teams();
            let allied = teams.by_member(&name);
            // AABB.unitCubeFromLowerCorner(position).inflate(followRange,10,followRange)
            let [x, y, z] = pose.pos;
            let r = if kind == Kind::ZombifiedPiglin {
                35.
            } else {
                16.
            };
            let area = CollisionBox {
                min: [x - r, y - 10., z - r],
                max: [x + 1. + r, y + 11., z + 1. + r],
            };
            let center = pose.chunk();
            let distance = (r / 16.0).ceil() as i32;
            for key in (-distance..=distance).flat_map(|z| {
                (-distance..=distance).map(move |x| ChunkPos::new(center.x + x, center.z + z))
            }) {
                let Some(group) = next.get_mut(&key) else {
                    continue;
                };
                for ally in group {
                    let piglin_pair = matches!(kind, Kind::Piglin | Kind::PiglinBrute)
                        && matches!(ally.kind, Kind::Piglin | Kind::PiglinBrute);
                    if ally.id == id
                        || (ally.kind != kind && !piglin_pair)
                        || (ally.kind.nether() && ally.baby())
                        || ally.health <= 0.
                        || ally.brain.prey.is_some()
                        || (kind == Kind::Wolf && ally.wolf.owner != owner)
                        || !area.intersects_entity(&ally.body(ally.pose.pos))
                    {
                        continue;
                    }
                    if let Some(team) = allied
                        && teams
                            .by_member(&crate::play::operators::format_uuid(ally.uuid))
                            .is_some_and(|other| std::ptr::eq(team, other))
                    {
                        continue;
                    }
                    let Some(Some(selected)) = decisions.decide(
                        ally,
                        None,
                        Some(candidate),
                        crate::mobs::TargetReason::TargetAttackedNearbyEntity,
                    ) else {
                        continue;
                    };
                    let redirected = selected.id != attacker;
                    let attacker = selected.id;
                    // Alerting sets a target, not hurt memory. The recipient
                    // must not alert another group or restart its wake timer.
                    if kind == Kind::ZombifiedPiglin {
                        super::piglin::target(ally, attacker);
                    } else if ally.kind.nether() {
                        let Some(uuid) = sim.players.shot_player(attacker, decisions.live) else {
                            continue;
                        };
                        let nether = ally.nether.as_mut().unwrap();
                        if nether.pacified > 0 {
                            continue;
                        }
                        nether.anger = if ally.kind == Kind::Hoglin { 200 } else { 600 };
                        nether.angry_at = Some(uuid);
                        ally.brain.prey = Some(attacker);
                    } else if let Some((uuid, now)) = bee_target {
                        let uuid = if redirected {
                            let Some(uuid) = sim.players.shot_player(attacker, decisions.live)
                            else {
                                continue;
                            };
                            uuid
                        } else {
                            uuid
                        };
                        ally.anger_bee(attacker, uuid, now);
                    } else {
                        ally.brain.prey = Some(attacker);
                    }
                    ally.brain.retaliating = false;
                    ally.brain.unseen_ticks = 0;
                }
            }
        }
    }
}
