//! FireworkRocketItem.use and the player-attached branch of FireworkRocketEntity.tick.
use super::*;
use crate::auxiliary::EntityPose;
use crate::crafting::fireworks::{FIREWORKS, Fireworks, ROCKET};
use crate::registry::CollisionBox;
use crate::targeting::{clip_entity, clip_path, view_vector};

#[derive(Clone)]
pub(in crate::play) struct Rocket {
    _event_data: crate::auxiliary::EventData,
    pub(super) id: i32,
    pub(super) uuid: [u8; 16],
    pub(super) item: Arc<Item>,
    pub(super) pose: EntityPose,
    pub(super) age: i32,
    lifetime: i32,
    explosions: usize,
    pub(super) exploded: bool,
}

impl Rocket {
    fn launch(id: i32, item: &Item, pos: [f64; 3], fireworks: Fireworks) -> io::Result<Self> {
        let (uuid, pose, lifetime) =
            crate::thrown::Thrown::rocket_trajectory(pos, fireworks.flight_duration)?;
        Ok(Self {
            _event_data: crate::auxiliary::EventData::new(id, uuid),
            id,
            uuid,
            item: Arc::new(item.clone()),
            pose,
            age: 0,
            lifetime,
            explosions: fireworks.explosions.len(),
            exploded: false,
        })
    }

    // An attached rocket stops at neither walls nor entities. The ray
    // selects an early explosion, only starred rockets explode on a block.
    fn collision(&self, session: &Session<'_>, targets: &[CollisionBox]) -> bool {
        let from = self.pose.pos;
        let end = std::array::from_fn(|i| from[i] + self.pose.motion[i]);
        let Some(block) = clip_path(session.registry, from, end, |p| {
            session.registry.block_id(&session.view.block(p)?)
        }) else {
            return false;
        };
        if block.is_some() && self.explosions != 0 {
            return true;
        }
        let end = block.map_or(end, |b| b.location);
        let margin = f64::from(((self.age - 1) as f32 / 20.).clamp(0., 0.3));
        targets.iter().any(|body| {
            clip_entity(
                from,
                end,
                CollisionBox {
                    min: body.min.map(|v| v - margin),
                    max: body.max.map(|v| v + margin),
                },
            )
            .is_some()
        })
    }

    fn explode(&mut self, player: &mut Player, session: &mut Session<'_>) -> io::Result<()> {
        if session.controls.is_some()
            && player
                .life_event(
                    session,
                    PlayerControl::RocketExplode {
                        id: self.id,
                        uuid: self.uuid,
                        pose: self.pose,
                        item: (*self.item).clone(),
                        lifetime: self.lifetime,
                        age: self.age,
                    },
                )?
                .cancelled
        {
            return Ok(());
        }
        self.exploded = true;
        // Broadcast the animation before any of the damage callbacks.
        let mut event = self.id.to_be_bytes().to_vec();
        event.push(17); // FIREWORKS_EXPLODE
        session.entity_event(crate::armor::ENTITY_EVENT, &event)?;
        if self.explosions != 0 {
            let source = FireworkSource {
                villager: None,
                attached: true,
                shooter_uuid: session.slot.profile_id,
                id: self.id,
                uuid: self.uuid,
                pose: self.pose,
                item: (*self.item).clone(),
                lifetime: self.lifetime,
                age: self.age,
            };
            let damage = 5. + 2. * self.explosions as f32;
            player.hurt_firework(session, &source, damage, None)?;
            let kills =
                session
                    .world
                    .firework_area(&session.view, session.slot.id, source, damage)?;
            for _ in 0..kills {
                session.time.score_mob_kill(&session.slot.name);
            }
        }
        Ok(())
    }
}

impl Player {
    pub(super) fn use_firework(
        &mut self,
        session: &mut Session<'_>,
        slot: usize,
    ) -> io::Result<bool> {
        self.launch_rocket(session, slot, None)
    }

