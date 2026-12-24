//! Creaking sensors run on the entity owner. Only the owner of a linked
//! heart may update its protector or turn a player hit into resin.
use super::*;
use crate::mobs::{Strike, Target, TargetFilter, TargetReason};
use crate::protocol::{Packet, put_varint};

type ReadBlock<'a> = dyn Fn(i32, i32, i32) -> Option<u32> + 'a;

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

impl Simulation {
    pub(super) fn attribute_creaking_impact(&self, mob: &mut Mob, player: Option<[u8; 16]>) {
        if mob.kind == Kind::Creaking
            && mob.brain.creaking.hit_pending
            && mob.brain.creaking.responsible_player.is_none()
        {
            let player = player.or_else(|| {
                let source = mob.brain.creaking.hit_source?;
                self.players.enderman_view(source).map(|(uuid, _, _)| uuid)
            });
            mob.attribute_creaking_hit(player.map(Some), |uuid| {
                self.players.shot_owners().contains_key(&uuid)
            });
        }
    }

    pub(super) fn creaking_life(&self, live: &TickWorld, chunks: &Chunks, mob: &mut Mob) {
        if mob.health <= 0. {
            if mob.brain.creaking.tearing && mob.death_ticks == 0 && !mob.silent {
                self.play_sound("minecraft:entity.creaking.twitch", 5, mob.pose.pos, 1., 1.);
            }
            return;
        }
        if let Some([x, _, z]) = mob.creaking_home
            && (!live.owns(ChunkPos::new(x >> 4, z >> 4)) || !heart_protects(chunks, mob))
        {
            mob.health = 0.;
            return;
        }
        self.attribute_creaking_impact(mob, None);
        let state = &mut mob.brain.creaking;
        if mob.ticks >= 2 {
            state.poof = false;
        }
        state.shake_ticks = state.shake_ticks.saturating_sub(1);
        if std::mem::take(&mut state.hit_pending) {
            state.hit_source = None;
            if state.responsible_player.take().flatten().is_some() {
                mob.creaking_resin = mob.creaking_resin.wrapping_add(1);
            }
            self.mob_event(mob, "minecraft:entity_action");
            if !mob.silent {
                self.play_sound("minecraft:entity.creaking.sway", 5, mob.pose.pos, 1., 1.);
            }
        }
    }

    fn creaking_action(&self, mob: &Mob, sound: &str) {
        self.mob_event(mob, "minecraft:entity_action");
        if !mob.silent {
            self.play_sound(sound, 5, mob.pose.pos, 1., 1.);
        }
    }

    fn watches_creaking(&self, mob: &Mob, p: &Target, block: &ReadBlock<'_>) -> bool {
        let Some((_, rotation, disguised)) = self.players.enderman_view(p.id) else {
            return false;
        };
        if mob.brain.creaking.active && disguised {
            return false;
        }
        let look = crate::targeting::view_vector(rotation);
        let from = [p.pos[0], p.eye, p.pos[2]];
        let [x, y, z] = mob.pose.pos;
        let eye = mob.eyes()[1];
        let norm = distance(look, [0.; 3]).sqrt();
        [eye, y + 0.5 * f64::from(mob.body_scale()), (y + eye) * 0.5]
            .into_iter()
            .any(|h| {
                let to = [x, h, z];
                let dot = (0..3).map(|i| look[i] * (to[i] - from[i])).sum::<f64>();
                dot > 0.5 * norm * distance(to, from).sqrt()
                    && crate::targeting::clear_path(&self.registry, from, to, |[x, y, z]| {
                        block(x, y, z)
                    }) == Some(true)
            })
    }

