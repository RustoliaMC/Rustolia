//! One observer's linear player movement baseline. Position and rotation
//! advance independently, and a fresh observer always gets an absolute pose.
use super::*;
use crate::auxiliary::EntityPose;
use crate::drops::wire;

pub(super) struct Movement {
    base: Pose,
    start: i64,
    frame: Option<i64>,
    last_absolute: i64,
}

pub(super) fn encode(n: f64) -> i64 {
    let value = n * 4096.;
    let lower = value.floor();
    lower as i64 + i64::from(value - lower >= 0.5)
}

pub(in crate::play::game) fn delta(base: [f64; 3], pos: [f64; 3]) -> Option<[i16; 3]> {
    let mut result = [0; 3];
    for axis in 0..3 {
        result[axis] = (encode(pos[axis]) - encode(base[axis])).try_into().ok()?;
    }
    Some(result)
}

pub(in crate::play::game) fn relative(
    id: i32,
    grounded: bool,
    axes: Option<[i16; 3]>,
    rotation: Option<[u8; 2]>,
) -> (u32, Vec<u8>) {
    let mut data = wire::header(id);
    data.push(u8::from(grounded)); // zero interpolation steps
    if let Some(axes) = axes {
        for part in axes {
            data.extend(part.to_be_bytes());
        }
    }
    if let Some(angles) = rotation {
        data.extend(angles);
    }
    let kind = match (axes, rotation) {
        (Some(_), None) => 54,
        (Some(_), Some(_)) => 55,
        (None, Some(_)) => 57,
        _ => unreachable!("a relative update requires position or rotation"),
    };
    (kind, data)
}

pub(in crate::play::game) fn position_changed(a: [f64; 3], b: [f64; 3]) -> bool {
    a.into_iter()
        .zip(b)
        .map(|(a, b)| (a - b) * (a - b))
        .sum::<f64>()
        >= 7.62939453125e-6
}

pub(super) fn angles(pose: Pose) -> [u8; 2] {
    pose.rotation
        .map(|v| (v * 256. / 360.).floor() as i32 as u8)
}

impl Movement {
    pub(super) fn new(base: Pose, start: i64) -> Self {
        Self {
            base,
            start,
            frame: None,
            last_absolute: 0,
        }
    }

