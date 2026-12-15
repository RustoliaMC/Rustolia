//! AbstractNautilus shares the saddle and body slots with mounts, but
//! taming follows TamableAnimal and its navigation is entirely aquatic.
use super::{Kind, Mob};

#[derive(Clone, Debug, Default)]
pub(crate) struct Nautilus {
    pub variant: u8,
    pub dash: u8,
    pub charge: Option<Box<Charge>>,
    pub home: Option<([i32; 3], i32)>,
    pub anger: Option<([u8; 16], i64)>,
    pub cooldown: i32,
    pub hunt: i32,
    pub last_hurt: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct Charge {
    pub start: [f64; 3],
    pub velocity: [f64; 3],
}

impl Kind {
    pub fn nautilus(self) -> bool {
        matches!(self, Self::Nautilus | Self::ZombieNautilus)
    }
}

impl Mob {
    pub fn nautilus_food(&self, id: &str) -> bool {
        if !self.kind.nautilus() {
            return false;
        }
        if !self.horse.tamed && !self.baby() {
            matches!(
                id.strip_prefix("minecraft:").unwrap_or(id),
                "pufferfish" | "pufferfish_bucket"
            )
        } else {
            self.kind.is_food(id)
        }
    }

    pub fn start_nautilus_charge(&mut self, target: [f64; 3]) {
        let start = self.pose.pos;
        let delta: [f64; 3] = std::array::from_fn(|i| target[i] - start[i]);
        let length = delta.into_iter().map(|v| v * v).sum::<f64>().sqrt();
        let speed = if self.kind == Kind::Nautilus {
            f64::from(0.6f32)
        } else {
            0.5
        };
        let velocity = if length < 1.0e-4 {
            [0.; 3]
        } else {
            delta.map(|v| v / length * speed)
        };
        self.nautilus.charge = Some(Box::new(Charge { start, velocity }));
    }

    pub fn stop_nautilus_charge(&mut self) {
        if self.nautilus.charge.take().is_some() {
            self.nautilus.cooldown = 80;
        }
        self.brain.prey = None;
    }
}
