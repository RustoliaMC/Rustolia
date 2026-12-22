use super::*;
use crate::random::LegacyRandomSource;

#[derive(Clone, Copy)]
pub(in crate::play::world::mobs) struct Redirect {
    id: i32,
    uuid: [u8; 16],
    rotation: [f32; 2],
}

impl Flight {
    pub(in crate::play::world::mobs) fn can_redirect(&self) -> bool {
        self.shot.kind.redirectable() && self.can_push(|_| true)
    }

    pub(in crate::play::world::mobs) fn redirect(&mut self, owner: Redirect) {
        if self.can_redirect()
            && self.shot.ticks >= self.deflect_at
            && self.shot.last_deflector != Some(owner.uuid)
        {
            self.aim_redirect(owner);
            self.ticket = None;
            self.shot.last_deflector = Some(owner.uuid);
        }
    }

    fn aim_redirect(&mut self, owner: Redirect) {
        let [yaw, pitch] = owner.rotation;
        let (sy, cy) = crate::physics::sin_cos_degrees(-yaw);
        let (sp, cp) = crate::physics::sin_cos_degrees(pitch);
        self.shot.pose.motion = [sy * cp, -sp, cy * cp].map(f64::from);
        self.shot.impulse_revision = self.shot.impulse_revision.wrapping_add(1);
        self.shot.acceleration_power = crate::thrown::FIREBALL_POWER;
        self.shot.owner = owner.id;
        if let ProjectileKind::LargeFireball { reflected, .. } = &mut self.shot.kind {
            *reflected = true;
        }
        self.shooter = owner.uuid;
    }
}

fn redirect_owner(cross_region: bool, local: bool, owner: Redirect) -> Option<Redirect> {
    (cross_region || local).then_some(owner)
}

impl Simulation {
    pub(in crate::play::world::mobs) fn projectile_redirect(
        &self,
        live: &TickWorld,
        shooter: [u8; 16],
    ) -> Option<Redirect> {
        if shooter == [0; 16] {
            return None;
        }
        let cross_region = self.projectiles.read().unwrap().cross_region_redirect;
        if let Some(player) = self.players.get(shooter).filter(|p| !p.is_retired()) {
            let id = i32::try_from(player.id()).ok()?;
            let chunk = player.attached_chunk()?;
            let rotation = self.players.state(id)?.location.rotation;
            return redirect_owner(
                cross_region,
                live.owns(chunk),
                Redirect {
                    id,
                    uuid: shooter,
                    rotation,
                },
            );
        }
        // Read a published snapshot. Only the receiving projectile is
        // changed, even when the shooter belongs to another tick thread.
        let (id, pose) = self.mob_projectile_owner(shooter)?;
        redirect_owner(
            cross_region,
            live.owns(pose.chunk()),
            Redirect {
                id,
                uuid: shooter,
                rotation: pose.rotation,
            },
        )
    }

    pub(super) fn mob_projectile_owner(&self, shooter: [u8; 16]) -> Option<(i32, EntityPose)> {
        let state = self.state.lock().unwrap();
        state
            .by_chunk
            .values()
            .flat_map(|group| group.iter())
            .find(|mob| mob.uuid == shooter && mob.health > 0.)
            .map(|mob| (mob.id, mob.pose))
    }
}

