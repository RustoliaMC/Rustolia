//! Boat and animal links to players, other entities and fence knots. Region ticks only read the holder
//! snapshot. Re-resolving a saved UUID requires a login on the same owner.
use super::*;
use crate::drops::GroundItem;
use crate::mobs::{Leash, Target};
use crate::play::{HitMob, LeashEvent};
use crate::player_data::Item;
use crate::random::RandomSource;

mod group;
mod knots;
use group::{Candidate, Endpoint};
pub(in crate::play) use knots::KnotAction;
pub(super) use knots::Knots;

#[derive(Clone, Copy)]
pub(in crate::play) enum LeadUse {
    Attach,
    Transfer,
    Release,
    Cut,
    Denied(bool),
}

enum Change {
    Transfer {
        player: i32,
        offhand: bool,
        destination: Leash,
    },
    Hand {
        player: i32,
        offhand: bool,
        attach: bool,
    },
    Distance,
    HolderGone,
    AnimalGone,
}

type Point = [f64; 3];
type Goal = (Point, Point);

fn difference(a: Point, b: Point) -> Point {
    std::array::from_fn(|axis| a[axis] - b[axis])
}
const MAX_LEAD_MOMENTUM: f64 = 180.;

fn lead_momentum(momentum: f64) -> f64 {
    crate::drops::motion::finite_or_zero(momentum).clamp(-MAX_LEAD_MOMENTUM, MAX_LEAD_MOMENTUM)
}

fn length(a: Point) -> f64 {
    a.into_iter().map(|v| v * v).sum::<f64>().sqrt()
}
fn center(player: &Target) -> Point {
    std::array::from_fn(|i| (player.body.min[i] + player.body.max[i]) * 0.5)
}
fn distance(mob: &Endpoint, player: &Target) -> f64 {
    let mut pos = mob.pose.pos;
    pos[1] += mob.dimensions[1] * 0.5;
    length(difference(pos, center(player)))
}

fn lead_drop(
    chunks: &Chunks,
    ground: &ground::Ground,
    mob: &Endpoint,
) -> io::Result<Vec<GroundItem>> {
    ground.prepare(
        chunks,
        ground::Source::Mob(mob.pose.pos),
        vec![Item::new("minecraft:lead", 1)?],
    )
}

impl Simulation {
    fn lead_sound(&self, key: &str, at: Point, category: u8) {
        let seed = self.sound_seed.lock().unwrap().next_long();
        self.sound_at(key, category, at, 1., 1., seed);
    }

    fn lead_event(
        &self,
        chunks: &Chunks,
        mob: &Endpoint,
        change: Change,
        drop_lead: bool,
    ) -> Option<bool> {
        let Some(callback) = &self.leash_events else {
            return Some(drop_lead);
        };
        let mut holder = mob.leash;
        let (player, hand, cause) = match change {
            Change::Transfer {
                player,
                offhand,
                destination,
            } => {
                holder = Some(destination);
                (player, offhand as u8, 0)
            }
            Change::Hand {
                player,
                offhand,
                attach,
            } => (player, offhand as u8, u8::from(!attach)),
            Change::Distance => (-1, 0, 2),
            Change::HolderGone => (-1, 0, 3),
            Change::AnimalGone => (-1, 0, 4),
        };
        let owner = self.owner.upgrade()?;
        let pos = mob.pose.chunk();
        let chunk = chunks.get(&pos)?.chunk.read().unwrap().clone();
        callback(LeashEvent {
            holder_mob: holder
                .filter(|link| link.animal_holder())
                .or_else(|| mob.leash.filter(Leash::animal_holder))
                .and_then(|link| self.holder_endpoint(pos, link).map(|m| (m.id, m.event()))),
            knot: holder
                .and_then(Leash::knot)
                .or_else(|| mob.leash.and_then(Leash::knot)),
            entity: mob.id,
            mob: mob.event(),
            player,
            holder: holder.and_then(|link| link.holder).unwrap_or(player),
            hand,
            cause,
            drop_lead,
            chunk,
            owner,
        })
    }

    // A dead animal cannot be reloaded. Stage the lead with death rewards
    // even when doMobLoot is disabled. Its default gate is doEntityDrops.
    pub(super) fn death_lead(
        &self,
        chunks: &Chunks,
        ground: &ground::Ground,
        mob: &Mob,
        drops: &mut Vec<GroundItem>,
    ) -> io::Result<()> {
        let mob = &Endpoint::animal(mob);
        let drop = self.clock.rules().entity_drops;
        if self
            .lead_event(chunks, mob, Change::AnimalGone, drop)
            .unwrap_or(drop)
        {
            drops.extend(lead_drop(chunks, ground, mob)?);
        }
        Ok(())
    }

