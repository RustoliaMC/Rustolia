use super::{DropSettings, DropTick, GroundItem, stack_limit};
use crate::auxiliary::EntityPose;
use crate::fluids::{FluidBody, FluidContact, FluidKind, Fluids};
use crate::physics::{EPSILON, collide};
use crate::protocol::invalid;
use crate::random::{LegacyRandomSource, RandomSource};
use crate::registry::{BlockMetadata, BlockState, CollisionBox, RegistrySnapshot};
use std::io;

const DRAG: f32 = 0.98;
pub(crate) const MAX_COMPONENT: f64 = 16.;

type Cell = [i32; 3];
fn cell(pos: [f64; 3]) -> Cell {
    pos.map(|v| v.floor() as i32)
}

// Stable over one region's item and experience updates. No lid means
// no allocation, no additional terrain lookup and no position writes.
#[derive(Default)]
pub(crate) struct Lids {
    pub boxes: Vec<CollisionBox>,
    pub pushes: Vec<(CollisionBox, [f64; 3])>,
}

pub(crate) struct Blocks<'a, F> {
    pub(crate) registry: &'a RegistrySnapshot,
    pub(crate) block: F,
}

impl<'a, F: FnMut(i32, i32, i32) -> Option<u32>> Blocks<'a, F> {
    pub(crate) fn at(
        &mut self,
        [x, y, z]: Cell,
    ) -> io::Result<Option<(&'a BlockState, &'a BlockMetadata)>> {
        let Some(id) = (self.block)(x, y, z) else {
            return Ok(None);
        };
        self.registry
            .block_state(id)
            .zip(self.registry.block_metadata(id))
            .map(Some)
            .ok_or_else(|| invalid("invalid block state in item collision"))
    }

