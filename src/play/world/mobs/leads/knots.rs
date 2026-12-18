//! LeashFenceKnotEntity has no save record of its own. Share one transient
//! entity per block, reconstructed from loaded animals' BlockPos references.
use super::*;
use crate::play::{KnotEvent, LeashKnot};
use crate::registry::CollisionBox;
use std::collections::hash_map::Entry;

type Post = [i32; 3];

#[derive(Clone, Copy)]
pub(in crate::play) enum KnotAction {
    Bind(Post),
    Use { entity: i32, shift: bool, cut: bool },
    Hit(i32, f64),
}

impl Leash {
    pub(in crate::play) fn knot(self) -> Option<LeashKnot> {
        Some(LeashKnot {
            entity: self.holder?,
            uuid: self.uuid,
            pos: self.post?,
        })
    }
}

fn key(pos: Post) -> ChunkPos {
    ChunkPos::new(pos[0] >> 4, pos[2] >> 4)
}

impl LeashKnot {
    fn link(self) -> Leash {
        Leash {
            post: Some(self.pos),
            ..Leash::new(self.uuid, Some(self.entity))
        }
    }

    pub(in crate::play::world::mobs) fn target(self) -> Target {
        let [x, y, z] = self.pos.map(f64::from);
        let pos = [x + 0.5, y + 0.375, z + 0.5];
        Target {
            id: self.entity,
            pos,
            vulnerable: false,
            lures: 0,
            tempt_range: 0.,
            eye: pos[1] + 0.0625,
            body: CollisionBox {
                min: [pos[0] - 0.1875, pos[1], pos[2] - 0.1875],
                max: [pos[0] + 0.1875, pos[1] + 0.5, pos[2] + 0.1875],
            },
        }
    }
}

fn support(sim: &Simulation, chunks: &Chunks, post: Post) -> Option<u8> {
    let loaded = chunks.get(&key(post))?;
    if !sim.gameplay_editable(loaded) {
        return None;
    }
    let chunk = loaded.chunk.read().unwrap();
    let [x, y, z] = post;
    let state = chunk.block(x, y, z)?;
    Some(if state.name().to_string_lossy().ends_with("_fence") {
        0
    } else if sim.registry.is_air(state) {
        1
    } else {
        2
    })
}

impl Simulation {
    fn allocate_knot(&self, pos: Post) -> io::Result<LeashKnot> {
        let mut uuid = [0; 16];
        getrandom::fill(&mut uuid).map_err(io::Error::other)?;
        uuid[6] = (uuid[6] & 15) | 64;
        uuid[8] = (uuid[8] & 63) | 128;
        Ok(LeashKnot {
            entity: self.allocate()?,
            uuid,
            pos,
        })
    }

    fn known_knot(&self, center: ChunkPos, action: KnotAction) -> Option<LeashKnot> {
        let matches = |knot: &LeashKnot| match action {
            KnotAction::Bind(post) => knot.pos == post,
            KnotAction::Use { entity, .. } | KnotAction::Hit(entity, _) => knot.entity == entity,
        };
        let state = self.state.lock().unwrap();
        let animal = grid(center)
            .filter_map(|p| state.by_chunk.get(&p))
            .flat_map(|group| group.iter())
            .filter_map(|mob| mob.leash.and_then(Leash::knot))
            .find(&matches);
        drop(state);
        animal.or_else(|| {
            let boats = self.boats.lock().unwrap();
            grid(center)
                .filter_map(|p| boats.get(&p))
                .flatten()
                .filter_map(|b| b.leash.and_then(Leash::knot))
                .find(matches)
        })
    }

    fn knot_event(
        &self,
        chunks: &Chunks,
        knot: LeashKnot,
        cause: u8,
        player: i32,
        hand: u8,
    ) -> bool {
        let Some(callback) = &self.knot_events else {
            return true;
        };
        let Some(owner) = self.owner.upgrade() else {
            return false;
        };
        let Some(loaded) = chunks.get(&key(knot.pos)) else {
            return false;
        };
        let chunk = loaded.chunk.read().unwrap().clone();
        callback(KnotEvent {
            knot,
            cause,
            player,
            hand,
            chunk,
            owner,
        })
    }
}

type CheckedKnot = Option<(LeashKnot, Option<u32>)>;

#[derive(Default)]
pub(in crate::play::world::mobs) struct Knots {
    seen: HashMap<Post, CheckedKnot>,
}

impl Knots {
    pub(super) fn resolve(
        &mut self,
        sim: &Simulation,
        chunks: &Chunks,
        post: Post,
        link: &mut Leash,
    ) -> io::Result<Option<Target>> {
        let entry = match self.seen.entry(post) {
            Entry::Occupied(entry) => *entry.get(),
            Entry::Vacant(entry) => {
                let knot = match link
                    .knot()
                    .or_else(|| sim.known_knot(key(post), KnotAction::Bind(post)))
                {
                    Some(knot) => knot,
                    None => sim.allocate_knot(post)?,
                };
                let mut ticks = link.knot_checks;
                let mut broken = false;
                if sim.hanging_check(knot.entity, &mut ticks)
                    && let Some(cause @ (1 | 2)) = support(sim, chunks, post)
                    && sim.knot_event(chunks, knot, cause, -1, 0)
                {
                    sim.lead_sound("minecraft:item.lead.untied", knot.target().pos, 6);
                    broken = true;
                }
                *entry.insert((!broken).then_some((knot, ticks)))
            }
        };
        let Some((knot, ticks)) = entry else {
            return Ok(None);
        };
        link.holder = Some(knot.entity);
        link.uuid = knot.uuid;
        link.knot_checks = ticks;
        Ok(Some(knot.target()))
    }
}

