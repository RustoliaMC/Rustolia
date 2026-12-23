//! Movement packet accounting and the two independent floating timers.
use super::*;
use crate::attributes::Key;
use crate::effects::Kind;
use crate::gamerules::GameRules;

pub(super) struct Speed {
    first: Option<[f64; 3]>,
    last: Option<[f64; 3]>,
    packets: u32,
    allowed: u32,
    clock: Instant,
}

impl Default for Speed {
    fn default() -> Self {
        Self {
            first: None,
            last: None,
            packets: 0,
            allowed: 1,
            clock: Instant::now(),
        }
    }
}

impl Speed {
    fn tick(&mut self, pos: [f64; 3]) {
        self.first = Some(pos);
        self.last = Some(pos);
        self.packets = 0;
    }

    fn packet(&mut self, active: bool, now: Instant) -> u32 {
        // The allowance follows real 50 ms intervals even when region ticks lag.
        let elapsed = now.duration_since(self.clock).as_millis() / 50;
        self.clock += Duration::from_millis(elapsed as u64 * 50);
        self.allowed = self.allowed.saturating_add(elapsed as u32).max(1);
        self.packets = self.packets.saturating_add(1);
        let count = if self.packets > self.allowed.max(5) {
            1
        } else {
            self.packets
        };
        self.allowed = if active { self.allowed - 1 } else { 20 };
        count
    }
}

impl Movement {
    pub(in crate::play::game) fn reset_position(&mut self, pos: [f64; 3]) {
        self.speed.tick(pos);
        self.floating = Floating::default();
        self.collision_below = false;
        self.landing_collision = None;
    }

    pub(in crate::play::game) fn passenger_look(&mut self) {
        self.speed.allowed = 20;
    }

    pub(in crate::play::game) fn vehicle_move(&mut self, active: bool) {
        self.speed.packet(active, Instant::now());
    }
}

impl Player {
    pub(super) fn speed_multiplier(&self, rules: GameRules, multiplier: f64) -> Option<f64> {
        (!self.life.changing_dimension
            && rules.player_movement_check
            && (!self.gliding() || rules.elytra_movement_check))
            .then_some(multiplier)
    }

    pub(in crate::play::game) fn movement_distance_squared(&self, target: Pose) -> f64 {
        let current = self.pose.pos;
        let distance = |from: [f64; 3]| {
            target
                .pos
                .into_iter()
                .zip(from)
                .map(|(a, b)| (a - b).powi(2))
                .sum::<f64>()
        };
        let speed = &self.motion.speed;
        distance(speed.first.unwrap_or(current))
            .max(distance(current) - 1.)
            .max(distance(speed.last.unwrap_or(current)) - 1.)
    }

    pub(in crate::play::game) fn moved_too_quickly(
        &mut self,
        target: Pose,
        multiplier: Option<f64>,
    ) -> bool {
        let moved = self.movement_distance_squared(target);
        let speed = &mut self.motion.speed;
        speed.first.get_or_insert(self.pose.pos);
        speed.last.get_or_insert(self.pose.pos);
        let packets = speed.packet(
            moved > 0. || self.pose.rotation != target.rotation,
            Instant::now(),
        );
        let Some(multiplier) = multiplier else {
            return false;
        };
        let expected = self.velocity.into_iter().map(|v| v * v).sum::<f64>();
        let ability = if self.abilities.flying {
            self.abilities.fly_speed * 20.
        } else {
            self.abilities.walk_speed * 10.
        };
        let minimum: f64 = if self.gliding() { 300. } else { 100. };
        moved - expected
            > minimum.max((multiplier * f64::from(packets) * f64::from(ability)).powi(2))
    }

    /// Advance a server impulse without applying the displacement twice.
    /// Client position deltas must never grant extra speed allowance.
    pub(in crate::play::game) fn tick_impulse_velocity(
        &mut self,
        session: &mut Session<'_>,
        mc136249: bool,
    ) -> io::Result<()> {
        if self.gliding() || self.spinning() || self.ride.is_some() {
            return Ok(());
        }
        let target = Pose {
            pos: std::array::from_fn(|i| self.pose.pos[i] + self.velocity[i]),
            ..self.pose
        };
        let step = if !allowed(target.pos) || session.view.chunk(target.chunk()).is_none() {
            None
        } else {
            self.flight_step(session, self.velocity, mc136249)?
        };
        if let Some(step) = step {
            step.publish_slime_bounce(session, self.pose.pos)?;
        }
        self.velocity = step.map_or([0.; 3], |step| step.velocity);
        Ok(())
    }

