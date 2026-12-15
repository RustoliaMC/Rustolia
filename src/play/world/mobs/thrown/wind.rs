use super::*;
use crate::random::LegacyRandomSource;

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
                .is_some_and(|cell| cell.editable && !cell.copied)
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
        let shot = Thrown::breeze_charge(
            self.allocate()?,
            mob.id,
            pos,
            std::array::from_fn(|i| aim[i] - pos[i]),
            self.difficulty() as i32,
            &mut random,
        )?;
        if !self.wind_launch(chunks, &shot, Some(mob)) {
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
        if !(FIRST_ID..END_ID).contains(&entity) || self.copied() {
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
                    .is_some_and(|cell| cell.editable && !cell.copied)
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
            let [yaw, pitch] = rotation;
            let (sy, cy) = crate::physics::sin_cos_degrees(-yaw);
            let (sp, cp) = crate::physics::sin_cos_degrees(pitch);
            flight.shot.pose.motion = [sy * cp, -sp, cy * cp].map(f64::from);
            flight.shot.impulse_revision = flight.shot.impulse_revision.wrapping_add(1);
            flight.shot.acceleration_power = crate::thrown::FIREBALL_POWER;
            flight.shot.owner = player;
            if let ProjectileKind::LargeFireball { reflected, .. } = &mut flight.shot.kind {
                *reflected = true;
            }
            flight.shooter = uuid;
            Some((reply, true))
        })
    }
}
