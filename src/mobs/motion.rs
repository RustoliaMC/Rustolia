//! LivingEntity.aiStep and travel for unmounted mobs.
use super::{Kind, Mob};
use crate::attributes::Key;
use crate::auxiliary::EntityPose;
use crate::drops::motion::Blocks;
use crate::effects::Kind as Effect;
use crate::fluids::{FluidKind, Fluids};
use crate::physics::{EPSILON, move_with_step, sin_cos_degrees};
use crate::protocol::invalid;
use crate::region::ChunkPos;
use crate::registry::{CollisionBox, RegistrySnapshot};
use rustolia_entity_models::living_locomotion::{
    AIR_DRAG, EffectiveGravity, FluidBuoyancy, LAVA_DRAG, Motion, Travel, VERTICAL_DRAG,
    WATER_DRAG, Water, handle_on_climbable, travel_in_lava, travel_in_water,
};
use std::collections::HashMap;
use std::io;

const GRAVITY: f64 = 0.08;
const STEP: f32 = 0.6;
const DRAG: f32 = VERTICAL_DRAG as f32;
type View<'a> = Blocks<'a, &'a dyn Fn(i32, i32, i32) -> Option<u32>>;

pub(crate) fn cramming_candidate(mob: &Mob, count_climbing: bool) -> bool {
    mob.collidable && super::push::cramming_candidate(mob, count_climbing)
}

/// Exclude both sides of disabled pairs before the collision budget is
/// allocated. Restore the original resident ordering, including on error.
pub(crate) fn push_groups(
    registry: &RegistrySnapshot,
    groups: &mut HashMap<ChunkPos, Vec<Mob>>,
    mode: crate::config::EntityCollisionMode,
    no_spawner_collision: bool,
    max_cramming: i32,
    collision_limit: i32,
    only_players: bool,
    count_climbing: bool,
    ticking: impl Fn(ChunkPos) -> bool,
    contacts: impl Fn(ChunkPos, CollisionBox, usize) -> usize,
    crammed: impl FnMut(&mut Mob, u32) -> io::Result<()>,
) -> io::Result<()> {
    let mut excluded = Vec::new();
    for (&key, group) in groups.iter_mut() {
        for i in (0..group.len()).rev() {
            if !group[i].collidable {
                group[i].brain.collisions = 0;
                excluded.push((key, i, group.swap_remove(i)));
            }
        }
    }
    let result = super::push::push_groups(
        registry,
        groups,
        mode,
        no_spawner_collision,
        max_cramming,
        collision_limit,
        only_players,
        count_climbing,
        ticking,
        contacts,
        crammed,
    );
    for (key, i, mob) in excluded.into_iter().rev() {
        let group = groups.get_mut(&key).unwrap();
        let end = group.len();
        group.push(mob);
        group.swap(i, end);
    }
    result
}

#[test]
fn disabled_collision_excludes_both_directions_and_preserves_order() -> io::Result<()> {
    let key = ChunkPos::new(0, 0);
    let mut cow = Mob::new(1, Kind::Cow, Default::default(), false)?;
    cow.collidable = false;
    let mut other = Mob::new(2, Kind::Cow, Default::default(), false)?;
    other.pose.pos[0] = 0.2;
    let mut groups = HashMap::from([(key, vec![cow, other])]);
    for enabled in [false, true] {
        groups.get_mut(&key).unwrap()[0].collidable = enabled;
        push_groups(
            &crate::registry::terrain_registry(&[]),
            &mut groups,
            crate::config::EntityCollisionMode::Vanilla,
            false,
            0,
            8,
            false,
            false,
            |_| true,
            |_, _, _| 0,
            |_, _| Ok(()),
        )?;
        for (index, mob) in groups[&key].iter().enumerate() {
            assert_eq!(mob.id, index as i32 + 1);
            assert_eq!(mob.pose.motion[0] != 0., enabled);
            assert_eq!(mob.brain.collisions > 0, enabled);
        }
    }
    Ok(())
}

impl CollisionBox {
    /// The contact scan already established that this body overlaps the cell.
    /// HoneyBlock reconstructs the pre-gravity speed from post-travel motion.
    pub(crate) fn honey_slide(
        self,
        block: [i32; 3],
        grounded: bool,
        velocity: [f64; 3],
    ) -> Option<[f64; 3]> {
        use crate::blocks_extra::mechanics::{HoneyBlock, HoneyEntity};
        let entity = HoneyEntity {
            position: [
                (self.min[0] + self.max[0]) * 0.5,
                self.min[1],
                (self.min[2] + self.max[2]) * 0.5,
            ],
            width: (self.max[0] - self.min[0]) as f32,
            velocity,
            on_ground: grounded,
            server_player: false,
            slide_effects: false,
        };
        // Physics only. With effects disabled the model consumes no random draws.
        HoneyBlock::slide(
            block,
            entity,
            0,
            false,
            true,
            &mut crate::random::LegacyRandomSource::new(0),
        )
        .map(|slide| slide.velocity)
    }
}

pub(super) fn body([width, height]: [f64; 2], [x, y, z]: [f64; 3]) -> CollisionBox {
    CollisionBox {
        min: [x - width * 0.5, y, z - width * 0.5],
        max: [x + width * 0.5, y + height, z + width * 0.5],
    }
}

impl Kind {
    /// Default bounds for spawning an entity before it has a live age.
    pub fn body(self, pos: [f64; 3]) -> CollisionBox {
        body(self.dimensions(), pos)
    }
}

impl Mob {
    // Shulker.getPhysicalPeek drives both body extent and the displacement
    // of other entities. Eye height uses the linear animation amount.
    pub(crate) fn physical_peek(&self) -> f32 {
        let angle = (0.5 + self.brain.peek_amount) * std::f32::consts::PI;
        0.5 - crate::terrain::trig::sin(angle) * 0.5
    }

    pub(crate) fn base_body(&self, pos: [f64; 3]) -> CollisionBox {
        let mut bounds = body(self.dimensions(), pos);
        if self.warden.as_ref().is_some_and(|w| w.buried()) {
            bounds.max[1] = pos[1] + 1.;
        }
        bounds
    }

    pub(crate) fn body(&self, pos: [f64; 3]) -> CollisionBox {
        let mut bounds = self.base_body(pos);
        if self.kind == Kind::Shulker && self.brain.peek_amount > 0. {
            let extension = f64::from(self.physical_peek()) * f64::from(self.body_scale());
            let axis = [1, 1, 2, 2, 0, 0][self.brain.shulker_face as usize];
            if self.brain.shulker_face & 1 == 0 {
                bounds.max[axis] += extension;
            } else {
                bounds.min[axis] -= extension;
            }
        }
        bounds
    }

    fn walks_on_powder_snow(&self) -> bool {
        matches!(
            self.kind,
            Kind::Rabbit | Kind::Endermite | Kind::Silverfish | Kind::Fox
        ) || self.plugin_equipment_slot(2).map_or_else(
            || self.gear.leather_boots(),
            |boots| {
                boots
                    .as_ref()
                    .is_some_and(|item| item.id == "minecraft:leather_boots")
            },
        )
    }

    fn powder_snow_jump(&self, view: &mut View<'_>, [x, y, z]: [i32; 3]) -> io::Result<bool> {
        Ok(!self.no_ai
            && !self.brain.controlled
            && self.walks_on_powder_snow()
            && (self.brain.in_powder_snow
                || view
                    .at([x, y, z])?
                    .is_some_and(|(state, _)| state.name == "minecraft:powder_snow"))
            && view.at([x, y + 1, z])?.is_some_and(|(state, meta)| {
                state.name == "minecraft:powder_snow" || meta.collision.is_empty()
            }))
    }

    fn speed_attribute(&self) -> f64 {
        if let Some(value) = self.custom_value(crate::attributes::Key::MovementSpeed) {
            return value;
        }
        // LivingEntity.tryAddFrost uses ADD_VALUE, before potion multipliers.
        let base = if let Some(ravager) = &self.ravager {
            ravager.speed
        } else if self.panda.as_ref().is_some_and(|p| p.variant() == 1) {
            f64::from(0.07f32)
        } else if self.kind.horse_family() {
            self.horse.speed
        } else {
            self.kind.speed()
        };
        let mut speed = base + f64::from(self.brain.frost_speed);
        if self.witch_drinking() {
            speed -= 0.25;
        }
        if self.kind == Kind::Enderman && self.brain.prey.is_some() {
            speed += f64::from(0.15f32);
        }
        if self.baby_zombie {
            speed += speed * self.baby_speed;
        } else if self.kind == Kind::Piglin && self.baby() {
            speed += speed * f64::from(0.2f32);
        } else if self.kind == Kind::ZombifiedPiglin && self.brain.piglin.anger_end > 0 {
            speed += 0.05;
        }
        if self.kind == Kind::Strider && self.brain.cold {
            // Strider.SUFFOCATING_MODIFIER is ADD_MULTIPLIED_BASE.
            speed += speed * f64::from(-0.34f32);
        }
        if !self.effects.is_empty() {
            // Both effects use ADD_MULTIPLIED_TOTAL. MoveControl applies
            // the current goal's modifier after attribute sanitization.
            speed *= 1. + f64::from(0.2f32) * f64::from(self.effects.level(Effect::Speed));
            speed *= 1. + f64::from(-0.15f32) * f64::from(self.effects.level(Effect::Slowness));
            speed = speed.max(0.);
        }
        speed.clamp(0., 1024.)
    }