    fn can_float(&self, allow_flight: bool) -> bool {
        !allow_flight
            && !self.life.controls.no_physics
            && !self.life.controls.no_gravity
            && !self.waiting
            && !self.dead()
            && self.life.sleeping.is_none()
            && self.ride.is_none()
            && self.abilities.mode != GameMode::Spectator
            && !self.allows_flight()
            && self.life.effects.level(Kind::Levitation) == 0
            && !self.gliding()
            && !self.spinning()
    }

    pub(in crate::play::game) fn accept_movement(
        &mut self,
        session: &Session<'_>,
        old: Pose,
        supported: bool,
    ) {
        let last = self
            .motion
            .speed
            .last
            .replace(self.pose.pos)
            .unwrap_or(old.pos);
        self.motion.floating.active = self.can_float(session.allow_flight)
            && self.pose.pos[1] - last[1] >= -0.03125
            && !supported
            && no_blocks_around(
                &session.view,
                session.registry,
                self.geometry().body(self.pose.pos),
            );
    }

    pub(in crate::play::game) fn tick_movement(
        &mut self,
        session: &mut Session<'_>,
        elapsed: i64,
    ) -> io::Result<()> {
        self.motion.speed.tick(self.pose.pos);
        let gravity = self.command_value(Key::Gravity, 0.08);
        let check = self.can_float(session.allow_flight);
        let player = self.motion.floating.advance(check, gravity, elapsed);
        let vehicle = self
            .ride
            .as_mut()
            .is_some_and(|ride| ride.tick_floating(session.allow_flight || self.waiting, elapsed));
        let cause = if player {
            "FLYING_PLAYER"
        } else if vehicle {
            "FLYING_VEHICLE"
        } else {
            return Ok(());
        };
        let key = "multiplayer.disconnect.flying";
        if session.disconnect_player(cause, &chat::translated(key, false)?)? {
            return Err(io::Error::new(io::ErrorKind::ConnectionAborted, key));
        }
        Ok(())
    }
}

#[derive(Default)]
pub(in crate::play::game) struct Floating {
    pub(in crate::play::game) active: bool,
    ticks: i32,
}

impl Floating {
    pub(in crate::play::game) fn advance(
        &mut self,
        check: bool,
        gravity: f64,
        elapsed: i64,
    ) -> bool {
        if !check || !self.active {
            self.active = false;
            self.ticks = 0;
            return false;
        }
        self.ticks = self
            .ticks
            .saturating_add(elapsed.min(i64::from(i32::MAX)) as i32);
        gravity >= f64::from(1.0e-5_f32)
            && self.ticks > (80. * (0.08 / gravity).max(1.)).ceil() as i32
    }
}

