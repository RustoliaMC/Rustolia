//! Pathfinding conditions and random destination selection.
use super::world::{
    Agent, BlockPos, Context, Fluid, NavigationKind, Vec3, World, block_pos, bottom_center,
    distance_sq, offset,
};

pub(crate) const HALF_PI: f64 = std::f32::consts::FRAC_PI_2 as f64;

pub(crate) fn center(pos: BlockPos) -> Vec3 {
    pos.map(|axis| f64::from(axis) + 0.5)
}
pub(crate) fn delta(to: Vec3, from: Vec3) -> Vec3 {
    std::array::from_fn(|i| to[i] - from[i])
}

pub struct GoalUtils;

impl GoalUtils {
    pub fn has_ground_path_navigation(agent: &Agent) -> bool {
        matches!(
            agent.navigation,
            NavigationKind::Ground | NavigationKind::Amphibious
        )
    }
    pub fn mob_restricted(agent: &Agent, horizontal_distance: f64) -> bool {
        agent.home.is_some_and(|(home, radius)| {
            distance_sq(center(home), agent.body.pos) < (radius + horizontal_distance + 1.0).powi(2)
        })
    }
    pub fn within_home(agent: &Agent, pos: BlockPos) -> bool {
        agent.home.is_none_or(|(home, radius)| {
            distance_sq(home.map(f64::from), pos.map(f64::from)) < radius.powi(2)
        })
    }
    pub fn is_outside_limits(world: &dyn World, pos: BlockPos) -> bool {
        pos[1] < world.min_y() || pos[1] > world.max_y()
    }
    pub fn is_restricted(restrict: bool, agent: &Agent, pos: BlockPos) -> bool {
        restrict && !Self::within_home(agent, pos)
    }
    pub fn is_restricted_position(restrict: bool, agent: &Agent, pos: Vec3) -> bool {
        restrict
            && agent
                .home
                .is_some_and(|(home, radius)| distance_sq(center(home), pos) >= radius.powi(2))
    }
    pub fn is_not_stable(world: &dyn World, agent: &Agent, pos: BlockPos) -> bool {
        !world.stable_destination(agent, pos)
    }
    pub fn is_water(world: &dyn World, pos: BlockPos) -> bool {
        world.block(pos).fluid == Fluid::Water
    }
    pub fn has_malus(world: &dyn World, agent: &Agent, pos: BlockPos) -> bool {
        world.path_malus(agent, pos) != 0.0
    }
    pub fn is_solid(world: &dyn World, pos: BlockPos) -> bool {
        world.block(pos).solid
    }
}

pub struct AirAndWaterRandomPos;

impl AirAndWaterRandomPos {
    pub fn get_pos(
        cx: &mut Context<'_>,
        horizontal: i32,
        vertical: i32,
        flying_height: i32,
        direction: [f64; 2],
        max_angle: f64,
    ) -> Option<Vec3> {
        sample(
            cx,
            RandomPos {
                horizontal: f64::from(horizontal),
                vertical,
                flying_height,
                mode: PositionMode::AirAndWater,
                cone: Some(Cone {
                    direction,
                    min_radius: 0.0,
                    angle: max_angle,
                }),
            },
            walk_weight,
        )
    }

    pub fn generate_random_pos(
        cx: &mut Context<'_>,
        horizontal: i32,
        vertical: i32,
        flying_height: i32,
        direction: [f64; 2],
        max_angle: f64,
        restrict: bool,
    ) -> Option<BlockPos> {
        RandomPos {
            horizontal: f64::from(horizontal),
            vertical,
            flying_height,
            mode: PositionMode::AirAndWater,
            cone: Some(Cone {
                direction,
                min_radius: 0.0,
                angle: max_angle,
            }),
        }
        .candidate(cx, restrict)
    }
}

#[derive(Clone, Copy)]
enum PositionMode {
    Default,
    Land,
    AirAndWater,
    Hover,
}
#[derive(Clone, Copy)]
struct Cone {
    direction: [f64; 2],
    min_radius: f64,
    angle: f64,
}

#[derive(Clone, Copy)]
struct RandomPos {
    horizontal: f64,
    vertical: i32,
    flying_height: i32,
    mode: PositionMode,
    cone: Option<Cone>,
}