    pub(super) fn boat_lead_drop(
        &self,
        chunks: &Chunks,
        ground: &ground::Ground,
        boat: &Boat,
        drops: &mut Vec<GroundItem>,
    ) -> io::Result<()> {
        if boat.leash.and_then(|l| l.holder).is_some() {
            // AbstractBoat.remove explicitly defaults to dropping the lead.
            let source = Endpoint::boat(boat);
            if self
                .lead_event(chunks, &source, Change::AnimalGone, true)
                .unwrap_or(true)
            {
                drops.extend(lead_drop(chunks, ground, &source)?);
            }
        }
        Ok(())
    }

    pub(super) fn boat_lead(
        &self,
        chunks: &Chunks,
        ground: &ground::Ground,
        boat: &mut Boat,
        drops: &mut Vec<GroundItem>,
        knots: &mut Knots,
        in_water: bool,
    ) -> io::Result<()> {
        let mut source = Endpoint::boat(boat);
        self.pull_leash(
            chunks,
            ground,
            &mut source,
            &|x, y, z| {
                let key = ChunkPos::new(x >> 4, z >> 4);
                let chunk = chunks.get(&key)?.chunk.read().unwrap();
                self.registry.block_id(chunk.block(x, y, z)?)
            },
            drops,
            knots,
            || in_water,
        )?;
        boat.pose = source.pose;
        boat.leash = source.leash;
        Ok(())
    }

    pub(super) fn lead_goal(
        &self,
        chunks: &Chunks,
        ground: &ground::Ground,
        mob: &mut Mob,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        drops: &mut Vec<GroundItem>,
        knots: &mut Knots,
    ) -> io::Result<Option<Goal>> {
        if mob.leash.is_none() {
            return Ok(None);
        }
        let mut source = Endpoint::animal(mob);
        let result = self.pull_leash(chunks, ground, &mut source, block, drops, knots, || {
            mob.immersion(&self.registry, block)
                .into_iter()
                .any(|d| d > 0.)
        })?;
        mob.pose = source.pose;
        mob.leash = source.leash;
        let Some((target, elastic)) = result else {
            return Ok(None);
        };
        if elastic {
            if mob.kind.camel() {
                mob.camel.leash_pull = true;
            }
            if mob.pose.motion[1] > -0.5 && mob.fall_distance > 1. {
                mob.fall_distance = 1.;
            }
        }

        // PathfinderMob.closeRangeLeashBehaviour navigates to a point two
        // blocks short, reusing normal collision and panic goals.
        if mob.kind == Kind::HappyGhast
            || elastic
            || mob.passenger().is_some()
            || mob.brain.panic > 0
        {
            return Ok(None);
        }
        let delta = difference(target.pos, mob.pose.pos);
        let d = length(delta);
        let factor = if d < 1e-4 {
            0.
        } else {
            f64::from((d as f32 - 2.).max(0.)) / d
        };
        Ok(Some((
            std::array::from_fn(|i| mob.pose.pos[i] + factor * delta[i]),
            center(&target),
        )))
    }

