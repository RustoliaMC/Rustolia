use super::*;

impl Simulation {
    pub(super) fn guard_velocity(&self) -> bool {
        self.reload
            .get(self.prevent_excessive_velocity_move_out_of_region, |s| {
                s.prevent_excessive_velocity_move_out_of_region
            })
    }
}

pub(super) fn reset(
    enabled: bool,
    pose: &mut EntityPose,
    owns_area: impl FnOnce(ChunkPos, ChunkPos) -> bool,
) -> bool {
    if blocked(enabled, pose.pos, pose.motion, owns_area) {
        pose.motion = [0.; 3];
        true
    } else {
        false
    }
}

pub(super) fn blocked(
    enabled: bool,
    [x, _, z]: [f64; 3],
    [dx, dy, dz]: [f64; 3],
    owns_area: impl FnOnce(ChunkPos, ChunkPos) -> bool,
) -> bool {
    if !(enabled && dx * dx + dy * dy + dz * dz >= 900.) {
        return false;
    }
    let chunk = |n: f64| n.floor() as i32 >> 4;
    let min = ChunkPos::new(chunk(x.min(x + dx) - 16.), chunk(z.min(z + dz) - 16.));
    let max = ChunkPos::new(chunk(x.max(x + dx) + 16.), chunk(z.max(z + dz) + 16.));
    !owns_area(min, max)
}

#[test]
fn canvas_0108_move_guard_checks_threshold_and_padded_ownership() {
    let pos = [-0.5, 64., 0.];
    for (enabled, speed) in [(false, 30.), (true, 29.)] {
        let mut pose = EntityPose {
            pos,
            motion: [-speed, 0., 0.],
            ..Default::default()
        };
        let before = pose;
        assert!(!reset(enabled, &mut pose, |_, _| panic!(
            "checked ownership"
        )));
        assert_eq!(pose, before);
    }
    let mut pose = EntityPose {
        pos,
        motion: [-30., 0., 0.],
        ..Default::default()
    };
    assert!(!reset(true, &mut pose, |min, max| {
        assert_eq!(min, ChunkPos::new(-3, -1));
        assert_eq!(max, ChunkPos::new(0, 1));
        true
    }));
    assert!(reset(true, &mut pose, |_, max| max.z < 1));
    assert_eq!(pose.motion, [0.; 3]);
    assert_eq!(pose.pos, pos);
}