impl Simulation {
    pub(in crate::play::world::mobs) fn breeze_shot(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        mob: &mut Mob,
        target: crate::mobs::Target,
    ) -> io::Result<bool> {
        let key = mob.pose.chunk();
        if !live.owns(key)
            || !chunks
                .get(&key)
                .is_some_and(|cell| self.gameplay_editable(cell))
        {
            return Ok(false);
        }
        let mut pos = mob.pose.pos;
        pos[1] += mob.dimensions()[1] / 2. + f64::from(0.3f32);
        let mut aim = target.pos;
        let target_chunk =
            ChunkPos::new((aim[0].floor() as i32) >> 4, (aim[2].floor() as i32) >> 4);
        let passenger = self
            .mob_snapshot(target_chunk)
            .iter()
            .flat_map(|group| group.iter())
            .any(|ride| ride.passenger() == Some(target.id))
            || {
                let boats = self.boats.lock().unwrap();
                grid(target_chunk)
                    .filter_map(|p| boats.get(&p))
                    .flatten()
                    .any(|ride| ride.passengers().contains(&target.id))
            };
        aim[1] += (target.body.max[1] - target.body.min[1]) * if passenger { 0.8 } else { 0.3 };
        let mut random =
            LegacyRandomSource::new(getrandom::u64().map_err(io::Error::other)? as i64);
        let mut shot = Thrown::breeze_charge(
            self.allocate()?,
            mob.id,
            pos,
            std::array::from_fn(|i| aim[i] - pos[i]),
            self.difficulty() as i32,
            &mut random,
        )?;
        if !self.wind_launch(chunks, &mut shot, Some(mob)) {
            return Ok(false);
        }
        let mut flight = Flight::new(shot, mob.uuid);
        flight.pending_launch = true;
        let mut shots = self.shots.lock().unwrap();
        Arc::make_mut(shots.entry(key).or_default()).push(flight);
        Ok(true)
    }
}

// An unredirected Breeze charge has zero acceleration. On AIM_DEFLECT,
// AbstractHurtingProjectile.onDeflection sets the normal fireball power.
// Both the power and the replacement shooter UUID survive a checkpoint.
impl Thrown {
    pub(in crate::play::world::mobs) fn breeze_owner(&self) -> bool {
        self.kind == ProjectileKind::BreezeWindCharge && self.acceleration_power == 0.
    }

    pub(in crate::play::world::mobs) fn mob_owned(&self) -> bool {
        !self.player_arrow()
            && (self.witch
                || self.snow_golem
                || self.kind == crate::thrown::Kind::Spit
                || self.villager
                || self.breeze_owner()
                || matches!(
                    self.kind,
                    ProjectileKind::SmallFireball { .. }
                        | ProjectileKind::LargeFireball {
                            reflected: false,
                            ..
                        }
                        | ProjectileKind::WitherSkull { .. }
                        | ProjectileKind::Arrow(_)
                ))
    }
}

