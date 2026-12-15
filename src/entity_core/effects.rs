use super::{Aabb, BlockPos, Vec3};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsideBlockEffectType {
    Freeze,
    ClearFreeze,
    FireIgnite,
    LavaIgnite,
    Extinguish,
}

impl InsideBlockEffectType {
    const ORDER: [Self; 5] = [
        Self::Freeze,
        Self::ClearFreeze,
        Self::FireIgnite,
        Self::LavaIgnite,
        Self::Extinguish,
    ];

    fn apply(self, entity: &mut impl InsideBlockEntity, position: BlockPos) {
        match self {
            Self::Freeze => {
                entity.set_in_powder_snow();
                if entity.can_freeze() && !entity.freeze_locked() {
                    entity.set_ticks_frozen(
                        entity
                            .required_freeze_ticks()
                            .min(entity.ticks_frozen().wrapping_add(1)),
                    );
                }
            }
            Self::ClearFreeze => entity.clear_freeze(),
            Self::FireIgnite => entity.fire_ignite(),
            Self::LavaIgnite => entity.lava_ignite(position),
            Self::Extinguish => entity.clear_fire(),
        }
    }
}

pub trait InsideBlockEntity {
    fn is_alive(&self) -> bool;
    fn set_in_powder_snow(&mut self);
    fn can_freeze(&self) -> bool;
    fn freeze_locked(&self) -> bool;
    fn ticks_frozen(&self) -> i32;
    fn required_freeze_ticks(&self) -> i32;
    fn set_ticks_frozen(&mut self, ticks: i32);
    fn clear_freeze(&mut self);
    fn fire_ignite(&mut self);
    fn lava_ignite(&mut self, position: BlockPos);
    fn clear_fire(&mut self);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MissingBlockPosition;

pub type BlockEffect<E> = Box<dyn FnOnce(&mut E)>;

pub trait InsideBlockEffectApplier<E> {
    fn apply(&mut self, effect: InsideBlockEffectType) -> Result<(), MissingBlockPosition>;
    fn run_before(&mut self, effect: InsideBlockEffectType, callback: BlockEffect<E>);
    fn run_after(&mut self, effect: InsideBlockEffectType, callback: BlockEffect<E>);
}

#[derive(Debug, Default)]
pub struct NoOpInsideBlockEffectApplier;

impl<E> InsideBlockEffectApplier<E> for NoOpInsideBlockEffectApplier {
    fn apply(&mut self, _: InsideBlockEffectType) -> Result<(), MissingBlockPosition> {
        Ok(())
    }
    fn run_before(&mut self, _: InsideBlockEffectType, _: BlockEffect<E>) {}
    fn run_after(&mut self, _: InsideBlockEffectType, _: BlockEffect<E>) {}
}

enum RecordedEffect<E> {
    BuiltIn(InsideBlockEffectType, BlockPos),
    Custom(BlockEffect<E>),
}

struct StepEffects<E> {
    before: Vec<BlockEffect<E>>,
    position: Option<BlockPos>,
    after: Vec<BlockEffect<E>>,
}

pub struct StepBasedCollector<E> {
    steps: [StepEffects<E>; 5],
    effects: Vec<RecordedEffect<E>>,
    last_step: i32,
    position: Option<BlockPos>,
}

impl<E> Default for StepBasedCollector<E> {
    fn default() -> Self {
        Self {
            steps: std::array::from_fn(|_| StepEffects {
                before: Vec::new(),
                position: None,
                after: Vec::new(),
            }),
            effects: Vec::new(),
            last_step: -1,
            position: None,
        }
    }
}

impl<E: InsideBlockEntity> StepBasedCollector<E> {
    pub fn advance_step(&mut self, step: i32, position: BlockPos) {
        self.position = Some(position);
        if self.last_step != step {
            self.last_step = step;
            self.flush();
        }
    }

    fn flush(&mut self) {
        for (kind, effects) in InsideBlockEffectType::ORDER
            .into_iter()
            .zip(&mut self.steps)
        {
            self.effects
                .extend(effects.before.drain(..).map(RecordedEffect::Custom));
            if let Some(pos) = effects.position.take() {
                self.effects.push(RecordedEffect::BuiltIn(kind, pos));
            }
            self.effects
                .extend(effects.after.drain(..).map(RecordedEffect::Custom));
        }
    }

