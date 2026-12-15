//! Linear item and experience orb tracking. The simulation owns motion.
//! Each connection retains only the baseline that its observer has seen.
use super::movement::{delta, encode, position_changed, relative};
use crate::drops::wire::{self, GroundPose, MotionHints};
use std::io;

pub(in crate::play::game) struct GroundMovement {
    position: [f64; 3],
    rotation: [u8; 2],
    velocity: [f64; 3],
    grounded: bool,
    ticks: i32,
    hints: MotionHints,
    clock: u64,
    delay: u64,
    pairing: bool,
    item: bool,
    filter: bool,
}

fn precise(hints: MotionHints, pos: [f64; 3], axes: [i16; 3]) -> bool {
    let loss = |axis: usize| encode(pos[axis]) as f64 / 4096. != pos[axis];
    (hints.vertical && ((axes[0] != 0 && loss(0)) || (axes[2] != 0 && loss(2))))
        || (hints.horizontal && ((axes[0] != 0 && loss(2)) || (axes[2] != 0 && loss(0))))
}

impl GroundMovement {
    pub(in crate::play::game) fn new(first: GroundPose, item: bool, filter: bool) -> Self {
        Self {
            position: first.pose.pos,
            rotation: wire::angles(first.pose),
            velocity: first.pose.motion,
            grounded: first.pose.grounded,
            ticks: first.ticks,
            hints: first.hints,
            clock: 0,
            delay: 0,
            pairing: true,
            item,
            filter,
        }
    }

    pub(in crate::play::game) fn sync(
        &mut self,
        id: i32,
        sample: GroundPose,
        dirty: bool,
        mut send: impl FnMut(u32, &[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        let pose = sample.pose;
        let previous = self.clock;
        self.clock += u64::from(sample.ticks.wrapping_sub(self.ticks) as u32);
        if sample.hints.bounces != self.hints.bounces {
            self.clock = (self.clock / 20 + 1) * 20;
        }
        let requested = sample.hints.syncs != self.hints.syncs;
        self.ticks = sample.ticks;
        self.hints = sample.hints;
        let periods = self.clock / 20 - previous / 20;
        if !self.pairing && !dirty && !requested && periods == 0 {
            return Ok(());
        }
        self.delay += periods.max(1);
        let force = self.pairing || self.delay > 400 || self.grounded != pose.grounded;
        let position = self.pairing
            || self.clock / 60 != previous / 60
            || position_changed(self.position, pose.pos);
        let diff = self
            .velocity
            .into_iter()
            .zip(pose.motion)
            .map(|(a, b)| (a - b) * (a - b))
            .sum::<f64>();
        if diff > 1.0e-7 || (diff > 0. && pose.motion == [0.; 3]) {
            self.velocity = pose.motion;
            // The Canvas filter advances the velocity baseline even if it
            // suppresses this update. A forced packet alone is insufficient.
            if !self.filter || (self.item && position) {
                send(wire::SET_ENTITY_MOTION, &wire::motion(id, pose.motion))?;
            }
        }
        let angles = wire::angles(pose);
        let rotation = (self.rotation != angles).then_some(angles);
        if force || position {
            if !force
                && let Some(axes) = delta(self.position, pose.pos)
                && !(self.item && precise(sample.hints, pose.pos, axes))
            {
                let (kind, body) = relative(id, pose.grounded, Some(axes), rotation);
                send(kind, &body)?;
            } else {
                send(wire::ENTITY_POSITION_SYNC, &wire::position(id, pose))?;
            }
            self.position = pose.pos;
        } else if rotation.is_some() {
            let (kind, body) = relative(id, pose.grounded, None, rotation);
            send(kind, &body)?;
        }
        self.rotation = angles;
        if force {
            self.delay = 0;
            self.grounded = pose.grounded;
        }
        self.pairing = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auxiliary::EntityPose;

    #[test]
    fn skipped_ticks_keep_sync_and_periodic_refresh_without_replaying_old_motion() {
        let mut sample = GroundPose {
            pose: EntityPose::default(),
            ticks: i32::MAX - 1,
            hints: MotionHints::default(),
        };
        let mut tracker = GroundMovement::new(sample, true, true);
        let mut packets = Vec::new();
        let mut apply = |s| {
            tracker
                .sync(1, s, false, |kind, _| {
                    packets.push(kind);
                    Ok(())
                })
                .unwrap()
        };
        apply(sample);
        sample.ticks = i32::MIN;
        sample.pose.motion = [0.05, 0., 0.];
        sample.hints.syncs += 1;
        apply(sample);
        sample.ticks += 3;
        sample.pose.pos[0] = 0.5;
        sample.hints.syncs += 1;
        apply(sample);
        apply(sample);
        sample.ticks += 62;
        apply(sample);
        assert_eq!(packets, [35, 54, 54]);
    }

    #[test]
    #[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
    fn canvas_item_and_orb_tracking_match_with_velocity_filter_on_and_off() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("ground.bin");
        let status = std::process::Command::new("./gradlew")
            .args([
                "--quiet",
                "--no-configuration-cache",
                "-I",
                "parity/tracking/trace.gradle",
                ":canvas-server:rustoliaTrackingTrace",
                "-PrustoliaGround",
            ])
            .arg(format!("-PrustoliaTrace={}", path.display()))
            .status()
            .unwrap();
        assert!(status.success());
        let trace = std::fs::read(path).unwrap();
        let mut input = trace.as_slice();
        fn read<const N: usize>(input: &mut &[u8]) -> [u8; N] {
            input.split_off(..N).unwrap().try_into().unwrap()
        }
        let mut total = 0;
        for item in [true, false] {
            for filter in [false, true] {
                let mut hints = MotionHints::default();
                let mut movement = None;
                for ticks in 0..640 {
                    let mut vec3 = || std::array::from_fn(|_| f64::from_be_bytes(read(&mut input)));
                    let pose = EntityPose {
                        pos: vec3(),
                        motion: vec3(),
                        rotation: [0.; 2],
                        grounded: read::<1>(&mut input)[0] != 0,
                    };
                    let [sync, bounce, vertical, horizontal, dirty] = read(&mut input);
                    hints.syncs += u32::from(sync);
                    hints.bounces += u32::from(bounce);
                    hints.vertical = vertical != 0;
                    hints.horizontal = horizontal != 0;
                    let sample = GroundPose { pose, ticks, hints };
                    let mut packets = Vec::new();
                    movement
                        .get_or_insert_with(|| GroundMovement::new(sample, item, filter))
                        .sync(16492, sample, dirty != 0, |kind, data| {
                            let mut packet = vec![u8::try_from(kind).unwrap()];
                            packet.extend_from_slice(data);
                            packets.push(packet);
                            Ok(())
                        })
                        .unwrap();
                    let n = u32::from_be_bytes(read(&mut input)) as usize;
                    assert_eq!(
                        packets.len(),
                        n,
                        "tick {ticks} item {item} filtered {filter}"
                    );
                    for packet in packets {
                        let size = u32::from_be_bytes(read(&mut input)) as usize;
                        let expected = input.split_off(..size).unwrap();
                        assert_eq!(
                            packet, expected,
                            "tick {ticks} item {item} filtered {filter}"
                        );
                    }
                    total += n;
                }
            }
        }
        assert_eq!(total, 576);
        assert!(input.is_empty());
    }
}
