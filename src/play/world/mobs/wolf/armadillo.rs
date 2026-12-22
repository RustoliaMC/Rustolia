//! A five-tick MobSensor shares the loaded resident snapshots used by the
//! other animal goals. Expiry continues even when the threat walks away.
use super::*;
use crate::drops::GroundItem;
use crate::mobs::Shell;

impl Pack<'_> {
    fn danger_near(&self, mob: &Mob) -> bool {
        let mut bounds = mob.body(mob.pose.pos);
        for (axis, amount) in [7., 2., 7.].into_iter().enumerate() {
            bounds.min[axis] -= amount;
            bounds.max[axis] += amount;
        }
        let recent = mob
            .armadillo
            .as_ref()
            .and_then(|a| a.hurt_by)
            .filter(|(_, time)| (0..=100).contains(&mob.ticks.wrapping_sub(*time)))
            .map(|(id, _)| id);
        for (key, group) in self.groups {
            if !self.live.owns(*key) {
                continue;
            }
            for other in group.iter() {
                if other.health > 0.
                    && other.id != mob.id
                    && (other.kind.undead() || Some(other.id) == recent)
                    && bounds.intersects_entity(&other.body(other.pose.pos))
                {
                    return true;
                }
            }
        }
        for &player in self.players {
            if !bounds.intersects_entity(&player.body) || !self.local(player) {
                continue;
            }
            if player.lures & tempt::SPRINTING != 0
                || Some(player.id) == recent
                || self.groups.iter().any(|(key, group)| {
                    self.live.owns(*key)
                        && group
                            .iter()
                            .any(|other| other.passenger() == Some(player.id))
                })
            {
                return true;
            }
            let cell = ChunkPos::new(
                (player.pos[0].floor() as i32) >> 4,
                (player.pos[2].floor() as i32) >> 4,
            );
            let boats = self.sim.boats.lock().unwrap();
            for dx in -1..=1 {
                for dz in -1..=1 {
                    let key = ChunkPos::new(cell.x + dx, cell.z + dz);
                    if self.live.owns(key)
                        && boats.get(&key).is_some_and(|group| {
                            group
                                .iter()
                                .any(|boat| boat.passengers().contains(&player.id))
                        })
                    {
                        return true;
                    }
                }
            }
        }
        false
    }

    pub(in crate::play::world::mobs) fn armadillo(
        &self,
        mob: &mut Mob,
        ground: &ground::Ground,
        drops: &mut Vec<GroundItem>,
        events: &mut Vec<(Point, &'static str, crate::play::PlateEntity)>,
    ) -> io::Result<()> {
        let free = mob.can_roll() && mob.immersion(&self.sim.registry, self.block) == [0., 0.];
        let danger =
            free && mob.ticks.wrapping_add(mob.id).rem_euclid(5) == 0 && self.danger_near(mob);
        let adult = !mob.baby();
        let Some(a) = mob.armadillo.as_mut() else {
            return Ok(());
        };
        let mut random = mob.brain.rng();
        let was_rolling = a.state == Shell::Rolling;
        if danger {
            a.danger = 80;
        } else {
            a.danger = a.danger.saturating_sub(1);
        }
        if !free || a.danger == 0 {
            a.switch(Shell::Idle);
        } else if a.state == Shell::Idle && mob.pose.grounded {
            a.switch(Shell::Rolling);
        } else if a.state == Shell::Rolling && a.elapsed > 10 {
            a.switch(Shell::Scared);
        } else if a.state != Shell::Idle {
            let near = a.danger > 75;
            a.peek_delay = a.peek_delay.saturating_sub(1);
            if near != a.alerted {
                a.peek_delay = random.next_int_inclusive(150, 450) as u16;
            }
            a.alerted = near;
            if a.state == Shell::Scared {
                if a.peek_delay == 0 && near && mob.pose.grounded {
                    a.peeks = a.peeks.wrapping_add(1);
                    a.peek_delay = random.next_int_inclusive(150, 450) as u16;
                }
                if a.danger < 30 {
                    a.switch(Shell::Unrolling);
                }
            } else if a.state == Shell::Unrolling && a.danger > 30 {
                a.switch(Shell::Scared);
            }
        }
        let changed = a.pending.take();
        a.elapsed = a.elapsed.saturating_add(1);
        a.scute_time = a.scute_time.saturating_sub(1);
        let shed = a.scute_time <= 0 && adult && self.sim.clock.rules().mob_drops;
        let stacks = if shed {
            self.sim.reward(
                self.chunks,
                "minecraft:gameplay/armadillo_shed",
                LiveReward::Gift(mob),
            )?
        } else {
            Vec::new()
        };
        let pitch = if stacks.is_empty() {
            1.
        } else {
            1. + (random.next_float() - random.next_float()) * 0.2
        };
        if shed {
            mob.armadillo.as_mut().unwrap().scute_time = 6000 + random.next_bounded(6000);
        }
        mob.brain.random = random.state().seed;
        if mob.in_shell() {
            mob.reset_love();
            mob.brain.path.clear();
            mob.brain.target = None;
            mob.brain.tempted = None;
            mob.brain.head_yaw = mob.brain.body_yaw;
        }
        let mut event = |name| events.push((mob.pose.pos, name, mob.contact_entity()));
        if let Some(state) = changed {
            let key = match state {
                Shell::Idle => Some("minecraft:entity.armadillo.unroll_finish"),
                Shell::Rolling => Some("minecraft:entity.armadillo.roll"),
                Shell::Scared if mob.pose.grounded && was_rolling => {
                    Some("minecraft:entity.armadillo.land")
                }
                Shell::Unrolling => Some("minecraft:entity.armadillo.unroll_start"),
                _ => None,
            };
            if matches!(state, Shell::Idle | Shell::Rolling) {
                event("minecraft:entity_action");
            }
            if !mob.silent
                && let Some(sound) = key
            {
                self.sim.play_sound(sound, 6, mob.pose.pos, 1., 1.);
            }
        }
        if shed {
            let has_scutes = !stacks.is_empty();
            let mut scutes =
                ground.prepare(self.chunks, ground::Source::Mob(mob.pose.pos), stacks)?;
            scutes.retain(|item| self.sim.carrier_event(self.chunks, mob, item, true, 0));
            drops.extend(scutes);
            if has_scutes && !mob.silent {
                self.sim.play_sound(
                    "minecraft:entity.armadillo.scute_drop",
                    6,
                    mob.pose.pos,
                    1.,
                    pitch,
                );
            }
            if has_scutes {
                event("minecraft:entity_place");
            }
        }
        Ok(())
    }
}