    pub fn apply_and_clear(&mut self, entity: &mut E) {
        self.flush();
        let mut effects = self.effects.drain(..);
        let run = |effect, entity: &mut E| match effect {
            RecordedEffect::BuiltIn(kind, pos) => kind.apply(entity, pos),
            RecordedEffect::Custom(effect) => effect(entity),
        };
        // Canvas checks liveness at the end of each full group of four.
        while effects.len() >= 4 && entity.is_alive() {
            for effect in effects.by_ref().take(4) {
                run(effect, entity);
            }
        }
        for effect in effects {
            if !entity.is_alive() {
                break;
            }
            run(effect, entity);
        }
        self.last_step = -1;
    }
}

impl<E: InsideBlockEntity> InsideBlockEffectApplier<E> for StepBasedCollector<E> {
    fn apply(&mut self, kind: InsideBlockEffectType) -> Result<(), MissingBlockPosition> {
        self.steps[kind as usize].position = Some(self.position.ok_or(MissingBlockPosition)?);
        Ok(())
    }

    fn run_before(&mut self, kind: InsideBlockEffectType, callback: BlockEffect<E>) {
        self.steps[kind as usize].before.push(callback);
    }

    fn run_after(&mut self, kind: InsideBlockEffectType, callback: BlockEffect<E>) {
        self.steps[kind as usize].after.push(callback);
    }
}

#[derive(Debug, Clone, Copy)]
pub struct FluidCell<F> {
    pub fluid: F,
    pub height: f32,
    pub camera_height: f32,
    pub flow: Vec3,
    pub lava: bool,
}

pub trait FluidInteractionLevel<F, T> {
    fn full_chunk_loaded(&self, chunk_x: i32, chunk_z: i32) -> bool;
    fn section_has_fluid(&self, section_x: i32, section_y: i32, section_z: i32) -> bool;
    fn fluid_at(&self, block: BlockPos) -> Option<FluidCell<F>>;
    fn matches_tag(&self, fluid: &F, tag: &T) -> bool;
}

#[derive(Debug, Clone, Copy)]
pub struct FluidEntitySample {
    pub interaction_box: Option<Aabb>,
    pub bounding_box_min_y: f64,
    pub eye_block_x: i32,
    pub eye_y: f64,
    pub eye_block_z: i32,
}

#[derive(Debug)]
struct FluidTracker<F> {
    fluid: F,
    height: f64,
    eyes_inside: bool,
}

#[derive(Debug, Default, Clone, Copy)]
struct Current {
    height: f64,
    flow: Vec3,
    count: u32,
}

#[derive(Debug)]
pub struct EntityFluidInteraction<F, T> {
    trackers: Vec<FluidTracker<F>>,
    currents: Vec<(T, Current)>,
}

impl<F: Eq, T: Eq> EntityFluidInteraction<F, T> {
    pub fn new(tags: impl IntoIterator<Item = T>) -> Self {
        Self {
            trackers: Vec::new(),
            currents: tags
                .into_iter()
                .map(|tag| (tag, Current::default()))
                .collect(),
        }
    }

