use super::super::super::{Vec3, math::rot_lerp};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MinecartStep {
    pub position: Vec3,
    pub movement: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub weight: f32,
}

impl MinecartStep {
    pub const ZERO: Self = Self {
        position: Vec3::ZERO,
        movement: Vec3::ZERO,
        yaw: 0.,
        pitch: 0.,
        weight: 0.,
    };
    pub const WIRE_SIZE: usize = 54;

    pub fn encode(self) -> [u8; Self::WIRE_SIZE] {
        let mut bytes = [0; Self::WIRE_SIZE];
        let values = [
            self.position.x,
            self.position.y,
            self.position.z,
            self.movement.x,
            self.movement.y,
            self.movement.z,
        ];
        for (chunk, value) in bytes[..48].as_chunks_mut::<8>().0.iter_mut().zip(values) {
            chunk.copy_from_slice(&value.to_be_bytes());
        }
        bytes[48] = ((self.yaw * 256. / 360.).floor() as i32) as u8;
        bytes[49] = ((self.pitch * 256. / 360.).floor() as i32) as u8;
        bytes[50..].copy_from_slice(&self.weight.to_be_bytes());
        bytes
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let bytes: &[u8; Self::WIRE_SIZE] = bytes.try_into().ok()?;
        let read = |offset: usize| -> Option<f64> {
            Some(f64::from_be_bytes(
                bytes[offset..offset + 8].try_into().ok()?,
            ))
        };
        Some(Self {
            position: Vec3::new(read(0)?, read(8)?, read(16)?),
            movement: Vec3::new(read(24)?, read(32)?, read(40)?),
            yaw: f32::from(bytes[48] as i8) * 360. / 256.,
            pitch: f32::from(bytes[49] as i8) * 360. / 256.,
            weight: f32::from_be_bytes(bytes[50..].try_into().ok()?),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StepPartialTicks {
    pub partial_ticks: f32,
    pub current: MinecartStep,
    pub previous: MinecartStep,
}

impl StepPartialTicks {
    pub fn sample(self) -> MinecartStep {
        let Self {
            partial_ticks,
            current,
            previous,
        } = self;
        MinecartStep {
            position: previous
                .position
                .lerp(current.position, f64::from(partial_ticks)),
            movement: previous
                .movement
                .lerp(current.movement, f64::from(partial_ticks)),
            yaw: rot_lerp(partial_ticks, previous.yaw, current.yaw),
            pitch: rot_lerp(partial_ticks, previous.pitch, current.pitch),
            weight: current.weight,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct MinecartInterpolation {
    pending: Vec<MinecartStep>,
    current: Vec<MinecartStep>,
    old: MinecartStep,
    total_weight: f64,
    delay: i32,
    cache: Option<(f32, i32, StepPartialTicks)>,
}

impl MinecartInterpolation {
    pub const TICKS: i32 = 3;

    pub fn enqueue(&mut self, steps: impl IntoIterator<Item = MinecartStep>) {
        self.pending.extend(steps.into_iter().filter(|step| {
            step.position.is_finite()
                && step.movement.is_finite()
                && step.yaw.is_finite()
                && step.pitch.is_finite()
                && step.weight.is_finite()
        }));
    }

    pub fn tick(&mut self, pose: MinecartStep) -> Option<MinecartStep> {
        self.delay = self.delay.saturating_sub(1);
        if self.delay <= 0 {
            self.old = pose;
            self.current.clear();
            std::mem::swap(&mut self.current, &mut self.pending);
            self.total_weight = self.current.iter().map(|step| f64::from(step.weight)).sum();
            self.delay = if self.total_weight == 0. {
                0
            } else {
                Self::TICKS
            };
            self.cache = None;
        }
        self.step_at(1.).map(StepPartialTicks::sample)
    }

    pub fn has_steps(&self) -> bool {
        !self.current.is_empty()
    }

    pub fn step_at(&mut self, partial_tick: f32) -> Option<StepPartialTicks> {
        if let Some((cached_tick, delay, step)) = self.cache
            && partial_tick == cached_tick
            && self.delay == delay
        {
            return Some(step);
        }
        let (last, _) = self.current.split_last()?;
        let alpha = (Self::TICKS as f32 - self.delay as f32 + partial_tick) / Self::TICKS as f32;
        let target = self.total_weight * f64::from(alpha);
        let mut accumulated = 0_f32;
        let mut fraction = 1.;
        let mut index = self.current.len() - 1;
        let mut current = *last;
        for (candidate, step) in self.current.iter().enumerate() {
            if step.weight > 0. {
                accumulated += step.weight;
                if f64::from(accumulated) >= target {
                    fraction = ((target - f64::from(accumulated - step.weight))
                        / f64::from(step.weight)) as f32;
                    index = candidate;
                    current = *step;
                    break;
                }
            }
        }
        let previous = index
            .checked_sub(1)
            .map_or(self.old, |index| self.current[index]);
        let step = StepPartialTicks {
            partial_ticks: fraction,
            current,
            previous,
        };
        self.cache = Some((partial_tick, self.delay, step));
        Some(step)
    }
}
