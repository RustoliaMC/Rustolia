// SPDX-License-Identifier: GPL-3.0-only
// Retry policy adapted from Pumpkin contributors, 8fd9194, entity/player.rs.
#![forbid(unsafe_code)]
use super::*;

impl Player {
    pub(in crate::play::game) fn confirm_teleport(&mut self) {
        self.motion.reset_position(self.pose.pos);
        self.motion.pending_position = None;
        self.waiting = false;
        self.life.changing_dimension = false;
    }

    pub(super) fn retry_teleport(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        if self.position_expired(session.slot.tick()) {
            session
                .conn
                .send(73, &position_packet(self.teleport, self.pose))?;
        }
        Ok(())
    }

    fn position_expired(&mut self, now: i64) -> bool {
        if !self.waiting || self.dead() {
            self.motion.pending_position = None;
            return false;
        }
        if let Some((id, since)) = self.motion.pending_position
            && id == self.teleport
        {
            if now.wrapping_sub(since) <= 20 {
                return false;
            }
            self.begin_teleport(self.pose.pos);
            self.motion.pending_position = Some((self.teleport, now));
            return true;
        }
        self.motion.pending_position = Some((self.teleport, now));
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirmation_moves_from_the_pending_destination_and_wraps_angles_once() {
        let mut player = Player::default();
        let destination = [400., 70., -90.];
        player.begin_teleport(destination);
        player.position_expired(1);
        let pos = [400.5_f64, 70.25, -90.];
        let mut payload: Vec<_> = pos.into_iter().flat_map(f64::to_be_bytes).collect();
        payload.extend((175f32 + 35.).to_be_bytes());
        payload.extend((-50f32 + 15.).to_be_bytes());
        let requested = player.decode_movement(0, &payload).unwrap();
        player.confirm_teleport();
        assert!(!player.apply_movement(0, requested, Some(10.)).unwrap());
        assert_eq!(player.pose.pos, pos);
        assert_eq!(player.pose.rotation, [-150., -35.]);
        assert!(!player.pose.grounded);
        assert_eq!(player.motion.pending_position, None);
        assert!(!player.waiting);
        assert!(player.decode_movement(0, &payload[..31]).is_err());
        payload.push(0);
        assert!(player.decode_movement(0, &payload).is_err());
        payload.pop();
        payload[28..].copy_from_slice(&f32::NAN.to_be_bytes());
        assert!(player.decode_movement(0, &payload).is_err());
        payload[28..].copy_from_slice(&0f32.to_be_bytes());
        payload[8..16].copy_from_slice(&f64::INFINITY.to_be_bytes());
        assert!(player.decode_movement(0, &payload).is_err());
    }

    #[test]
    fn timeout_renews_only_the_current_id() {
        let mut player = Player::default();
        player.begin_teleport(SPAWN);
        assert!(!player.position_expired(5));
        assert!(!player.position_expired(25));
        player.begin_teleport(SPAWN);
        let latest = player.teleport;
        assert!(!player.position_expired(26));
        assert!(!player.position_expired(46));
        assert!(player.position_expired(47));
        assert_eq!(player.teleport, latest + 1);
        assert!(!player.position_expired(48));
        player.waiting = false;
        assert!(!player.position_expired(99));
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn only_current_confirm_accepts_absolute_result_of_relative_rotation() {
        use std::io::Cursor;
        let dir = tempfile::tempdir().unwrap();
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT).unwrap();
        let settings = PlaySettings::default();
        let (world, executor) = World::configured(dir.path(), &settings).unwrap();
        let time = time::Time::start(dir.path(), &registry, &world, None).unwrap();
        let roster = Roster::default();
        let profile = Profile {
            name: "Confirm".into(),
            id: [7; 16],
            properties: Vec::new(),
        };
        let slot = roster.reserve(&world, &profile).unwrap().unwrap();
        let (mut player, _) = Player::load(&world, &profile, &settings, &registry).unwrap();
        let spawn = world.spawn();
        let (view, chunks) = world.watch(spawn.chunk()).unwrap();
        let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
        let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
        session.relight(&chunks).unwrap();
        player.pose.rotation = [170., -30.];
        player.begin_teleport(spawn.pos);
        let id = player.teleport;
        let ack = |n: u32| {
            let mut payload = Vec::new();
            put_varint(&mut payload, n as usize);
            for v in spawn.pos {
                payload.extend((v + 0.1).to_be_bytes());
            }
            for v in [170f32 + 25., -30f32 + 10.] {
                payload.extend(v.to_be_bytes());
            }
            Packet { id: 0, payload }
        };
        for stale in [id - 1, id + 1] {
            player.handle(ack(stale), &mut session).unwrap();
            assert!(player.waiting);
            assert_eq!(player.pose.rotation, [170., -30.]);
        }
        let mut malformed = ack(id);
        malformed.payload.pop();
        assert!(player.handle(malformed, &mut session).is_err());
        assert!(player.waiting);
        assert_eq!(player.pose.pos, spawn.pos);
        player.handle(ack(id), &mut session).unwrap();
        assert!(!player.waiting);
        assert_eq!(player.pose.pos, spawn.pos.map(|v| v + 0.1));
        assert_eq!(player.pose.rotation, [-165., -20.]);
        assert!(player.handle(ack(id), &mut session).is_err());

        // A distant destination is the new movement origin. An echo back at
        // spawn must be corrected with a fresh ID, even across dimensions.
        let destination = [spawn.pos[0] + 128., 90., spawn.pos[2]];
        player.begin_teleport(destination);
        player.life.changing_dimension = true;
        let current = player.teleport;
        player.handle(ack(current), &mut session).unwrap();
        assert_eq!(player.pose.pos, destination);
        assert!(player.waiting);
        assert_eq!(player.teleport, current + 1);
        assert!(!player.life.changing_dimension);
        executor.shutdown().unwrap();
    }
}