    pub(crate) fn movement_speed(&self) -> f32 {
        let speed = self.speed_attribute();
        if self.kind.camel() && self.brain.controlled {
            let sprint = self.camel.cooldown == 0
                && self.front_rider().is_some_and(|seat| {
                    seat.input.load(std::sync::atomic::Ordering::Relaxed) & 64 != 0
                });
            return speed as f32 + if sprint { 0.1 } else { 0. };
        }
        let modifier = if self.brain.controlled {
            self.ridden_speed()
        } else {
            self.speed_modifier()
        };
        (speed * modifier) as f32
    }

    pub(crate) fn jump_power(&self, factor: f32) -> f32 {
        let base = if self.kind.horse_family() {
            self.horse.jump as f32
        } else {
            0.42
        };
        let base = self
            .custom_value(crate::attributes::Key::Jump)
            .map_or(base, |n| n as f32);
        let base = if self.kind == Kind::Rabbit {
            let height = if self.rabbit.high_jump {
                0.5
            } else if self.rabbit_pace() <= 0.6 {
                0.2
            } else {
                0.3
            };
            base * (height / 0.42)
        } else {
            base
        };
        base * factor + 0.1 * self.effects.level(Effect::JumpBoost) as f32
    }

    pub(crate) fn safe_fall_distance(&self) -> f64 {
        if let Some(value) = self.custom_value(crate::attributes::Key::SafeFall) {
            return value;
        }
        let safe = if self.kind.horse_family() {
            6.
        } else if self.kind == Kind::Fox {
            5.
        } else {
            3.
        };
        safe + f64::from(self.effects.level(Effect::JumpBoost))
    }

    pub(crate) fn fluid_jump_threshold(&self) -> f64 {
        // Entity.getFluidJumpThreshold includes cats and baby chickens.
        if self.kind == Kind::Breeze {
            self.eye_height()
        } else if self.eye_height() < 0.4 {
            0.
        } else {
            0.4
        }
    }
}

fn cell(pos: [f64; 3]) -> [i32; 3] {
    pos.map(|v| v.floor() as i32)
}

fn below([x, y, z]: [f64; 3]) -> [i32; 3] {
    cell([x, y - f64::from(0.500001f32), z])
}

fn above_lava(feet: f64, block_y: i32) -> bool {
    feet > f64::from(block_y) + 0.5 - f64::from(1.0e-5f32)
}

pub(crate) fn border_obstacles(
    edges: Option<[[f64; 2]; 2]>,
    origin: [f64; 3],
    sweep: CollisionBox,
) -> Vec<CollisionBox> {
    let Some(edges) = edges else {
        return Vec::new();
    };
    let extent = (sweep.max[0] - sweep.min[0])
        .max(sweep.max[2] - sweep.min[2])
        .max(1.);
    if [0, 2]
        .into_iter()
        .zip(edges)
        .any(|(axis, [min, max])| origin[axis] < min - extent || origin[axis] >= max + extent)
    {
        return Vec::new();
    }
    let mut walls = Vec::new();
    for (axis, [min, max]) in [0, 2].into_iter().zip(edges) {
        if sweep.min[axis] < min.floor() {
            let mut wall = CollisionBox {
                min: [-1e9; 3],
                max: [1e9; 3],
            };
            wall.max[axis] = min.floor();
            walls.push(wall);
        }
        if sweep.max[axis] > max.ceil() {
            let mut wall = CollisionBox {
                min: [-1e9; 3],
                max: [1e9; 3],
            };
            wall.min[axis] = max.ceil();
            walls.push(wall);
        }
    }
    walls
}

// The owner only provides loaded columns. Add vertical faces at their
// boundaries so a moving mob can still fall or slide along an unloaded edge.
fn obstacles(
    view: &mut View<'_>,
    start: CollisionBox,
    sweep: CollisionBox,
    mob: &Mob,
    lids: &[CollisionBox],
) -> io::Result<Vec<CollisionBox>> {
    let falling = mob.fall_distance > 2.5;
    let strider = mob.kind == Kind::Strider;
    let block = view.block;
    let registry = view.registry;
    let mut shapes = if falling || mob.walks_on_powder_snow() || strider {
        // PowderSnowBlock.getCollisionShape prioritizes the falling slab.
        // Walkable mobs otherwise require EntityCollisionContext.isAbove.
        view.obstacles_with(sweep, |state, [x, y, z]| {
            // LiquidBlock only offers a stable surface on a source.
            // EntityCollisionContext additionally rejects stacked fluid.
            if strider
                && state.name == "minecraft:lava"
                && state.pairs().any(|p| p == ("level", "0"))
                && above_lava(mob.pose.pos[1], y)
                && block(x, y + 1, z)
                    .and_then(|id| registry.block_state(id))
                    .is_none_or(|s| s.name != "minecraft:lava")
            {
                return Some(CollisionBox {
                    min: [0.; 3],
                    max: [1., 0.5, 1.],
                });
            }
            if state.name != "minecraft:powder_snow" || !(falling || mob.walks_on_powder_snow()) {
                return None;
            }
            let top = if falling {
                f64::from(0.9f32)
            } else if mob.pose.pos[1] > f64::from(y) + 1. - f64::from(1.0e-5f32) {
                1.
            } else {
                return None;
            };
            Some(CollisionBox {
                min: [0.; 3],
                max: [1., top, 1.],
            })
        })?
    } else {
        view.obstacles(sweep)?
    };
    shapes.extend(lids.iter().filter(|b| b.intersects(&sweep)).copied());
    let [x0, _, z0] = cell(sweep.min);
    let [x1, _, z1] = sweep.max.map(|v| v.ceil() as i32);
    let y = (start.min[1].floor() as i32).clamp(-64, 319);
    for x in x0..x1 {
        for z in z0..z1 {
            if (view.block)(x, y, z).is_some() {
                continue;
            }
            let mut wall = CollisionBox {
                min: [f64::from(x), sweep.min[1] - 1., f64::from(z)],
                max: [f64::from(x + 1), sweep.max[1] + 1., f64::from(z + 1)],
            };
            // A neighbouring chunk may have unloaded while the body's edge
            // overlapped it. Allow retreat, but no further penetration.
            if start.intersects(&wall) {
                for i in [0, 2] {
                    let center = (start.min[i] + start.max[i]) * 0.5;
                    if wall.min[i] > center {
                        wall.min[i] = start.max[i];
                    } else if wall.max[i] <= center {
                        wall.max[i] = start.min[i];
                    }
                }
            }
            shapes.push(wall);
        }
    }
    Ok(shapes)
}

// FloatGoal only needs depth. A reduced registry can use this for travel
// as well when liquid metadata is available but the flow table is absent.
fn fluid_depths(view: &mut View<'_>, bounds: CollisionBox) -> io::Result<[f64; 2]> {
    let [x0, y0, z0] = cell(bounds.min.map(|v| v + 0.001));
    let [x1, y1, z1] = bounds.max.map(|v| (v - 0.001).ceil() as i32);
    let mut depths = [0.0f64; 2];
    for x in x0..x1 {
        for y in y0..y1 {
            for z in z0..z1 {
                let Some((name, height)) = view.fluid([x, y, z])? else {
                    continue;
                };
                let full = view
                    .fluid([x, y + 1, z])?
                    .is_some_and(|(above, _)| above == name);
                let top = f64::from(y) + if full { 1. } else { f64::from(height) };
                let i = usize::from(name == "lava");
                if top >= bounds.min[1] + 0.001 {
                    depths[i] = depths[i].max(top - bounds.min[1]);
                }
            }
        }
    }
    Ok(depths)
}

// Mob.setSpeed also sets zza. The goal supplies the local direction and
// MoveControl sets its magnitude after LivingEntity.applyInput has run.
fn accelerate(
    pose: &mut EntityPose,
    input: [f32; 2],
    speed: f32,
    vertical: f32,
    acceleration: f32,
) {
    let [mut x, mut z] = input.map(|v| f64::from(v * speed));
    let mut y = f64::from(vertical);
    let length = x * x + y * y + z * z;
    if length < 1.0e-7 {
        return;
    }
    if length > 1. {
        x /= length.sqrt();
        y /= length.sqrt();
        z /= length.sqrt();
    }
    x *= f64::from(acceleration);
    z *= f64::from(acceleration);
    let (sin, cos) = sin_cos_degrees(pose.rotation[0]);
    pose.motion[0] += x * f64::from(cos) - z * f64::from(sin);
    pose.motion[1] += y * f64::from(acceleration);
    pose.motion[2] += z * f64::from(cos) + x * f64::from(sin);
}