    pub(super) fn launch_rocket(
        &mut self,
        session: &mut Session<'_>,
        slot: usize,
        placed: Option<[f64; 3]>,
    ) -> io::Result<bool> {
        let Some(item) = self.inventory[slot].as_ref().filter(|i| i.id == ROCKET) else {
            return Ok(false);
        };
        // FireworkRocketItem.useOn passes while gliding. The subsequent
        // use-in-air packet then starts an attached boost instead.
        if self.gliding() == placed.is_some() {
            return Ok(false);
        }
        let fireworks = match item.components().get(FIREWORKS) {
            Some(tag) => Fireworks::parse(tag),
            None => Some(Fireworks {
                flight_duration: 1,
                ..Default::default()
            }),
        };
        let Some(fireworks) = fireworks.filter(|_| {
            (!session.world.copied() || session.world.in_place_java() || placed.is_none())
                && self.life.active.is_none()
                && !self.has_transient_items()
                && crate::drops::stack_limit(item, session.registry).is_ok()
                && crate::menu::supported_with_registry(item, session.registry)
        }) else {
            self.force_held_slot(session, slot)?;
            return Ok(true);
        };
        let Some(id) = session.world.allocate_shot()? else {
            self.force_held_slot(session, slot)?;
            return Ok(true);
        };
        let original = item.clone();
        let mut rocket = Rocket::launch(id, item, placed.unwrap_or(self.pose.pos), fireworks)?;
        let mut consume = self.abilities.mode != GameMode::Creative;
        if session.controls.is_some() {
            let action = if placed.is_some() {
                PlayerControl::RocketLaunch {
                    id,
                    uuid: rocket.uuid,
                    pose: rocket.pose,
                    item: item.clone(),
                    off_hand: slot == 40,
                    lifetime: rocket.lifetime,
                }
            } else {
                PlayerControl::RocketBoost {
                    id,
                    uuid: rocket.uuid,
                    pose: rocket.pose,
                    item: item.clone(),
                    off_hand: slot == 40,
                    lifetime: rocket.lifetime,
                }
            };
            let result = self.life_event(session, action)?;
            if result.cancelled {
                self.force_held_slot(session, slot)?;
                return Ok(placed.is_none());
            }
            match result.life {
                Some(LifeChange::Launch {
                    edit,
                    consume: take,
                }) => {
                    let motion = edit.motion;
                    if motion
                        .iter()
                        .any(|value| !value.is_finite() || value.abs() > 16.)
                    {
                        self.force_held_slot(session, slot)?;
                        return Ok(false);
                    }
                    rocket.pose.motion = motion;
                    consume &= take;
                }
                Some(LifeChange::RocketBoost(take)) if placed.is_none() => consume &= take,
                _ => {}
            }
        }
        let release = if placed.is_some() {
            let shot = crate::thrown::Thrown::firework(
                id,
                rocket.uuid,
                session.slot.id,
                Arc::unwrap_or_clone(rocket.item),
                rocket.pose,
                rocket.lifetime,
            )?;
            if !session
                .world
                .launch_shot(&session.view, shot, session.slot.profile_id)?
            {
                self.force_held_slot(session, slot)?;
                return Ok(false);
            }
            Ok(())
        } else {
            self.life.rockets.push(rocket);
            session.slot.publish_rockets(&self.life.rockets);
            self.stats
                .increment(session, statistics::USED, &original.id, 1);
            let body = self.geometry().body(self.pose.pos);
            let center = std::array::from_fn(|i| (body.min[i] + body.max[i]) * 0.5);
            session.world.release_boost_leads(
                &session.view,
                session.slot,
                self.pose.pos,
                center,
                slot == 40,
            )
        };
        if consume {
            let stack = self.inventory[slot].as_mut().unwrap();
            stack.count -= 1;
            if stack.count == 0 {
                self.inventory[slot] = None;
            }
        }
        if placed.is_none() {
            self.complete_item_action(session, slot, &original, None)?;
        } else {
            self.complete_block_action(session, slot, &original)?;
        }
        if consume {
            self.sync_inventory_hand(session, slot, false)?;
        } else {
            self.force_held_slot(session, slot)?;
        }
        self.swing_interaction(session, slot == 40, true)?;
        session.refresh(self)?;
        release?;
        Ok(true)
    }