    #[allow(clippy::too_many_arguments)]
    fn pull_leash(
        &self,
        chunks: &Chunks,
        ground: &ground::Ground,
        mob: &mut Endpoint,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        drops: &mut Vec<GroundItem>,
        knots: &mut Knots,
        in_liquid: impl FnOnce() -> bool,
    ) -> io::Result<Option<(Target, bool)>> {
        let Some(mut link) = mob.leash else {
            return Ok(None);
        };
        let Some(live) = self.owner.upgrade() else {
            return Ok(None);
        };
        let holder = if let Some(post) = link.post {
            if live.owns(ChunkPos::new(post[0] >> 4, post[2] >> 4)) {
                let anchor = knots.resolve(self, chunks, post, &mut link)?;
                mob.leash = Some(link);
                anchor.map(|target| (target, [0.; 3], true))
            } else {
                // Never restore or check a fence on a different owner.
                // An existing link still has a fixed point for snapping.
                link.knot().map(|knot| (knot.target(), [0.; 3], false))
            }
        } else {
            let animal = || {
                self.holder_endpoint(mob.pose.chunk(), link).map(|holder| {
                    (
                        holder.target(),
                        holder.pose.motion,
                        live.owns(holder.pose.chunk()),
                    )
                })
            };
            if link.animal_holder() {
                animal()
            } else {
                self.players
                    .leash_holder(link.uuid, link.holder, &live)
                    .or_else(|| {
                        if link.holder.is_none() {
                            animal()
                        } else {
                            None
                        }
                    })
            }
        };
        // Leashable.restoreLeashFromSave waits 100 entity ticks. Native
        // checkpoints preserve total age, so use a separate load timer.
        if link.holder.is_none() {
            if let Some((target, _, true)) = holder {
                link.holder = Some(target.id);
            } else {
                link.pending += 1;
                if link.pending > 100 {
                    drops.extend(lead_drop(chunks, ground, mob)?);
                    mob.leash = None;
                } else {
                    mob.leash = Some(link);
                }
                return Ok(None);
            }
            mob.leash = Some(link);
        }
        let Some((target, motion, _)) = holder else {
            let drop = self.clock.rules().entity_drops;
            if self
                .lead_event(chunks, mob, Change::HolderGone, drop)
                .unwrap_or(drop)
            {
                drops.extend(lead_drop(chunks, ground, mob)?);
            }
            mob.leash = None;
            return Ok(None);
        };
        let separation = distance(mob, &target);
        if !separation.is_finite() || separation > mob.snap() {
            if let Some(drop) = self.lead_event(chunks, mob, Change::Distance, true) {
                if drop {
                    drops.extend(lead_drop(chunks, ground, mob)?);
                }
                self.lead_sound("minecraft:item.lead.break", target.pos, 6);
                mob.leash = None;
            }
            return Ok(None);
        }
        let width = target.body.max[0] - target.body.min[0];
        let elastic = if separation > mob.slack() - width - mob.dimensions[0] {
            let quad = if mob.quad() && link.animal_holder() {
                self.holder_mob(mob.pose.chunk(), link, |holder| {
                    (holder.kind == Kind::HappyGhast).then_some(holder.pose.rotation[0])
                })
                .flatten()
            } else {
                None
            };
            spring(mob, &target, motion, &mut link, quad)
        } else {
            false
        };
        let friction = if mob.pose.grounded {
            let [x, y, z] = mob.pose.pos;
            block(
                x.floor() as i32,
                (y - f64::from(0.500001f32)).floor() as i32,
                z.floor() as i32,
            )
            .and_then(|id| self.registry.block_metadata(id))
            .map_or(0.6, |meta| f64::from(meta.friction))
                * 0.91
        } else if in_liquid() {
            0.8
        } else {
            0.91
        };
        let yaw = crate::drops::motion::finite_or_zero(f64::from(mob.pose.rotation[0]));
        let momentum = lead_momentum(link.momentum);
        mob.pose.rotation[0] = (yaw - momentum) as f32;
        link.momentum = lead_momentum(momentum * friction);
        mob.leash = Some(link);

        Ok(Some((target, elastic)))
    }
}

// Leashable.computeElasticInteraction. A boat or equine hanging from a
// happy ghast has four independent slack lengths. Weight each corner by
// one quarter even when only one line is under tension.
fn spring(
    mob: &mut Endpoint,
    holder: &Target,
    velocity: Point,
    link: &mut Leash,
    quad_yaw: Option<f32>,
) -> bool {
    let [width, height] = mob.dimensions;
    let span = holder.body.max[0] - holder.body.min[0];
    let pivot = center(holder);
    let slack = mob.slack();
    let (sin, cos) = crate::physics::sin_cos_degrees(mob.pose.rotation[0]);
    let (hs, hc) = crate::physics::sin_cos_degrees(quad_yaw.unwrap_or(0.));
    let mut force = [0.; 3];
    let mut torque = 0.;
    let mut taut = false;
    let points: &[[f64; 2]] = if quad_yaw.is_some() {
        &[[-0.5, 0.5], [-0.5, -0.5], [0.5, -0.5], [0.5, 0.5]]
    } else {
        &[[0., 0.5]]
    };
    for &[x, z] in points {
        let arm = [
            (x * f64::from(cos) - z * f64::from(sin)) * width,
            height * 0.5,
            (z * f64::from(cos) + x * f64::from(sin)) * width,
        ];
        let mut peer = pivot;
        if quad_yaw.is_some() {
            peer[0] += (x * f64::from(hc) - z * f64::from(hs)) * span;
            peer[2] += (z * f64::from(hc) + x * f64::from(hs)) * span;
        }
        let delta = difference(peer, std::array::from_fn(|i| mob.pose.pos[i] + arm[i]));
        let d = length(delta);
        if !d.is_finite() || d <= f64::EPSILON || d < slack {
            continue;
        }
        taut = true;
        let displacement = delta.map(|v| v / d * (d - slack));
        torque += arm[2] * displacement[0] - arm[0] * displacement[2];
        let dot = (0..3)
            .map(|i| displacement[i] * mob.pose.motion[i])
            .sum::<f64>();
        let damping = if dot >= 0. { f64::from(0.3f32) } else { 1. };
        for i in 0..3 {
            force[i] += displacement[i] * damping;
        }
    }
    if !taut {
        return false;
    }
    let weight = 1. / points.len() as f64;
    link.momentum = lead_momentum(lead_momentum(link.momentum) + 10. * torque * weight);
    let velocity = crate::drops::motion::bounded_motion(velocity);
    mob.pose.motion = crate::drops::motion::bounded_motion(mob.pose.motion);
    let impulse = std::array::from_fn(|i| {
        force[i] * weight * [0.8, 0.2, 0.8][i] + (velocity[i] - mob.pose.motion[i]) * 0.11
    });
    crate::drops::motion::push(&mut mob.pose.motion, impulse);
    true
}