    /// Players use a two-tick update interval. Coalesce skipped samples if
    /// the observer's connection did not poll on the scheduled tick.
    pub(super) fn sync(
        &mut self,
        id: i32,
        pose: Pose,
        tick: i64,
        send: impl FnMut(u32, &[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        self.update(id, pose, tick, false, send)
    }

    // ServerEntity.sendChanges checks velocity first, then position and
    // head rotation, then handles syncVelocity independently of filtering.
    pub(super) fn knockback(
        &mut self,
        id: i32,
        pose: Pose,
        tick: i64,
        update: roster::Knockback,
        packet: &[u8],
        mut send: impl FnMut(u32, &[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        if update.send_delta {
            send(wire::SET_ENTITY_MOTION, packet)?;
        }
        self.update(id, pose, tick, true, &mut send)?;
        if update.sync_velocity {
            send(wire::SET_ENTITY_MOTION, packet)?;
        }
        Ok(())
    }

    fn update(
        &mut self,
        id: i32,
        pose: Pose,
        tick: i64,
        immediate: bool,
        mut send: impl FnMut(u32, &[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        let frame = tick.wrapping_sub(self.start) / 2;
        if self
            .frame
            .is_some_and(|prev| frame < prev || (!immediate && frame == prev))
        {
            return Ok(());
        }
        let refresh = self.frame.is_none_or(|prev| prev / 30 != frame / 30);
        let force = self.frame.is_none()
            || pose.grounded != self.base.grounded
            || frame - self.last_absolute > 400;
        let position = refresh || position_changed(pose.pos, self.base.pos);
        let before = angles(self.base);
        let after = angles(pose);
        let rotated = before != after;
        let encoded = position.then(|| delta(self.base.pos, pose.pos)).flatten();
        let absolute = force || (position && encoded.is_none());
        if absolute {
            let entity = EntityPose {
                pos: pose.pos,
                rotation: pose.rotation,
                grounded: pose.grounded,
                ..Default::default()
            };
            send(35, &wire::position(id, entity))?;
            if force {
                self.last_absolute = frame;
            }
        } else if position || rotated {
            let (kind, data) = relative(id, pose.grounded, encoded, rotated.then_some(after));
            send(kind, &data)?;
        }
        if after[0] != before[0] {
            let mut head = wire::header(id);
            head.push(after[0]);
            send(85, &head)?;
        }
        if absolute || position {
            self.base.pos = pose.pos;
        }
        if absolute || rotated {
            self.base.rotation = pose.rotation;
        }
        self.base.grounded = pose.grounded;
        self.frame = Some(frame);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deltas_use_rounded_endpoints_and_the_full_signed_range() {
        let half = 0.5 / 4096.;
        assert_eq!(encode(-half), 0);
        assert_eq!(encode(half), 1);
        assert_eq!(encode(half.next_down()), 0);
        assert_eq!(encode((-half).next_down()), -1);
        assert_eq!(
            delta([0.; 3], [-8., 32767. / 4096., -half]),
            Some([i16::MIN, i16::MAX, 0])
        );
        assert_eq!(delta([0.; 3], [0., 0., 8.]), None);
        assert_eq!(delta([0.; 3], [0., -8.0002, 0.]), None);
    }

    #[test]
    fn knockback_flushes_an_odd_tick_before_final_motion_without_replaying_it() {
        let mut pose = Pose::default();
        let mut movement = Movement::new(pose, 20);
        let mut packets = Vec::new();
        let mut send = |kind, data: &[u8]| {
            packets.push((kind, data.to_vec()));
            Ok(())
        };
        movement.sync(42, pose, 20, &mut send).unwrap();
        pose.pos[0] += 0.5;
        pose.rotation[0] = 90.;
        movement.sync(42, pose, 21, &mut send).unwrap();
        let impulse = wire::motion(42, [0.4, 0.4, 0.]);
        for send_delta in [true, false] {
            movement
                .knockback(
                    42,
                    pose,
                    21,
                    roster::Knockback {
                        send_delta,
                        sync_velocity: true,
                    },
                    &impulse,
                    &mut send,
                )
                .unwrap();
        }
        movement.sync(42, pose, 22, &mut send).unwrap();
        pose.pos[0] += 0.25;
        movement.sync(42, pose, 24, &mut send).unwrap();
        assert_eq!(
            packets.iter().map(|p| p.0).collect::<Vec<_>>(),
            [35, 103, 55, 85, 103, 103, 54]
        );
        assert_eq!(
            packets[2],
            relative(42, false, Some([2048, 0, 0]), Some([64, 0]))
        );
        assert_eq!(packets[6], relative(42, false, Some([1024, 0, 0]), None));
    }

    #[test]
    fn swept_knockback_during_cooldown_flushes_movement_with_only_the_optional_delta() {
        for send_delta in [true, false] {
            let mut pose = Pose::default();
            let mut movement = Movement::new(pose, 20);
            movement.sync(42, pose, 20, |_, _| Ok(())).unwrap();
            pose.pos[2] += 0.25;
            let mut packets = Vec::new();
            movement
                .knockback(
                    42,
                    pose,
                    21,
                    roster::Knockback {
                        send_delta,
                        sync_velocity: false,
                    },
                    &wire::motion(42, [0., 0.4, 0.4]),
                    |kind, _| {
                        packets.push(kind);
                        Ok(())
                    },
                )
                .unwrap();
            if send_delta {
                assert_eq!(packets, [wire::SET_ENTITY_MOTION, 54]);
            } else {
                assert_eq!(packets, [54]);
            }
        }
    }

    #[test]
    fn retained_pose_accumulates_small_moves_and_refreshes_after_skipped_ticks() {
        let mut pose = Pose::default();
        let mut movement = Movement::new(pose, 17);
        let mut result = Vec::new();
        let mut sample = |pose, tick| {
            movement
                .sync(42, pose, tick, |id, _| {
                    result.push(id);
                    Ok(())
                })
                .unwrap()
        };
        sample(pose, 17);
        pose.pos[0] += 0.002;
        sample(pose, 19);
        pose.pos[0] += 0.002;
        sample(pose, 20);
        sample(pose, 21);
        sample(pose, 78);
        sample(pose, 819);
        assert_eq!(result, [35, 54, 54, 35]);
    }

    #[test]
    #[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
    fn canvas_tracked_player_movement_matches_every_tick_and_packet() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("tracking.bin");
        let status = std::process::Command::new("./gradlew")
            .args([
                "--quiet",
                "--no-configuration-cache",
                "-I",
                "parity/tracking/trace.gradle",
                ":canvas-server:rustoliaTrackingTrace",
            ])
            .arg(format!("-PrustoliaTrace={}", file.display()))
            .status()
            .unwrap();
        assert!(status.success());
        let trace = std::fs::read(file).unwrap();
        let mut input = trace.as_slice();
        let mut tracker = None;
        let mut counts = std::collections::BTreeMap::new();
        for tick in 0..1400 {
            let pose = Pose {
                pos: std::array::from_fn(|_| f64::from_be_bytes(read(&mut input).unwrap())),
                rotation: std::array::from_fn(|_| f32::from_be_bytes(read(&mut input).unwrap())),
                grounded: read::<1>(&mut input).unwrap()[0] != 0,
            };
            let mut actual = Vec::new();
            tracker
                .get_or_insert_with(|| Movement::new(pose, tick))
                .sync(3817, pose, tick, |kind, data| {
                    let mut packet = vec![u8::try_from(kind).unwrap()];
                    packet.extend(data);
                    actual.push(packet);
                    Ok(())
                })
                .unwrap();
            let n = u32::from_be_bytes(read(&mut input).unwrap()) as usize;
            assert_eq!(actual.len(), n, "tick {tick}, {pose:?}");
            for packet in actual {
                let size = u32::from_be_bytes(read(&mut input).unwrap()) as usize;
                let expected = input.split_off(..size).unwrap();
                assert_eq!(packet, expected, "tick {tick}, {pose:?}");
                *counts.entry(packet[0]).or_insert(0usize) += 1;
            }
        }
        assert!(input.is_empty());
        assert_eq!(
            counts.keys().copied().collect::<Vec<_>>(),
            [35, 54, 55, 57, 85]
        );
    }
}
