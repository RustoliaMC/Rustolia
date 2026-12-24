//! Destination state sent by ServerPlayer and PlayerList before the new
//! chunk loader takes over. The two default-spawn packets are intentional.
use super::*;
use crate::experience::{Experience, SET_EXPERIENCE};
use crate::properties::Difficulty;
use crate::weather::WeatherLevels;

struct Spawn(Arc<str>, Pose);

impl From<Pose> for Spawn {
    fn from(pose: Pose) -> Self {
        Self::from((BuiltinDimension::Overworld, pose))
    }
}

impl From<(BuiltinDimension, Pose)> for Spawn {
    fn from((dimension, pose): (BuiltinDimension, Pose)) -> Self {
        Self(Arc::from(dimension.id()), pose)
    }
}

fn default_spawn(spawn: impl Into<Spawn>) -> Vec<u8> {
    let Spawn(dimension, spawn) = spawn.into();
    crate::play::roster::feedback::compass_packet_for_key(
        &dimension,
        spawn.pos.map(|v| v.floor() as i32),
        spawn.rotation,
    )
}

fn packet(id: u32, payload: Vec<u8>) -> Packet {
    Packet { id, payload }
}

pub(super) fn difficulty((difficulty, locked): (Difficulty, bool)) -> [u8; 2] {
    [difficulty as u8, locked as u8]
}

fn pre_add(spawn: impl Into<Spawn>, settings: (Difficulty, bool), xp: Experience) -> [Packet; 3] {
    [
        packet(99, default_spawn(spawn)),
        packet(10, difficulty(settings).to_vec()),
        packet(SET_EXPERIENCE, xp.packet()),
    ]
}

fn tick_packet((rate, frozen): (TickRate, bool)) -> Packet {
    let mut data = rate.tps().to_be_bytes().to_vec();
    data.push(u8::from(frozen));
    packet(130, data)
}

fn level_packets(
    spawn: impl Into<Spawn>,
    border: Vec<u8>,
    clock: Vec<u8>,
    weather: WeatherLevels,
    ticking: (TickRate, bool),
) -> Vec<Packet> {
    let event = |id, value: f32| {
        let mut data = vec![id];
        data.extend(value.to_be_bytes());
        packet(39, data)
    };
    // PlayerList calls setPlayerWeather followed by updateWeather. While
    // raining, the latter compares the level with its own negation, so a
    // zero thunder level is omitted. Clear weather compares against -1.
    let raining = weather.is_raining();
    let WeatherLevels { rain, thunder } = weather;
    let mut packets = Vec::with_capacity(8);
    packets.extend([
        packet(44, border),
        packet(115, clock),
        packet(99, default_spawn(spawn)),
        event(if raining { 2 } else { 1 }, 0.),
        event(7, rain),
    ]);
    if !raining || thunder != 0. {
        packets.push(event(8, thunder));
    }
    packets.push(event(13, 0.)); // LEVEL_CHUNKS_LOAD_START
    packets.push(tick_packet(ticking));
    packets
}