    pub(super) fn tick_rockets(
        &mut self,
        session: &mut Session<'_>,
        fixes: &crate::config::VanillaFixes,
    ) -> io::Result<()> {
        if self.life.rockets.is_empty() {
            return Ok(());
        }
        let mut rockets = std::mem::take(&mut self.life.rockets);
        // The previous tick's terminal sample was visible to trackers.
        rockets.retain(|rocket| !rocket.exploded);
        if !rockets.is_empty() {
            let mut targets = session.slot.rocket_contacts();
            for group in session.world.mob_snapshot(self.pose.chunk()) {
                targets.extend(
                    group
                        .iter()
                        .filter(|mob| mob.health > 0.)
                        .map(|mob| mob.body(mob.pose.pos)),
                );
            }
            let void = f64::from(session.world.dimension().build_range().start - 64);
            let mut keep = 0;
            for index in 0..rockets.len() {
                let rocket = &mut rockets[index];
                // Entity.baseTick checks the rocket's previous Y before
                // following the holder. MC-261810 exempts only attachments
                // still belonging to the holder's tick region.
                let discarded =
                    rocket.pose.pos[1] < void
                        && !(fixes.mc261810
                            && session.world.live.owner(rocket.pose.chunk()).is_some_and(
                                |owner| session.world.live.owner(self.pose.chunk()) == Some(owner),
                            ));
                let flying = self.gliding()
                    && !self.dead()
                    && (!fixes.mc119754 || self.abilities.mode != GameMode::Spectator);
                let mut pos = self.pose.pos;
                let mut motion = self.flight_motion();
                if flying {
                    let look = view_vector(self.pose.rotation);
                    motion = std::array::from_fn(|i| {
                        motion[i] + (look[i] * 0.1 + (look[i] * 1.5 - motion[i]) * 0.5)
                    });
                    // setDeltaMovement does not mark needsSync. The player
                    // tracker samples the final motion after all boosts.
                    self.set_flight_motion(motion);
                    let holds = |slot: usize| {
                        self.inventory[slot]
                            .as_ref()
                            .is_some_and(|item| item.id == ROCKET)
                    };
                    let right =
                        (session.appearance.arm == 1) ^ (holds(40) && !holds(self.selected));
                    let yaw = self.pose.rotation[0] + if right { 80. } else { -80. };
                    let offset = view_vector([yaw, 0.]);
                    pos = std::array::from_fn(|i| pos[i] + 0.5 * offset[i]);
                }
                rocket.pose.pos = pos;
                rocket.pose.motion = motion;
                // The attached branch still runs on the discard tick,
                // but preHitTargetOrDeflectSelf requires a live projectile.
                if !discarded && rocket.collision(session, &targets) {
                    rocket.explode(self, session)?;
                }
                let angles = crate::thrown::rotation(motion);
                rocket.pose.rotation = std::array::from_fn(|i| {
                    crate::thrown::turn(rocket.pose.rotation[i], angles[i])
                });
                if rocket.age == 0 {
                    let sound = session
                        .registry
                        .id(
                            "minecraft:sound_event",
                            "minecraft:entity.firework_rocket.launch",
                        )
                        .ok_or_else(|| invalid("missing rocket launch sound"))?;
                    const AMBIENT: u8 = 8;
                    session
                        .world
                        .effects
                        .sound_at(pos, sound, AMBIENT, 3., 1., None);
                }
                rocket.age = rocket.age.saturating_add(1);
                if !rocket.exploded && rocket.age > rocket.lifetime {
                    rocket.explode(self, session)?;
                }
                if !discarded || rocket.exploded {
                    rockets.swap(index, keep);
                    keep += 1;
                }
            }
            rockets.truncate(keep);
        }
        self.life.rockets = rockets;
        session.slot.publish_rockets(&self.life.rockets);
        Ok(())
    }
}
