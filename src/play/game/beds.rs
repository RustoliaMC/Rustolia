//! A dyed bed selects a personal respawn even when the daylight check fails.
//! Straw beds never set spawn and are consumed when the player gets up.
//! The owner protects the two occupied blocks. The global clock only keeps
//! vote counts and elapsed sleep ticks, never a view or a connection.
use super::*;
use crate::chunk::Bed;
use crate::nbt::{Compound, Tag, write_network};
use crate::player_data::RespawnConfig;

fn translation(key: &str) -> Compound {
    [("translate", Tag::String(key.into()))]
        .into_iter()
        .collect()
}

fn overlay(session: &mut Session<'_>, value: Tag) -> io::Result<()> {
    let mut packet = write_network(&value).map_err(io::Error::other)?;
    packet.push(1);
    session.conn.send(124, &packet)
}

fn problem(session: &mut Session<'_>, reason: &str) -> io::Result<()> {
    overlay(
        session,
        Tag::Compound(translation(&format!("block.minecraft.bed.{reason}"))),
    )
}

pub(super) mod announce;
use announce::announce;

/// A normal wake shows the ten-tick transition. Damage, loss of the
/// supporting block and disconnection all clear the counter immediately.
#[derive(PartialEq, Eq)]
pub(super) enum Wake {
    Normal,
    Forced,
    Plugin,
    Teleport,
    Disconnect,
}

impl Player {
    pub(super) fn sleeping_pos(&self) -> Option<[i32; 3]> {
        self.life.sleeping.map(|b| b.head)
    }

    pub(super) fn use_bed(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
        bed: Bed,
    ) -> io::Result<bool> {
        let Some(other) = bed.partner(pos) else {
            return Ok(false);
        };
        if self.dead()
            || self.life.sleeping.is_some()
            || !session
                .view
                .block(other)
                .is_some_and(|b| bed.matches(other, &b))
        {
            return Ok(false);
        }
        self.try_sleep(session, bed, None)?;
        // AbstractBedBlock returns SUCCESS_SERVER for a valid pair,
        // including when a listener or the sleep rules deny entry.
        Ok(true)
    }

    fn destroy_bed(session: &mut Session<'_>, bed: Bed) -> io::Result<()> {
        if bed.straw() {
            session
                .world
                .break_straw_bed(&session.view, session.slot, bed)?;
        } else {
            session
                .world
                .detonate_bed(&session.view, session.slot, bed)?;
        }
        Ok(())
    }

    pub(super) fn plugin_sleep(&mut self, session: &mut Session<'_>, head: [i32; 3], force: bool) -> io::Result<()> {
        if self.dead() || self.life.sleeping.is_some() || self.abilities.mode == GameMode::Spectator {
            return Ok(());
        }
        let Some(bed) = session.view.block(head).and_then(|b| Bed::from_half(head, &b)) else {
            return Ok(());
        };
        if bed.head != head || bed.occupied
            || !session.view.block(bed.foot).is_some_and(|b| bed.matches(bed.foot, &b))
        {
            return Ok(());
        }
        if self.ride.is_some() {
            self.stop_ride_for_teleport(session, false)?;
            if self.ride.is_some() {
                return Ok(());
            }
        }
        self.try_sleep(session, bed, Some(force))
    }

    pub(super) fn plugin_wake(&mut self, session: &mut Session<'_>, set_spawn: bool) -> io::Result<()> {
        if set_spawn && let Some(bed) = self.life.sleeping
            && !bed.straw() && session.world.dimension() == BuiltinDimension::Overworld
        {
            session.slot.receive_spawnpoint(&mut self.life.respawn, false);
            session.set_spawn(&mut self.life.respawn, Some(RespawnConfig {
                dimension: OVERWORLD.into(),
                pos: bed.head,
                rotation: self.pose.rotation,
                forced: false,
            }))?;
        }
        self.leave_bed(session, Wake::Plugin)
    }