#[test]
fn lead_spring_stays_finite_at_coincident_and_subnormal_anchors() {
    let boat = Boat::new(1, [1; 16], "minecraft:oak_boat", EntityPose::default());
    let mut mob = Endpoint::boat(&boat);
    let [width, height] = mob.dimensions;
    let mut holder = mob.target();
    let mut link = Leash::new([2; 16], Some(2));
    for x in [0., f64::from_bits(1)] {
        let attachment = [x, height * 0.5, width * 0.5];
        holder.body.min = attachment;
        holder.body.max = attachment;
        assert!(!spring(&mut mob, &holder, [0.; 3], &mut link, None));
        assert_eq!(mob.pose.motion, [0.; 3]);
        assert_eq!(link.momentum, 0.);
    }
    holder.body.min[0] = 10.;
    holder.body.max[0] = 10.;
    for _ in 0..50 {
        assert!(spring(&mut mob, &holder, [f64::MAX; 3], &mut link, None));
    }
    assert!(mob.pose.validate().is_ok());
    assert!(
        mob.pose
            .motion
            .into_iter()
            .all(|v| v.abs() <= crate::drops::motion::MAX_COMPONENT)
    );
    assert!(link.momentum.abs() <= MAX_LEAD_MOMENTUM);
}

impl Simulation {
    pub(super) fn quad_leashes(
        &self,
        groups: &[(ChunkPos, Arc<Vec<Mob>>)],
        chunks: &Chunks,
    ) -> std::collections::HashSet<[u8; 16]> {
        let residents = || groups.iter().flat_map(|(_, group)| group.iter());
        if !residents().any(|m| m.kind == Kind::HappyGhast) {
            return Default::default();
        }
        let mut holders = std::collections::HashSet::new();
        for mob in residents().filter(|m| m.kind.equine() && m.health > 0.) {
            if let Some(link) = mob.leash {
                holders.insert(link.uuid);
            }
        }
        let boats = self.boats.lock().unwrap();
        for boat in chunks
            .entity_ticking_keys()
            .iter()
            .filter_map(|key| boats.get(key))
            .flatten()
        {
            if !boat.is_cart()
                && let Some(link) = boat.leash
            {
                holders.insert(link.uuid);
            }
        }
        holders
    }
}