impl RandomPos {
    fn candidate(self, cx: &mut Context<'_>, restrict: bool) -> Option<BlockPos> {
        let mut direction = if let Some(cone) = self.cone {
            let [x, z] = cone.direction;
            let angle = minecraft_atan2(z, x) - HALF_PI
                + f64::from(2.0 * cx.random.float() - 1.0) * cone.angle;
            let radius = (cone.min_radius
                + cx.random.double().sqrt() * (self.horizontal - cone.min_radius))
                * f64::from(std::f32::consts::SQRT_2);
            let x = -radius * angle.sin();
            let z = radius * angle.cos();
            if x.abs() > self.horizontal || z.abs() > self.horizontal {
                return None;
            }
            let y = symmetric(cx, self.vertical)?.saturating_add(self.flying_height);
            [x.floor(), f64::from(y), z.floor()]
        } else {
            let radius = self.horizontal as i32;
            [
                f64::from(symmetric(cx, radius)?),
                f64::from(symmetric(cx, self.vertical)?),
                f64::from(symmetric(cx, radius)?),
            ]
        };

        let position = cx.agent.body.pos;
        if let Some((home, _)) = cx.agent.home
            && self.horizontal > 1.0
        {
            for axis in [0, 2] {
                let bias = cx.random.double() * self.horizontal / 2.0;
                direction[axis] += if position[axis] > f64::from(home[axis]) {
                    -bias
                } else {
                    bias
                };
            }
        }

        let mut pos = block_pos(std::array::from_fn(|i| position[i] + direction[i]));
        if GoalUtils::is_outside_limits(cx.world, pos)
            || GoalUtils::is_restricted(restrict, cx.agent, pos)
        {
            return None;
        }
        if !matches!(self.mode, PositionMode::AirAndWater)
            && GoalUtils::is_not_stable(cx.world, cx.agent, pos)
        {
            return None;
        }
        let hover = matches!(self.mode, PositionMode::Hover).then(|| 1 + cx.random.bounded(3));
        if !matches!(self.mode, PositionMode::Default) && GoalUtils::is_solid(cx.world, pos) {
            loop {
                pos[1] = pos[1].checked_add(1)?;
                if pos[1] > cx.world.max_y() || !GoalUtils::is_solid(cx.world, pos) {
                    break;
                }
            }
            for _ in 0..hover.unwrap_or(0) {
                if pos[1] > cx.world.max_y() {
                    break;
                }
                let next = [pos[0], pos[1].checked_add(1)?, pos[2]];
                if GoalUtils::is_solid(cx.world, next) {
                    break;
                }
                pos = next;
            }
        }
        if matches!(self.mode, PositionMode::Land | PositionMode::Hover)
            && GoalUtils::is_water(cx.world, pos)
        {
            return None;
        }
        (!GoalUtils::has_malus(cx.world, cx.agent, pos)).then_some(pos)
    }
}

fn symmetric(cx: &mut Context<'_>, range: i32) -> Option<i32> {
    let bound = range.checked_mul(2)?.checked_add(1)?;
    (bound > 0).then(|| cx.random.bounded(bound as u32) as i32 - range)
}

fn sample(
    cx: &mut Context<'_>,
    options: RandomPos,
    mut weight: impl FnMut(&dyn World, &Agent, BlockPos) -> f64,
) -> Option<Vec3> {
    let restrict = GoalUtils::mob_restricted(cx.agent, options.horizontal);
    let mut best = None;
    let mut best_score = f64::NEG_INFINITY;
    for _ in 0..10 {
        if let Some(pos) = options.candidate(cx, restrict) {
            let score = weight(cx.world, cx.agent, pos);
            if score > best_score {
                best = Some(pos);
                best_score = score;
            }
        }
    }
    best.map(bottom_center)
}

fn walk_weight(world: &dyn World, agent: &Agent, pos: BlockPos) -> f64 {
    world.walk_target_value(agent, pos)
}

pub(crate) fn default_pos(cx: &mut Context<'_>, horizontal: i32, vertical: i32) -> Option<Vec3> {
    sample(
        cx,
        RandomPos {
            horizontal: f64::from(horizontal),
            vertical,
            flying_height: 0,
            mode: PositionMode::Default,
            cone: None,
        },
        walk_weight,
    )
}