impl Session<'_> {
    fn refresh_tick_state(&mut self) -> bool {
        self.last_tick_check = Instant::now();
        let updates = self.world.live.tick_updates();
        let Some(current) = self.world.live.ticking_state(self.view.center) else {
            return false;
        };
        let changed = self.ticking != current || self.tick_updates != updates;
        self.tick_updates = updates;
        self.ticking = current;
        changed
    }

    pub(super) fn sync_tick_state(&mut self) -> io::Result<()> {
        // Check once per network polling interval, even when the player
        // sends many packets or the destination region is paused.
        if self.last_tick_check.elapsed() >= NETWORK_POLL_INTERVAL && self.refresh_tick_state() {
            let state = tick_packet(self.ticking);
            self.conn.send(state.id, &state.payload)?;
        }
        Ok(())
    }

    pub(super) fn sync_spawn(&mut self) -> io::Result<()> {
        for update in self.slot.presentation.border_updates(
            &self.world.border,
            &mut self.border_revision,
            self.level_time.game_time(),
        ) {
            self.conn.send(update.id, &update.payload)?;
        }
        // A live spawn update only reaches peers in the source dimension.
        // Bed and command respawn points remain personal to their owner.
        for pose in self.world.poll_spawn(&mut self.spawn_revision) {
            self.slot.reset_compass();
            self.conn
                .send(99, &default_spawn(Spawn(Arc::from(self.world.dimension_key()), pose)))?;
        }
        Ok(())
    }

    pub(super) fn send_pre_add(&mut self, xp: Experience) -> io::Result<()> {
        let (key, pose) = self.world.initial_spawn_key(&mut self.spawn_revision);
        let spawn = Spawn(key, pose);
        self.slot.reset_compass();
        for packet in pre_add(spawn, self.difficulty, xp) {
            self.conn.send(packet.id, &packet.payload)?;
        }
        Ok(())
    }

    pub(super) fn send_level_info(&mut self) -> io::Result<()> {
        // The initial level and each respawn include the destination state
        // unconditionally, even if it matches the previous region.
        self.refresh_tick_state();
        self.send_level_info_with(self.ticking)
    }

    pub(super) fn send_level_info_with(&mut self, ticking: (TickRate, bool)) -> io::Result<()> {
        let view = self.slot.presentation.atmosphere(
            self.world.dimension(),
            self.level_time.game_time(),
            true,
        );
        self.cursor.select_clock(view.clock, view.resync);
        let (game_time, clock, weather) =
            self.level_time.level_sync(&mut self.cursor, self.slot.id);
        let weather = match self.world.dimension() {
            BuiltinDimension::Overworld => weather,
            BuiltinDimension::Nether | BuiltinDimension::End => Default::default(),
        };
        // PlayerList sends the actual destination border even while
        // world-wide border broadcasts are suppressed for this player.
        let (key, pose) = self.world.initial_spawn_key(&mut self.spawn_revision);
        let spawn = Spawn(key, pose);
        self.slot.reset_compass();
        for mut packet in level_packets(
            spawn,
            self.world
                .border
                .initial(&mut self.border_revision, game_time),
            clock,
            weather,
            ticking,
        ) {
            if packet.id == 39
                && let Some(downfall) = view.downfall
            {
                match packet.payload[0] {
                    1 | 2 if view.weather_changed => {
                        packet.payload[0] = if downfall { 2 } else { 1 }
                    }
                    1 | 2 | 7 => continue,
                    8 if !downfall => packet.payload[1..].fill(0),
                    _ => {}
                }
            }
            self.conn.send(packet.id, &packet.payload)?;
        }
        Ok(())
    }

    pub(super) fn send_distance(&self) -> u8 {
        self.sent_distance.unwrap_or_else(|| {
            self.slot
                .distances_for(self.world, self.delivery.auto_distance)[1]
        })
    }

    pub(super) fn sync_simulation(&mut self, initial: bool) -> io::Result<()> {
        let [view, send, distance] = self
            .slot
            .distances_for(self.world, self.delivery.auto_distance);
        let generate = self.slot.can_generate(self.world);
        if generate && self.view.center != self.view.anchor() {
            self.recenter(self.view.center)?;
        }
        self.view.sync_simulation(
            self.world,
            [view, send, distance],
            generate,
            &self.load_budget,
        )?;
        if initial || self.sent_distance != Some(send) {
            self.conn.send(97, &[send])?;
            self.sent_distance = Some(send);
            if !initial {
                self.transition_send_distance(send)?;
            }
        }
        if initial || self.sent_simulation_distance != distance {
            self.conn.send(113, &[distance])?;
            self.sent_simulation_distance = distance;
        }
        // A load-only change can leave both packet values unchanged.
        self.slot.publish_distances(view, send, distance);
        Ok(())
    }

    pub(super) fn send_view_settings(&mut self) -> io::Result<()> {
        self.sync_simulation(true)?;
        send_center(self.conn, self.view.anchor())
    }

    pub(super) fn transfer_tick_state(
        &mut self,
        destination: ChunkPos,
    ) -> io::Result<(TickRate, bool)> {
        // The connection keeps the old view until position confirmation.
        // A new region starts unfrozen at the current server rate.
        let ticking = self
            .world
            .live
            .ticking_state(destination)
            .unwrap_or((self.ticking.0, false));
        let state = tick_packet(ticking);
        // Both ServerPlayer.placeSingleSync and Entity.placeInAsync call
        // postChangeDimension before the optional refresh.
        self.conn.send(state.id, &state.payload)?;
        self.conn.send(state.id, &state.payload)?;
        Ok(ticking)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires pinned Canvas classes and Java 25"]
    fn respawn_state_matches_canvas_level_info_and_region_tick_packets() {
        let dir = tempfile::tempdir().unwrap();
        let trace = dir.path().join("respawn.bin");
        let result = std::process::Command::new(if cfg!(windows) {
            "gradlew.bat"
        } else {
            "./gradlew"
        })
        .args([
            "--quiet",
            "--no-configuration-cache",
            "--console=plain",
            "-I",
            "parity/client_load/respawn.gradle",
            ":canvas-server:rustoliaRespawnTrace",
        ])
        .arg(format!("-PrustoliaTrace={}", trace.display()))
        .output()
        .unwrap();
        assert!(
            result.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        let spawn = Pose {
            pos: [-32.5, -12., 736.5],
            rotation: [-71.75, 10.5],
            grounded: false,
        };
        let xp = Experience {
            progress: 0.25,
            total: 334,
            level: 7,
            ..Default::default()
        };
        let mut clock = 53_i64.to_be_bytes().to_vec();
        clock.push(0);
        let expected = std::fs::read(trace).unwrap();
        let mut input = expected.as_slice();
        let mut packets = Vec::from(pre_add(spawn, (Difficulty::Hard, true), xp));
        for (rain, thunder) in [(0., 0.), (1., 0.), (1., 1.)] {
            packets.extend(level_packets(
                spawn,
                crate::level::WorldBorder::default()
                    .at(0)
                    .initialize_body(29_999_984),
                clock.clone(),
                WeatherLevels { rain, thunder },
                (TickRate::default(), false),
            ));
        }
        assert_eq!(packets.len(), 26);
        for packet in packets {
            let len = u32::from_be_bytes(read(&mut input).unwrap()) as usize;
            let mut encoded = Vec::new();
            put_varint(&mut encoded, packet.id as usize);
            encoded.extend(packet.payload);
            assert_eq!(
                input.split_off(..len).unwrap(),
                encoded,
                "packet {}",
                packet.id
            );
        }
        assert!(input.is_empty());
    }
}
