use super::{BorderError, Location, WorldBorder, WorldHandle, util::Vector};

#[derive(Clone, Copy, Debug)]
struct Resize {
    from: f64,
    to: f64,
    start_tick: u64,
    duration: u32,
}

/// World border state driven by the host's game tick.
#[derive(Clone, Debug)]
pub struct WorldBorderState {
    world: Option<WorldHandle>,
    center: [f64; 2],
    diameter: f64,
    resize: Option<Resize>,
    tick: u64,
    damage_buffer: f64,
    damage_amount: f64,
    warning_time: u32,
    warning_distance: i32,
}

impl WorldBorderState {
    pub const MAX_SIZE: f64 = 59_999_968.0;
    pub const MAX_CENTER: f64 = 29_999_984.0;

    pub fn new(world: Option<WorldHandle>) -> Self {
        Self {
            world,
            center: [0.0; 2],
            diameter: Self::MAX_SIZE,
            resize: None,
            tick: 0,
            damage_buffer: 5.0,
            damage_amount: 0.2,
            warning_time: 300,
            warning_distance: 5,
        }
    }

    pub fn advance_to(&mut self, tick: u64) {
        self.tick = self.tick.max(tick);
        if let Some(resize) = self.resize
            && self.tick - resize.start_tick >= u64::from(resize.duration)
        {
            self.diameter = resize.to;
            self.resize = None;
        }
    }
}

impl WorldBorder for WorldBorderState {
    fn world(&self) -> Option<&WorldHandle> {
        self.world.as_ref()
    }

    fn reset(&mut self) {
        *self = Self {
            tick: self.tick,
            ..Self::new(self.world.clone())
        };
    }

    fn size(&self) -> f64 {
        let Some(resize) = self.resize else {
            return self.diameter;
        };
        let fraction = (self.tick - resize.start_tick) as f64 / f64::from(resize.duration);
        resize.from + (resize.to - resize.from) * fraction
    }

    fn change_size(&mut self, size: f64, ticks: u32) -> Result<(), BorderError> {
        if ticks > i32::MAX as u32 {
            return Err(BorderError::Duration);
        }
        if !(1.0..=Self::MAX_SIZE).contains(&size) {
            return Err(BorderError::Size);
        }
        self.resize = if ticks == 0 {
            self.diameter = size;
            None
        } else {
            Some(Resize {
                from: self.size(),
                to: size,
                start_tick: self.tick,
                duration: ticks,
            })
        };
        Ok(())
    }

    fn center(&self) -> Location {
        Location::new(
            self.world.clone(),
            Vector::new(self.center[0], 0.0, self.center[1]),
            0.0,
            0.0,
        )
    }

    fn set_center(&mut self, x: f64, z: f64) -> Result<(), BorderError> {
        let limits = -Self::MAX_CENTER..=Self::MAX_CENTER;
        if !limits.contains(&x) || !limits.contains(&z) {
            return Err(BorderError::Center);
        }
        self.center = [x, z];
        Ok(())
    }

    fn damage_buffer(&self) -> f64 {
        self.damage_buffer
    }
    fn set_damage_buffer(&mut self, blocks: f64) {
        self.damage_buffer = blocks;
    }
    fn damage_amount(&self) -> f64 {
        self.damage_amount
    }
    fn set_damage_amount(&mut self, damage: f64) {
        self.damage_amount = damage;
    }
    fn warning_time_ticks(&self) -> u32 {
        self.warning_time
    }
    fn set_warning_time_ticks(&mut self, ticks: u32) {
        self.warning_time = ticks;
    }
    fn warning_distance(&self) -> i32 {
        self.warning_distance
    }
    fn set_warning_distance(&mut self, blocks: i32) {
        self.warning_distance = blocks;
    }
    fn max_size(&self) -> f64 {
        Self::MAX_SIZE
    }
    fn max_center_coordinate(&self) -> f64 {
        Self::MAX_CENTER
    }

    fn is_inside(&self, location: &Location) -> bool {
        if !location.position.is_finite()
            || self.world.as_ref().is_some_and(|world| {
                location
                    .world
                    .as_ref()
                    .is_none_or(|other| world.id != other.id)
            })
        {
            return false;
        }
        let [x, _, z] = location.block_coordinates().map(f64::from);
        let half = self.size() * 0.5;
        [x, z].into_iter().zip(self.center).all(|(point, center)| {
            point >= (center - half).max(-Self::MAX_CENTER)
                && point < (center + half).min(Self::MAX_CENTER)
        })
    }
}
