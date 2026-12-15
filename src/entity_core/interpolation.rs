use std::collections::VecDeque;

use super::{
    PositionPathWireError, Vec3,
    wire::{get_var_int, put_var_int, read_vec, write_vec},
};

const MOVEMENT_EPSILON_SQUARED: f64 = 1.0e-5_f32 as f64;

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct PositionAndRotation {
    pub position: Vec3,
    pub y_rot: f32,
    pub x_rot: f32,
}

impl PositionAndRotation {
    pub const fn new(position: Vec3, y_rot: f32, x_rot: f32) -> Self {
        Self {
            position,
            y_rot,
            x_rot,
        }
    }
}

fn same_position(a: Vec3, b: Vec3) -> bool {
    let same = |a: f64, b: f64| a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan());
    same(a.x, b.x) && same(a.y, b.y) && same(a.z, b.z)
}

fn wrap_degrees(angle: f64) -> f64 {
    let wrapped = angle % 360.0;
    if wrapped >= 180.0 {
        wrapped - 360.0
    } else if wrapped < -180.0 {
        wrapped + 360.0
    } else {
        wrapped
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PositionStep {
    pub position: Vec3,
    pub tick_offset: i32,
}

impl PositionStep {
    pub fn add_delta(self, delta: Vec3) -> Self {
        Self {
            position: self.position + delta,
            ..self
        }
    }
}

named_enum! { pub enum PositionPathType { Linear = 0 => "linear", Stepped = 1 => "stepped" } }

#[derive(Debug, Clone, PartialEq)]
pub struct SteppedPath {
    steps: Vec<PositionStep>,
    end: Vec3,
}

impl SteppedPath {
    pub fn steps(&self) -> &[PositionStep] {
        &self.steps
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum PositionPath {
    Linear(Vec3),
    Stepped(SteppedPath),
}

impl PositionPath {
    pub fn stepped(steps: Vec<PositionStep>) -> Option<Self> {
        let end = steps.last()?.position;
        Some(Self::Stepped(SteppedPath { steps, end }))
    }

    pub fn end_position(&self) -> Vec3 {
        match self {
            Self::Linear(end) => *end,
            Self::Stepped(path) => path.end,
        }
    }

    pub fn encode(&self, output: &mut Vec<u8>) -> Result<(), PositionPathWireError> {
        match self {
            Self::Linear(position) => {
                put_var_int(i32::from(PositionPathType::Linear.id()), output);
                write_vec(*position, output);
            }
            Self::Stepped(path) => {
                let count = i32::try_from(path.steps.len())
                    .map_err(|_| PositionPathWireError::InvalidStepCount)?;
                put_var_int(i32::from(PositionPathType::Stepped.id()), output);
                put_var_int(count, output);
                for step in &path.steps {
                    write_vec(step.position, output);
                    put_var_int(step.tick_offset, output);
                }
            }
        }
        Ok(())
    }

    pub fn decode(input: &mut &[u8]) -> Result<Self, PositionPathWireError> {
        let id = get_var_int(input)?;
        if PositionPathType::by_id(id) != Some(PositionPathType::Stepped) {
            return Ok(Self::Linear(read_vec(input)?));
        }
        let count = usize::try_from(get_var_int(input)?)
            .map_err(|_| PositionPathWireError::InvalidStepCount)?;
        if count == 0 {
            return Err(PositionPathWireError::InvalidStepCount);
        }
        if count > input.len() / 25 {
            return Err(PositionPathWireError::Truncated);
        }
        let mut steps = Vec::new();
        steps
            .try_reserve_exact(count)
            .map_err(|_| PositionPathWireError::AllocationFailed)?;
        for _ in 0..count {
            steps.push(PositionStep {
                position: read_vec(input)?,
                tick_offset: get_var_int(input)?,
            });
        }
        Self::stepped(steps).ok_or(PositionPathWireError::InvalidStepCount)
    }

    pub fn path_type(&self) -> PositionPathType {
        match self {
            Self::Linear(_) => PositionPathType::Linear,
            Self::Stepped(_) => PositionPathType::Stepped,
        }
    }
}

pub trait InterpolationEntity {
    fn position_and_rotation(&self) -> PositionAndRotation;
    fn set_position_and_rotation(&mut self, value: PositionAndRotation);
    fn snap_to(&mut self, value: PositionAndRotation) {
        self.set_position_and_rotation(value);
    }
    fn no_collision_at(&self, _position: Vec3) -> bool {
        true
    }
    fn on_interpolation_start(&mut self, _target: PositionAndRotation) {}
    fn relative_tick_speed(&self) -> f32 {
        1.0
    }
}

pub trait InterpolationTracker {
    fn update_tracking(&mut self, tracking_pos: Vec3, sync_position: &mut bool);
    fn position_path(&mut self, position: Vec3) -> PositionPath;
    fn clear(&mut self);
}

#[derive(Debug, Default)]
pub struct NoOpInterpolationTracker;

impl InterpolationTracker for NoOpInterpolationTracker {
    fn update_tracking(&mut self, _: Vec3, _: &mut bool) {}
    fn position_path(&mut self, position: Vec3) -> PositionPath {
        PositionPath::Linear(position)
    }
    fn clear(&mut self) {}
}

pub trait InterpolationHandler {
    fn target(&self) -> Option<PositionAndRotation>;
    fn interpolate_to(
        &mut self,
        entity: &mut dyn InterpolationEntity,
        position: Option<PositionPath>,
        rotation: Option<(f32, f32)>,
    ) -> bool;
    fn interpolate(&mut self, entity: &mut dyn InterpolationEntity);
    fn apply_predicted_movement(&mut self, entity: &dyn InterpolationEntity, delta: Vec3);
    fn cancel(&mut self);
    fn has_active_interpolation(&self) -> bool {
        self.target().is_some()
    }
    fn interpolation_tracker(&mut self) -> &mut dyn InterpolationTracker;
}

#[derive(Debug, Default)]
pub struct NoOpInterpolationHandler(NoOpInterpolationTracker);

impl InterpolationHandler for NoOpInterpolationHandler {
    fn target(&self) -> Option<PositionAndRotation> {
        None
    }
    fn interpolate_to(
        &mut self,
        _: &mut dyn InterpolationEntity,
        _: Option<PositionPath>,
        _: Option<(f32, f32)>,
    ) -> bool {
        false
    }
    fn interpolate(&mut self, _: &mut dyn InterpolationEntity) {}
    fn apply_predicted_movement(&mut self, _: &dyn InterpolationEntity, _: Vec3) {}
    fn cancel(&mut self) {}
    fn interpolation_tracker(&mut self) -> &mut dyn InterpolationTracker {
        &mut self.0
    }
}

trait InterpolationData {
    fn active(&self) -> bool;
    fn start(
        &mut self,
        previous_target: PositionAndRotation,
        current: PositionAndRotation,
        path: PositionPath,
        target: PositionAndRotation,
        steps: i32,
    );
    fn next(
        &mut self,
        current: PositionAndRotation,
        target: PositionAndRotation,
        steps: i32,
        tick_speed: f32,
    ) -> PositionAndRotation;
    fn adjust(&mut self, _delta: Vec3, _y_rot: f32, _x_rot: f32) {}
    fn cancel(&mut self);
}

#[derive(Debug)]
pub struct AbstractInterpolationHandler<D> {
    steps: i32,
    end: PositionAndRotation,
    last: PositionAndRotation,
    data: D,
    tracker: NoOpInterpolationTracker,
}

impl<D: Default> AbstractInterpolationHandler<D> {
    fn new(steps: i32) -> Self {
        Self {
            steps: steps.max(0),
            end: PositionAndRotation::default(),
            last: PositionAndRotation::default(),
            data: D::default(),
            tracker: NoOpInterpolationTracker,
        }
    }
}

impl<D: InterpolationData> InterpolationHandler for AbstractInterpolationHandler<D> {
    fn target(&self) -> Option<PositionAndRotation> {
        self.data.active().then_some(self.end)
    }

    fn interpolate_to(
        &mut self,
        entity: &mut dyn InterpolationEntity,
        position: Option<PositionPath>,
        rotation: Option<(f32, f32)>,
    ) -> bool {
        let current = entity.position_and_rotation();
        let active = self.target();
        let existing = active.unwrap_or(current);
        let path = position.unwrap_or(PositionPath::Linear(existing.position));
        let (y_rot, x_rot) = rotation.unwrap_or((existing.y_rot, existing.x_rot));
        let target = PositionAndRotation::new(path.end_position(), y_rot, x_rot);
        if self.steps == 0 {
            entity.snap_to(target);
            self.cancel();
        } else if !active.is_some_and(|old| {
            same_position(old.position, target.position)
                && old.y_rot == target.y_rot
                && old.x_rot == target.x_rot
        }) {
            self.data.start(self.end, current, path, target, self.steps);
            self.end = target;
            self.last = current;
            entity.on_interpolation_start(target);
        }
        true
    }

    fn interpolate(&mut self, entity: &mut dyn InterpolationEntity) {
        if !self.data.active() {
            self.cancel();
            return;
        }
        let current = entity.position_and_rotation();
        let delta = current.position - self.last.position;
        if delta.length_squared() > MOVEMENT_EPSILON_SQUARED {
            self.apply_predicted_movement(entity, delta);
        }
        let y_rot = current.y_rot - self.last.y_rot;
        let x_rot = current.x_rot - self.last.x_rot;
        self.end.y_rot += y_rot;
        self.end.x_rot += x_rot;
        self.data.adjust(Vec3::ZERO, y_rot, x_rot);
        let next = self
            .data
            .next(current, self.end, self.steps, entity.relative_tick_speed());
        entity.set_position_and_rotation(next);
        self.last = entity.position_and_rotation();
    }

    fn apply_predicted_movement(&mut self, entity: &dyn InterpolationEntity, delta: Vec3) {
        let adjusted = self.end.position + delta;
        if entity.no_collision_at(adjusted) {
            self.end.position = adjusted;
            self.data.adjust(delta, 0.0, 0.0);
        }
        self.last.position = self.last.position + delta;
    }

    fn cancel(&mut self) {
        self.data.cancel();
    }

    fn interpolation_tracker(&mut self) -> &mut dyn InterpolationTracker {
        &mut self.tracker
    }
}

#[derive(Debug, Default)]
pub struct LinearInterpolationData {
    remaining: i32,
}

pub type LinearInterpolationHandler = AbstractInterpolationHandler<LinearInterpolationData>;

impl LinearInterpolationHandler {
    pub const DEFAULT_INTERPOLATION_STEPS: i32 = 3;

    pub fn with_steps(steps: i32) -> Self {
        Self::new(steps)
    }

    pub fn create(client_side: bool, steps: i32) -> Box<dyn InterpolationHandler> {
        if client_side {
            Box::new(Self::with_steps(steps))
        } else {
            Box::<NoOpInterpolationHandler>::default()
        }
    }

    pub fn set_interpolation_length(&mut self, steps: i32) {
        self.steps = steps.max(0);
    }
}

impl Default for LinearInterpolationHandler {
    fn default() -> Self {
        Self::with_steps(Self::DEFAULT_INTERPOLATION_STEPS)
    }
}

impl InterpolationData for LinearInterpolationData {
    fn active(&self) -> bool {
        self.remaining > 0
    }
    fn start(
        &mut self,
        _: PositionAndRotation,
        _: PositionAndRotation,
        _: PositionPath,
        _: PositionAndRotation,
        steps: i32,
    ) {
        self.remaining = steps;
    }
    fn next(
        &mut self,
        current: PositionAndRotation,
        target: PositionAndRotation,
        _: i32,
        _: f32,
    ) -> PositionAndRotation {
        let alpha = 1.0 / f64::from(self.remaining);
        self.remaining -= 1;
        let y = f64::from(current.y_rot);
        let x = f64::from(current.x_rot);
        PositionAndRotation::new(
            current.position.lerp(target.position, alpha),
            (y + alpha * wrap_degrees(f64::from(target.y_rot) - y)) as f32,
            (x + alpha * (f64::from(target.x_rot) - x)) as f32,
        )
    }
    fn cancel(&mut self) {
        self.remaining = 0;
    }
}

#[derive(Debug)]
pub struct SteppedInterpolationData {
    queue: VecDeque<(PositionAndRotation, i32)>,
    previous: PositionAndRotation,
    current_ticks: f32,
    remaining_ticks: f32,
    speed: f32,
}

impl Default for SteppedInterpolationData {
    fn default() -> Self {
        Self {
            queue: VecDeque::new(),
            previous: PositionAndRotation::default(),
            current_ticks: 0.0,
            remaining_ticks: 0.0,
            speed: 1.0,
        }
    }
}

pub type SteppedInterpolationHandler = AbstractInterpolationHandler<SteppedInterpolationData>;

impl SteppedInterpolationHandler {
    pub fn with_update_interval(steps: i32) -> Self {
        Self::new(steps)
    }
    pub fn create(client_side: bool, update_interval: i32) -> Box<dyn InterpolationHandler> {
        if client_side {
            Box::new(Self::with_update_interval(update_interval))
        } else {
            Box::<SteppedInterpolationTracker>::default()
        }
    }
}

fn blend_steps(
    from: PositionAndRotation,
    to: PositionAndRotation,
    alpha: f32,
) -> PositionAndRotation {
    PositionAndRotation::new(
        from.position.lerp(to.position, f64::from(alpha)),
        from.y_rot + alpha * wrap_degrees(f64::from(to.y_rot - from.y_rot)) as f32,
        from.x_rot + alpha * (to.x_rot - from.x_rot),
    )
}

impl SteppedInterpolationData {
    fn push(&mut self, target: PositionAndRotation, ticks: i32) {
        let ticks = ticks.max(0);
        self.queue.push_back((target, ticks));
        self.remaining_ticks += ticks as f32;
    }

    fn sample(&mut self, target: PositionAndRotation) -> PositionAndRotation {
        while let Some(&(next, offset)) = self.queue.front() {
            if offset > 0 && self.current_ticks < offset as f32 {
                return blend_steps(self.previous, next, self.current_ticks / offset as f32);
            }
            self.current_ticks -= offset as f32;
            self.previous = next;
            self.queue.pop_front();
        }
        target
    }
}

impl InterpolationData for SteppedInterpolationData {
    fn active(&self) -> bool {
        !self.queue.is_empty()
    }

    fn start(
        &mut self,
        previous_target: PositionAndRotation,
        current: PositionAndRotation,
        path: PositionPath,
        target: PositionAndRotation,
        ticks: i32,
    ) {
        if !self.active() {
            self.previous = current;
            self.current_ticks = 1.0;
        }
        match path {
            PositionPath::Stepped(path)
                if !same_position(target.position, previous_target.position) =>
            {
                let total: i64 = path
                    .steps
                    .iter()
                    .map(|step| i64::from(step.tick_offset.max(0)))
                    .sum();
                let mut elapsed = 0_i64;
                for step in path.steps {
                    elapsed += i64::from(step.tick_offset.max(0));
                    let mut point = target;
                    if total > 0
                        && (previous_target.y_rot != target.y_rot
                            || previous_target.x_rot != target.x_rot)
                    {
                        point = blend_steps(previous_target, target, elapsed as f32 / total as f32);
                    }
                    point.position = step.position;
                    self.push(point, step.tick_offset);
                }
            }
            _ => self.push(target, ticks),
        }
    }

    fn next(
        &mut self,
        _: PositionAndRotation,
        target: PositionAndRotation,
        ticks: i32,
        relative_speed: f32,
    ) -> PositionAndRotation {
        let next = self.sample(target);
        let interval = ticks.max(1) as f32;
        let target_speed = (self.remaining_ticks / interval).max(1.0);
        self.speed += (1.0 / interval) * (target_speed - self.speed);
        let mut elapsed = relative_speed * self.speed;
        if elapsed >= self.remaining_ticks {
            elapsed = self.remaining_ticks;
            self.speed = 1.0;
        }
        self.current_ticks += elapsed;
        self.remaining_ticks -= elapsed;
        next
    }

    fn adjust(&mut self, delta: Vec3, y_rot: f32, x_rot: f32) {
        let adjust = |point: &mut PositionAndRotation| {
            point.position = point.position + delta;
            point.y_rot += y_rot;
            point.x_rot += x_rot;
        };
        adjust(&mut self.previous);
        for (point, _) in &mut self.queue {
            adjust(point);
        }
    }

    fn cancel(&mut self) {
        self.queue.clear();
        self.remaining_ticks = 0.0;
        self.speed = 1.0;
    }
}

#[derive(Debug)]
pub struct SteppedInterpolationTracker {
    tracked_steps: Vec<PositionStep>,
    ticks_since_last_step: i32,
    predicted_delta: Vec3,
}

impl Default for SteppedInterpolationTracker {
    fn default() -> Self {
        Self {
            tracked_steps: Vec::new(),
            ticks_since_last_step: -1,
            predicted_delta: Vec3::ZERO,
        }
    }
}

impl SteppedInterpolationTracker {
    pub fn record_predicted_movement(&mut self, delta: Vec3) {
        self.predicted_delta = self.predicted_delta + delta;
    }

    fn add_step(&mut self, position: Vec3) {
        if self.ticks_since_last_step > 0 {
            self.tracked_steps.push(PositionStep {
                position,
                tick_offset: self.ticks_since_last_step,
            });
            self.ticks_since_last_step = 0;
        }
    }
}

impl InterpolationTracker for SteppedInterpolationTracker {
    fn update_tracking(&mut self, tracking_pos: Vec3, sync_position: &mut bool) {
        if self.predicted_delta.length_squared() > MOVEMENT_EPSILON_SQUARED {
            for step in &mut self.tracked_steps {
                *step = step.add_delta(self.predicted_delta);
            }
        }
        self.predicted_delta = Vec3::ZERO;
        self.ticks_since_last_step = self.ticks_since_last_step.wrapping_add(1);
        if std::mem::take(sync_position) {
            self.add_step(tracking_pos);
        }
    }

    fn position_path(&mut self, position: Vec3) -> PositionPath {
        self.add_step(position);
        PositionPath::stepped(self.tracked_steps.clone()).unwrap_or(PositionPath::Linear(position))
    }

    fn clear(&mut self) {
        self.tracked_steps.clear();
        self.ticks_since_last_step = 0;
    }
}

impl InterpolationHandler for SteppedInterpolationTracker {
    fn target(&self) -> Option<PositionAndRotation> {
        None
    }
    fn interpolate_to(
        &mut self,
        _: &mut dyn InterpolationEntity,
        _: Option<PositionPath>,
        _: Option<(f32, f32)>,
    ) -> bool {
        false
    }
    fn interpolate(&mut self, _: &mut dyn InterpolationEntity) {}
    fn apply_predicted_movement(&mut self, _: &dyn InterpolationEntity, delta: Vec3) {
        self.record_predicted_movement(delta);
    }
    fn cancel(&mut self) {}
    fn interpolation_tracker(&mut self) -> &mut dyn InterpolationTracker {
        self
    }
}