fn climbable(view: &mut View<'_>, pos: [f64; 3]) -> io::Result<bool> {
    let [x, y, z] = cell(pos);
    let Some((state, _)) = view.at([x, y, z])? else {
        return Ok(false);
    };
    if state.name.ends_with("_trapdoor") && state.pairs().any(|p| p == ("open", "true")) {
        let facing = state.pairs().find(|(k, _)| *k == "facing");
        return Ok(view.at([x, y - 1, z])?.is_some_and(|(below, _)| {
            below.name == "minecraft:ladder" && below.pairs().any(|p| Some(p) == facing)
        }));
    }
    Ok(matches!(
        state.name.as_str(),
        "minecraft:ladder"
            | "minecraft:vine"
            | "minecraft:scaffolding"
            | "minecraft:weeping_vines"
            | "minecraft:weeping_vines_plant"
            | "minecraft:twisting_vines"
            | "minecraft:twisting_vines_plant"
            | "minecraft:cave_vines"
            | "minecraft:cave_vines_plant"
    ))
}

fn block_speed_factor(view: &mut View<'_>, pos: [f64; 3]) -> io::Result<f32> {
    let here = view.at(cell(pos))?;
    let factor = here.map_or(1., |(_, meta)| meta.speed_factor);
    if factor != 1.
        || here.is_some_and(|(state, _)| {
            matches!(
                state.name.as_str(),
                "minecraft:water" | "minecraft:bubble_column"
            )
        })
    {
        return Ok(factor);
    }
    Ok(view
        .at(below(pos))?
        .map_or(1., |(_, meta)| meta.speed_factor))
}

#[cfg(test)]
fn move_body(
    view: &mut View<'_>,
    bounds: CollisionBox,
    pose: &mut EntityPose,
    gravity: f64,
    mob: &Mob,
) -> io::Result<bool> {
    move_with_lids(view, bounds, pose, gravity, mob, &[], None).map(|(horizontal, _)| horizontal)
}

fn cobweb_drag(weaving: bool) -> [f32; 3] {
    if weaving {
        [0.5, 0.25, 0.5]
    } else {
        [0.25, 0.05, 0.25]
    }
}

fn stuck_drag(view: &mut View<'_>, bounds: CollisionBox, mob: &Mob) -> io::Result<Option<[f32; 3]>> {
    let cobweb = !mob.kind.spider() && !matches!(mob.kind, Kind::Shulker | Kind::Vex);
    let berries = super::environment::slowed_by_berries(mob.kind);
    let mut drag = None;
    let [x0, y0, z0] = bounds.min.map(|v| (v + 1e-5).floor() as i32);
    let [x1, y1, z1] = bounds.max.map(|v| (v - 1e-5).floor() as i32);
    for y in y0..=y1 {
        for z in z0..=z1 {
            for x in x0..=x1 {
                match view.at([x, y, z])?.map(|(state, _)| state.name.as_str()) {
                    Some("minecraft:cobweb") if cobweb => {
                        return Ok(Some(cobweb_drag(mob.effects.get(Effect::Weaving).is_some())));
                    }
                    Some("minecraft:sweet_berry_bush") if berries => {
                        drag = Some([0.8, 0.75, 0.8]);
                    }
                    _ => {}
                }
            }
        }
    }
    Ok(drag)
}

fn move_with_lids(
    view: &mut View<'_>,
    bounds: CollisionBox,
    pose: &mut EntityPose,
    gravity: f64,
    mob: &Mob,
    lids: &[CollisionBox],
    border: Option<[[f64; 2]; 2]>,
) -> io::Result<(bool, Option<[i32; 3]>)> {
    const SPAN: f64 = 16.;
    let step_height = mob.effective_step_height();
    // Jump Boost 255 yields 26.02 blocks, multiplied by 1.4285 on a dash.
    let max_rise = if mob.kind.camel() { 38. } else { 27. };
    let mut delta = pose.motion;
    // Bound strip scans even when repeated impulses or custom movement
    // attributes have accumulated an extreme horizontal component.
    for axis in [0, 2] {
        delta[axis] = crate::drops::motion::finite_or_zero(delta[axis]).clamp(-1024., 1024.);
        pose.motion[axis] = delta[axis];
    }
    // Modified jump strength, gravity and drag can exceed the ordinary
    // vertical scan budget. Keep each owner scan bounded for those mobs.
    let custom_vertical = [Key::Jump, Key::Gravity, Key::Drag, Key::Bounce]
        .into_iter()
        .any(|key| mob.attributes.has(key));
    let (fall, max_rise) = if custom_vertical {
        (64., 64.)
    } else {
        (SPAN, max_rise)
    };
    if custom_vertical && delta[1].is_finite() {
        delta[1] = delta[1].clamp(-fall, max_rise);
        pose.motion[1] = delta[1];
    }
    if !delta.into_iter().all(f64::is_finite) || !(-fall..=max_rise).contains(&delta[1]) {
        return Err(invalid("mob movement exceeds collision budget"));
    }
    // Entity.move consumes a previous tick's makeStuckInBlock exactly
    // once. The displacement is scaled, but no old impulse survives.
    let drag = if mob.brain.powder_drag {
        Some([0.9f32, 1.5, 0.9])
    } else {
        stuck_drag(view, bounds, mob)?
    };
    if let Some(drag) = drag {
        for (component, scale) in delta.iter_mut().zip(drag) {
            *component *= f64::from(scale);
        }
        pose.motion = [0.; 3];
    }
    let walls = border_obstacles(border, pose.pos, bounds.swept(delta));
    let mut obstacles = |start, sweep| {
        let mut shapes = obstacles(view, start, sweep, mob, lids)?;
        shapes.extend(walls.iter().filter(|wall| wall.intersects(&sweep)).copied());
        Ok::<_, io::Error>(shapes)
    };
    let movement = if delta[0].abs().max(delta[2].abs()) <= SPAN {
        let mut sweep = bounds.swept(delta);
        sweep.max[1] = sweep.max[1].max(bounds.max[1] + f64::from(step_height));
        let shapes = obstacles(bounds, sweep)?;
        move_with_step(bounds, delta, &shapes, pose.grounded, step_height)
    } else {
        // Many pushes can accumulate on one mob. Scan short strips in collide's
        // axis order, stopping each axis at the first obstacle or unloaded edge.
        // Gravity, stepping and drag still apply once for the entire movement.
        use crate::physics::{collide, step_heights};
        let axes = if delta[0].abs() < delta[2].abs() {
            [2, 0]
        } else {
            [0, 2]
        };
        let mut scan = |body: CollisionBox, dy: f64, mut steps: Option<&mut Vec<f32>>| {
            let vertical = [0., dy, 0.];
            let shapes = obstacles(body, body.swept(vertical))?;
            let mut moved = collide(body, vertical, &shapes);
            let base = if dy < 0. && moved[1] != dy {
                body.translated(moved)
            } else {
                body
            };
            for axis in axes {
                while moved[axis] != delta[axis] {
                    let start = body.translated(moved);
                    let remaining = delta[axis] - moved[axis];
                    let mut part = [0.; 3];
                    part[axis] = remaining.clamp(-SPAN, SPAN);
                    let mut sweep = start.swept(part);
                    if steps.is_some() {
                        sweep.min[1] = sweep.min[1].min(base.min[1]);
                        sweep.max[1] = sweep.max[1].max(base.max[1] + f64::from(step_height));
                    }
                    let shapes = obstacles(start, sweep)?;
                    if let Some(heights) = steps.as_mut() {
                        heights.extend(step_heights(base, &shapes, step_height, moved[1] as f32));
                    }
                    let clipped = collide(start, part, &shapes)[axis];
                    moved[axis] += clipped;
                    if clipped != part[axis] || remaining.abs() <= SPAN {
                        break;
                    }
                }
            }
            Ok::<_, io::Error>(moved)
        };
        let mut steps = Vec::new();
        let mut moved = scan(bounds, delta[1], Some(&mut steps))?;
        let landed = delta[1] < 0. && moved[1] != delta[1];
        if (pose.grounded || landed) && axes.iter().any(|&i| moved[i] != delta[i]) {
            let base = bounds.translated([0., if landed { moved[1] } else { 0. }, 0.]);
            steps.sort_unstable_by(f32::total_cmp);
            steps.dedup();
            let distance = |[x, _, z]: [f64; 3]| x * x + z * z;
            for step in steps {
                let mut candidate = scan(base, f64::from(step), None)?;
                if distance(candidate) > distance(moved) {
                    candidate[1] += base.min[1] - bounds.min[1];
                    moved = candidate;
                    break;
                }
            }
        }
        moved
    };
    let length = |v: [f64; 3]| v.into_iter().map(|n| n * n).sum::<f64>();
    if length(movement) > EPSILON || length(delta) - length(movement) < EPSILON {
        for (n, shift) in pose.pos.iter_mut().zip(movement) {
            *n += shift;
        }
    }
    let [x, y, z] = pose.pos;
    let factor = block_speed_factor(view, pose.pos)?;
    let factor = factor + mob.custom_value(Key::Movement).unwrap_or(0.) as f32 * (1. - factor);
    let bounce = mob.custom_value(Key::Bounce).unwrap_or(0.);
    let mut horizontal = false;
    for i in [0, 2] {
        if (movement[i] - delta[i]).abs() >= f64::from(1.0e-5f32) {
            horizontal = true;
            pose.motion[i] = if bounce == 0. {
                0.
            } else {
                -bounce * pose.motion[i]
            };
        }
        pose.motion[i] *= f64::from(factor);
    }
    let vertical = movement[1] != delta[1];
    pose.grounded = vertical && delta[1] < 0.;
    let contact = cell([x, y - f64::from(0.2f32), z]);
    let mut bounced = horizontal && bounce > 0.;
    if vertical {
        pose.motion[1] = 0.;
        let restitution = if mob.brain.powder_drag {
            0.
        } else if !pose.grounded {
            bounce
        } else if -delta[1] > gravity {
            view.at(contact)?.map_or(0., |(state, _)| {
                crate::drops::motion::landing_restitution(&state.name, 1., bounce)
            })
        } else {
            0.
        };
        if restitution > 0. {
            let portion = movement[1] / delta[1];
            let drag = 1. + portion * (f64::from(mob.travel_friction(Key::Drag, DRAG)) - 1.);
            pose.motion[1] = (portion * gravity - delta[1]) * drag * restitution;
            bounced = true;
        }
    }
    Ok((horizontal, bounced.then_some(contact)))
}

