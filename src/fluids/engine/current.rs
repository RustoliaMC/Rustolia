//! Loaded, non-riding entity interaction with water and lava.
use super::*;
use crate::registry::CollisionBox;

#[derive(Clone, Copy, Debug)]
pub struct FluidBody {
    pub bounds: CollisionBox,
    pub eye_y: f64,
}

#[derive(Clone, Copy, Default, Debug)]
struct Current {
    height: f64,
    flow: [f64; 3],
    count: u32,
    eyes: bool,
}

impl Current {
    fn add(&mut self, depth: f64, flow: [f64; 3]) {
        if !depth.is_finite() || !flow.into_iter().all(f64::is_finite) {
            return;
        }
        self.height = self.height.max(depth);
        let factor = if self.height < 0.4 { self.height } else { 1. };
        for (sum, v) in self.flow.iter_mut().zip(flow) {
            *sum += v * factor;
        }
        self.count = self.count.saturating_add(1);
    }

    fn push(&self, motion: &mut [f64; 3], player: bool, scale: f64) {
        let length_sq = |v: [f64; 3]| v.into_iter().map(|n| n * n).sum::<f64>();
        let flow_squared = length_sq(self.flow);
        if self.count == 0 || !flow_squared.is_finite() || flow_squared < f64::from(1.0e-5_f32) {
            return;
        }
        let mut impulse = if player {
            self.flow.map(|n| n * (1. / f64::from(self.count)))
        } else {
            normalize(self.flow)
        }
        .map(|n| n * scale);
        const MIN: f64 = 0.0045000000000000005;
        if motion[0].abs() < 0.003 && motion[2].abs() < 0.003 && length_sq(impulse).sqrt() < MIN {
            impulse = normalize(impulse).map(|n| n * MIN);
        }
        for (v, change) in motion.iter_mut().zip(impulse) {
            *v += change;
        }
    }
}

/// The running depth used to scale shallow currents depends on scan order.
#[derive(Clone, Copy, Default, Debug)]
pub struct FluidContact {
    water: Current,
    lava: Current,
}

impl FluidContact {
    fn current(&self, kind: FluidKind) -> &Current {
        if kind.water() {
            &self.water
        } else {
            &self.lava
        }
    }

    pub fn depth(&self, kind: FluidKind) -> f64 {
        self.current(kind).height
    }

    pub fn eyes_inside(&self, kind: FluidKind) -> bool {
        self.current(kind).eyes
    }

    pub fn present(&self) -> bool {
        self.water.count != 0 || self.lava.count != 0
    }

    pub fn push(&self, motion: [f64; 3], player: bool, fast_lava: bool) -> [f64; 3] {
        let mut motion = motion.map(crate::drops::motion::finite_or_zero);
        self.water.push(&mut motion, player, 0.014);
        self.lava.push(
            &mut motion,
            player,
            if fast_lava {
                0.007
            } else {
                0.0023333333333333335
            },
        );
        motion
    }
}

impl Fluids {
    /// The caller supplies a loaded block view. None indicates an unavailable
    /// chunk. A horizontal one-block border is required for current gradients.
    pub fn contact(
        &self,
        registry: &RegistrySnapshot,
        body: FluidBody,
        block: impl FnMut(i32, i32, i32) -> Option<u32>,
    ) -> io::Result<FluidContact> {
        let CollisionBox { min, max } = body.bounds;
        if !body.eye_y.is_finite() || (0..3).any(|i| !(0.002..=16.).contains(&(max[i] - min[i]))) {
            return Err(invalid("invalid fluid interaction bounds"));
        }
        // Neighbor probes need room for a block on all sides of the body.
        let indexable = f64::from(i32::MIN + 2)..=f64::from(i32::MAX - 2);
        if !min.into_iter().chain(max).all(|v| indexable.contains(&v)) {
            return Err(invalid("fluid interaction outside block coordinate range"));
        }
        let start = min.map(|v| (v + 0.001).floor() as i32);
        let end = max.map(|v| ((v - 0.001).ceil() - 1.) as i32);
        let settings = FluidSettings::default();
        let mut view = self.context(registry, &settings, start, block)?;
        // Probe a real cell even if the body straddles the lower build
        // limit. Synthetic void air says nothing about horizontal loading.
        let probe_y = self.dimension.map_or(start[1], |dimension| {
            let range = dimension.build_range();
            start[1].clamp(range.start, range.end - 1)
        });
        // Checking the four corners suffices for the supported item, orb
        // and player widths. Include interior chunks for wider test bodies.
        for x in (start[0] - 1) >> 4..=(end[0] + 1) >> 4 {
            for z in (start[2] - 1) >> 4..=(end[2] + 1) >> 4 {
                let probe = [
                    (x * 16).max(start[0] - 1),
                    probe_y,
                    (z * 16).max(start[2] - 1),
                ];
                if view.get(probe).is_none() {
                    view.finish()?;
                    return Ok(FluidContact::default());
                }
            }
        }
        let mut result = FluidContact::default();
        let center = |i: usize| ((min[i] + max[i]) * 0.5).floor() as i32;
        for x in start[0]..=end[0] {
            for y in start[1]..=end[1] {
                for z in start[2]..=end[2] {
                    let Some(cell) = view.get([x, y, z]) else {
                        continue;
                    };
                    let Some(fluid) = cell.state.fluid else {
                        continue;
                    };
                    let top = f64::from(y) + f64::from(view.height(cell, fluid));
                    if top < min[1] + 0.001 {
                        continue;
                    }
                    let current = if fluid.kind.water() {
                        &mut result.water
                    } else {
                        &mut result.lava
                    };
                    if x == center(0) && z == center(2) && body.eye_y >= f64::from(y) {
                        let covered = fluid.kind.source()
                            && view.adjacent(cell, UP).is_some_and(|above| {
                                registry
                                    .block_metadata(above.id)
                                    .is_some_and(|meta| meta.sturdy_faces & (1 << DOWN) != 0)
                            });
                        let camera_top = if covered { f64::from(y + 1) } else { top };
                        current.eyes |= body.eye_y <= camera_top;
                    }
                    current.add(top - min[1], view.flow(cell.pos, fluid));
                }
            }
        }
        view.finish()?;
        Ok(result)
    }
}