pub(crate) fn land_pos(cx: &mut Context<'_>, horizontal: i32, vertical: i32) -> Option<Vec3> {
    land_weighted(cx, horizontal, vertical, walk_weight)
}

pub(crate) fn land_weighted(
    cx: &mut Context<'_>,
    horizontal: i32,
    vertical: i32,
    weight: impl FnMut(&dyn World, &Agent, BlockPos) -> f64,
) -> Option<Vec3> {
    sample(
        cx,
        RandomPos {
            horizontal: f64::from(horizontal),
            vertical,
            flying_height: 0,
            mode: PositionMode::Land,
            cone: None,
        },
        weight,
    )
}

pub(crate) fn towards(
    cx: &mut Context<'_>,
    horizontal: i32,
    vertical: i32,
    target: Vec3,
    land: bool,
) -> Option<Vec3> {
    let [x, _, z] = delta(target, cx.agent.body.pos);
    sample(
        cx,
        RandomPos {
            horizontal: f64::from(horizontal),
            vertical,
            flying_height: 0,
            mode: if land {
                PositionMode::Land
            } else {
                PositionMode::Default
            },
            cone: Some(Cone {
                direction: [x, z],
                min_radius: 0.0,
                angle: HALF_PI,
            }),
        },
        walk_weight,
    )
}

pub(crate) fn land_away(
    cx: &mut Context<'_>,
    min_radius: f64,
    horizontal: f64,
    vertical: i32,
    avoid: Vec3,
) -> Option<Vec3> {
    let [mut x, y, mut z] = delta(cx.agent.body.pos, avoid);
    if x * x + y * y + z * z == 0.0 {
        x = cx.random.double() - 0.5;
        z = cx.random.double() - 0.5;
    }
    sample(
        cx,
        RandomPos {
            horizontal,
            vertical,
            flying_height: 0,
            mode: PositionMode::Land,
            cone: Some(Cone {
                direction: [x, z],
                min_radius,
                angle: HALF_PI,
            }),
        },
        walk_weight,
    )
}

pub(crate) fn hover(cx: &mut Context<'_>, direction: [f64; 2]) -> Option<Vec3> {
    sample(
        cx,
        RandomPos {
            horizontal: 8.0,
            vertical: 7,
            flying_height: 0,
            mode: PositionMode::Hover,
            cone: Some(Cone {
                direction,
                min_radius: 0.0,
                angle: HALF_PI,
            }),
        },
        walk_weight,
    )
}

pub(crate) fn closest_village_section(world: &dyn World, section: BlockPos) -> BlockPos {
    let mut best = section;
    let mut distance = world.sections_to_village(section);
    for x in -2..=2 {
        for z in -2..=2 {
            for y in -2..=2 {
                let next = offset(section, [x, y, z]);
                let score = world.sections_to_village(next);
                if score < distance {
                    distance = score;
                    best = next;
                }
            }
        }
    }
    best
}

pub(crate) fn section_center(section: BlockPos) -> BlockPos {
    section.map(|i| i.saturating_mul(16).saturating_add(8))
}

pub(crate) fn minecraft_atan2(mut y: f64, mut x: f64) -> f64 {
    let squared = x * x + y * y;
    if !squared.is_finite() {
        return y.atan2(x);
    }
    let negative_y = y < 0.0;
    let negative_x = x < 0.0;
    y = y.abs();
    x = x.abs();
    let steep = y > x;
    if steep {
        std::mem::swap(&mut x, &mut y);
    }
    let estimate = f64::from_bits(6_910_469_410_427_058_090 - (squared.to_bits() >> 1));
    let inverse = estimate * (1.5 - 0.5 * squared * estimate * estimate);
    x *= inverse;
    y *= inverse;
    let bias = f64::from_bits(0x42b0000000000000);
    let rounded = bias + y;
    let sine = rounded - bias;
    let phi = sine.asin();
    let correction = y * phi.cos() - x * sine;
    let mut theta = phi + (6.0 + correction * correction) * correction * (1.0 / 6.0);
    if steep {
        theta = std::f64::consts::FRAC_PI_2 - theta;
    }
    if negative_x {
        theta = std::f64::consts::PI - theta;
    }
    if negative_y {
        theta = -theta;
    }
    theta
}