    fn try_sleep(&mut self, session: &mut Session<'_>, bed: Bed, plugin: Option<bool>) -> io::Result<()> {
        let destructive = session.world.dimension() != crate::level::BuiltinDimension::Overworld;
        if bed.occupied {
            // The occupied branch precedes both bed-entry callbacks.
            if destructive {
                return Self::destroy_bed(session, bed);
            }
            if session.world.wake_villager(&session.view, bed)? {
                return Ok(());
            }
            return problem(session, "occupied");
        }
        let [x, y, z] = self.pose.pos;
        let reachable = |[bx, by, bz]: [i32; 3]| {
            (x - (f64::from(bx) + 0.5)).abs() <= 3.
                && (y - f64::from(by)).abs() <= 2.
                && (z - (f64::from(bz) + 0.5)).abs() <= 3.
        };
        let dark = session.level_time.is_dark_outside();
        let settings = session.level_time.sleep_settings();
        let result = if destructive {
            BedEnterResult::Explosion
        } else if !reachable(bed.head) && !reachable(bed.foot) {
            BedEnterResult::TooFarAway
        } else if [bed.head, bed.foot].iter().any(|&[x, y, z]| {
            y < 319
                && session
                    .view
                    .block([x, y + 1, z])
                    .and_then(|b| session.registry.chunk_metadata(&b))
                    .is_none_or(|m| m.suffocating)
        }) {
            BedEnterResult::Obstructed
        } else {
            // ServerPlayer.getBedResult sets the spawn even when the
            // later daylight, monster or plugin check denies sleep.
            if !bed.straw() {
                session
                    .slot
                    .receive_spawnpoint(&mut self.life.respawn, false);
                let [yaw, pitch] = self.pose.rotation;
                let yaw = yaw.rem_euclid(360.);
                session.set_spawn(
                    &mut self.life.respawn,
                    Some(RespawnConfig {
                        dimension: OVERWORLD.into(),
                        pos: bed.head,
                        rotation: [
                            if yaw >= 180. { yaw - 360. } else { yaw },
                            pitch.clamp(-90., 90.),
                        ],
                        forced: false,
                    }),
                )?;
            }
            if !dark {
                BedEnterResult::NotPossibleNow
            } else if self.abilities.mode != GameMode::Creative
                && !settings.sleep_ignores_nearby_mobs
                && session
                    .world
                    .monsters_near_bed(bed.head, session.slot.profile_id)
            {
                BedEnterResult::NotSafe
            } else {
                BedEnterResult::Ok
            }
        };
        // Bukkit already dispatched the enter event synchronously on the region owner.
        let reply = if let Some(force) = plugin {
            if !force && result != BedEnterResult::Ok {
                return Ok(());
            }
            ControlReply { allow_bed: force, ..Default::default() }
        } else {
            session.control(PlayerControl::BedEnter { pos: bed.head, result, dark })?
        };
        if reply.cancelled || (!reply.allow_bed && result != BedEnterResult::Ok) {
            let result = if reply.cancelled {
                BedEnterResult::OtherProblem
            } else {
                result
            };
            let failure = session.control(PlayerControl::BedFail {
                pos: bed.head,
                result,
                dark,
            })?;
            if failure.cancelled {
                return Ok(());
            }
            if failure
                .bed_explode
                .unwrap_or(result == BedEnterResult::Explosion)
            {
                Self::destroy_bed(session, bed)?;
            }
            if let Some(message) = failure.bed_message {
                return message.map_or(Ok(()), |component| overlay(session, component));
            }
            return problem(
                session,
                match result {
                    BedEnterResult::TooFarAway => "too_far_away",
                    BedEnterResult::Obstructed => "obstructed",
                    BedEnterResult::NotPossibleNow => "no_sleep",
                    BedEnterResult::NotSafe => "not_safe",
                    BedEnterResult::OtherProblem
                    | BedEnterResult::Ok
                    | BedEnterResult::Explosion => return Ok(()),
                },
            );
        }
        // The owner rechecks both halves after the connection's preview.
        if !session.world.occupy_bed(&session.view, bed, true)? {
            return Ok(());
        }
        if !destructive
            && !session.level_time.begin_sleep(
                session.slot.id,
                reply.allow_bed,
                session.controls.is_some(),
            )
        {
            session.world.occupy_bed(&session.view, bed, false)?;
            return problem(session, "no_sleep");
        }
        self.life.sleeping = Some(bed);
        let stat = if bed.straw() {
            "minecraft:sleep_in_straw_bed"
        } else {
            "minecraft:sleep_in_bed"
        };
        self.stats.custom(session, stat, 1);
        if !bed.straw() && !destructive {
            self.advance_event(session, crate::advancements::Event::Sleep, "")?;
        }
        self.stats.reset(session, "minecraft:time_since_rest");
        self.life.sleep_ticks = 0;
        self.motion.sprint = false;
        self.motion.swimming = false;
        let [x, y, z] = bed.head.map(f64::from);
        // StrawBedBlock uses the foot shape even though the sleep position
        // is the head. LivingEntity adds 1/8 above the top of that shape.
        let height = if bed.straw() { 0.375 } else { 0.6875 };
        self.begin_teleport([x + 0.5, y + height, z + 0.5]);
        self.sync_sleep_metadata(session)?;
        session
            .conn
            .send(73, &position_packet(self.teleport, self.pose))?;
        if session.level_time.rules().players_sleeping_percentage > 100 {
            announce(
                session,
                &settings.sleep_not_possible,
                "sleep.not_possible",
                None,
            )?;
        }
        Ok(())
    }