    pub(super) fn creaking_ai(
        &self,
        mob: &mut Mob,
        block: &ReadBlock<'_>,
        players: &[Target],
        filter: &TargetFilter<'_>,
    ) -> ([f32; 2], bool, Option<Strike>) {
        let active = mob.brain.creaking.active;
        let mut potential = false;
        let mut watching = None;
        let mut nearest = None;
        let mut nearest_dist = f64::INFINITY;
        let mut old = None;
        for p in players.iter().copied().filter(|p| p.vulnerable) {
            let d = distance(p.pos, mob.pose.pos);
            if d > 1024. {
                continue;
            }
            potential = true;
            if (active || d < 144.)
                && self.watches_creaking(mob, &p, block)
                && watching.is_none_or(|(previous, _)| d < previous)
            {
                watching = Some((d, p));
            }
            if active
                && crate::targeting::clear_path(
                    &self.registry,
                    mob.eyes(),
                    [p.pos[0], p.eye, p.pos[2]],
                    |[x, y, z]| block(x, y, z),
                ) == Some(true)
            {
                if d < nearest_dist {
                    nearest_dist = d;
                    nearest = Some(p)
                }
                if Some(p.id) == mob.brain.prey {
                    old = Some(p);
                }
            }
        }
        if !active && let Some((_, player)) = watching {
            if let Some(Some(next)) = filter(mob, None, Some(player), TargetReason::ClosestPlayer) {
                mob.activate_creaking(Some(next.id));
            }
        } else if active {
            let proposed = old.or(nearest);
            if proposed.map(|p| p.id) != mob.brain.prey {
                let reason = if proposed.is_some() {
                    TargetReason::ClosestPlayer
                } else {
                    TargetReason::ForgotTarget
                };
                if let Some(changed) = filter(mob, mob.brain.prey, proposed, reason) {
                    mob.brain.prey = changed.map(|p| p.id);
                    mob.brain.path.clear();
                    mob.brain.pursuing = false;
                    mob.brain.melee_check_delay = 0;
                }
            }
            if !potential {
                mob.activate_creaking(None);
            }
        }
        if mob.brain.creaking.announced != mob.brain.creaking.active {
            mob.brain.creaking.announced = mob.brain.creaking.active;
            self.creaking_action(
                mob,
                if mob.brain.creaking.active {
                    "minecraft:entity.creaking.activate"
                } else {
                    "minecraft:entity.creaking.deactivate"
                },
            );
        }
        let freeze = watching.is_some() && mob.brain.creaking.active;
        if freeze != mob.brain.creaking.frozen {
            mob.brain.creaking.frozen = freeze;
            self.creaking_action(
                mob,
                if freeze {
                    "minecraft:entity.creaking.freeze"
                } else {
                    "minecraft:entity.creaking.unfreeze"
                },
            );
        }
        if freeze {
            mob.brain.attack_delay = (mob.brain.attack_delay - 1).max(0);
            mob.brain.path.clear();
            mob.brain.target = None;
            mob.brain.repath_delay = 0;
            mob.brain.look_target = None;
            mob.pose.motion[0] = 0.;
            mob.pose.motion[2] = 0.;
            return ([0.; 2], false, None);
        }
        mob.steer(&self.registry, block, players, None)
    }

    pub(super) fn crumble_creaking(&self, mob: &Mob) {
        if !mob.silent {
            self.play_sound("minecraft:entity.creaking.death", 5, mob.pose.pos, 1., 1.)
        }
        let Some(id) = self
            .registry
            .id("minecraft:particle_type", "minecraft:block_crumble")
        else {
            return;
        };
        let body = mob.body(mob.pose.pos);
        let origin = std::array::from_fn(|i| (body.max[i] + body.min[i]) / 2.);
        let spread: [f32; 3] = std::array::from_fn(|i| ((body.max[i] - body.min[i]) * 0.3) as f32);
        let wood = self.registry.default_block_state("minecraft:pale_oak_wood");
        let heart = self
            .registry
            .block_state_id(
                "minecraft:creaking_heart",
                &[
                    ("axis", "y"),
                    ("creaking_heart_state", "awake"),
                    ("natural", "false"),
                ],
            )
            .or_else(|| {
                self.registry
                    .default_block_state("minecraft:creaking_heart")
            });
        for (state, count) in [(wood, 100), (heart, 10)] {
            let Some(state) = state else { continue };
            let mut payload = Vec::new();
            put_varint(&mut payload, id as usize);
            put_varint(&mut payload, state as usize);
            payload.extend([0, 0]);
            for value in origin {
                payload.extend(value.to_be_bytes())
            }
            for value in spread.into_iter().chain([0f32; 3]) {
                payload.extend(value.to_be_bytes())
            }
            put_varint(&mut payload, count);
            payload.push(0);
            self.players
                .broadcast(origin, 32., Packet { id: 48, payload });
        }
    }
}
