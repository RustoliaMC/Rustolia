//! AbstractWindCharge damages only the directly contacted entity. The
//! subsequent explosion has its own cancellable prime and never deals damage.
use super::*;
use crate::play::WindContact;
use crate::thrown::{Hit, Kind as Projectile, Thrown};

impl Simulation {
    pub(in crate::play::world::mobs) fn wind_contact(
        &self,
        shot: &Thrown,
        shooter: [u8; 16],
        live: &TickWorld,
    ) -> WindContact {
        let shooter_mob = self
            .wind_source(shot, shooter)
            .and_then(|(_, source)| source);
        let owner = if shot.breeze_owner() {
            shooter_mob.is_some()
        } else {
            self.players.shot_player(shot.owner, live) == Some(shooter)
        };
        WindContact {
            id: shot.id,
            uuid: shot.uuid,
            shooter_mob,
            ticks: shot.ticks,
            left_shooter: shot.left_owner,
            owner: if owner { shot.owner } else { 0 },
            shooter,
            pose: shot.pose,
            breeze: shot.kind == Projectile::BreezeWindCharge,
        }
    }

    pub(in crate::play::world::mobs) fn wind_burst(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        shot: &Thrown,
        shooter: [u8; 16],
    ) -> io::Result<Option<Burst>> {
        let breeze = shot.kind == Projectile::BreezeWindCharge;
        let mut center = shot.pose.pos;
        match shot.hit {
            Some(Hit::Block(_, face) | Hit::Border(_, face)) => {
                for (value, delta) in center.iter_mut().zip(crate::redstone::offset([0; 3], face)) {
                    *value += 0.25 * f64::from(delta);
                }
            }
            Some(Hit::Entity(id)) => {
                let hit = self.wind_contact(shot, shooter, live);
                if (FIRST_ID..END_ID).contains(&id) {
                    if self
                        .hit_stand(
                            chunks,
                            live,
                            ground,
                            id,
                            crate::play::StandCause::Wind(&hit),
                        )?
                        .is_none()
                    {
                        self.wind_mob(chunks, live, ground, id, hit)?;
                    }
                } else {
                    self.players.wind_contact(live, id, hit);
                }
            }
            Some(Hit::Fuse) => {} // End of flight above the build limit.
            None => return Ok(None),
        }
        let radius = if breeze { 3. } else { 1.2 };
        let Some(radius) = self.wind_prime(chunks, shot, shooter, radius) else {
            return Ok(None);
        };
        // Limit the writable blast to the local 3x3 terrain snapshot.
        Ok((1.0e-5..=6.).contains(&radius).then_some(Burst {
            center,
            radius,
            breeze: Some(breeze),
        }))
    }

    fn wind_mob(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        victim: i32,
        hit: WindContact,
    ) -> io::Result<()> {
        let Some((pos, index, mut mob)) =
            self.target(chunks, hit.pose.chunk(), victim, hit.pose.pos, 1.)
        else {
            return Ok(());
        };
        if !live.owns(pos)
            || chunks[&pos].copied
            || (hit.shooter_mob.is_some() && mob.kind == Kind::Breeze)
        {
            return Ok(());
        }
        let sequence = mob.damage_sequence;
        if mob.rejects_projectile(&self.registry, "minecraft:wind_charge") {
            self.publish_impacts(
                vec![Impact {
                    pos,
                    index,
                    mob,
                    sequence,
                }],
                Vec::new(),
            );
            return Ok(());
        }
        let owner = (hit.owner > 0).then_some(hit.owner);
        let [x, _, z] = hit.pose.motion;
        if !mob.hurt_wind_charge(&self.registry, owner, hit.id, |m| sweep::push(m, [x, z])) {
            return Ok(());
        }
        mob.record_direct(
            hit.id,
            if hit.shooter_mob.is_some() {
                "minecraft:breeze_wind_charge"
            } else {
                "minecraft:wind_charge"
            },
            hit.pose.pos,
        );
        let player = owner.is_some() && hit.shooter_mob.is_none();
        if player {
            mob.kill_credit = Some((hit.shooter, 100));
        }
        self.check_mob_protection(chunks, &mut mob);
        let killed = mob.health <= 0.;
        self.publish_area_impacts(
            chunks,
            ground,
            vec![Impact {
                pos,
                index,
                mob,
                sequence,
            }],
        )?;
        if player
            && killed
            && let Some(name) = self.players.shooter_name(hit.owner, hit.shooter)
        {
            self.clock.score_mob_kill(&name);
        }
        Ok(())
    }
}