    // Always release the bed on a connection failure, even if a packet
    // could not be sent. Keep a safe stand-up location for the next login.
    pub(super) fn leave_bed(&mut self, session: &mut Session<'_>, cause: Wake) -> io::Result<()> {
        let Some(bed) = self.life.sleeping else {
            return Ok(());
        };
        let send = cause != Wake::Disconnect;
        let decision = if cause == Wake::Plugin {
            Ok(ControlReply::default())
        } else {
            self.life_event(session, PlayerControl::BedLeave { pos: bed.head })
        };
        if cause == Wake::Normal && decision.as_ref().is_ok_and(|reply| reply.cancelled) {
            // A natural wake has consumed the vote. Preserve the player
            // and let the next tick reevaluate the bed rule after a veto.
            session
                .level_time
                .restore_sleeper(session.slot.id, self.life.sleep_ticks);
            return Ok(());
        }
        // Never abandon occupancy on a plugin or connection error.
        if send {
            decision?;
        }
        session.level_time.stop_sleep(session.slot.id);
        if send {
            session.wake_animation()?;
        }
        let destroyed = if bed.straw()
            && session.world.dimension() == crate::level::BuiltinDimension::Overworld
        {
            session.world.leave_straw_bed(&session.view, bed)?
        } else {
            session.world.occupy_bed(&session.view, bed, false)?;
            false
        };
        self.life.sleeping = None;
        self.life.sleep_ticks = if cause == Wake::Normal { 100 } else { 0 };
        let border = session
            .world
            .border_at(session.level_time.game_time())
            .edges(session.world.border.limit);
        let exit = if destroyed {
            life::bed_spawn::wake_after_straw(
                bed,
                self.pose.rotation[0],
                border,
                session.registry,
                |p| session.view.block(p),
            )
        } else {
            life::bed_spawn::wake(
                bed.head,
                self.pose.rotation[0],
                border,
                session.registry,
                |p| session.view.block(p),
            )
        }
        .unwrap_or(self.pose);
        if !self.dead() {
            self.pose = exit;
            self.confirm_pose(session.world);
        }
        if send {
            let teleport = !self.dead() && cause != Wake::Teleport;
            if teleport {
                self.begin_teleport(exit.pos);
            }
            self.sync_sleep_metadata(session)?;
            if teleport {
                session
                    .conn
                    .send(73, &position_packet(self.teleport, self.pose))?;
            }
        }
        Ok(())
    }

    pub(super) fn poll_bed(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        let id = session.slot.id;
        // Never count a player in another dimension toward the Overworld's
        // sleeping percentage or send them its announcements.
        if session.world.dimension() != crate::level::BuiltinDimension::Overworld {
            if session.cursor.spectator.take().is_some() {
                session.level_time.sleep_leave(id);
            }
            // A plugin may explicitly allow sleep even when the local bed
            // rule is NEVER. Player.tick then attempts to wake that player.
            if self.life.sleeping.is_some() {
                return self.leave_bed(session, Wake::Normal);
            }
            return Ok(());
        }
        if self.confirmed.is_none() {
            return Ok(());
        }
        let spectator = self.abilities.mode == GameMode::Spectator;
        if session.cursor.spectator != Some(spectator) {
            session.level_time.sleep_join(id, spectator);
            session.level_time.sleep_ignored(id, self.life.controls.sleeping_ignored);
            session.cursor.spectator = Some(spectator);
        }
        if !std::mem::take(&mut session.cursor.sleep_changed) && self.life.sleeping.is_none() {
            return Ok(());
        }
        let (wake, notice) = session.level_time.poll_sleep(id);
        if let Some(bed) = self.life.sleeping {
            let occupied = Bed {
                occupied: true,
                ..bed
            };
            self.life.sleep_ticks = session.cursor.sleep_ticks;
            let valid = !self.dead()
                && (!bed.straw()
                    || session
                        .view
                        .block(bed.foot)
                        .is_some_and(|b| occupied.matches(bed.foot, &b)))
                && session
                    .view
                    .block(bed.head)
                    .is_some_and(|b| occupied.matches(bed.head, &b));
            if valid && session.cursor.check_deep {
                // The clock snapshot and wake poll have both released their
                // locks. Only this connection waits for its own player owner.
                let cancelled = self
                    .life_event(session, PlayerControl::DeepSleep)?
                    .cancelled;
                session.level_time.finish_deep_sleep(id, cancelled);
                if cancelled {
                    self.life.sleep_ticks = i32::MIN;
                }
            }
            if wake {
                return self.leave_bed(session, Wake::Normal);
            }
            if !valid {
                return self.leave_bed(session, Wake::Forced);
            }
        }
        if let Some((n, needed)) = notice {
            let settings = session.level_time.sleep_settings();
            if n >= needed {
                announce(
                    session,
                    &settings.sleep_skipping_night,
                    "sleep.skipping_night",
                    None,
                )?;
            } else {
                announce(
                    session,
                    &settings.sleeping_players_percent,
                    "sleep.players_sleeping",
                    Some((n, needed)),
                )?;
            }
        }
        Ok(())
    }
}