impl World {
    pub(in crate::play) fn interact_leash(
        &self,
        view: &View,
        actor: &roster::Slot,
        id: i32,
        offhand: bool,
        shift: bool,
        held: Option<&str>,
    ) -> io::Result<Option<LeadUse>> {
        if (self.copied() && !self.in_place_java())
            || self.ground.get().is_none()
            || self.mobs.get().is_none()
        {
            return Ok(None);
        }
        let lead = held == Some("minecraft:lead");
        let cut = held == Some("minecraft:shears");
        let center = view.center;
        let (player, profile) = (actor.id, actor.profile_id);
        let simulation = self.mobs.clone();
        let live = self.live.clone();
        self.ground_call(view, Some(actor), move |ground, chunks, claim| {
            let sim = simulation.get().unwrap();
            let Some((eye, creative)) = sim.players.chest_viewer(player, profile) else {
                return claim.respond(None);
            };
            let Some(Candidate {
                key: pos,
                index,
                mob,
            }) = sim.leash_target(chunks, center, id, eye, if creative { 8. } else { 6. })
            else {
                return claim.respond(None);
            };
            if !live.owns(pos) {
                return claim.respond(None);
            }
            let Some((target, _, true)) = sim.players.leash_holder(profile, Some(player), &live)
            else {
                return claim.respond(None);
            };
            // Entity.interact tries secondary transfer before shearing,
            // and shears all links touching the clicked animal at once.
            if shift || cut {
                let mut changes = if shift && mob.can_hold {
                    sim.gather_leads(chunks, player, offhand, &mob)
                } else {
                    Vec::new()
                };
                let mut result = LeadUse::Transfer;
                let mut drops = Vec::new();
                if changes.is_empty() && cut {
                    result = LeadUse::Cut;
                    let source = Candidate {
                        key: pos,
                        index,
                        mob,
                    };
                    (changes, drops) = sim.cut_links(chunks, ground, player, offhand, source)?;
                }
                if !changes.is_empty() {
                    let checkpoint = sim.rewards.read().unwrap();
                    let mut committed = false;
                    claim.commit(|| {
                        committed = sim.commit_links(changes);
                        Ok(Some(if committed {
                            result
                        } else {
                            LeadUse::Denied(false)
                        }))
                    })?;
                    if committed && !drops.is_empty() {
                        ground.publish(drops);
                    }
                    drop(checkpoint);
                    if committed {
                        if matches!(result, LeadUse::Cut) {
                            sim.lead_sound(
                                "minecraft:item.shears.snip",
                                mob.pose.pos.map(|v| v.floor() + 0.5),
                                7,
                            );
                        } else {
                            sim.lead_sound("minecraft:item.lead.tied", mob.pose.pos, 6);
                        }
                    }
                    return Ok(());
                }
                if cut {
                    return claim.respond(None);
                }
            }
            let action = match mob.leash_holder() {
                Some(holder) if holder == player => LeadUse::Release,
                _ if lead
                    && (mob.leash.is_none()
                        || mob
                            .leash
                            .is_some_and(|link| link.knot().is_some() || link.animal_holder()))
                    && mob.can_tie =>
                {
                    LeadUse::Attach
                }
                _ => return claim.respond(None),
            };
            let attach = matches!(action, LeadUse::Attach);
            if attach && distance(&mob, &target) > mob.snap() {
                return claim.respond(None);
            }
            let change = Change::Hand {
                player,
                offhand,
                attach,
            };
            // Entity.interact first unhooks a fence lead when a player uses
            // a fresh lead. An attachment veto leaves the old lead dropped.
            let mut result = action;
            let drop_item = if attach && mob.leash_holder().is_some() {
                let Some(old_drop) = sim.lead_event(
                    chunks,
                    &mob,
                    Change::Hand {
                        player,
                        offhand,
                        attach: false,
                    },
                    true,
                ) else {
                    return claim.respond(Some(LeadUse::Denied(false)));
                };
                let mut untied = mob;
                untied.leash = None;
                if sim.lead_event(chunks, &untied, change, false).is_none() {
                    result = LeadUse::Denied(true);
                }
                old_drop
            } else {
                let Some(drop) = sim.lead_event(chunks, &mob, change, !attach && !creative) else {
                    return claim.respond(Some(LeadUse::Denied(attach)));
                };
                !attach && drop
            };
            let checkpoint = sim.rewards.read().unwrap();
            let drops = if drop_item {
                lead_drop(chunks, ground, &mob)?
            } else {
                Vec::new()
            };
            let origin = mob.pose.pos;
            let mut committed = false;
            claim.commit(|| {
                let link =
                    matches!(result, LeadUse::Attach).then(|| Leash::new(profile, Some(player)));
                committed = sim.commit_links(vec![(
                    Candidate {
                        key: pos,
                        index,
                        mob,
                    },
                    link,
                )]);
                if !committed {
                    return Ok(Some(LeadUse::Denied(attach)));
                }
                Ok(Some(result))
            })?;
            if committed && !drops.is_empty() {
                ground.publish(drops);
            }
            drop(checkpoint);
            if committed && !matches!(result, LeadUse::Denied(_)) {
                match action {
                    LeadUse::Attach => sim.lead_sound("minecraft:item.lead.tied", origin, 6),
                    LeadUse::Release => sim.lead_sound("minecraft:item.lead.untied", origin, 6),
                    LeadUse::Denied(_) | LeadUse::Transfer | LeadUse::Cut => {}
                }
            }
            Ok(())
        })
    }
}