    /// Non-living movers share the same HoneyBlock velocity rule as mobs.
    /// Only inspect cells inside the final, clipped box.
    pub(crate) fn slide_on_honey(
        &mut self,
        body: CollisionBox,
        pose: &mut EntityPose,
    ) -> io::Result<bool> {
        if pose.grounded || pose.motion[1] >= 0. {
            return Ok(false);
        }
        let inset = f64::from(1.0e-5_f32);
        let [x0, y0, z0] = cell(body.min.map(|v| v + inset));
        let [x1, y1, z1] = cell(body.max.map(|v| v - inset));
        for z in z0..=z1 {
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let pos = [x, y, z];
                    if self
                        .at(pos)?
                        .is_some_and(|(s, _)| s.name == "minecraft:honey_block")
                        && let Some(velocity) = body.honey_slide(pos, pose.grounded, pose.motion)
                    {
                        pose.motion = velocity;
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }

    pub(crate) fn obstacles(&mut self, sweep: CollisionBox) -> io::Result<Vec<CollisionBox>> {
        self.obstacles_with(sweep, |_, _| None)
    }

    pub(crate) fn lid_obstacles(
        &mut self,
        query: CollisionBox,
        lids: &Lids,
    ) -> io::Result<Vec<CollisionBox>> {
        let mut shapes = self.obstacles(query)?;
        shapes.extend(lids.boxes.iter().filter(|s| s.intersects(&query)).copied());
        Ok(shapes)
    }

    pub(crate) fn push_lids(
        &mut self,
        pose: &mut EntityPose,
        mut body: CollisionBox,
        lids: &Lids,
    ) -> io::Result<()> {
        for &(strip, delta) in &lids.pushes {
            if !body.intersects_entity(&strip) {
                continue;
            }
            let shapes = self.lid_obstacles(body.swept(delta), lids)?;
            let moved = collide(body, delta, &shapes);
            for (axis, shift) in moved.into_iter().enumerate() {
                pose.pos[axis] += shift;
                if shift != delta[axis] {
                    pose.motion[axis] = 0.;
                }
            }
            if delta[1] != 0. {
                pose.grounded = moved[1] != delta[1] && delta[1] < 0.;
            }
            body = body.translated(moved);
        }
        Ok(())
    }

    // Some blocks with no static shape gain collision for particular mobs.
    // Include those boxes in the existing bounded scan, in cell order.
    pub(crate) fn obstacles_with(
        &mut self,
        sweep: CollisionBox,
        extra: impl Fn(&BlockState, Cell) -> Option<CollisionBox>,
    ) -> io::Result<Vec<CollisionBox>> {
        let indexable = f64::from(i32::MIN + 1)..=f64::from(i32::MAX - 1);
        if !sweep
            .min
            .into_iter()
            .chain(sweep.max)
            .all(|v| indexable.contains(&v))
        {
            return Err(invalid("collision sweep outside block coordinate range"));
        }
        let [x0, y0, z0] = cell(sweep.min);
        let [x1, y1, z1] = cell(sweep.max);
        let mut found = Vec::new();
        // Include overhanging collision such as fences one cell below.
        for y in y0 - 1..=y1 + 1 {
            for z in z0 - 1..=z1 + 1 {
                for x in x0 - 1..=x1 + 1 {
                    if let Some((state, meta)) = self.at([x, y, z])? {
                        let offset = [x, y, z].map(f64::from);
                        for shape in meta
                            .collision
                            .iter()
                            .copied()
                            .chain(extra(state, [x, y, z]))
                        {
                            let obstacle = shape.translated(offset);
                            if obstacle.intersects(&sweep) {
                                found.push(obstacle);
                            }
                        }
                    }
                }
            }
        }
        Ok(found)
    }

    pub(crate) fn fluid(&mut self, at: Cell) -> io::Result<Option<(&'a str, f32)>> {
        let Some((_, meta)) = self.at(at)? else {
            return Ok(None);
        };
        self.registry.fluid_properties(meta)
    }

    pub(crate) fn contact(
        &mut self,
        table: &Fluids,
        body: CollisionBox,
        eye_y: f64,
    ) -> io::Result<FluidContact> {
        // Most objects occupy one dry block. Skip the gradient cache and
        // border checks when no fluid can intersect this body.
        let start = cell(body.min);
        if start == cell(body.max) && self.at(start)?.is_none_or(|(_, meta)| !meta.has_fluid) {
            return Ok(FluidContact::default());
        }
        table.contact(
            self.registry,
            FluidBody {
                bounds: body,
                eye_y,
            },
            &mut self.block,
        )
    }

    fn immersed_drag(&mut self, body: CollisionBox) -> io::Result<Option<f32>> {
        let [x0, y0, z0] = cell(body.min.map(|n| n + 0.001));
        let [x1, y1, z1] = cell(body.max.map(|n| n - 0.001));
        let mut lava = false;
        for y in y0..=y1 {
            for z in z0..=z1 {
                for x in x0..=x1 {
                    let Some((name, height)) = self.fluid([x, y, z])? else {
                        continue;
                    };
                    let full = self
                        .fluid([x, y + 1, z])?
                        .is_some_and(|(above, _)| above == name);
                    let top = f64::from(y) + if full { 1. } else { f64::from(height) };
                    if top - body.min[1] > f64::from(0.1f32) {
                        if name == "water" {
                            return Ok(Some(0.99));
                        }
                        lava = true;
                    }
                }
            }
        }
        Ok(lava.then_some(0.95))
    }

    // Entity.moveTowardsClosestSpace tests five faces in this exact order.
    pub(crate) fn eject(
        &mut self,
        center: [f64; 3],
        delta: &mut [f64; 3],
        seed: i64,
    ) -> io::Result<()> {
        let block = cell(center);
        let mut closest = (f64::INFINITY, 1, 1);
        for (axis, step) in [(2, -1), (2, 1), (0, -1), (0, 1), (1, 1)] {
            let mut neighbor = block;
            neighbor[axis] += step;
            if self
                .at(neighbor)?
                .is_some_and(|(_, meta)| meta.full_collision)
            {
                continue;
            }
            let fraction = center[axis] - f64::from(block[axis]);
            let distance = if step > 0 { 1. - fraction } else { fraction };
            if distance < closest.0 {
                closest = (distance, axis, step);
            }
        }
        let speed = LegacyRandomSource::new(seed).next_float() * 0.2 + 0.1;
        *delta = delta.map(|n| n * 0.75);
        delta[closest.1] = f64::from(speed) * f64::from(closest.2);
        Ok(())
    }

    fn slide(
        &mut self,
        mut pose: EntityPose,
        gravity: f64,
        friction: Option<bool>,
        body: CollisionBox,
        seed: i64,
        lids: &Lids,
    ) -> io::Result<(EntityPose, bool, bool, bool)> {
        let mut delta = bounded_motion(pose.motion);
        let obstacles = self.lid_obstacles(body.swept(delta), lids)?;
        let embedded = obstacles.iter().any(|obstacle| body.intersects(obstacle));
        let movement = if embedded {
            self.eject(
                [pose.pos[0], pose.pos[1] + 0.125, pose.pos[2]],
                &mut delta,
                seed,
            )?;
            delta
        } else {
            collide(body, delta, &obstacles)
        };
        let length = |vector: [f64; 3]| vector.into_iter().map(|v| v * v).sum::<f64>();
        if embedded || length(movement) > EPSILON || length(delta) - length(movement) < EPSILON {
            for (n, shift) in pose.pos.iter_mut().zip(movement) {
                *n += shift;
            }
        }
        let vertical = movement[1] != delta[1];
        if !embedded {
            pose.grounded = vertical && delta[1] < 0.;
        }
        let mut horizontal = false;
        for axis in [0, 2] {
            if (movement[axis] - delta[axis]).abs() >= f64::from(1.0e-5f32) {
                horizontal = true;
                delta[axis] = -delta[axis] * 0.;
            }
        }
        let [x, y, z] = pose.pos;
        let below = self.at(cell([x, y - f64::from(0.999999f32), z]))?;
        let mut bounced = false;
        if vertical {
            let mut restitution = 0.;
            if pose.grounded
                && -delta[1] > gravity
                && let Some((effect, _)) = self.at(cell([x, y - f64::from(0.2f32), z]))?
            {
                restitution = landing_restitution(&effect.name, 0.8, 0.);
            }
            let portion = if restitution > 0. {
                movement[1] / delta[1]
            } else {
                0.
            };
            let drag = 1. + portion * (f64::from(DRAG) - 1.);
            delta[1] = (portion * gravity - delta[1]) * drag * restitution;
            bounced = restitution > 0.;
        }
        if !embedded {
            let here = self.at(cell(pose.pos))?;
            let mut factor = here.map_or(1., |(_, meta)| meta.speed_factor);
            if factor == 1.
                && !here.is_some_and(|(state, _)| {
                    matches!(
                        state.name.as_str(),
                        "minecraft:water" | "minecraft:bubble_column"
                    )
                })
            {
                factor = below.map_or(1., |(_, meta)| meta.speed_factor);
            }
            for i in [0, 2] {
                delta[i] *= f64::from(factor);
            }
        }
        let surface = if friction == Some(false) {
            1.
        } else if pose.grounded {
            DRAG * below.map_or(0.6, |(_, meta)| meta.friction)
        } else {
            DRAG
        };
        delta[0] *= f64::from(surface);
        delta[2] *= f64::from(surface);
        delta[1] *= f64::from(DRAG);
        if pose.grounded && delta[1] < 0. {
            delta[1] *= -0.5;
        }
        pose.motion = bounded_motion(delta);
        pose.validate()?;
        Ok((pose, bounced, horizontal, vertical))
    }
}

pub(crate) fn landing_restitution(block: &str, surface_scale: f32, bounciness: f64) -> f64 {
    let surface = match block {
        "minecraft:honey_block" => return 0.,
        "minecraft:slime_block" => 1.,
        "minecraft:shelf_mushroom" => 0.75,
        name if name.ends_with("_bed") && name != "minecraft:straw_bed" => 0.75,
        _ => 0.,
    };
    f64::from(surface * surface_scale).max(bounciness)
}

pub(crate) fn finite_or_zero(value: f64) -> f64 {
    if value.is_finite() { value } else { 0. }
}

pub(crate) fn bounded_motion(motion: [f64; 3]) -> [f64; 3] {
    motion.map(|v| finite_or_zero(v).clamp(-MAX_COMPONENT, MAX_COMPONENT))
}

/// Keep a stack of impulses within the existing collision sweep budget.
pub(crate) fn push(motion: &mut [f64; 3], impulse: [f64; 3]) {
    for (axis, delta) in motion.iter_mut().zip(impulse) {
        // Reject invalid operands individually. A finite sum that overflows
        // still has a direction and saturates at the movement limit.
        *axis =
            (finite_or_zero(*axis) + finite_or_zero(delta)).clamp(-MAX_COMPONENT, MAX_COMPONENT);
    }
}

#[test]
fn stacked_impulses_saturate_and_invalid_components_are_ignored() {
    let mut motion = [f64::NAN, f64::MAX, f64::NEG_INFINITY];
    push(&mut motion, [f64::from_bits(1), f64::MAX, f64::INFINITY]);
    assert_eq!(motion, [f64::from_bits(1), MAX_COMPONENT, 0.]);
    for _ in 0..50 {
        push(&mut motion, [1., f64::NAN, -1.]);
    }
    assert_eq!(motion, [MAX_COMPONENT, MAX_COMPONENT, -MAX_COMPONENT]);
}

impl GroundItem {
    fn count_tick(&mut self) {
        self.ticks = self.ticks.wrapping_add(1);
        if self.invulnerable_time > 0 {
            self.invulnerable_time -= 1;
        }
        self.ticks_lived = self.ticks_lived.wrapping_add(1);
        if self.pickup_delay > 0 && self.pickup_delay != i16::MAX {
            self.pickup_delay -= 1;
        }
    }

    fn advance_age(&mut self, settings: &DropSettings) {
        if self.age != i32::from(i16::MIN) {
            self.age = self.age.wrapping_add(1);
        }
        if self.age >= settings.despawn_rate {
            self.item = None;
        }
    }

    /// Paper activation-range maintenance for an inactive item.
    pub fn inactive_tick(&mut self, settings: &DropSettings) -> bool {
        if !self.is_removed() {
            self.count_tick();
            self.advance_age(settings);
        }
        self.is_removed()
    }

    /// Simulate one server tick. The block callback receives world coordinates.
    /// None means air. The owner must supply a blocking state at unavailable
    /// boundaries. Static collision shapes and fluid heights use the snapshot.
    /// Failed lookups leave the entire item unchanged.
    pub fn tick(
        &mut self,
        settings: &DropSettings,
        registry: &RegistrySnapshot,
        block: impl FnMut(i32, i32, i32) -> Option<u32>,
    ) -> io::Result<DropTick> {
        self.tick_with_fluids(settings, registry, None, block)
    }

    /// A loaded fluid table enables the two current samples in an item tick.
    /// Without it the caller gets the registry-only buoyancy calculation.
    pub fn tick_with_fluids(
        &mut self,
        settings: &DropSettings,
        registry: &RegistrySnapshot,
        fluids: Option<&Fluids>,
        block: impl FnMut(i32, i32, i32) -> Option<u32>,
    ) -> io::Result<DropTick> {
        self.tick_with_lids(settings, registry, fluids, block, &Lids::default(), &mut ())
    }

    pub(crate) fn tick_with_lids(
        &mut self,
        settings: &DropSettings,
        registry: &RegistrySnapshot,
        fluids: Option<&Fluids>,
        block: impl FnMut(i32, i32, i32) -> Option<u32>,
        lids: &Lids,
        environment: &mut impl super::hazard::Environment,
    ) -> io::Result<DropTick> {
        let Some(item) = self.item() else {
            return Ok(DropTick {
                removed: true,
                ..Default::default()
            });
        };
        let limit = stack_limit(item, registry)?;
        if self.pos()[1] < f64::from(settings.min_y) - 64. {
            self.item = None;
            return Ok(DropTick {
                removed: true,
                ..Default::default()
            });
        }
        // Reject unbounded caller-supplied velocity before enumerating the
        // swept volume. Entity.load already zeroes components larger than 10.
        self.pose.motion = bounded_motion(self.pose.motion);
        self.pose.validate()?;
        let mut blocks = Blocks { registry, block };
        if !lids.pushes.is_empty() {
            let body = self.bounds();
            blocks.push_lids(&mut self.pose, body, lids)?;
        }
        let old = self.pose;
        let mut next = old;
        let body = self.bounds();
        let gravity = if self.no_gravity { 0. } else { 0.04 };
        let mut immersed = None;
        let drag = if let Some(table) = fluids {
            let contact = blocks.contact(table, body, old.pos[1] + f64::from(0.2125_f32))?;
            immersed = Some(contact.depth(FluidKind::Lava) > 0.);
            next.motion = contact.push(next.motion, false, table.fast_lava());
            if contact.depth(FluidKind::Water) > f64::from(0.1_f32) {
                Some(0.99)
            } else if contact.depth(FluidKind::Lava) > f64::from(0.1_f32) {
                Some(0.95)
            } else {
                None
            }
        } else {
            blocks.immersed_drag(body)?
        };
        let initial_motion = next.motion;
        if let Some(factor) = drag {
            next.motion[0] *= f64::from(factor);
            next.motion[2] *= f64::from(factor);
            if next.motion[1] < f64::from(0.06f32) {
                next.motion[1] += f64::from(0.0005f32);
            }
        } else {
            next.motion[1] -= gravity;
        }
        let [dx, _, dz] = next.motion;
        let tick = self.ticks.wrapping_add(1);
        let mut needs_sync = false;
        let mut hints = self.hints;
        if !old.grounded
            || dx * dx + dz * dz > f64::from(1.0e-5f32)
            || tick.wrapping_add(self.id) % 4 == 0
        {
            let seed = i64::from_be_bytes(self.uuid[..8].try_into().unwrap()) ^ i64::from(tick);
            (next, needs_sync, hints.horizontal, hints.vertical) =
                blocks.slide(next, gravity, self.friction, body, seed, lids)?;
            if needs_sync {
                hints.bounces = hints.bounces.wrapping_add(1);
            }
        }
        if let Some(table) = fluids {
            let shift = std::array::from_fn(|i| next.pos[i] - old.pos[i]);
            let contact = blocks.contact(
                table,
                body.translated(shift),
                next.pos[1] + f64::from(0.2125_f32),
            )?;
            next.motion = contact.push(next.motion, false, table.fast_lava());
            needs_sync |= contact.present();
        }
        self.count_tick();
        if environment.active(next.chunk()) {
            let shift = std::array::from_fn(|i| next.pos[i] - old.pos[i]);
            let contacts =
                super::contact::scan(&mut blocks, body, shift, dx.abs() < dz.abs(), immersed)?;
            self.apply_contacts(next, contacts, environment)?;
            if self.is_removed() {
                return Ok(DropTick {
                    moved: old.pos != self.pos(),
                    removed: true,
                    ..Default::default()
                });
            }
        } else {
            self.pose = next;
        }
        needs_sync |= blocks.slide_on_honey(self.bounds(), &mut self.pose)?;
        let crossed = cell(old.pos) != cell(next.pos);
        let rate = if crossed && !settings.always_wait_for_merge {
            2
        } else {
            40
        };
        let merge_due = self.ticks % rate == 0 && self.can_merge(settings, limit);
        self.advance_age(settings);
        needs_sync |= initial_motion
            .into_iter()
            .zip(self.pose.motion)
            .map(|(a, b)| (a - b) * (a - b))
            .sum::<f64>()
            > 0.01;
        if needs_sync {
            hints.syncs = hints.syncs.wrapping_add(1);
        }
        self.hints = hints;
        Ok(DropTick {
            moved: old.pos != next.pos,
            merge_due: merge_due && !self.is_removed(),
            needs_sync,
            removed: self.is_removed(),
        })
    }
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn dropped_item_and_orb_slide_only_in_the_honey_wall_cell() -> io::Result<()> {
    use crate::experience::{Orb, OrbSettings};
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let honey = registry
        .default_block_state("minecraft:honey_block")
        .unwrap();
    let air = registry.default_block_state("minecraft:air").unwrap();
    let blocks = |x, y, z| Some(if [x, y, z] == [0, 64, 0] { honey } else { air });
    let motion = [0., -0.4, 0.1];
    let mut drop = GroundItem::new(
        1,
        [1; 16],
        crate::player_data::Item::new("stone", 1)?,
        [1.0625, 65., 0.5],
        motion,
        &registry,
    )?;
    drop.tick(&Default::default(), &registry, blocks)?;
    let mut orb = Orb::new(2, [2; 16], 1, [1.1875, 65., 0.5], motion)?;
    orb.tick(&OrbSettings::default(), &registry, &[], blocks)?;
    for velocity in [drop.motion(), orb.motion()] {
        assert_eq!(velocity[1], -0.13 * f64::from(0.98_f32));
        assert!(velocity[2] > 0. && velocity[2] < 0.02);
    }
    let mut clear = Orb::new(3, [3; 16], 1, [1.26, 65., 0.5], motion)?;
    clear.tick(&OrbSettings::default(), &registry, &[], blocks)?;
    assert!(clear.motion()[1] < -0.4);
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn dropped_record_rebounds_from_shelf_but_not_straw_bed() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let air = registry.default_block_state("minecraft:air").unwrap();
    for (surface, rebounds) in [
        ("minecraft:shelf_mushroom", true),
        ("minecraft:straw_bed", false),
    ] {
        let block = registry.default_block_state(surface).unwrap();
        let mut item = GroundItem::new(
            1,
            [1; 16],
            crate::player_data::Item::new("music_disc_cat", 1)?,
            [0.5, 65., 0.5],
            [0., -1., 0.],
            &registry,
        )?;
        item.tick(&Default::default(), &registry, |x, y, z| {
            Some(if [x, y, z] == [0, 64, 0] { block } else { air })
        })?;
        assert_eq!(item.tracking_pose().hints.bounces, u32::from(rebounds));
        assert_eq!(item.motion()[1] > 0., rebounds);
    }
    Ok(())
}

#[test]
fn honey_absorbs_landing_rebound_from_a_bouncy_entity() {
    assert_eq!(landing_restitution("minecraft:honey_block", 1., 0.9), 0.);
    assert_eq!(landing_restitution("minecraft:stone", 1., 0.9), 0.9);
}