impl World {
    /// Attackable wind charges use the same entity reach as a melee hit.
    /// An approved attack resets charge even inside the projectile grace period.
    pub(in crate::play) fn attack_wind(
        &self,
        view: &View,
        hit: &Hit,
        rotation: [f32; 2],
        magic: f32,
        controls: Option<&crate::play::PlayerControls>,
    ) -> io::Result<Option<(crate::play::ControlReply, bool)>> {
        use crate::play::{ControlReply, LifeChange, PlayerControl};
        let Some(sim) = self.mobs.get() else {
            return Ok(None);
        };
        let Hit {
            entity,
            player,
            uuid,
            eye,
            reach,
            cooled,
            ..
        } = *hit;
        if !(FIRST_ID..END_ID).contains(&entity) || (self.copied() && !self.in_place_java()) {
            return Ok(None);
        }
        let key = {
            let groups = sim.shots.lock().unwrap();
            if groups.is_empty() {
                return Ok(None);
            }
            grid(view.center).find(|key| {
                groups.get(key).is_some_and(|group| {
                    group
                        .iter()
                        .any(|f| f.shot.id == entity && f.shot.kind.redirectable())
                })
            })
        };
        let Some(key) = key else { return Ok(None) };
        let controls = controls.cloned();
        let border = self.border_at(sim.clock.game_time());
        let simulation = self.mobs.clone();
        let live = self.live.clone();
        self.call(view.center, move |chunks| {
            let sim = simulation.get()?;
            if !live.owns(key)
                || !chunks
                    .get(&key)
                    .is_some_and(|cell| sim.gameplay_editable(cell))
                || sim.players.shot_player(player, &live) != Some(uuid)
            {
                return None;
            }
            // No projectile or checkpoint locks across a plugin call. Only
            // this region ticks the charge until this owner action returns.
            let (shot, shooter) = {
                let groups = sim.shots.lock().unwrap();
                let f = groups.get(&key)?.iter().find(|f| {
                    f.shot.id == entity && f.shot.kind.redirectable() && f.can_push(|_| true)
                })?;
                (f.shot.clone(), f.shooter)
            };
            let at = shot.pose.pos;
            let half = border.size / 2.;
            if !roster::combat::reachable(eye, &shot.body(), reach)
                || !(border.center_x - half..border.center_x + half).contains(&at[0].floor())
                || !(border.center_z - half..border.center_z + half).contains(&at[2].floor())
            {
                return None;
            }
            let mut reply = controls.map_or_else(ControlReply::default, |callback| {
                callback(
                    player,
                    PlayerControl::WindAttack {
                        shot: sim.wind_contact(&shot, shooter, &live),
                        fireball: sim.fireball_hit(&shot, shooter),
                        cooled,
                        magic,
                    },
                )
            });
            if reply.cancelled {
                return Some((reply, false));
            }
            if let Some(LifeChange::WindAttack { reset, deflect }) = reply.life.as_ref() {
                reply.keep_attack_charge = !reset;
                if !deflect {
                    return Some((reply, false));
                }
            }
            if sim.players.shot_player(player, &live) != Some(uuid) {
                return None;
            }
            let _checkpoint = sim.rewards.read().unwrap();
            let mut groups = sim.shots.lock().unwrap();
            let group = groups.get_mut(&key)?;
            let index = group.iter().position(|f| {
                f.shot.id == entity
                    && f.shot.uuid == shot.uuid
                    && f.shot.ticks == shot.ticks
                    && f.shooter == shooter
                    && f.can_push(|_| true)
            })?;
            if shot.ticks < group[index].deflect_at {
                return Some((reply, false));
            }
            let flight = &mut Arc::make_mut(group)[index];
            flight.aim_redirect(Redirect {
                id: player,
                uuid,
                rotation,
            });
            Some((reply, true))
        })
    }
}

#[test]
fn canvas_0108_projectile_redirect_respects_shooter_region_and_grace() -> io::Result<()> {
    let shot = Thrown::breeze_charge(
        7,
        2,
        [0.; 3],
        [1., 0., 0.],
        2,
        &mut LegacyRandomSource::new(42),
    )?;
    let owner = Redirect {
        id: 9,
        uuid: [9; 16],
        rotation: [90., 0.],
    };
    for (enabled, local, redirects) in [
        (false, false, false),
        (false, true, true),
        (true, false, true),
        (true, true, true),
    ] {
        let mut flight = Flight::new(shot.clone(), [2; 16]);
        let before = flight.shot.pose.motion;
        if let Some(owner) = redirect_owner(enabled, local, owner) {
            flight.redirect(owner);
        }
        if redirects {
            assert_eq!(flight.shot.pose.motion, [-1., 0., 0.]);
            assert_eq!((flight.shot.owner, flight.shooter), (9, [9; 16]));
            assert_eq!(flight.shot.impulse_revision, 1);
            flight.redirect(owner);
            assert_eq!(flight.shot.impulse_revision, 1);
        } else {
            assert_eq!(flight.shot.pose.motion, before);
            assert_eq!((flight.shot.owner, flight.shooter), (2, [2; 16]));
        }
    }
    let mut flight = Flight::new(shot, [2; 16]);
    flight.deflect_at = 1;
    flight.redirect(owner);
    assert_eq!(flight.shooter, [2; 16]);
    flight.shot.ticks = 1;
    flight.redirect(owner);
    assert_eq!(flight.shooter, [9; 16]);
    Ok(())
}