impl Mob {
    pub(super) fn effective_step_height(&self) -> f32 {
        self.custom_value(Key::Step)
            .map_or_else(|| self.default_step(), |n| n as f32)
    }
}

fn free_exit(
    view: &mut View<'_>,
    pose: EntityPose,
    mob: &Mob,
    lids: &[CollisionBox],
    border: Option<[[f64; 2]; 2]>,
) -> io::Result<bool> {
    let [x, y, z] = pose.motion;
    let bounds = mob.body(pose.pos);
    let target = bounds.translated([x, y + f64::from(STEP) - pose.pos[1] + mob.pose.pos[1], z]);
    if !border_obstacles(border, pose.pos, target).is_empty()
        || !obstacles(view, bounds, target, mob, lids)?.is_empty()
    {
        return Ok(false);
    }
    let [x0, y0, z0] = cell(target.min);
    let [x1, y1, z1] = target.max.map(|v| v.ceil() as i32);
    for x in x0..x1 {
        for y in y0..y1 {
            for z in z0..z1 {
                if view.fluid([x, y, z])?.is_some() {
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}

impl Mob {
    pub(crate) fn immersion(
        &self,
        registry: &RegistrySnapshot,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
    ) -> [f64; 2] {
        let mut view = Blocks { registry, block };
        fluid_depths(&mut view, self.body(self.pose.pos)).unwrap_or_default()
    }

    fn travel_friction(&self, key: Key, original: f32) -> f32 {
        if self.filled_sulfur_cube() {
            (1. - (1. - original) * self.custom_value(key).unwrap_or(1.) as f32).clamp(0., 1.)
        } else {
            self.attributes.friction(key, original)
        }
    }

    #[cfg(test)]
    pub fn travel(
        &mut self,
        registry: &RegistrySnapshot,
        fluids: Option<&Fluids>,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        input: [f32; 2],
        jump: bool,
    ) -> io::Result<()> {
        self.travel_among_lids(registry, fluids, block, input, jump, &[], None, None)
            .map(|_| ())
    }

    // Entity.move(SHULKER_BOX) changes position without adding a
    // knockback impulse. Reuse the same unloaded faces as normal travel.
    pub(crate) fn push_lid(
        &mut self,
        registry: &RegistrySnapshot,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        delta: [f64; 3],
        lids: &[CollisionBox],
    ) -> io::Result<()> {
        let body = self.body(self.pose.pos);
        let mut sweep = body.swept(delta);
        let step = self.custom_value(Key::Step).map_or(STEP, |n| n as f32);
        sweep.max[1] += f64::from(step);
        let mut view = Blocks { registry, block };
        let shapes = obstacles(&mut view, body, sweep, self, lids)?;
        let moved = move_with_step(body, delta, &shapes, self.pose.grounded, step);
        for (i, shift) in moved.into_iter().enumerate() {
            self.pose.pos[i] += shift;
            if (shift - delta[i]).abs() > EPSILON {
                self.pose.motion[i] = 0.;
            }
        }
        Ok(())
    }

    /// FlyingMoveControl: 90-degree yaw limit, 20-degree pitch limit.
    /// WAIT zeros both controls without restoring gravity on a hovering mob.
    pub(crate) fn fly_to(&mut self, target: Option<([f64; 3], f32)>) -> [f32; 2] {
        use super::behavior::{aim_degrees, turn_delta};
        self.brain.flight = [0.; 2];
        if self.kind == Kind::Parrot {
            self.brain.hovering = false;
        }
        let Some((point, modifier)) = target else {
            return [0.; 2];
        };
        self.brain.hovering = true;
        let [dx, dy, dz] = std::array::from_fn(|i| point[i] - self.pose.pos[i]);
        if dx * dx + dy * dy + dz * dz < f64::from(2.5000003e-7f32) {
            return [0.; 2];
        }
        let yaw = aim_degrees(dz, dx) - 90.;
        let pitch = -aim_degrees(dy, dx.hypot(dz));
        let speed = modifier
            * if self.pose.grounded {
                self.movement_speed()
            } else if let Some(speed) = self.custom_value(crate::attributes::Key::FlyingSpeed) {
                speed as f32
            } else if self.kind == Kind::Allay {
                0.1
            } else if self.kind == Kind::Parrot {
                0.4
            } else {
                0.6
            };
        self.pose.rotation[0] += turn_delta(self.pose.rotation[0], yaw, 90.);
        let limit = if self.kind == Kind::Parrot { 10. } else { 20. };
        self.pose.rotation[1] += turn_delta(self.pose.rotation[1], pitch, limit);
        self.brain.head_yaw = self.pose.rotation[0];
        self.brain.flight = [speed, if dy > 0. { speed } else { -speed }];
        [0., 1.]
    }

    pub(crate) fn travel_among_lids(
        &mut self,
        registry: &RegistrySnapshot,
        fluids: Option<&Fluids>,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        input: [f32; 2],
        jump: bool,
        lids: &[CollisionBox],
        border: Option<[[f64; 2]; 2]>,
        owner: Option<&crate::scheduler::TickWorld>,
    ) -> io::Result<Option<[i32; 3]>> {
        let mut pose = self.pose;
        pose.validate()?;
        let [x, y, z] = cell(pose.pos);
        if block(x, y.clamp(-64, 319), z).is_none() {
            return Ok(None);
        }
        let mut view = Blocks { registry, block };
        let bounds = self.body(pose.pos);
        let [water, lava] = if let Some(table) = fluids {
            let contact = view.contact(table, bounds, self.eyes()[1])?;
            if !self.brain.drowned.swimming
                && !self.kind.aquatic()
                && !matches!(self.kind, Kind::Frog | Kind::Turtle)
            {
                pose.motion = contact.push(pose.motion, false, table.fast_lava());
            }
            [
                contact.depth(FluidKind::Water),
                contact.depth(FluidKind::Lava),
            ]
        } else {
            fluid_depths(&mut view, bounds)?
        };
        let in_liquid = water > 0. || lava > 0.;
        // LivingEntity.shouldTravelInFluid checks the feet cell, even
        // if only the outer edge of the body touches the fluid.
        let strider = self.kind == Kind::Strider;
        let wet =
            in_liquid && !(strider && view.fluid([x, y, z])?.is_some_and(|(f, _)| f == "lava"));
        let threshold = self.fluid_jump_threshold();
        for n in &mut pose.motion {
            if n.abs() < 0.003 {
                *n = 0.;
            }
        }
        let ground = view.at(below(pose.pos))?;
        let input = if pose.grounded && self.kind.camel() && self.camel.locked {
            pose.motion[0] = 0.;
            pose.motion[2] = 0.;
            [0.; 2]
        } else {
            input
        };
        let powder_jump = !in_liquid && self.powder_snow_jump(&mut view, [x, y, z])?;
        let jump = jump || powder_jump;
        let mut delay = self.brain.jump_delay.saturating_sub(1);
        if self.kind.nautilus() && self.brain.controlled && self.horse.jump_pending > 0. {
            let amount = std::mem::take(&mut self.horse.jump_pending);
            if self.nautilus.dash == 0
                && let Some(seat) = self.front_rider()
                && let Some([yaw, pitch]) = *seat.steering.lock().unwrap()
            {
                let power = f64::from((if water > 0. { 1.2f32 } else { 0.5 }) * amount)
                    * self.speed_attribute()
                    * f64::from(block_speed_factor(&mut view, pose.pos)?);
                let (sy, cy) = sin_cos_degrees(yaw);
                let (sp, cp) = sin_cos_degrees(pitch);
                for (speed, component) in pose.motion.iter_mut().zip([-sy * cp, -sp, cy * cp]) {
                    *speed += f64::from(component) * power;
                }
                self.nautilus.dash = 40;
                self.brain.impulse_revision = self.brain.impulse_revision.wrapping_add(1);
            }
        }
        if self.kind.horse_family()
            && self.brain.controlled
            && pose.grounded
            && self.horse.jump_pending > 0.
        {
            // AbstractHorse.executeRidersJump scales the base impulse before
            // multiplying by the block jump factor and adding Jump Boost.
            let amount = std::mem::take(&mut self.horse.jump_pending);
            let mut factor = view.at([x, y, z])?.map_or(1., |(_, meta)| meta.jump_factor);
            if factor == 1. {
                factor = ground.map_or(1., |(_, meta)| meta.jump_factor);
            }
            if self.kind.camel() {
                // Camel.executeRidersJump adds both impulses to the current
                // motion and uses the speed attribute before the sprint bonus.
                let speed = block_speed_factor(&mut view, pose.pos)?;
                let power =
                    f64::from(22.2222f32 * amount) * self.speed_attribute() * f64::from(speed);
                let (sin, cos) = sin_cos_degrees(pose.rotation[0]);
                let norm = f64::from(sin).hypot(f64::from(cos));
                pose.motion[0] -= power * f64::from(sin) / norm;
                pose.motion[2] += power * f64::from(cos) / norm;
                pose.motion[1] +=
                    f64::from(1.4285f32 * amount) * f64::from(self.jump_power(factor));
                self.camel.cooldown = 55;
                self.camel.dashing = true;
            } else {
                pose.motion[1] = f64::from(
                    self.custom_value(crate::attributes::Key::Jump)
                        .unwrap_or(self.horse.jump) as f32
                        * amount
                        * factor
                        + 0.1 * self.effects.level(Effect::JumpBoost) as f32,
                );
            }
            if !self.kind.camel() && input[1] > 0. {
                let (sin, cos) = sin_cos_degrees(pose.rotation[0]);
                pose.motion[0] -= f64::from(0.4 * sin * amount);
                pose.motion[2] += f64::from(0.4 * cos * amount);
            }
            self.brain.impulse_revision = self.brain.impulse_revision.wrapping_add(1);
            delay = 0;
        } else if !jump {
            delay = 0;
        } else if in_liquid && (!pose.grounded || water.max(lava) > threshold) {
            if let Kind::MagmaCube(size) = self.kind
                && lava > 0.
                && water == 0.
            {
                // MagmaCube.jumpInLiquid replaces the vertical component in lava.
                pose.motion[1] = f64::from(0.22f32 + 0.05 * f32::from(size));
            } else {
                let fluid = if water > 0. {
                    FluidBuoyancy::Water
                } else {
                    FluidBuoyancy::Lava
                };
                pose.motion = fluid.swim_up(pose.motion);
            }
        } else if pose.grounded && delay == 0 {
            let mut factor = view.at([x, y, z])?.map_or(1., |(_, meta)| meta.jump_factor);
            if factor == 1. {
                factor = ground.map_or(1., |(_, meta)| meta.jump_factor);
            }
            let power = self.jump_power(factor);
            pose.motion[1] = if let Kind::MagmaCube(size) = self.kind {
                f64::from(power + 0.1 * f32::from(size))
            } else {
                pose.motion[1].max(f64::from(power))
            };
            if self.kind == Kind::Rabbit {
                if pose.motion[0].powi(2) + pose.motion[2].powi(2) < 0.01 {
                    // Rabbit.jumpFromGround supplies a vertical component to
                    // moveRelative. Normalize the full vector before yaw.
                    let y = if self.baby() { 0.5f64 } else { 1.5 };
                    let impulse = f64::from(0.1f32) / y.hypot(1.);
                    let (sin, cos) = sin_cos_degrees(pose.rotation[0]);
                    pose.motion[0] -= f64::from(sin) * impulse;
                    pose.motion[1] += y * impulse;
                    pose.motion[2] += f64::from(cos) * impulse;
                }
                self.rabbit.jumps = self.rabbit.jumps.wrapping_add(1);
            }
            delay = 10;
        }

        if powder_jump && !pose.grounded {
            pose.motion[1] = pose.motion[1].max(0.2);
        }

        let flying = matches!(self.kind, Kind::Bee | Kind::Allay | Kind::Parrot);
        let swimming = water > 0. && self.brain.drowned.swimming;
        let speed = if swimming {
            self.brain.drowned.speed
        } else if self.kind.fish()
            || matches!(self.kind, Kind::Axolotl | Kind::Dolphin)
            || (self.kind.nautilus() && !self.brain.controlled)
        {
            self.fish.speed
        } else if self.kind.guardian() {
            self.brain.guardian.speed
        } else if flying {
            self.brain.flight[0]
        } else {
            self.movement_speed()
        };
        let friction = if pose.grounded {
            self.travel_friction(Key::Friction, ground.map_or(0.6, |(_, meta)| meta.friction))
        } else {
            1.
        };
        let water_efficiency = if water > 0. {
            self.custom_value(Key::Water).unwrap_or(0.) as f32
                * if pose.grounded { 1. } else { 0.5 }
        } else {
            0.
        };
        let acceleration = if self.kind == Kind::HappyGhast {
            self.custom_value(Key::FlyingSpeed).unwrap_or(0.05) as f32 * 5. / 3.
        } else if swimming || water > 0. && self.kind.fish() {
            0.01
        } else if !wet && self.kind == Kind::Allay
            || water > 0.
                && (self.kind.nautilus()
                    || matches!(self.kind, Kind::Axolotl | Kind::Frog | Kind::Dolphin))
        {
            speed
        } else if water > 0. && (self.kind.guardian() || self.kind == Kind::Turtle) {
            0.1
        } else if !wet && !pose.grounded && self.brain.controlled {
            // LivingEntity.getFlyingSpeed when controlled by a player.
            speed * 0.1
        } else if water_efficiency > 0. {
            0.02 + (speed - 0.02) * water_efficiency
        } else if wet || !pose.grounded {
            0.02
        } else if f64::from(friction) > 0.6 {
            speed * (0.21600002 / (friction * friction * friction))
        } else {
            speed
        };
        // Mob.setSpeed scales MoveControl input, but travelRidden supplies
        // its own unscaled forward vector.
        // STRAFE also overwrites both relative inputs after setting speed.
        let magnitude = if self.brain.controlled
            || self.brain.bow.strafing > 0
            || self.kind.nautilus()
            || matches!(self.kind, Kind::Axolotl | Kind::Tadpole | Kind::Bat)
        {
            1.
        } else {
            speed
        };
        // HappyGhast.getRiddenInput scales the entire vector before
        // travelFlying, including the additional lift while jumping.
        let (magnitude, vertical) = if self.kind == Kind::HappyGhast && self.brain.controlled {
            let factor = 3.9f32 * self.custom_value(Key::FlyingSpeed).unwrap_or(0.05) as f32;
            (factor, self.brain.flight[1] * factor)
        } else {
            (magnitude, self.brain.flight[1])
        };
        accelerate(&mut pose, input, magnitude, vertical, acceleration);
        // Spider.onClimbable reads the previous tick's collision flag. It
        // is updated after travel in Spider.tick, even away from ladders.
        let spider = self.kind.spider();
        let on_climbable = if spider {
            self.brain.climbing
        } else {
            !wet && self.phantom.is_none()
                && !matches!(self.kind, Kind::Ghast | Kind::HappyGhast)
                && !self.kind.horse_family()
                && climbable(&mut view, pose.pos)?
        };
        if !wet && on_climbable {
            pose.motion = handle_on_climbable(pose.motion, false);
        }
        // Fluid travel snapshots gravity before moving. Air travel reads
        // it again after collision response, which may reverse the velocity.
        let slow = self.effects.get(Effect::SlowFalling).is_some();
        let lift = self.effects.level(Effect::Levitation);
        let base_gravity = self.custom_value(Key::Gravity).unwrap_or(GRAVITY);
        let gravity = EffectiveGravity {
            base: base_gravity,
            slow_falling: slow,
            no_gravity: self.no_gravity || self.phantom.is_some() || flying && self.brain.hovering,
        };
        let before_motion = pose.motion;
        let before = gravity.at(before_motion[1]);
        // Resolve the rider request in the same movement slot as travel.
        // Forces above and drag below still run once on the owner.
        let mut client_moved = false;
        if let Some(seat) = self.front_rider().filter(|_| {
            self.health > 0.
                && self.mob_passenger().is_none()
                && self.brain.cart.is_none()
                && self.brain.mob_mount.is_none()
                && if self.kind == Kind::HappyGhast {
                    self.horse.armor.is_some() && self.brain.ghast.still == 0
                } else if self.kind.equine() || self.kind.nautilus() {
                    self.saddle.is_some()
                } else {
                    self.brain.controlled && self.saddle.is_some()
                }
        }) {
            client_moved = seat
                .vehicle_move
                .lock()
                .unwrap()
                .apply(&mut pose, bounds, |sweep| {
                    let [x0, _, z0] = sweep.min.map(|n| n.floor() as i32 >> 4);
                    let [x1, _, z1] = sweep.max.map(|n| (n.ceil() as i32 - 1) >> 4);
                    let y = (bounds.min[1].floor() as i32).clamp(-64, 319);
                    if owner.is_some_and(|live| {
                        !live.owns_area(ChunkPos::new(x0, z0), ChunkPos::new(x1, z1))
                    }) || !(x0..=x1)
                        .all(|x| (z0..=z1).all(|z| block(x << 4, y, z << 4).is_some()))
                    {
                        return Ok(None);
                    }
                    let mut shapes = obstacles(&mut view, bounds, sweep, self, lids)?;
                    shapes.extend(border_obstacles(border, self.pose.pos, sweep));
                    Ok(Some(shapes))
                })?;
            if client_moved {
                self.brain.head_yaw = pose.rotation[0];
            }
        }
        let (horizontal, bounce) = if client_moved {
            (false, None)
        } else {
            move_with_lids(&mut view, bounds, &mut pose, before, self, lids, border)?
        };
        self.brain.powder_drag = false;
        if let Some(phantom) = &mut self.phantom {
            // Phantom.travel uses LivingEntity.travelFlying with no
            // relative input. Only the move controller supplies velocity.
            phantom.collision = horizontal;
            let drag = if water > 0. {
                WATER_DRAG as f32
            } else if lava > 0. {
                LAVA_DRAG as f32
            } else {
                AIR_DRAG as f32
            };
            pose.motion = pose.motion.map(|v| v * f64::from(drag));
            pose.validate()?;
            self.pose = pose;
            return Ok(bounce);
        }
        if self.kind.squid() {
            self.finish_squid(
                &mut pose,
                water > 0.,
                lift,
                if self.no_gravity { 0. } else { base_gravity },
            );
            pose.validate()?;
            self.pose = pose;
            return Ok(bounce);
        }
        if let Some(ravager) = &mut self.ravager {
            ravager.collided = horizontal;
        }
        if self.kind == Kind::Rabbit {
            self.rabbit.collided = horizontal;
        }
        if self.kind == Kind::Vindicator
            && let Some(goal) = self.brain.march.as_deref_mut()
        {
            goal.horizontal_collision = horizontal;
        }
        let can_climb = if wet {
            water > 0. && horizontal
        } else {
            horizontal || jump
        };
        let climbing = if spider {
            on_climbable
        } else {
            !matches!(self.kind, Kind::Ghast | Kind::HappyGhast)
                && !self.kind.horse_family()
                && climbable(&mut view, pose.pos)?
        };
        let climb_snow = !wet && self.brain.in_powder_snow && self.walks_on_powder_snow();
        if powder_jump {
            if view
                .at(cell(pose.pos))?
                .is_some_and(|(state, _)| state.name == "minecraft:powder_snow")
            {
                pose.motion[1] = pose.motion[1].max(0.2);
            }
        } else if can_climb && (climbing || climb_snow) {
            pose.motion[1] = 0.2;
        }
        if matches!(self.kind, Kind::Allay | Kind::Ghast | Kind::HappyGhast) {
            // LivingEntity.travelFlying has no gravity,
            // and the same drag on all axes even at the surface of a liquid.
            let drag = if water > 0. {
                WATER_DRAG as f32
            } else if lava > 0. {
                LAVA_DRAG as f32
            } else {
                AIR_DRAG as f32
            };
            pose.motion = pose.motion.map(|v| v * f64::from(drag));
        } else if water > 0. && self.kind == Kind::Turtle {
            pose.motion = pose.motion.map(|v| v * 0.9);
            if !self.turtle.as_ref().is_some_and(|t| {
                t.going_home
                    && (0..3)
                        .map(|axis| (pose.pos[axis] - f64::from(t.home[axis]) - 0.5).powi(2))
                        .sum::<f64>()
                        < 400.
            }) {
                pose.motion[1] -= 0.005;
            }
        } else if swimming
            || water > 0.
                && (self.kind.nautilus()
                    || matches!(self.kind, Kind::Axolotl | Kind::Frog | Kind::Dolphin))
        {
            pose.motion = pose.motion.map(|n| n * 0.9);
            if self.kind == Kind::Dolphin && self.brain.prey.is_none() {
                pose.motion[1] -= 0.005;
            }
        } else if water > 0. && self.kind.fish() {
            pose.motion = pose.motion.map(|n| n * 0.9);
            pose.motion[1] -= 0.005;
        } else if water > 0. && self.kind.guardian() {
            // Guardian.travelInWater sinks only between swims and beams.
            pose.motion = pose.motion.map(|n| n * 0.9);
            if !self.brain.guardian.moving && self.brain.prey.is_none() {
                pose.motion[1] -= 0.005;
            }
        } else if wet {
            let travel = Travel {
                velocity: before_motion,
                gravity,
                ..Travel::default()
            };
            let surface_exit = horizontal && free_exit(&mut view, pose, self, lids, border)?;
            let resolve = |_| {
                let mut velocity = pose.motion;
                if !surface_exit && (water > 0. || lava <= threshold) {
                    // The live mob integrator historically widens vanilla's float drag.
                    velocity[1] *= f64::from(WATER_DRAG as f32) / WATER_DRAG;
                }
                Motion {
                    velocity,
                    horizontal_collision: horizontal,
                    surface_exit,
                }
            };
            if water > 0. {
                let grace = self.kind == Kind::SkeletonHorse
                    || self.effects.get(Effect::DolphinsGrace).is_some();
                let drag = if grace {
                    0.96f32
                } else {
                    WATER_DRAG as f32 + (0.54600006 - WATER_DRAG as f32) * water_efficiency
                };
                let vertical = travel_in_water(travel, Water::default(), resolve)[1];
                pose.motion = [
                    pose.motion[0] * f64::from(drag),
                    vertical,
                    pose.motion[2] * f64::from(drag),
                ];
            } else {
                pose.motion = travel_in_lava(travel, lava <= threshold, resolve);
            }
            if surface_exit {
                pose.motion[1] = f64::from(0.3f32);
            }
        } else {
            // LongJump discards friction but still receives post-collision gravity.
            let discard_friction = self.breeze_jumping()
                || self.goat.as_ref().is_some_and(|g| g.airborne)
                || self.frog.as_ref().is_some_and(|f| f.pose == 6);
            if !discard_friction {
                for i in [0, 2] {
                    pose.motion[i] *=
                        f64::from(friction * self.travel_friction(Key::Drag, AIR_DRAG as f32));
                }
            }
            // LivingEntity.travelInAir adjusts the post-collision motion.
            // Levitation replaces gravity, even when Slow Falling is active.
            let y = pose.motion[1];
            let vertical = if lift > 0 {
                y + (0.05 * f64::from(lift) - y) * 0.2
            } else {
                y - gravity.at(y)
            };
            // Bee.omnidirectionalAirMover applies horizontal air drag to Y.
            pose.motion[1] = if discard_friction {
                vertical
            } else {
                vertical
                    * f64::from(self.travel_friction(
                        Key::Drag,
                        if flying || self.filled_sulfur_cube() {
                            AIR_DRAG as f32
                        } else {
                            DRAG
                        },
                    ))
            };
        }
        // Strider.tick floats after ordinary travel. Use the base tick's
        // lava contact but the post-movement position for the surface test.
        if strider && lava > 0. {
            let [x, y, z] = cell(pose.pos);
            if above_lava(pose.pos[1], y)
                && view.fluid([x, y + 1, z])?.is_none_or(|(f, _)| f != "lava")
            {
                pose.grounded = true;
            } else {
                pose.motion = pose.motion.map(|n| n * 0.5);
                pose.motion[1] += 0.05;
            }
        }
        if wet && self.sulfur_archetypes().any(|data| data.buoyant) {
            let oscillation = f64::from(0.2 * (self.ticks as f32 * 0.4).sin());
            let immersion = water.max(lava) - self.dimensions()[1] * 0.2 + oscillation;
            pose.motion[1] += immersion.clamp(0., 1.) * f64::from(0.04f32);
        }
        if self.kind == Kind::Chicken && !pose.grounded && pose.motion[1] < 0. {
            pose.motion[1] *= 0.6;
        }
        pose.validate()?;
        self.pose = pose;
        self.brain.climbing = if spider { horizontal } else { climbing };
        if slow || lift > 0 || (spider && on_climbable && !wet) {
            self.fall_distance = 0.;
        }
        self.brain.jump_delay = delay;
        Ok(bounce)
    }
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn strider_walks_on_source_lava_and_rises_in_a_stack() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let air = registry.default_block_state("minecraft:air").unwrap();
    let solid = registry.default_block_state("minecraft:stone").unwrap();
    let lava = registry.default_block_state("minecraft:lava").unwrap();
    let pose = EntityPose {
        pos: [1.5, 64.75, 1.5],
        motion: [0., -0.4, 0.],
        ..Default::default()
    };
    let mut mob = Mob::with_uuid(1, [1; 16], Kind::Strider, pose, false);
    let pool = |_, y, _| {
        Some(match y {
            64 => lava,
            ..64 => solid,
            _ => air,
        })
    };
    mob.travel(&registry, None, &pool, [0.; 2], false)?;
    assert_eq!(mob.pose.pos[1], 64.5);
    assert!(mob.pose.grounded);
    let warm = mob.movement_speed();
    mob.brain.cold = true;
    assert_eq!(
        mob.movement_speed(),
        (f64::from(warm) * (1. - f64::from(0.34f32))) as f32
    );
    let flowing = registry
        .block_state_id("minecraft:lava", &[("level", "1")])
        .unwrap();
    mob.pose = pose;
    mob.travel(
        &registry,
        None,
        &|x, y, z| {
            if y == 64 {
                Some(flowing)
            } else {
                pool(x, y, z)
            }
        },
        [0.; 2],
        false,
    )?;
    assert!(!mob.pose.grounded && mob.pose.pos[1] < 64.5);

    mob.pose = EntityPose {
        pos: [1.5, 64.5, 1.5],
        ..Default::default()
    };
    let deep = |_, y, _| Some(if y <= 65 { lava } else { air });
    mob.travel(&registry, None, &deep, [0.; 2], false)?;
    assert!(!mob.pose.grounded);
    assert_eq!(mob.pose.motion[1], 0.05 - 0.5 * GRAVITY * f64::from(DRAG));
    for _ in 0..120 {
        mob.travel(&registry, None, &deep, [0.; 2], false)?;
    }
    assert!(mob.pose.grounded && mob.pose.pos[1] == 65.5);

    // Cross one solid block to reach the closest exposed lava surface.
    let shore = |x, y, z| {
        if y == 64 && x < 3 {
            Some(solid)
        } else {
            pool(x, y, z)
        }
    };
    mob.pose = EntityPose {
        pos: [1.5, 65., 1.5],
        grounded: true,
        ..Default::default()
    };
    let (input, jump, _) = mob.steer(&registry, &shore, &[], None);
    assert_eq!((input, jump), ([0., 1.], false));
    assert_eq!(mob.brain.path.first(), Some(&[3, 64, 1]));
    Ok(())
}

#[test]
fn young_farm_animals_change_bounds_eyes_and_death_rewards() {
    use crate::random::XoroshiroRandomSource;
    let mut random = XoroshiroRandomSource::new(7);
    for (kind, height, eyes) in [
        (Kind::Cow, 0.7f32, 0.69f32),
        (Kind::Pig, 0.45, 0.40625),
        (Kind::Chicken, 0.4, 0.28125),
        (Kind::Sheep, 0.65, 0.65625),
    ] {
        let mut mob = Mob::with_uuid(1, [1; 16], kind, EntityPose::default(), false);
        mob.age = -1;
        assert_eq!(mob.body([0.; 3]).max[1], f64::from(height));
        assert_eq!(mob.eye_height(), f64::from(eyes));
        assert_eq!(mob.fluid_jump_threshold() == 0., kind == Kind::Chicken);
        let (items, xp) = mob
            .death_drops(
                &mut random,
                crate::mobs::LootCredit {
                    player_kill: true,
                    ..Default::default()
                },
                None,
            )
            .unwrap();
        assert!(items.is_empty());
        assert_eq!(xp, 0);

        mob.age = 0;
        assert_eq!(mob.body([0.; 3]), kind.body([0.; 3]));
        let (items, xp) = mob
            .death_drops(
                &mut random,
                crate::mobs::LootCredit {
                    player_kill: true,
                    ..Default::default()
                },
                None,
            )
            .unwrap();
        assert!(!items.is_empty());
        assert!((1..=3).contains(&xp));
    }
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn accumulated_pushes_stop_at_wall_and_unloaded_chunk() {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT).unwrap();
    let air = registry.default_block_state("minecraft:air").unwrap();
    let stone = registry.default_block_state("minecraft:stone").unwrap();
    // Both contacts occur in the third 16-block strip of the sweep.
    let block = |x, y, z| (z >= -32).then_some(if y < 64 || x == 36 { stone } else { air });
    let mut view = View {
        registry: &registry,
        block: &block,
    };
    let mut pose = EntityPose {
        pos: [0.5, 64., 0.5],
        motion: [48., -GRAVITY, -48.],
        ..Default::default()
    };
    let bounds = Kind::Cow.body(pose.pos);
    let mob = Mob::with_uuid(1, [1; 16], Kind::Cow, pose, false);
    assert!(move_body(&mut view, bounds, &mut pose, GRAVITY, &mob).unwrap());
    let stopped = Kind::Cow.body(pose.pos);
    assert_eq!(stopped.max[0], 36.);
    assert_eq!(stopped.min[2], -32.);
    assert_eq!(pose.pos[1], 64.);
    assert!(pose.grounded);
    assert_eq!(pose.motion, [0.; 3]);
}

#[test]
fn young_berries_scale_mob_displacement_and_leave_bees_and_foxes_free() -> io::Result<()> {
    let mut registry = crate::registry::terrain_registry(&["minecraft:sweet_berry_bush"]);
    let air = registry.default_block_state("minecraft:air").unwrap();
    let bush = registry.default_block_state("minecraft:sweet_berry_bush").unwrap();
    registry.test_block_property(bush, "age", "0");
    registry.test_block_shape(air, &[]);
    registry.test_block_shape(bush, &[]);
    let block = |x, y, z| Some(if [x, y, z] == [0, 64, 0] { bush } else { air });
    let mut view = View {
        registry: &registry,
        block: &block,
    };
    let start = EntityPose {
        pos: [0.5, 64., 0.5],
        motion: [0.25, -0.25, 0.125],
        ..Default::default()
    };
    for (kind, scale) in [
        (Kind::Cow, [0.8f32, 0.75, 0.8]),
        (Kind::Bee, [1.; 3]),
        (Kind::Fox, [1.; 3]),
    ] {
        let mob = Mob::with_uuid(1, [1; 16], kind, start, false);
        let mut pose = start;
        assert!(!move_body(
            &mut view,
            mob.body(start.pos),
            &mut pose,
            GRAVITY,
            &mob
        )?);
        let expected = std::array::from_fn(|i| {
            start.pos[i] + start.motion[i] * f64::from(scale[i])
        });
        assert_eq!(pose.pos, expected);
        assert_eq!(
            pose.motion,
            if kind == Kind::Cow { [0.; 3] } else { start.motion }
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn powder_snow_uses_mob_collision_context_and_consumes_stuck_motion() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let air = registry.default_block_state("minecraft:air").unwrap();
    let powder = registry
        .default_block_state("minecraft:powder_snow")
        .unwrap();
    let floor = |_, y, _| Some(if y == 64 { powder } else { air });
    let pose = EntityPose {
        pos: [0.5, 65.25, 0.5],
        motion: [0., -0.75, 0.],
        ..Default::default()
    };
    for (kind, distance, height) in [
        (Kind::Cow, 2.5, 64.5),
        (Kind::Cow, 2.6, 64. + f64::from(0.9f32)),
        (Kind::Endermite, 0., 65.),
        (Kind::Silverfish, 0., 65.),
        (Kind::Silverfish, 6., 64. + f64::from(0.9f32)),
    ] {
        let mut mob = Mob::with_uuid(1, [1; 16], kind, pose, false);
        mob.fall_distance = distance;
        mob.travel(&registry, None, &floor, [0.; 2], false)?;
        assert_eq!(mob.pose.pos[1], height);
        assert_eq!(mob.pose.grounded, height != 64.5);
        let start = mob.clone();
        mob.environment(&registry, None, &floor, &start, |_, _, _| unreachable!())?;
        assert_eq!(mob.fall_distance, 0.);
        assert_eq!(mob.brain.powder_drag, height < 65.);
        if height == 64.5 {
            mob.pose.motion = [0.25, -0.125, 0.];
            mob.travel(&registry, None, &floor, [0.; 2], false)?;
            assert_eq!(mob.pose.pos, [0.5 + 0.25 * f64::from(0.9f32), 64.3125, 0.5]);
            assert_eq!(mob.pose.motion, [0., -GRAVITY * f64::from(DRAG), 0.]);
            assert!(!mob.brain.powder_drag);
        }
    }
    Ok(())
}

#[test]
fn powder_snow_walking_uses_the_species_tag_and_leather_boots() -> io::Result<()> {
    use crate::player_data::Item;

    for kind in [Kind::Fox, Kind::Rabbit, Kind::Endermite, Kind::Silverfish] {
        let mob = Mob::with_uuid(1, [1; 16], kind, EntityPose::default(), false);
        assert!(mob.walks_on_powder_snow());
    }
    let mut cow = Mob::with_uuid(2, [2; 16], Kind::Cow, EntityPose::default(), false);
    assert!(!cow.walks_on_powder_snow());
    let mut slots = super::PluginEquipment::default();
    slots[2] = Some(Some(Item::new("minecraft:leather_boots", 1)?));
    cow.plugin_equipment = Some(Box::new(slots));
    assert!(cow.walks_on_powder_snow());
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn powder_snow_jump_climbs_from_inside_the_block() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let air = registry.default_block_state("minecraft:air").unwrap();
    let snow = registry
        .default_block_state("minecraft:powder_snow")
        .unwrap();
    let stone = registry.default_block_state("minecraft:stone").unwrap();
    let pose = EntityPose {
        pos: [0.5, 64.4, 0.5],
        ..Default::default()
    };
    let mut fox = Mob::with_uuid(1, [1; 16], Kind::Fox, pose, false);
    let mut cow = Mob::with_uuid(2, [2; 16], Kind::Cow, pose, false);
    for mob in [&mut fox, &mut cow] {
        for _ in 0..5 {
            let floor = |_, y, _| {
                Some(match y {
                    ..=63 => stone,
                    64 => snow,
                    _ => air,
                })
            };
            mob.travel(&registry, None, &floor, [0.; 2], false)?;
            let previous = mob.clone();
            mob.environment(&registry, None, &floor, &previous, |_, _, _| unreachable!())?;
        }
    }
    assert!(fox.pose.pos[1] >= 65.);
    assert!(cow.pose.pos[1] < 64.4);
    Ok(())
}

#[cfg(test)]
mod potion_tests {
    use super::*;
    use crate::mobs::Target;

    fn effect(kind: Effect, amplifier: u8) -> crate::brewing::Effect {
        crate::brewing::Effect {
            effect: kind.name().into(),
            duration: 100,
            amplifier,
            ambient: false,
            visible: true,
            icon: true,
            instant: false,
        }
    }

    #[test]
    fn cobweb_drag_factors_match_weaving() {
        assert_eq!(cobweb_drag(false), [0.25, 0.05, 0.25]);
        assert_eq!(cobweb_drag(true), [0.5, 0.25, 0.5]);
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn weaving_changes_cobweb_displacement_for_susceptible_mobs() -> io::Result<()> {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let web = registry.default_block_state("minecraft:cobweb").unwrap();
        let air = registry.default_block_state("minecraft:air").unwrap();
        let terrain = |x, y, z| Some(if (x, y, z) == (0, 64, 0) { web } else { air });
        let mut view = Blocks {
            registry: &registry,
            block: &terrain as &dyn Fn(i32, i32, i32) -> Option<u32>,
        };
        let start = EntityPose {
            pos: [0.5, 64.5, 0.5],
            motion: [0.5, -0.25, 0.5],
            ..Default::default()
        };
        for (kind, weaving, drag) in [
            (Kind::Zombie, false, [0.25f32, 0.05, 0.25]),
            (Kind::Zombie, true, [0.5f32, 0.25, 0.5]),
            (Kind::Spider, true, [1.; 3]),
            (Kind::Shulker, false, [1.; 3]),
            (Kind::Vex, false, [1.; 3]),
        ] {
            let mut mob = Mob::with_uuid(1, [1; 16], kind, start, false);
            if weaving {
                mob.effects.drink(&[effect(Effect::Weaving, 0)])?;
            }
            let mut pose = start;
            move_body(&mut view, mob.body(start.pos), &mut pose, GRAVITY, &mob)?;
            let expected = std::array::from_fn(|axis| {
                start.pos[axis] + start.motion[axis] * f64::from(drag[axis])
            });
            assert_eq!(pose.pos, expected);
        }
        Ok(())
    }

    #[test]
    fn mob_effects_modify_movement_and_jump_attributes() -> io::Result<()> {
        let mut mob = Mob::with_uuid(1, [1; 16], Kind::Zombie, EntityPose::default(), false);
        mob.effects.drink(&[effect(Effect::Speed, 1)])?;
        // Float values from the pinned Zombie AttributeMap and LivingEntity.
        assert_eq!(mob.movement_speed().to_bits(), 0x3ea4_dd2f);
        mob.effects
            .drink(&[effect(Effect::Slowness, 0), effect(Effect::JumpBoost, 1)])?;
        assert_eq!(mob.movement_speed().to_bits(), 0x3e8c_2268);
        assert_eq!(mob.jump_power(0.5).to_bits(), 0x3ed1_eb85);
        assert_eq!(mob.safe_fall_distance(), 5.);
        mob.effects.drink(&[effect(Effect::Slowness, 6)])?;
        assert_eq!(mob.movement_speed(), 0.);
        Ok(())
    }

    #[test]
    #[ignore = "requires the Canvas registry snapshot"]
    fn levitation_changes_air_travel_after_collision_but_not_fluid_gravity() -> io::Result<()> {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let air = registry.default_block_state("minecraft:air").unwrap();
        let stone = registry.default_block_state("minecraft:stone").unwrap();
        let water = registry.default_block_state("minecraft:water").unwrap();
        let floor = |_, y, _| Some(if y < 64 { stone } else { air });
        let pose = EntityPose {
            pos: [0.5, 64., 0.5],
            motion: [0., -0.25, 0.],
            ..Default::default()
        };
        let mut mob = Mob::with_uuid(1, [1; 16], Kind::Zombie, pose, false);
        mob.effects.drink(&[effect(Effect::SlowFalling, 0)])?;
        mob.effects.give(
            Effect::Levitation,
            crate::effects::Details {
                duration: -1,
                amplifier: 1,
                ambient: false,
                visible: true,
                icon: true,
            },
        )?;
        let saved = mob.effects.get(Effect::Levitation).unwrap();
        assert_eq!(crate::effects::Instance::from_nbt(&saved.to_nbt())?, *saved);
        mob.fall_distance = 8.;
        mob.travel(&registry, None, &floor, [0.; 2], false)?;
        assert_eq!(mob.pose.pos[1], 64.);
        assert_eq!(mob.fall_distance, 0.);
        let first = 0.1 * 0.2 * f64::from(DRAG);
        assert_eq!(mob.pose.motion[1], first);
        mob.travel(&registry, None, &floor, [0.; 2], false)?;
        assert_eq!(mob.pose.pos[1], 64. + first);
        assert_eq!(
            mob.pose.motion[1],
            (first + (0.1 - first) * 0.2) * f64::from(DRAG)
        );
        mob.pose.motion[1] = 0.;
        mob.travel(&registry, None, &|_, _, _| Some(water), [0.; 2], false)?;
        assert_eq!(mob.pose.motion[1], -0.003);
        Ok(())
    }

    #[test]
    #[ignore = "requires the Canvas registry snapshot"]
    fn mob_effects_reach_melee_and_air_and_fluid_travel() -> io::Result<()> {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let air = registry.default_block_state("minecraft:air").unwrap();
        let stone = registry.default_block_state("minecraft:stone").unwrap();
        let water = registry.default_block_state("minecraft:water").unwrap();
        let floor = |_, y, _| Some(if y < 64 { stone } else { air });
        let pose = EntityPose {
            pos: [0.5, 64., 0.5],
            grounded: true,
            ..Default::default()
        };
        let pos = [1.25, 64., 0.5];
        let player = Target {
            id: 2,
            pos,
            vulnerable: true,
            lures: 0,
            tempt_range: 0.,
            eye: 65.62,
            body: Kind::Zombie.body(pos),
        };
        for (kind, base) in [
            (Kind::Zombie, 3.),
            (Kind::Silverfish, 1.),
            (Kind::Endermite, 2.),
        ] {
            for (effects, damage) in [
                (vec![], base),
                (vec![effect(Effect::Weakness, 0)], 0.),
                (
                    vec![effect(Effect::Weakness, 0), effect(Effect::Strength, 1)],
                    base + 2.,
                ),
            ] {
                let mut mob = Mob::with_uuid(1, [1; 16], kind, pose, false);
                mob.brain.prey = Some(player.id);
                mob.effects.drink(&effects)?;
                let hit = mob.steer(&registry, &floor, &[player], None).2.unwrap();
                mob.effects.clear();
                assert_eq!(hit.damage, damage);
            }
        }
        let mut mob = Mob::with_uuid(1, [1; 16], Kind::Zombie, pose, false);
        mob.effects
            .drink(&[effect(Effect::SlowFalling, 0), effect(Effect::JumpBoost, 1)])?;
        mob.travel(&registry, None, &floor, [0.; 2], true)?;
        assert_eq!(mob.pose.pos[1], 64. + f64::from(0.42f32 + 0.2));
        assert_eq!(
            mob.pose.motion[1],
            (f64::from(0.42f32 + 0.2) - GRAVITY) * f64::from(DRAG)
        );
        mob.pose.motion[1] = -0.25;
        mob.fall_distance = 8.;
        mob.travel(&registry, None, &floor, [0.; 2], false)?;
        assert_eq!(mob.pose.motion[1], -0.26 * f64::from(DRAG));
        assert_eq!(mob.fall_distance, 0.);
        mob.pose.motion[1] = 0.;
        mob.travel(&registry, None, &|_, _, _| Some(water), [0.; 2], false)?;
        assert_eq!(mob.pose.motion[1], -0.003);
        for (grace, drag) in [(false, 0.8f32), (true, 0.96f32)] {
            if grace {
                mob.effects.drink(&[effect(Effect::DolphinsGrace, 3)])?;
            }
            mob.pose.motion = [0.25, 0.5, -0.125];
            mob.travel(&registry, None, &|_, _, _| Some(water), [0.; 2], false)?;
            assert_eq!(mob.pose.motion[0], 0.25 * f64::from(drag));
            assert_eq!(mob.pose.motion[2], -0.125 * f64::from(drag));
            assert_eq!(mob.pose.motion[1], 0.5 * f64::from(0.8f32) - GRAVITY / 16.);
        }
        Ok(())
    }
}

#[test]
fn honey_slide_requires_a_falling_wall_contact_and_scales_only_fast_motion() {
    let drag = f64::from(0.98_f32);
    let slide = |x, y, z, grounded, old_y| {
        body([0.5, 1.8], [x, y, z]).honey_slide(
            [0; 3],
            grounded,
            [0.4, (old_y - 0.08) * drag, -0.2],
        )
    };
    assert_eq!(
        slide(1.1875, 0., 0.5, false, -0.4),
        Some([0.05, -0.13 * drag, -0.025])
    );
    assert_eq!(
        slide(0.5, 0., -0.1875, false, -0.1),
        Some([0.4, -0.13 * drag, -0.2])
    );
    assert_eq!(slide(1.1875, 0., 0.5, false, -0.08), None);
    assert_eq!(slide(1.1875, 0., 0.5, true, -0.4), None);
    assert_eq!(slide(1.1875, 0.9375, 0.5, false, -0.4), None);
    assert_eq!(slide(0.5, 0., 0.5, false, -0.4), None);
}