impl World {
    pub(in crate::play) fn use_knot(
        &self,
        view: &View,
        actor: &roster::Slot,
        offhand: bool,
        action: KnotAction,
    ) -> io::Result<Option<LeadUse>> {
        if (self.copied() && !self.in_place_java()) || self.ground.get().is_none() {
            return Ok(None);
        }
        let Some(sim) = self.mobs.get() else {
            return Ok(None);
        };
        let center = view.center;
        if !matches!(action, KnotAction::Bind(_)) && sim.known_knot(center, action).is_none() {
            return Ok(None);
        }
        let (player, uuid) = (actor.id, actor.profile_id);
        let simulation = self.mobs.clone();
        let live = self.live.clone();
        self.ground_call(view, Some(actor), move |ground, chunks, claim| {
            let sim = simulation.get().unwrap();
            let Some((viewer, _, true)) = sim.players.leash_holder(uuid, Some(player), &live)
            else {
                return claim.respond(None);
            };
            let Some((eye, creative)) = sim.players.chest_viewer(player, uuid) else {
                return claim.respond(None);
            };
            let existing = sim.known_knot(center, action);
            let at = match action {
                KnotAction::Bind(post) => {
                    if !live.owns(key(post)) || support(sim, chunks, post) != Some(0) {
                        return claim.respond(None);
                    }
                    post.map(|v| f64::from(v) + 0.5)
                }
                _ => {
                    let Some(knot) = existing else {
                        return claim.respond(None);
                    };
                    if !live.owns(key(knot.pos)) || support(sim, chunks, knot.pos).is_none() {
                        return claim.respond(None);
                    }
                    let body = knot.target().body;
                    let reach = match action {
                        KnotAction::Hit(_, reach) => reach,
                        _ if creative => 8.,
                        _ => 6.,
                    };
                    if length(difference(
                        eye,
                        std::array::from_fn(|i| eye[i].clamp(body.min[i], body.max[i])),
                    )) >= reach
                    {
                        return claim.respond(None);
                    }
                    super::center(&viewer)
                }
            };
            let attached = sim.tied_animals(chunks, center, player, at);
            let knot = if let Some(knot) = existing {
                knot
            } else if let KnotAction::Bind(post) = action
                && !attached.is_empty()
            {
                let knot = sim.allocate_knot(post)?;
                if !sim.knot_event(chunks, knot, 0, player, offhand as u8) {
                    return claim.respond(None);
                }
                knot
            } else {
                return claim.respond(None);
            };
            let target = knot.target();
            let held = sim.tied_animals(chunks, center, knot.entity, super::center(&target));
            let hit = matches!(action, KnotAction::Hit(..));
            let cut = matches!(action, KnotAction::Use { cut: true, .. });
            let mut edits: Vec<(Candidate, Option<Leash>)> = Vec::new();
            let mut drops = Vec::new();
            if hit && !sim.knot_event(chunks, knot, 3, player, 0) {
                return claim.respond(Some(LeadUse::Denied(false)));
            }
            let mut result = LeadUse::Attach;
            if hit || cut {
                result = if hit { LeadUse::Release } else { LeadUse::Cut };
                for c in &held {
                    let drop = if hit {
                        let default = sim.clock.rules().entity_drops;
                        sim.lead_event(chunks, &c.mob, Change::HolderGone, default)
                            .unwrap_or(default)
                    } else {
                        let Some(drop) = sim.lead_event(
                            chunks,
                            &c.mob,
                            Change::Hand {
                                player,
                                offhand,
                                attach: false,
                            },
                            true,
                        ) else {
                            continue;
                        };
                        drop
                    };
                    if drop {
                        drops.extend(lead_drop(chunks, ground, &c.mob)?);
                    }
                    edits.push((*c, None));
                }
            }
            if !hit && edits.is_empty() {
                // LeashFenceKnotEntity.interact prefers additional ties.
                // A primary empty-handed use can take the existing ties back.
                for (source, destination, link) in [
                    (attached, target, knot.link()),
                    (held, viewer, Leash::new(uuid, Some(player))),
                ] {
                    if !edits.is_empty() {
                        break;
                    }
                    if destination.id == player
                        && !matches!(action, KnotAction::Use { shift: false, .. })
                    {
                        break;
                    }
                    for c in source {
                        if distance(&c.mob, &destination) > 12. || !c.mob.can_tie {
                            continue;
                        }
                        if sim
                            .lead_event(
                                chunks,
                                &c.mob,
                                Change::Transfer {
                                    player,
                                    offhand,
                                    destination: link,
                                },
                                false,
                            )
                            .is_some()
                        {
                            edits.push((c, Some(link)));
                        }
                    }
                }
                result = LeadUse::Attach;
            }
            if edits.is_empty() {
                return claim.respond(None);
            }
            let checkpoint = sim.rewards.read().unwrap();
            let mut committed = false;
            claim.commit(|| {
                if !sim.commit_links(edits) {
                    return Ok(Some(LeadUse::Denied(false)));
                }
                committed = true;
                Ok(Some(result))
            })?;
            if committed && !drops.is_empty() {
                ground.publish(drops);
            }
            drop(checkpoint);
            if committed {
                match result {
                    LeadUse::Attach => sim.lead_sound("minecraft:item.lead.tied", target.pos, 6),
                    LeadUse::Release => sim.lead_sound("minecraft:item.lead.untied", target.pos, 6),
                    LeadUse::Cut => sim.lead_sound(
                        "minecraft:item.shears.snip",
                        knot.pos.map(|v| f64::from(v) + 0.5),
                        7,
                    ),
                    LeadUse::Denied(_) | LeadUse::Transfer => unreachable!(),
                }
            }
            Ok(())
        })
    }
}