    pub fn update(
        &mut self,
        world: &impl FluidInteractionLevel<F, T>,
        entity: FluidEntitySample,
        ignore_current: bool,
        mut lava_contact: impl FnMut(BlockPos),
    ) -> bool {
        self.trackers.retain_mut(|tracker| {
            let keep = tracker.height != 0.0 || tracker.eyes_inside;
            tracker.height = 0.0;
            tracker.eyes_inside = false;
            keep
        });
        for (_, current) in &mut self.currents {
            *current = Current::default();
        }

        let Some(bounds) = entity.interaction_box else {
            return false;
        };
        let min = BlockPos::new(
            bounds.min.x.floor() as i32,
            bounds.min.y.floor() as i32,
            bounds.min.z.floor() as i32,
        );
        let max = BlockPos::new(
            (bounds.max.x.ceil() as i32).saturating_sub(1),
            (bounds.max.y.ceil() as i32).saturating_sub(1),
            (bounds.max.z.ceil() as i32).saturating_sub(1),
        );
        if !has_fluid_and_loaded(world, min, max) {
            return false;
        }

        let mut found = false;
        for x in min.x..=max.x {
            for y in min.y..=max.y {
                for z in min.z..=max.z {
                    let pos = BlockPos::new(x, y, z);
                    let Some(cell) = world.fluid_at(pos) else {
                        continue;
                    };
                    let bottom = f64::from(y);
                    let top = bottom + f64::from(cell.height);
                    if top < bounds.min.y {
                        continue;
                    }

                    found = true;
                    let index = self
                        .trackers
                        .iter()
                        .position(|tracker| tracker.fluid == cell.fluid)
                        .unwrap_or_else(|| {
                            let index = self.trackers.len();
                            self.trackers.push(FluidTracker {
                                fluid: cell.fluid,
                                height: 0.0,
                                eyes_inside: false,
                            });
                            index
                        });
                    let tracker = &mut self.trackers[index];
                    if x == entity.eye_block_x
                        && z == entity.eye_block_z
                        && entity.eye_y >= bottom
                        && entity.eye_y <= bottom + f64::from(cell.camera_height)
                    {
                        tracker.eyes_inside = true;
                    }
                    tracker.height = tracker.height.max(top - entity.bounding_box_min_y);

                    if !ignore_current {
                        if let Some((_, current)) = self
                            .currents
                            .iter_mut()
                            .find(|(tag, _)| world.matches_tag(&tracker.fluid, tag))
                        {
                            current.height = current.height.max(tracker.height);
                            let flow = if current.height < 0.4 {
                                cell.flow.scale(current.height)
                            } else {
                                cell.flow
                            };
                            current.flow = current.flow + flow;
                            current.count = current.count.wrapping_add(1);
                            if cell.lava {
                                lava_contact(pos);
                            }
                        }
                    }
                }
            }
        }
        found
    }

    pub fn fluid_height(&self, world: &impl FluidInteractionLevel<F, T>, tag: &T) -> f64 {
        self.trackers
            .iter()
            .filter(|tracker| world.matches_tag(&tracker.fluid, tag))
            .fold(0.0_f64, |height, tracker| height.max(tracker.height))
    }

    pub fn is_in_fluid(&self, world: &impl FluidInteractionLevel<F, T>, tag: &T) -> bool {
        self.fluid_height(world, tag) > 0.0
    }

    pub fn is_eye_in_fluid(&self, world: &impl FluidInteractionLevel<F, T>, tag: &T) -> bool {
        self.trackers
            .iter()
            .any(|tracker| tracker.eyes_inside && world.matches_tag(&tracker.fluid, tag))
    }

    pub fn current_impulse(&self, tag: &T, player: bool, old_movement: Vec3, scale: f64) -> Vec3 {
        let Some((_, current)) = self.currents.iter().find(|(key, _)| key == tag) else {
            return Vec3::ZERO;
        };
        if current.count == 0 || current.flow.length_squared() < f64::from(1.0e-5_f32) {
            return Vec3::ZERO;
        }
        let impulse = if player {
            current.flow.scale(1.0 / f64::from(current.count))
        } else {
            current.flow.normalize()
        }
        .scale(scale);
        let min_impulse = 0.0045000000000000005;
        if old_movement.x.abs() < 0.003
            && old_movement.z.abs() < 0.003
            && impulse.length_squared().sqrt() < min_impulse
        {
            impulse.normalize().scale(min_impulse)
        } else {
            impulse
        }
    }
}

fn has_fluid_and_loaded<F, T>(
    world: &impl FluidInteractionLevel<F, T>,
    min: BlockPos,
    max: BlockPos,
) -> bool {
    let mut has_fluid = false;
    for z in (min.z.saturating_sub(1) >> 4)..=(max.z.saturating_add(1) >> 4) {
        for x in (min.x.saturating_sub(1) >> 4)..=(max.x.saturating_add(1) >> 4) {
            if !world.full_chunk_loaded(x, z) {
                return false;
            }
            for y in (min.y >> 4)..=(max.y >> 4) {
                has_fluid |= world.section_has_fluid(x, y, z);
            }
        }
    }
    has_fluid
}