/// Use block occupancy, including liquids and non-solid blocks, independently
/// of the client's on-ground bit and the collision shapes used for movement.
pub(in crate::play::game) fn no_blocks_around(
    view: &View,
    registry: &RegistrySnapshot,
    body: CollisionBox,
) -> bool {
    let mut min = body.min.map(|n| (n - 0.0625).floor() as i32);
    min[1] = (body.min[1] - 0.0625 - 0.55).floor() as i32;
    let max = body.max.map(|n| (n + 0.0625).floor() as i32);
    for y in min[1]..=max[1] {
        for z in min[2]..=max[2] {
            for x in min[0]..=max[0] {
                if view
                    .block([x, y, z])
                    .is_some_and(|state| !registry.is_air(&state))
                {
                    return false;
                }
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn survivor() -> Player {
        let mut player = Player {
            waiting: false,
            abilities: PlayerAbilities::new(GameMode::Survival),
            ..Default::default()
        };
        player.client_load.confirm();
        player
    }

    fn target(dx: f64) -> Pose {
        Pose {
            pos: [SPAWN[0] + dx, SPAWN[1], SPAWN[2]],
            ..Default::default()
        }
    }

    #[test]
    fn cumulative_displacement_survives_packet_flood_until_tick_reset() {
        let mut player = survivor();
        for i in 1..=6 {
            let next = target(f64::from(i * 3));
            let mut packet = next
                .pos
                .into_iter()
                .flat_map(f64::to_be_bytes)
                .collect::<Vec<_>>();
            packet.push(1);
            assert_eq!(player.movement(30, &packet, Some(10.)).unwrap(), i == 6);
        }
        assert_eq!(player.pose.pos, target(15.).pos);
        assert!(player.waiting);
        player.motion.speed.tick(player.pose.pos);
        assert!(!player.moved_too_quickly(target(18.), Some(10.)));
    }

    #[test]
    fn speed_uses_velocity_abilities_current_and_last_good_positions() {
        let mut player = survivor();
        player.set_flight_motion([6., 8., 0.]);
        assert!(!player.moved_too_quickly(target(14.), Some(10.)));
        player.velocity = [0.; 3];
        player.motion.speed.tick(SPAWN);
        assert!(player.moved_too_quickly(target(14.), Some(10.)));
        player.motion.speed.tick(SPAWN);
        player.abilities.walk_speed = 0.2;
        assert!(!player.moved_too_quickly(target(20.), Some(10.)));
        player.motion.speed.tick(SPAWN);
        player.abilities.flying = true;
        player.abilities.fly_speed = 0.15;
        assert!(!player.moved_too_quickly(target(30.), Some(10.)));
        player.motion.speed.tick(SPAWN);
        assert!(player.moved_too_quickly(target(16.), Some(5.)));
        player.motion.speed.tick(SPAWN);
        player.motion.speed.last = Some(target(12.).pos);
        assert!(player.moved_too_quickly(target(0.), Some(1.)));
        player.motion.speed.tick(SPAWN);
        player.pose = target(12.);
        assert!(player.moved_too_quickly(target(0.), Some(1.)));
    }

    #[test]
    fn packet_allowance_tracks_elapsed_intervals_and_passive_packets() {
        let mut speed = Speed::default();
        let start = speed.clock;
        for count in 1..=5 {
            assert_eq!(speed.packet(true, start), count);
        }
        assert_eq!(speed.packet(true, start), 1);
        let later = start + Duration::from_millis(350);
        assert_eq!(speed.packet(true, later), 7);
        assert_eq!(speed.packet(false, later), 1);
        assert_eq!(speed.packet(true, later), 9);
        speed.tick(SPAWN);
        assert_eq!(speed.packet(true, later), 1);
    }

    #[test]
    fn ordinary_and_gliding_rules_and_dimension_exemption_are_independent() {
        let mut player = survivor();
        let mut rules = GameRules::default();
        rules.player_movement_check = false;
        let multiplier = player.speed_multiplier(rules, 10.);
        assert!(!player.moved_too_quickly(target(90.), multiplier));
        rules.player_movement_check = true;
        rules.elytra_movement_check = false;
        assert_eq!(player.speed_multiplier(rules, 10.), Some(10.));
        player.restore_glide([0., 0., 10.]);
        assert_eq!(player.speed_multiplier(rules, 10.), None);
        rules.elytra_movement_check = true;
        player.motion.speed.tick(SPAWN);
        assert!(!player.moved_too_quickly(target(20.), player.speed_multiplier(rules, 10.)));
        player.life.changing_dimension = true;
        assert_eq!(player.speed_multiplier(rules, 10.), None);
    }

    #[test]
    fn floating_gravity_thresholds_and_reset() {
        for (gravity, limit) in [(0.16, 80), (0.08, 80), (0.04, 160), (0.03, 214)] {
            let mut floating = Floating {
                active: true,
                ..Default::default()
            };
            assert!(!floating.advance(true, gravity, limit));
            assert!(floating.advance(true, gravity, 1));
            assert!(!floating.advance(false, gravity, 1));
            assert!(!floating.active);
            assert_eq!(floating.ticks, 0);
        }
        let mut floating = Floating {
            active: true,
            ..Default::default()
        };
        assert!(!floating.advance(true, 0.000001, i64::from(i32::MAX)));
    }

    #[test]
    fn floating_exemptions_and_teleport_reset() {
        let mut player = survivor();
        assert!(player.can_float(false));
        assert!(!player.can_float(true));
        player.flight_override = Some((GameMode::Survival, true));
        assert!(!player.can_float(false));
        player.abilities.mode = GameMode::Spectator;
        player.flight_override = Some((GameMode::Spectator, false));
        assert!(!player.can_float(false));
        player.abilities.mode = GameMode::Survival;
        player
            .life
            .effects
            .give(
                Kind::Levitation,
                crate::effects::Instance::visible(Kind::Levitation, 20, 0).current(),
            )
            .unwrap();
        assert!(!player.can_float(false));
        player.life.effects.clear();
        player.restore_glide([0.; 3]);
        assert!(!player.can_float(false));
        player.motion.floating.active = true;
        player.begin_teleport(SPAWN);
        assert!(!player.motion.floating.active);
    }

    #[test]
    fn floating_support_includes_non_solid_cells_below_and_beside_body() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let registry = crate::registry::terrain_registry(&["minecraft:water"]);
        let (world, executor) = World::open(dir.path(), TickRate::default())?;
        let (view, _) = world.watch(ChunkPos::new(2, 2))?;
        let body = CollisionBox::standing([40.35, 210.6, 40.5]);
        assert!(no_blocks_around(&view, &registry, body));
        world.edit(
            &view,
            [39, 209, 40],
            Some(BlockState::new("minecraft:water")),
        )?;
        assert!(!no_blocks_around(&view, &registry, body));
        assert!(no_blocks_around(
            &view,
            &registry,
            body.translated([0., 0.02, 0.])
        ));
        drop(view);
        executor.shutdown().unwrap();
        Ok(())
    }
}
