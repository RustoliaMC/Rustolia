//! Ground goals for the live adult mobs. All probes use the owner's loaded
//! block view. Waypoints, look timers and the entity's random stream move
//! with the mob rather than being shared between ticking regions.
mod bow;
mod breeze;
pub(crate) use bow::BowGoal;
pub(crate) use breeze::Breeze;
mod creeper;
mod drowned;
pub(crate) use drowned::Drowned;

use super::{Giant, Illusioner, Kind, Mannequin, Mob, Strike, Target, TargetFilter, TargetReason};
use crate::play::{SlimeGoal, SlimeGoalDecision};
use crate::random::{LegacyRandomSource, RandomSource};
use crate::registry::{BlockMetadata, CollisionBox, RegistrySnapshot};
use crate::world_subsystems::pathfinder::{AmphibiousNodeEvaluator, PathType, neighbor_hazards};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

use crate::entity_ai_behaviors::spear::SpearStatus;
use crate::entity_ai_core::goal::SpearUseState;
use crate::item_components_crafting::component::KineticWeapon;

#[derive(Clone, Debug)]
pub(crate) struct Spear {
    target: i32,
    weapon: &'static KineticWeapon,
    state: SpearUseState,
}

impl Spear {
    fn phase(&self) -> SpearStatus {
        if self.state.not_engaged_yet() {
            SpearStatus::Approach
        } else if self.state.fleeing_ticks() > 0 {
            SpearStatus::Retreat
        } else {
            SpearStatus::Charging
        }
    }
}

type Cell = [i32; 3];
type Point = [f64; 3];
pub(crate) const INFESTATION_HOSTS: [(&str, &str); 7] = [
    ("minecraft:stone", "minecraft:infested_stone"),
    ("minecraft:cobblestone", "minecraft:infested_cobblestone"),
    ("minecraft:stone_bricks", "minecraft:infested_stone_bricks"),
    (
        "minecraft:mossy_stone_bricks",
        "minecraft:infested_mossy_stone_bricks",
    ),
    (
        "minecraft:cracked_stone_bricks",
        "minecraft:infested_cracked_stone_bricks",
    ),
    (
        "minecraft:chiseled_stone_bricks",
        "minecraft:infested_chiseled_stone_bricks",
    ),
    ("minecraft:deepslate", "minecraft:infested_deepslate"),
];

fn host(name: &str) -> bool {
    INFESTATION_HOSTS.iter().any(|&(block, _)| name == block)
}

const HEAD_LIMIT: f32 = 75.;
const HEAD_SPEED: f32 = 10.;
impl Kind {
    pub(crate) fn patrols_village(self) -> bool {
        matches!(self, Self::Zombie | Self::ZombieVillager | Self::Husk)
    }

    pub(crate) fn skeleton_family(self) -> bool {
        matches!(
            self,
            Self::Skeleton | Self::Stray | Self::Bogged | Self::Parched | Self::WitherSkeleton
        )
    }

    // Mob.doHurtTarget reads the modified ATTACK_DAMAGE attribute.
    // Strength and Weakness both add
    // to the base before the attribute is clamped.
    pub(super) fn melee_default(self) -> f64 {
        match self {
            Self::WitherSkeleton => 4. + 4., // finalized base and stone sword
            Self::Vex => 4. + 5.,            // iron sword
            Self::Pillager => 5.,
            Self::Vindicator => 5. + 8., // ATTACK_DAMAGE plus the iron axe
            Self::Wolf => 4.,
            Self::Rabbit => 3.,
            Self::Panda | Self::PolarBear => 6.,
            Self::Ocelot => 3.,
            Self::Frog => 10.,
            Self::Dolphin | Self::Nautilus | Self::ZombieNautilus => 3.,
            Self::Ravager => 12.,
            Self::Warden => 30.,
            Self::Giant => Giant::ATTACK_DAMAGE,
            Self::IronGolem => 15.,
            Self::Blaze | Self::Guardian => 6.,
            // The zero-size default does not dirty the synced value, leaving
            // Monster.createMonsterAttributes' default attack damage intact.
            Self::Phantom(0) => 2.,
            Self::Phantom(size) => 6. + f64::from(size),
            Self::ElderGuardian => 8.,
            Self::Enderman => 7.,
            Self::Creaking => 3.,
            Self::ZombifiedPiglin => 5. + 3.,
            Self::Piglin => 5.,
            Self::PiglinBrute => 7. + 6.,
            Self::Hoglin | Self::Zoglin => 6.,
            Self::Zombie | Self::ZombieVillager | Self::Drowned | Self::Husk | Self::Breeze => 3.,
            Self::Silverfish => 1.,
            Self::Slime(size) | Self::MagmaCube(size) => f64::from(size),
            _ => 2.,
        }
    }

    pub(crate) fn melee_damage(self, effects: &crate::effects::ActiveEffects) -> f32 {
        let base = self.melee_default();
        let damage = (base + effects.attack_damage_modifier()).max(0.) as f32;
        // MagmaCube.getAttackDamage adds two after attribute modifiers.
        if matches!(self, Self::MagmaCube(_)) {
            damage + 2.
        } else {
            damage
        }
    }

    pub(super) fn follow_range(self) -> f64 {
        match self {
            Self::Fox | Self::Pillager => 32.,
            Self::PolarBear => 20.,
            Self::Evoker | Self::Vindicator | Self::PiglinBrute => 12.,
            Self::Ravager => 32.,
            Self::Warden => 24.,
            Self::Blaze => 48.,
            Self::Illusioner => Illusioner::FOLLOW_RANGE,
            Self::Ghast => 100.,
            Self::Wither => 40.,
            Self::Breeze => 24.,
            Self::Enderman => 64.,
            Self::Creaking => 32.,
            Self::Zombie
            | Self::ZombieVillager
            | Self::Drowned
            | Self::Husk
            | Self::ZombifiedPiglin => 35.,
            _ => 16.,
        }
    }
}

impl Target {
    fn eyes(self) -> Point {
        [self.pos[0], self.eye, self.pos[2]]
    }
}

impl Strike {
    // Mob.getAttackBoundingBox for an unmounted mob with empty hands.
    pub(crate) fn in_reach(&self, target: &CollisionBox) -> bool {
        if self.kind == Kind::Ocelot {
            let feet = [
                (target.min[0] + target.max[0]) * 0.5,
                target.min[1],
                (target.min[2] + target.max[2]) * 0.5,
            ];
            return distance_sq(self.pose.pos, feet) <= (self.dimensions[0] * 2.).powi(2);
        }
        if matches!(self.kind, Kind::Phantom(_)) {
            let mut bounds = super::motion::body(self.dimensions, self.pose.pos);
            bounds.min = bounds.min.map(|v| v - f64::from(0.2f32));
            bounds.max = bounds.max.map(|v| v + f64::from(0.2f32));
            return bounds.intersects_entity(target);
        }
        if matches!(self.kind, Kind::Vex | Kind::Goat) {
            return super::motion::body(self.dimensions, self.pose.pos).intersects_entity(target);
        }
        if self.kind == Kind::Blaze || self.kind.guardian() {
            // Ranged attacks check feet-to-feet distance.
            let feet = [
                (target.min[0] + target.max[0]) * 0.5,
                target.min[1],
                (target.min[2] + target.max[2]) * 0.5,
            ];
            let distance = distance_sq(self.pose.pos, feet);
            return if self.kind.guardian() {
                distance <= 16. * 16.
            } else {
                distance < 4.
            };
        }
        let mut bounds = super::motion::body(self.dimensions, self.pose.pos);
        let extra = f64::from(2.04f32).sqrt() - f64::from(0.6f32);
        let extra = if self.kind == Kind::Ravager {
            extra - 0.05
        } else {
            extra
        };
        for axis in [0, 2] {
            bounds.min[axis] -= extra;
            bounds.max[axis] += extra;
        }
        bounds.intersects_entity(target)
    }
}

fn center([x, y, z]: Cell) -> Point {
    [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5]
}

fn distance_sq(a: Point, b: Point) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum()
}

// MoveControl and LookControl both convert Mth.atan2 using a float PI.
// Preserve its inverse-square-root and quantized sine correction, since
// even small angular differences can change the packed rotation byte.
pub(crate) fn aim_degrees(dy: f64, dx: f64) -> f32 {
    aim_degrees_f64(dy, dx) as f32
}

pub(crate) fn aim_degrees_f64(dy: f64, dx: f64) -> f64 {
    aim_radians(dy, dx) * 180. / f64::from(std::f32::consts::PI)
}

pub(crate) fn aim_radians(dy: f64, dx: f64) -> f64 {
    use std::f64::consts::{FRAC_PI_2, PI};
    use std::sync::LazyLock;
    static ANGLES: LazyLock<[(f64, f64); 257]> = LazyLock::new(|| {
        std::array::from_fn(|i| {
            let angle = (i as f64 / 256.).asin();
            (angle, angle.cos())
        })
    });
    const BIAS: f64 = f64::from_bits(4_805_340_802_404_319_232);
    let d2 = dx * dx + dy * dy;
    let estimate = f64::from_bits(6_910_469_410_427_058_090 - (d2.to_bits() >> 1));
    let inv = estimate * (1.5 - 0.5 * d2 * estimate * estimate);
    let x = dx.abs().max(dy.abs()) * inv;
    let y = dx.abs().min(dy.abs()) * inv;
    let biased = BIAS + y;
    let (base, cosine) = ANGLES[biased.to_bits() as u32 as usize];
    let residual = y * cosine - x * (biased - BIAS);
    let mut angle = base + (6. + residual * residual) * residual * (1. / 6.);
    if dy.abs() > dx.abs() {
        angle = FRAC_PI_2 - angle;
    }
    if dx < 0. {
        angle = PI - angle;
    }
    if dy < 0. {
        angle = -angle;
    }
    angle
}

pub(super) fn turn_delta(from: f32, to: f32, limit: f32) -> f32 {
    let mut delta = (to - from) % 360.;
    if delta >= 180. {
        delta -= 360.;
    } else if delta < -180. {
        delta += 360.;
    }
    delta.clamp(-limit, limit)
}

// Mth.rotateIfNecessary enforces an angular separation. Control.rotateTowards
// uses the same shortest arc but limits the actual movement instead.
fn constrain(angle: f32, target: f32, limit: f32) -> f32 {
    target - turn_delta(angle, target, limit)
}

// A known ID resolves an existing target or attacker. Only an idle
// selector asks for a new resident, after the player goal has failed.
type ResidentQuery<'a> = dyn Fn(&Mob, Option<i32>, &mut LegacyRandomSource) -> Option<Target> + 'a;
type PathfindFilter<'a> = dyn Fn(i32, &crate::play::HitMob, Cell, Option<i32>) -> bool + 'a;

#[derive(Clone, Debug)]
pub(super) struct GroundProgress {
    check_position: Point,
    check_tick: i32,
    node: Cell,
    last_node_check: i64,
    node_elapsed: i64,
    timeout: f64,
}

impl GroundProgress {
    fn stuck(
        &mut self,
        tick: i32,
        game_time: i64,
        position: Point,
        speed: f64,
        node: Cell,
        waypoint: Point,
    ) -> bool {
        if tick.wrapping_sub(self.check_tick) > 100 {
            let effective_speed = if speed < 1. { speed * speed } else { speed };
            let minimum_movement = effective_speed * 25.;
            let stuck = distance_sq(position, self.check_position) < minimum_movement.powi(2);
            self.check_tick = tick;
            self.check_position = position;
            if stuck {
                return true;
            }
        }
        if self.node == node {
            self.node_elapsed += game_time.saturating_sub(self.last_node_check).max(0);
        } else {
            self.node = node;
            self.timeout = Self::node_timeout(position, waypoint, speed);
        }
        self.last_node_check = game_time;
        self.timeout > 0. && self.node_elapsed as f64 > self.timeout
    }

    fn node_timeout(position: Point, waypoint: Point, speed: f64) -> f64 {
        if speed > 0. {
            distance_sq(position, waypoint).sqrt() / speed * 20. * 3.
        } else {
            0.
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct GroundRecompute {
    last_tick: i32,
    pending: Option<Point>,
}

impl GroundRecompute {
    fn take_due(&mut self, tick: i32, can_path: bool) -> Option<Point> {
        if tick.wrapping_sub(self.last_tick) <= 20 || !can_path {
            return None;
        }
        let target = self.pending.take()?;
        self.last_tick = tick;
        Some(target)
    }
}

pub(super) struct Terrain<'a> {
    entity: i32,
    source: crate::play::HitMob,
    pathfind_filter: &'a PathfindFilter<'a>,
    slime_goal: &'a dyn Fn(&Mob, SlimeGoal) -> SlimeGoalDecision,
    residents: Option<&'a ResidentQuery<'a>>,
    unseen_resident: Option<i32>,
    target_filter: Option<&'a TargetFilter<'a>>,
    home_limit: Option<([i32; 3], f64)>,
    kind: Kind,
    follow_range: f64,
    open_doors: bool,
    on_rail: bool,
    fall_limit: i32,
    step_height: f64,
    dimensions: [f64; 2],
    registry: &'a RegistrySnapshot,
    block: &'a dyn Fn(i32, i32, i32) -> Option<u32>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct DoorPath {
    pub previous: Option<Cell>,
    pub next: Option<Cell>,
    pub checked: Option<Cell>,
    pub delay: u8,
    pub doors: Vec<Cell>,
}

impl Mob {
    pub(crate) fn interacts_with_doors(&self) -> bool {
        matches!(self.kind, Kind::Villager | Kind::Piglin | Kind::PiglinBrute)
    }
}

impl<'a> Terrain<'a> {
    pub(super) fn for_mob(
        mob: &Mob,
        registry: &'a RegistrySnapshot,
        block: &'a dyn Fn(i32, i32, i32) -> Option<u32>,
    ) -> Self {
        let [x, y, z] = mob.pose.pos.map(|v| v.floor() as i32);
        let rail = |y| {
            block(x, y, z)
                .and_then(|id| registry.block_state(id))
                .is_some_and(|state| crate::redstone::rail::rail(&state.name))
        };
        Self {
            entity: mob.id,
            source: crate::play::HitMob {
                uuid: mob.uuid,
                kind: mob.kind.id(),
                pose: mob.pose,
                health: mob.health,
            },
            pathfind_filter: &crate::play::WorldAccess::pathfind_allowed,
            slime_goal: &crate::play::WorldAccess::slime_goal,
            on_rail: rail(y) || rail(y - 1),
            fall_limit: mob.navigation_fall_limit(),
            step_height: f64::from(mob.effective_step_height()),
            target_filter: None,
            residents: None,
            unseen_resident: None,
            home_limit: mob.creaking_home.map(|home| {
                let start = mob.pose.pos.map(f64::floor);
                (home, distance_sq(start, home.map(f64::from)))
            }),
            kind: mob.kind,
            follow_range: mob.follow_range(),
            open_doors: mob.interacts_with_doors()
                || mob.breaks_wooden_doors() && mob.brain.march.is_some()
                || (mob.kind == Kind::Vindicator
                    && mob.brain.raid.is_some()
                    && mob.brain.march.is_some()),
            dimensions: mob.dimensions(),
            registry,
            block,
        }
    }

    fn cell(&self, [x, y, z]: Cell) -> Option<(&str, &BlockMetadata)> {
        let id = (self.block)(x, y, z)?;
        Some((
            &self.registry.block_state(id)?.name,
            self.registry.block_metadata(id)?,
        ))
    }

    fn lava_surface(&self, pos @ [x, y, z]: Cell) -> bool {
        self.kind == Kind::Strider
            && self
                .cell(pos)
                .is_some_and(|(name, _)| name == "minecraft:lava")
            && self.cell([x, y + 1, z]).is_some_and(|(_, m)| !m.has_fluid)
    }

    // MoveToBlockGoal.findNearestBlock visits alternating offsets around
    // each square perimeter. A Strider targets the lava cell itself.
    fn lava_goal(&self, [x, y, z]: Cell) -> Option<Cell> {
        fn offsets(start: i32, radius: i32) -> impl Iterator<Item = i32> {
            std::iter::successors(Some(start), |&n| Some(if n > 0 { -n } else { 1 - n }))
                .take_while(move |&n| n <= radius)
        }
        for dy in offsets(0, 2) {
            for radius in 0..8 {
                for dx in offsets(0, radius) {
                    let start = if dx.abs() < radius { radius } else { 0 };
                    for dz in offsets(start, radius) {
                        let goal = [x + dx, y + dy - 1, z + dz];
                        if self.lava_surface(goal) && self.clear(goal) {
                            return Some(goal);
                        }
                    }
                }
            }
        }
        None
    }

    // Drowned, frogs, turtles, axolotls and guardians path through water.
    fn amphibious(&self) -> bool {
        matches!(
            self.kind,
            Kind::Drowned | Kind::Frog | Kind::Turtle | Kind::Axolotl
        ) || self.kind.guardian()
    }

    fn swims(&self, pos: Cell) -> bool {
        self.amphibious() && self.water(pos)
    }

    fn lava(&self, pos: Cell) -> bool {
        self.cell(pos)
            .is_some_and(|(name, _)| name == "minecraft:lava")
    }

    // Fire-immune mobs other than striders may wade through lava.
    fn wades_lava(&self, pos: Cell) -> bool {
        self.kind.fire_immune() && self.kind != Kind::Strider && self.lava(pos)
    }

    fn lit(&self, [x, y, z]: Cell) -> bool {
        (self.block)(x, y, z)
            .and_then(|id| self.registry.block_state(id))
            .is_some_and(|state| state.pairs().any(|p| p == ("lit", "true")))
    }

    // Only burning blocks hurt. An unlit campfire is harmless.
    fn hazard(&self, pos: Cell, name: &str) -> bool {
        match name {
            "minecraft:fire" | "minecraft:soul_fire" => true,
            "minecraft:campfire" | "minecraft:soul_campfire" => self.lit(pos),
            _ => false,
        }
    }

    fn path_door(&self, [x, y, z]: Cell, name: &str) -> PathType {
        let opened = (self.block)(x, y, z)
            .and_then(|id| self.registry.block_state(id))
            .is_some_and(crate::redstone::door::open);
        if opened {
            PathType::DoorOpen
        } else if crate::redstone::door::mob_interactable(name) {
            if self.open_doors && (!self.kind.zombie() || !name.contains("copper")) {
                PathType::WalkableDoor
            } else {
                PathType::DoorWoodClosed
            }
        } else {
            PathType::DoorIronClosed
        }
    }

    fn raw_path_type(&self, pos: Cell) -> PathType {
        let Some((name, meta)) = self.cell(pos) else {
            return PathType::Blocked;
        };
        match name {
            "minecraft:cactus" | "minecraft:sweet_berry_bush" => PathType::Damaging,
            "minecraft:powder_snow" => PathType::PowderSnow,
            "minecraft:honey_block" => PathType::StickyHoney,
            "minecraft:cocoa" => PathType::Cocoa,
            "minecraft:lily_pad" | "minecraft:big_dripleaf" => PathType::Trapdoor,
            "minecraft:wither_rose" | "minecraft:pointed_dripstone" => PathType::DamageCautious,
            "minecraft:lava" => PathType::Lava,
            "minecraft:magma_block" => PathType::Fire,
            _ if self.hazard(pos, name) => PathType::Fire,
            _ if name.ends_with("_door") => self.path_door(pos, name),
            _ if name.ends_with("_trapdoor") => PathType::Trapdoor,
            _ if self.kind == Kind::Ravager && name.ends_with("_leaves") => PathType::Walkable,
            _ if crate::redstone::rail::rail(name) => PathType::Rail,
            _ if meta.has_fluid && self.water(pos) => PathType::Water,
            _ if meta.collision.is_empty() => PathType::Open,
            _ => PathType::Blocked,
        }
    }

    fn path_type(&self, pos @ [x, y, z]: Cell) -> PathType {
        let kind = self.raw_path_type(pos);
        match kind {
            PathType::Water if self.amphibious_evaluator() => {
                AmphibiousNodeEvaluator::water_type(pos, |cell| self.raw_path_type(cell))
            }
            PathType::Open => match self.raw_path_type([x, y - 1, z]) {
                below @ (PathType::Fire
                | PathType::Damaging
                | PathType::StickyHoney
                | PathType::DamageCautious) => below,
                PathType::PowderSnow => PathType::OnTopOfPowderSnow,
                PathType::Trapdoor => PathType::OnTopOfTrapdoor,
                _ => neighbor_hazards(pos, PathType::Walkable, |cell| self.raw_path_type(cell)),
            },
            _ => kind,
        }
    }

    fn amphibious_evaluator(&self) -> bool {
        matches!(self.kind, Kind::Drowned | Kind::Axolotl)
    }

    fn malus(&self, pos: Cell) -> f32 {
        let kind = self.path_type(pos);
        match kind {
            PathType::Lava if self.kind == Kind::Strider => 0.,
            PathType::Lava if self.wades_lava(pos) => 8.,
            PathType::Water if self.amphibious() && !self.amphibious_evaluator() => 0.,
            PathType::Fire | PathType::FireInNeighbor
                if matches!(
                    self.kind,
                    Kind::Blaze | Kind::Strider | Kind::Warden | Kind::Creaking
                ) =>
            {
                0.
            }
            PathType::FireInNeighbor
                if self.kind.farm_animal()
                    || matches!(
                        self.kind,
                        Kind::Villager
                            | Kind::WanderingTrader
                            | Kind::CopperGolem
                            | Kind::Piglin
                            | Kind::PiglinBrute
                    ) =>
            {
                16.
            }
            PathType::Fire
                if self.kind.farm_animal()
                    || matches!(
                        self.kind,
                        Kind::Villager
                            | Kind::WanderingTrader
                            | Kind::CopperGolem
                            | Kind::Piglin
                            | Kind::PiglinBrute
                            | Kind::Breeze
                    ) =>
            {
                -1.
            }
            _ if self.amphibious_evaluator() => AmphibiousNodeEvaluator::terrain_malus(kind),
            _ => kind.malus(),
        }
    }

    // Spiders climb any wall; ladders, vines and scaffolding also count.
    fn climbable(&self, pos: Cell) -> bool {
        self.cell(pos).is_some_and(|(name, meta)| {
            meta.solid_render
                || matches!(
                    name,
                    "minecraft:ladder" | "minecraft:vine" | "minecraft:scaffolding"
                )
        })
    }

    fn floor_height(&self, pos @ [x, y, z]: Cell) -> Option<f64> {
        if self.lava_surface(pos) {
            return Some(f64::from(y) + 0.5);
        }
        if self.swims(pos) || self.wades_lava(pos) {
            return Some(f64::from(y));
        }
        self.solid_floor_height([x, y - 1, z])
    }

    fn solid_floor_height(&self, below @ [_, y, _]: Cell) -> Option<f64> {
        let (name, meta) = self.cell(below)?;
        if meta.is_air
            || meta.collision.is_empty()
            || name == "minecraft:cactus"
            || !self.kind.camel() && self.post(below)
        {
            return None;
        }
        meta.collision
            .iter()
            .map(|shape| shape.max[1])
            .reduce(f64::max)
            .filter(|&top| top > 0.)
            .map(|top| f64::from(y) + top)
    }

    pub(super) fn support(&self, pos: Cell) -> bool {
        self.floor_height(pos).is_some()
    }

    // A node is usually in the space above its supporting block. Feet
    // on a partial surface can still be inside that block's grid cell.
    fn node_at(&self, point: Point) -> Cell {
        let pos @ [x, y, z] = point.map(|v| v.floor() as i32);
        let above = [x, y + 1, z];
        if self
            .floor_height(above)
            .is_some_and(|floor| (floor - point[1]).abs() <= 1e-5)
        {
            above
        } else {
            pos
        }
    }

    // Path.getEntityPosAtNode offsets by half the whole number of columns
    // occupied by a node. Spiders need clearance in a 2x2 area.
    fn waypoint(&self, pos @ [x, y, z]: Cell) -> Point {
        let offset = (self.dimensions[0] + 1.).floor() * 0.5;
        let height = self.floor_height(pos).unwrap_or(f64::from(y));
        [f64::from(x) + offset, height, f64::from(z) + offset]
    }

    pub(super) fn clear(&self, pos: Cell) -> bool {
        if let Some((home, start)) = self.home_limit {
            let next = distance_sq(pos.map(f64::from), home.map(f64::from));
            if next > 1024. && next >= start {
                return false;
            }
        }
        self.clear_body(self.waypoint(pos))
    }

    fn clear_body(&self, point: Point) -> bool {
        let body = super::motion::body(self.dimensions, point);
        self.clear_bounds(body)
    }

    fn clear_bounds(&self, body: CollisionBox) -> bool {
        let [x, y, z] = body.min.map(|v| v.floor() as i32);
        let [x1, y1, z1] = body.max.map(|v| v.ceil() as i32);
        // Reject unknown columns, fluid paths and common damage hazards.
        let passable = |p: Cell| {
            self.cell(p).is_some_and(|(name, meta)| {
                // Ravagers path through foliage, then collide and attempt
                // the owner-side leaf destruction during their actual move.
                if self.kind == Kind::Ravager && name.ends_with("_leaves") {
                    return true;
                }
                if self.kind == Kind::Breeze && name.ends_with("_trapdoor") {
                    return false;
                }
                if self.open_doors && name.ends_with("_door") {
                    // Pathfinding may plan through a closed hand-operated door.
                    // Actual motion still collides until the owner opens it.
                    return matches!(
                        self.path_door(p, name),
                        PathType::DoorOpen | PathType::WalkableDoor
                    );
                }
                (self.on_rail || !crate::redstone::rail::rail(name))
                    && (!meta.has_fluid
                        || (p[1] == y && self.lava_surface(p))
                        || self.swims(p)
                        || self.wades_lava(p))
                    && !matches!(name, "minecraft:sweet_berry_bush" | "minecraft:powder_snow")
                    && !meta
                        .collision
                        .iter()
                        .any(|b| body.intersects(&b.translated(p.map(f64::from))))
            })
        };
        (x..x1).all(|u| (z..z1).all(|v| (y..y1).all(|level| passable([u, level, v]))))
    }

    fn can_skip_waypoint(&self, position: Point, current: Cell, next: Cell) -> bool {
        let target = self.waypoint(next);
        if current[1] != next[1]
            || self.node_at(position)[1] != current[1]
            || (target[1] - self.waypoint(current)[1]).abs() > 1e-5
            || (target[1] - position[1]).abs() > 1e-5
            || distance_sq(position, self.waypoint(current)) >= 4.
            || matches!(
                self.path_type(current),
                PathType::FireInNeighbor | PathType::DamagingInNeighbor
            )
        {
            return false;
        }
        let steps = (distance_sq(position, target).sqrt() * 8.).ceil() as u32;
        (1..=steps).all(|i| {
            let fraction = f64::from(i) / f64::from(steps);
            let point = std::array::from_fn(|axis| {
                position[axis] + (target[axis] - position[axis]) * fraction
            });
            let cell = self.node_at(point);
            self.support(cell)
                && (self.waypoint(cell)[1] - point[1]).abs() <= 1e-5
                && self.malus(cell) >= 0.
                && self.clear_body(point)
                && self
                    .cell(cell)
                    .is_some_and(|(name, _)| !name.ends_with("_door"))
        })
    }

    // WalkNodeEvaluator lets mobs narrower than half a block move
    // diagonally between two FENCE nodes. Movement still clips the
    // individual collision boxes (including connected arms).
    fn post(&self, [x, y, z]: Cell) -> bool {
        let Some(state) = (self.block)(x, y, z).and_then(|id| self.registry.block_state(id)) else {
            return false;
        };
        state.name.ends_with("_fence")
            || state.name.ends_with("_wall")
            || (state.name.ends_with("_fence_gate")
                && state.pairs().any(|p| p == ("open", "false")))
    }

    fn landing(&self, mut next: Cell) -> Option<Cell> {
        let height = next[1];
        if !self.clear(next) {
            if !self.on_rail && self.raw_path_type(next) == PathType::Rail {
                return None;
            }
            // A fractional floor can lie below the node's integer Y.
            for _ in 0..=self.max_rise().ceil() as i32 {
                next[1] += 1;
                if self.support(next) && self.clear(next) {
                    return Some(next);
                }
            }
            return None;
        }
        while !self.support(next) {
            next[1] -= 1;
            if height - next[1] > self.fall_limit + 1 || !self.clear(next) {
                return None;
            }
        }
        Some(next)
    }

    fn max_rise(&self) -> f64 {
        self.step_height.max(1.125)
    }

    fn should_jump(&self, feet: Point, waypoint: Point) -> bool {
        let dx = waypoint[0] - feet[0];
        let dz = waypoint[2] - feet[2];
        waypoint[1] - feet[1] > self.step_height
            && dx * dx + dz * dz <= self.dimensions[0].max(1.)
    }

    /// Bounded ground subset of PathFinder. Use its 1.5 distance weight,
    /// and keep a reverse path so the next node can be popped in place.
    fn path(&self, start: Cell, goal: Cell) -> Vec<Cell> {
        self.path_within(start, goal, 0)
    }

    fn path_within(&self, start: Cell, goal: Cell, tolerance: u32) -> Vec<Cell> {
        self.path_to(start, goal, goal, tolerance, None)
            .unwrap_or_default()
    }

    fn path_to(
        &self,
        start: Cell,
        goal: Cell,
        candidate: Cell,
        tolerance: u32,
        target: Option<i32>,
    ) -> Option<Vec<Cell>> {
        if !(self.pathfind_filter)(self.entity, &self.source, candidate, target) {
            return None;
        }
        let distance = |a: Cell, b: Cell| distance_sq(center(a), center(b)).sqrt() as f32;
        let range = self.follow_range as f32;
        let mut closest = start;
        let mut remaining = distance(start, goal);
        let mut best = HashMap::from([(start, (0.0f32, 0.0f32, start))]);
        let mut queue = BinaryHeap::from([Reverse((0u32, start, 0u32))]);
        let mut landings = HashMap::new();
        let mut grades = HashMap::new();
        for _ in 0..(range * 16.) as usize {
            let Some(Reverse((_, node, cost))) = queue.pop() else {
                break;
            };
            let cost = f32::from_bits(cost);
            let (best_cost, walked, _) = best[&node];
            if cost > best_cost {
                continue;
            }
            if node == goal
                || (tolerance != 0
                    && (0..3).map(|i| node[i].abs_diff(goal[i])).sum::<u32>() <= tolerance)
            {
                closest = node;
                break;
            }
            let mut visit = |next: Cell| {
                let length = distance(node, next);
                let walked = walked + length;
                if walked >= range {
                    return;
                }
                let malus = *grades.entry(next).or_insert_with(|| self.malus(next));
                let score = cost + length + malus;
                if malus < 0. || best.get(&next).is_some_and(|(old, _, _)| *old <= score) {
                    return;
                }
                best.insert(next, (score, walked, node));
                let left = distance(next, goal);
                if left < remaining {
                    closest = next;
                    remaining = left;
                }
                // Positive float bit patterns have the same order as their values.
                let priority = score + 1.5 * left;
                queue.push(Reverse((priority.to_bits(), next, score.to_bits())));
            };
            if self.swims(node) {
                for dy in [-1, 1] {
                    let at = [node[0], node[1] + dy, node[2]];
                    if self.water(at) && self.clear(at) {
                        visit(at);
                    }
                }
            }
            // Spiders climb vertically along an adjacent wall.
            if self.kind.spider() {
                let up = [node[0], node[1] + 1, node[2]];
                let walled = [(0, 1), (-1, 0), (0, -1), (1, 0)]
                    .into_iter()
                    .any(|(dx, dz)| self.climbable([node[0] + dx, up[1], node[2] + dz]));
                if walled && self.clear(up) {
                    visit(up);
                }
            }
            // A column can be reached from as many as eight other nodes.
            // Cache the result for this search only. A climb also needs
            // clearance above the starting cell.
            let from = self.waypoint(node);
            let downhill = |next| self.waypoint(next)[1] <= from[1];
            let mut step = |(dx, dz): (i32, i32)| {
                let [x, y, z] = node;
                let pos = [x + dx, y, z + dz];
                let next = (*landings.entry(pos).or_insert_with(|| self.landing(pos)))?;
                let floor = self.waypoint(next)[1];
                let rise = floor - from[1];
                ((-f64::from(self.fall_limit)..=self.max_rise()).contains(&rise)
                    && (rise <= 0.
                        || self.clear_bounds(
                            super::motion::body(self.dimensions, from).swept([0., rise, 0.]),
                        )))
                    .then_some(next)
            };
            let sides = [(0, 1), (-1, 0), (0, -1), (1, 0)];
            let adjacent = sides.map(&mut step);
            for next in adjacent.into_iter().flatten() {
                visit(next);
            }
            let narrow = self.dimensions[0] < 0.5;
            let walkable = |p: Cell| {
                !narrow
                    || self
                        .cell(p)
                        .is_some_and(|(name, _)| !name.ends_with("_door"))
            };
            let post = |i: usize| self.post([node[0] + sides[i].0, node[1], node[2] + sides[i].1]);
            for i in 0..4 {
                let j = (i + 1) % 4;
                let diagonal = adjacent[i].is_some_and(|p| downhill(p) && walkable(p))
                    && adjacent[j].is_some_and(|p| downhill(p) && walkable(p));
                if (diagonal || (narrow && post(i) && post(j)))
                    && let Some(next) = step((sides[i].0 + sides[j].0, sides[i].1 + sides[j].1))
                    && downhill(next)
                    && walkable(next)
                {
                    visit(next);
                }
            }
        }
        // PathFinder returns the closest reachable node even when a player
        // is in midair or on the far side of an impassable obstruction.
        let mut path = Vec::new();
        while closest != start {
            path.push(closest);
            closest = best[&closest].2;
        }
        Some(path)
    }

    fn destination(
        &self,
        start: Cell,
        panic: bool,
        wet: bool,
        random: &mut LegacyRandomSource,
    ) -> Option<Cell> {
        let (radius, rise) = if panic {
            (5, 4)
        } else if wet && !matches!(self.kind, Kind::Strider | Kind::Silverfish) {
            (15, 7)
        } else {
            (10, 7)
        };
        let chance = if self.kind == Kind::Enderman {
            0.
        } else if matches!(self.kind, Kind::Cat | Kind::Ocelot) {
            1.0000001e-5
        } else {
            0.001
        };
        // Striders and silverfish use RandomStrollGoal.
        let strider = self.kind == Kind::Strider;
        let land = !strider
            && self.kind != Kind::PolarBear
            && self.kind != Kind::Silverfish
            && !panic
            && (wet || random.next_float() >= chance);
        let mut best = None;
        // RandomPos considers ten candidates. Animals prefer grass, and
        // when no light data is available other scores retain the first tie.
        for _ in 0..10 {
            let mut pos = [
                start[0] + random.next_int_inclusive(-radius, radius),
                start[1] + random.next_int_inclusive(-rise, rise),
                start[2] + random.next_int_inclusive(-radius, radius),
            ];
            if strider && self.lava_surface(pos) {
                if pos != start && self.clear(pos) && !matches!(best, Some((true, _))) {
                    best = Some((true, pos));
                }
                continue;
            }
            if (strider && wet)
                || self
                    .solid_floor_height([pos[0], pos[1] - 1, pos[2]])
                    .is_none()
            {
                continue;
            }
            if land {
                while pos[1] < start[1] + rise
                    && self.cell(pos).is_some_and(|(_, m)| m.blocks_motion)
                {
                    pos[1] += 1;
                }
            }
            if pos == start || !self.support(pos) || !self.clear(pos) {
                continue;
            }
            let preferred = !strider
                && (self.kind == Kind::Silverfish || !self.kind.hostile())
                && self
                    .cell([pos[0], pos[1] - 1, pos[2]])
                    .is_some_and(|(name, _)| {
                        if self.kind == Kind::Silverfish {
                            host(name)
                        } else {
                            name == "minecraft:grass_block"
                        }
                    });
            if best.is_none() || (preferred && matches!(best, Some((false, _)))) {
                best = Some((preferred, pos));
            }
        }
        best.map(|(_, pos)| pos)
    }

    fn visible(&self, from: Point, to: Point) -> bool {
        crate::targeting::clear_path(self.registry, from, to, |[x, y, z]| (self.block)(x, y, z))
            == Some(true)
    }
}

impl Mob {
    /// DefaultRandomPos.getPosTowards for the raid approach and a stuck
    /// village search. Ten bounded attempts, sampling only loaded walk nodes.
    pub(crate) fn raid_waypoint(
        &self,
        registry: &RegistrySnapshot,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        goal: Cell,
        limits: (f64, i32, f32),
        rng: &mut LegacyRandomSource,
    ) -> Option<Cell> {
        let terrain = Terrain::for_mob(self, registry, block);
        let (radius, vertical, spread) = limits;
        let [x, y, z] = self.pose.pos;
        let [gx, _, gz] = center(goal);
        let angle = aim_radians(gz - z, gx - x) - f64::from(std::f32::consts::FRAC_PI_2);
        let mut result = None;
        for _ in 0..10 {
            let theta = angle + f64::from(2. * rng.next_float() - 1.) * f64::from(spread);
            let dist = rng.next_double().sqrt() * radius * f64::from(std::f32::consts::SQRT_2);
            let (dx, dz) = (-dist * theta.sin(), dist * theta.cos());
            if dx.abs() > radius || dz.abs() > radius {
                continue;
            }
            let pos = [
                x.floor() as i32 + dx.floor() as i32,
                y.floor() as i32 + rng.next_int_inclusive(-vertical, vertical),
                z.floor() as i32 + dz.floor() as i32,
            ];
            if result.is_none() && terrain.support(pos) && terrain.clear(pos) {
                result = Some(pos);
            }
        }
        result
    }

    pub(super) fn speed_modifier(&self) -> f64 {
        if let Some(goal) = self.brain.march.as_deref()
            && goal.pace > 0.
            && self.brain.raid.is_some()
        {
            return goal.pace;
        }
        match (self.kind, self.brain.panic > 0) {
            (Kind::ZombieHorse, _) if self.mob_passenger().is_some() => 1.4,
            (Kind::Creaking, _) => {
                if self.brain.prey.is_some() {
                    1.
                } else {
                    0.3
                }
            }
            (Kind::Wolf, false) if self.brain.avoiding => 1.5,
            (kind, _) if self.brain.avoiding && (kind.spider() || kind.skeleton_family()) => {
                if self
                    .brain
                    .avoid_target
                    .is_some_and(|p| distance_sq(self.pose.pos, p) < 49.)
                {
                    1.2
                } else {
                    1.
                }
            }
            (Kind::Rabbit, _) => self.rabbit_pace(),
            (Kind::Fox, panic) => {
                if panic {
                    2.2
                } else if self.brain.avoiding {
                    1.6
                } else if self.brain.pursuing || self.fox.as_ref().is_some_and(|f| f.bush.is_some())
                {
                    1.2
                } else if self.brain.parent.is_some() {
                    1.25
                } else {
                    1.
                }
            }
            (Kind::Panda, panic) => {
                if panic || self.brain.avoiding {
                    2.
                } else if self.brain.pursuing {
                    1.2
                } else if self.brain.parent.is_some() {
                    1.25
                } else {
                    1.
                }
            }
            (Kind::Hoglin, _) => {
                if self.brain.pursuing {
                    1.
                } else if let Some(nether) = &self.nether {
                    if nether.flee.is_some() {
                        f64::from(1.3f32)
                    } else if nether.nearby_repellent(self.pose.pos).is_some() {
                        1.
                    } else if nether.hoglin_returning_home
                        || self.brain.mate.is_some()
                        || self.brain.parent.is_some()
                    {
                        f64::from(0.6f32)
                    } else {
                        f64::from(0.4f32)
                    }
                } else {
                    f64::from(0.4f32)
                }
            }
            (kind, _) if kind.nether() => {
                if self.brain.pursuing
                    || self
                        .nether
                        .as_ref()
                        .is_some_and(|n| n.flee.is_some() || n.repellent.is_some())
                {
                    1.
                } else {
                    f64::from(0.6f32)
                }
            }
            (
                Kind::Axolotl
                | Kind::Tadpole
                | Kind::Dolphin
                | Kind::Nautilus
                | Kind::ZombieNautilus,
                _,
            ) => 1.,
            (Kind::Turtle, _) if self.brain.tempted.is_some() => 1.1,
            (Kind::Turtle, _) => 1.,
            (Kind::Frog, _) => self.frog.as_ref().map_or(1., |f| f.pace),
            (Kind::Breeze, _) => f64::from(0.6f32),
            (Kind::Villager, _) if self.villager.ai.speed > 0. => self.villager.ai.speed,
            (Kind::WanderingTrader, true) => 0.5,
            (Kind::WanderingTrader, false) => self.villager.ai.speed.max(0.35),
            (Kind::Villager, true) => 0.75,
            (Kind::Villager, false) => 0.5,
            (Kind::CamelHusk, _) if self.mob_passenger().is_some() => 4.,
            (Kind::Camel | Kind::CamelHusk, true) => 4.,
            (Kind::Camel, false) if self.brain.mate.is_some() => 1.,
            (Kind::Camel | Kind::CamelHusk, false)
                if self.brain.tempted.is_some() || self.brain.parent.is_some() =>
            {
                2.5
            }
            (Kind::Camel | Kind::CamelHusk, false) => 2.,
            (kind, false)
                if kind.horse_family() && !self.horse.tamed && self.passenger().is_some() =>
            {
                1.2
            }
            (kind, _) if kind.llama() && self.brain.caravan.is_some() => self.brain.caravan_speed,
            (Kind::TraderLlama, true) => 2.,
            (Kind::Llama, true) => 1.2,
            (kind, false) if kind.llama() && self.has_leash() => 2.,
            (kind, false)
                if kind.llama() && (self.brain.tempted.is_some() || self.brain.prey.is_some()) =>
            {
                1.25
            }
            (Kind::TraderLlama | Kind::Llama, false)
                if self.brain.parent.is_some() || self.brain.mate.is_some() =>
            {
                1.
            }
            (Kind::TraderLlama | Kind::Llama, false) => 0.7,
            (kind, true) if kind.equine() => 1.2,
            (kind, false) if kind.equine() && self.brain.tempted.is_some() => 1.25,
            (kind, false)
                if kind.equine() && self.brain.parent.is_none() && self.brain.mate.is_none() =>
            {
                0.7
            }
            (kind, false) if kind.equine() => 1.,
            (Kind::Warden, _) if self.brain.prey.is_some() => 1.2,
            (Kind::Warden, _)
                if self
                    .warden
                    .as_ref()
                    .is_some_and(|w| w.disturbance.is_some()) =>
            {
                0.7
            }
            (Kind::Warden, _) => 0.5,
            (Kind::Ravager, _) if !self.brain.pursuing => 0.4,
            (Kind::Cow | Kind::Mooshroom, true) => 2.,
            (Kind::CopperGolem, true) => 1.5,
            (Kind::Strider, true) => 1.65,
            (Kind::Pig | Kind::Sheep, true) => 1.25,
            (Kind::Chicken, true) => 1.4,
            (Kind::Cat | Kind::Wolf, true) => 1.5,
            (Kind::Cat, false) if self.wolf.following => 1.,
            (Kind::Cat, false)
                if self
                    .cat
                    .rest
                    .as_ref()
                    .is_some_and(|r| r.target.is_some() && r.bed) =>
            {
                1.1
            }
            (Kind::PolarBear, true) => 2.,
            (Kind::Armadillo, true) => 2.,
            (Kind::Goat, true) => 2.,
            (Kind::Goat, false) if self.goat.as_ref().is_some_and(|g| g.charging()) => 3.,
            (Kind::Goat, false)
                if self.brain.parent.is_some()
                    || self.brain.tempted.is_some()
                    || self.goat.as_ref().is_some_and(|g| g.ram.is_some()) =>
            {
                1.25
            }
            (Kind::Armadillo, false)
                if self.brain.tempted.is_some() || self.brain.parent.is_some() =>
            {
                1.25
            }
            (Kind::PolarBear, false) if self.brain.pursuing || self.brain.parent.is_some() => 1.25,
            (Kind::Ocelot, _) if self.brain.tempted.is_some() || self.cat.stalking => 0.6,
            (Kind::Ocelot, _) if self.cat.running => 1.33,
            (Kind::Ocelot, _) => 0.8,
            (Kind::Cat, false) if self.brain.tempted.is_some() => 0.6,
            (Kind::Cat, false) if self.cat.fleeing && self.cat.running => 1.33,
            (Kind::Cat, false) => 0.8,
            (Kind::IronGolem, _) if !self.brain.pursuing => 0.6,
            (Kind::SnowGolem, _) if self.brain.prey.is_some() => 1.25,
            (Kind::Pillager, _) => self.pillager.as_deref().map_or(0.6, super::Pillager::speed),
            (Kind::Vindicator, _) if !self.brain.pursuing => 0.6,
            (Kind::Illusioner, _) if self.brain.bow.strafing > 0 => 0.25,
            (Kind::Illusioner, _) if self.brain.pursuing => Illusioner::BOW_GOAL.0,
            (Kind::Illusioner, _) if self.brain.avoiding => 1.2,
            (Kind::Illusioner, _) => 0.6,
            (Kind::Evoker, _) if self.brain.pursuing => 1.,
            (Kind::Evoker, _) => 0.6,
            (Kind::Creeper, _) if self.brain.avoiding_cat => 1.2,
            (Kind::Creeper, _) if !self.brain.pursuing => 0.8,
            (Kind::Cow | Kind::Mooshroom, false)
                if self.brain.parent.is_some() || self.brain.tempted.is_some() =>
            {
                1.25
            }
            (Kind::Sheep, false) if self.brain.tempted.is_some() => 1.1,
            (Kind::Pig, false) if self.brain.tempted.is_some() => 1.2,
            (Kind::Strider, false) if self.brain.tempted.is_some() => 1.4,
            (_, false) if self.brain.parent.is_some() => 1.1,
            (Kind::Spider | Kind::CaveSpider, _) if !self.brain.pursuing => 0.8,
            (Kind::Skeleton | Kind::Stray | Kind::Bogged | Kind::Parched, _)
                if self.armed_archer() =>
            {
                if self.brain.bow.strafing > 0 {
                    0.25
                } else {
                    1.
                }
            }
            (
                Kind::Skeleton | Kind::WitherSkeleton | Kind::Stray | Kind::Bogged | Kind::Parched,
                _,
            ) if self.brain.pursuing => 1.2,
            _ => 1.,
        }
    }

    pub(crate) fn eyes(&self) -> Point {
        let mut pos = self.pose.pos;
        pos[1] += self.eye_height();
        pos
    }

    pub(super) fn eye_height(&self) -> f64 {
        let eye = self.default_eye_height();
        let scale = self.body_scale();
        if scale == 1. {
            eye
        } else {
            f64::from(eye as f32 * scale)
        }
    }

    fn default_eye_height(&self) -> f64 {
        // Baby dimensions override the entity type, including eye heights.
        match self.kind {
            Kind::ZombieVillager if self.baby_zombie => f64::from(0.67f32),
            Kind::Zombie | Kind::Drowned if self.baby_zombie => f64::from(0.775f32),
            Kind::Husk if self.baby_zombie => f64::from(0.825f32),
            Kind::ZombifiedPiglin if self.baby_zombie => f64::from(0.78f32),
            Kind::Cow | Kind::Mooshroom if self.baby() => f64::from(0.69f32),
            Kind::Pig if self.baby() => 0.40625,
            Kind::Sheep if self.baby() => 0.65625,
            Kind::Chicken if self.baby() => 0.28125,
            Kind::Rabbit if self.baby() => f64::from(0.39f32),
            Kind::Rabbit => f64::from(0.59f32),
            Kind::Fox if self.baby() => 0.34375,
            Kind::Fox => f64::from(0.4f32),
            Kind::Panda if self.baby() => 0.28125,
            Kind::Panda => f64::from(1.25f32 * 0.85),
            Kind::Strider if self.baby() => 0.4375,
            Kind::TraderLlama | Kind::Llama => {
                f64::from(1.7765f32 * if self.baby() { 0.5 } else { 1. })
            }
            Kind::Camel | Kind::CamelHusk => self.camel.eye_height(self.baby()),
            Kind::Ravager => f64::from(2.2f32 * 0.85),
            Kind::Warden => f64::from(2.9f32 * 0.85),
            Kind::Horse | Kind::SkeletonHorse | Kind::ZombieHorse => {
                f64::from(1.52f32 * if self.baby() { 0.7 } else { 1. })
            }
            Kind::Donkey => f64::from(1.425f32 * if self.baby() { 0.5 } else { 1. }),
            Kind::Mule => f64::from(1.52f32 * if self.baby() { 0.5 } else { 1. }),
            Kind::Cow | Kind::Mooshroom => f64::from(1.3f32),
            Kind::Sniffer => f64::from(1.05f32 * if self.baby() { 0.5 } else { 1. }),
            Kind::SulfurCube => {
                f64::from(0.175f32 * f32::from(self.sulfur_cube.unwrap_or_default().size))
            }
            Kind::Pig => f64::from(0.9f32 * 0.85),
            Kind::Sheep => f64::from(1.235f32),
            Kind::Strider | Kind::Creeper => f64::from(1.7f32 * 0.85),
            Kind::Chicken => f64::from(0.644f32),
            Kind::Bee => f64::from(if self.baby() { 0.15f32 } else { 0.3f32 }),
            Kind::Wolf | Kind::Cat | Kind::Ocelot | Kind::PolarBear if self.baby() => 0.34375,
            Kind::Ocelot => f64::from(0.7f32 * 0.85),
            Kind::PolarBear => f64::from(1.4f32 * 0.85),
            Kind::Armadillo if self.baby() => 0.21875,
            Kind::Armadillo => f64::from(0.26f32),
            Kind::Goat => f64::from(
                (if self.baby() {
                    0.59375f32
                } else {
                    1.3f32 * 0.85
                }) * if self.goat.as_ref().is_some_and(|g| g.airborne) {
                    0.7
                } else {
                    1.
                },
            ),
            Kind::Wolf => f64::from(0.68f32),
            Kind::Cat => 0.35,
            Kind::Villager if self.villager.ai.sleeping.is_some() => f64::from(0.2f32),
            Kind::Villager if self.baby() => f64::from(0.63f32),
            Kind::Villager | Kind::WanderingTrader => f64::from(1.62f32),
            Kind::Witch => 1.62,
            Kind::Pillager | Kind::Vindicator | Kind::Evoker | Kind::Illusioner => {
                f64::from(1.95f32 * 0.85)
            }
            Kind::Giant => f64::from(10.44f32),
            Kind::Mannequin => self
                .mannequin
                .as_deref()
                .map_or(f64::from(1.62f32), Mannequin::eye_height),
            Kind::Allay => f64::from(0.36f32),
            Kind::Bat => f64::from(0.45f32),
            Kind::Parrot => f64::from(0.54f32),
            Kind::Piglin if self.baby() => f64::from(0.78f32),
            Kind::Piglin | Kind::PiglinBrute => f64::from(1.79f32),
            Kind::Hoglin | Kind::Zoglin => f64::from(self.default_dimensions()[1] as f32 * 0.85),
            Kind::Phantom(size) => f64::from(0.175f32 * (1. + f32::from(size) * 0.15)),
            Kind::Vex => f64::from(0.51875f32),
            Kind::Blaze => f64::from(1.8f32 * 0.85),
            Kind::HappyGhast if self.baby() => 0.46875,
            Kind::Ghast | Kind::HappyGhast => f64::from(2.6f32),
            Kind::Breeze => f64::from(1.3452f32),
            Kind::WitherSkeleton => f64::from(2.1f32),
            Kind::Zombie
            | Kind::ZombieVillager
            | Kind::Drowned
            | Kind::Husk
            | Kind::ZombifiedPiglin
            | Kind::Skeleton
            | Kind::Stray
            | Kind::Bogged
            | Kind::Parched => f64::from(1.74f32),
            Kind::Spider => f64::from(0.65f32),
            Kind::CaveSpider => f64::from(0.45f32),
            Kind::Shulker if self.brain.shulker_face == 0 => {
                f64::from((1. + self.brain.peek_amount) * 0.5)
            }
            Kind::Shulker => 0.5,
            Kind::IronGolem => f64::from(2.7f32 * 0.85),
            Kind::SnowGolem => f64::from(1.7f32),
            Kind::CopperGolem => 0.8125,
            Kind::Guardian => f64::from(0.425f32),
            Kind::Cod => f64::from(0.195f32),
            Kind::Tadpole => f64::from(0.19500001f32),
            Kind::Dolphin => f64::from(if self.baby() { 0.09375f32 } else { 0.3 }),
            Kind::Nautilus | Kind::ZombieNautilus => {
                f64::from(0.2751f32 * if self.baby() { 0.5 } else { 1. })
            }
            Kind::Frog => f64::from(0.425f32),
            Kind::Turtle => f64::from(if self.baby() {
                0.4f32 * 0.85 * 0.3
            } else {
                0.4 * 0.85
            }),
            Kind::Squid | Kind::GlowSquid => f64::from(if self.baby() { 0.37f32 } else { 0.4 }),
            Kind::Axolotl => f64::from(if self.baby() { 0.09375f32 } else { 0.2751 }),
            Kind::Salmon | Kind::TropicalFish => f64::from(0.26f32 * self.fish.scale(self.kind)),
            Kind::Pufferfish => f64::from(0.455f32 * self.fish.scale(self.kind)),
            Kind::ElderGuardian => f64::from(0.99875f32),
            Kind::Enderman => f64::from(2.55f32),
            Kind::Creaking => f64::from(2.3f32),
            Kind::Wither => f64::from(3.5f32 * 0.85),
            Kind::Endermite | Kind::Silverfish => f64::from(0.13f32),
            Kind::Slime(size) | Kind::MagmaCube(size) => f64::from(0.325f32 * f32::from(size)),
        }
    }

    fn look(
        &mut self,
        terrain: &Terrain<'_>,
        players: &[Target],
        select: bool,
        random: &mut LegacyRandomSource,
    ) {
        let range = match self.kind {
            kind if kind.hostile() => 8.,
            Kind::Cat | Kind::Ocelot => 10.,
            Kind::Parrot => 6.,
            Kind::Wolf => 8.,
            _ => 6.,
        };
        let eyes = self.eyes();
        let walking = !self.brain.path.is_empty();
        let brain = &mut self.brain;
        let nearest = |reference, sight: bool| {
            players
                .iter()
                .copied()
                .filter(|p| distance_sq(self.pose.pos, p.pos) <= range * range)
                .filter(|p| !sight || terrain.visible(eyes, p.eyes()))
                .min_by(|a, b| {
                    distance_sq(reference, a.pos).total_cmp(&distance_sq(reference, b.pos))
                })
                .map(Target::eyes)
        };
        if brain.look_ticks <= 0 || (walking && brain.looking_around) {
            brain.look_target = None;
        }
        if select
            && !brain.pursuing
            && brain.mate.is_none()
            && brain.tempted.is_none()
            && brain.look_target.is_none()
        {
            if random.next_float() < 0.02
                && let Some(player) = nearest(eyes, true)
            {
                brain.look_target = Some(player);
                // LookAtPlayerGoal runs on alternate ticks. LookControl
                // keeps each sample active for two control ticks.
                brain.look_ticks = ((41 + random.next_bounded(40)) / 2) * 2;
                brain.looking_around = false;
            } else if !walking && self.kind != Kind::Cat && random.next_float() < 0.02 {
                let angle = std::f64::consts::TAU * random.next_double();
                brain.look_target = Some([angle.cos(), 0., angle.sin()]);
                brain.look_ticks = 20 + random.next_bounded(20);
                brain.looking_around = true;
            }
        }
        if select
            && !brain.pursuing
            && brain.mate.is_none()
            && brain.tempted.is_none()
            && !brain.looking_around
            && !self.wolf.interested
            && !self.wolf.following
            && let Some(target) = brain.look_target
        {
            // Follow the previous sample while the player remains in range.
            brain.look_target = nearest(target, false);
        }
        self.pose.rotation[1] = 0.;
        if let Some(target) = brain.look_target {
            brain.look_ticks -= 1;
            let [dx, dy, dz] = if brain.looking_around {
                target
            } else {
                std::array::from_fn(|d| target[d] - eyes[d])
            };
            let (speed, pitch) = if brain.pursuing {
                (30., 30.)
            } else {
                (HEAD_SPEED, 40.)
            };
            if dx.abs() > 1e-5 || dz.abs() > 1e-5 {
                let yaw = aim_degrees(dz, dx) - 90.;
                brain.head_yaw += turn_delta(brain.head_yaw, yaw, speed);
            }
            let horizontal = (dx * dx + dz * dz).sqrt();
            if dy.abs() > 1e-5 || horizontal > 1e-5 {
                self.pose.rotation[1] = (-aim_degrees(dy, horizontal)).clamp(-pitch, pitch);
            }
        } else {
            brain.head_yaw += turn_delta(brain.head_yaw, brain.body_yaw, HEAD_SPEED);
        }
        if walking {
            let limit = if self.kind == Kind::Ravager {
                45.
            } else {
                HEAD_LIMIT
            };
            brain.head_yaw = constrain(brain.head_yaw, brain.body_yaw, limit);
        }
    }

    pub(crate) fn face_player(&mut self, target: Target, pending: bool) {
        let [x, y, z] = self.eyes();
        let dx = target.pos[0] - x;
        let dz = target.pos[2] - z;
        let yaw = aim_degrees(dz, dx) - 90.;
        let pitch = -aim_degrees(target.eye - y, dx.hypot(dz));
        if pending {
            self.pose.rotation[0] += turn_delta(self.pose.rotation[0], yaw, 10.);
        }
        self.brain.head_yaw += turn_delta(self.brain.head_yaw, yaw, HEAD_SPEED);
        self.pose.rotation[1] += turn_delta(
            self.pose.rotation[1],
            pitch,
            if pending { 10. } else { 30. },
        );
    }

    /// Mob.tickHeadTurn calls BodyRotationControl after collision resolution.
    /// A blocked walk and a real displacement produce different body turns.
    pub(crate) fn turn_body(&mut self, previous: Point) {
        let dx = self.pose.pos[0] - previous[0];
        let dz = self.pose.pos[2] - previous[2];
        let brain = &mut self.brain;
        let limit = match self.kind {
            Kind::Breeze => 30.,
            Kind::Ravager => 45.,
            _ => HEAD_LIMIT,
        };
        if matches!(self.kind, Kind::Silverfish | Kind::Endermite) {
            brain.body_yaw = self.pose.rotation[0];
        }
        if dx * dx + dz * dz > f64::from(2.5000003e-7f32) {
            brain.body_yaw = self.pose.rotation[0];
            brain.head_yaw = constrain(brain.head_yaw, brain.body_yaw, limit);
            brain.last_head_yaw = brain.head_yaw;
            brain.stable_ticks = 0;
        } else if (brain.head_yaw - brain.last_head_yaw).abs() > 15. {
            brain.stable_ticks = 0;
            brain.last_head_yaw = brain.head_yaw;
            brain.body_yaw = constrain(brain.body_yaw, brain.head_yaw, limit);
        } else {
            brain.stable_ticks = brain.stable_ticks.saturating_add(1);
            if brain.stable_ticks > 10 {
                let progress = ((brain.stable_ticks - 10) as f32 / 10.).min(1.);
                brain.body_yaw = constrain(brain.body_yaw, brain.head_yaw, limit * (1. - progress));
            }
        }
    }

    pub(crate) fn breaks_wooden_doors(&self) -> bool {
        self.gear.break_doors
            && matches!(self.kind, Kind::Zombie | Kind::Husk | Kind::ZombieVillager)
    }

    pub(crate) fn start_avoidance(
        &mut self,
        registry: &RegistrySnapshot,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        threat: Point,
    ) -> bool {
        let terrain = Terrain::for_mob(self, registry, block);
        let mut random = self.brain.rng();
        let fleeing = terrain.flee(&mut self.brain, self.pose.pos, threat, &mut random);
        self.brain.random = random.state().seed;
        if fleeing {
            self.brain.avoiding = true;
            self.brain.avoid_target = Some(threat);
            self.brain.leaping = false;
            if self.armed_archer() {
                self.reset_bow();
            }
        }
        fleeing
    }

    /// HurtByTargetGoal takes priority over NearestAttackableTargetGoal.
    /// Only the alternating full selector ticks advance unseen memory, but
    /// every melee tick needs a fresh sight check and a still eligible target.
    fn select_prey(
        &mut self,
        terrain: &Terrain<'_>,
        players: &[Target],
        select: bool,
        random: &mut LegacyRandomSource,
    ) -> Option<(Target, bool)> {
        let old = self.brain.prey;
        let memory = (self.brain.retaliating, self.brain.unseen_ticks);
        let choice = self.choose_prey(terrain, players, select, random);
        let Some(filter) = terrain.target_filter.filter(|_| self.brain.prey != old) else {
            return choice;
        };
        let reason = match choice {
            None => TargetReason::ForgotTarget,
            Some(_) if self.brain.retaliating => TargetReason::TargetAttackedEntity,
            Some(_) => TargetReason::ClosestPlayer,
        };
        let accepted = match filter(self, old, choice.map(|(target, _)| target), reason) {
            None => {
                self.brain.prey = old;
                (self.brain.retaliating, self.brain.unseen_ticks) = memory;
                players
                    .iter()
                    .find(|p| Some(p.id) == old && p.vulnerable)
                    .copied()
                    .or_else(|| terrain.residents?(self, Some(old?), random))
            }
            Some(next) => {
                if next.map(|p| p.id) == self.brain.prey {
                    return choice;
                }
                self.brain.prey = next.map(|p| p.id);
                self.brain.retaliating = false;
                self.brain.unseen_ticks = 0;
                next
            }
        };
        accepted.map(|target| (target, terrain.visible(self.eyes(), target.eyes())))
    }

    fn choose_prey(
        &mut self,
        terrain: &Terrain<'_>,
        players: &[Target],
        select: bool,
        random: &mut LegacyRandomSource,
    ) -> Option<(Target, bool)> {
        let eyes = self.eyes();
        let range = terrain.follow_range;
        let aquatic_only = self.kind == Kind::Drowned && self.brain.drowned.bright;
        let cube = self.kind.cube_size().is_some();
        let cub_threat = (self.kind == Kind::PolarBear
            && self.brain.retaliating
            && self.brain.prey != self.attacker)
            .then_some(self.brain.prey)
            .flatten();
        let eligible = |player: &Target| {
            player.vulnerable
                && (!cube || (player.pos[1] - self.pose.pos[1]).abs() <= 4.)
                && (!aquatic_only || terrain.swimming_target(player))
                && (distance_sq(self.pose.pos, player.pos) <= range * range
                    || cub_threat == Some(player.id))
                && terrain.cell(player.pos.map(|v| v.floor() as i32)).is_some()
        };
        let visible = |player: Target| terrain.visible(eyes, player.eyes());
        let find = |mob: &Mob, id, random: &mut LegacyRandomSource| {
            players
                .iter()
                .find(|p| p.id == id && eligible(p))
                .copied()
                .or_else(|| terrain.residents?(mob, Some(id), random))
        };
        // EndermanLookForPlayerGoal runs on the owner with the viewer's
        // equipment and gaze. Never auto-acquire a nearby neutral player.
        if matches!(
            self.kind,
            Kind::Enderman
                | Kind::Creaking
                | Kind::ZombifiedPiglin
                | Kind::Wolf
                | Kind::Fox
                | Kind::Panda
                | Kind::Ocelot
                | Kind::PolarBear
                | Kind::IronGolem
                | Kind::Ravager
                | Kind::Warden
        ) {
            let target = players
                .iter()
                .copied()
                .find(|p| Some(p.id) == self.brain.prey && eligible(p))?;
            return Some((target, visible(target)));
        }
        // advance_damage decrements the ten-tick hurt timer before steering.
        if select
            && self.kind != Kind::Ghast
            && self.kind.cube_size().is_none()
            && self.hurt_ticks >= 8
            && let Some(attacker) = self.attacker
            && let Some(player) = find(self, attacker, random)
        {
            self.brain.prey = Some(attacker);
            self.brain.retaliating = true;
            self.brain.unseen_ticks = 0;
            return Some((player, visible(player)));
        }
        let nearest_player = |random: &mut LegacyRandomSource| {
            if !cube && random.next_bounded(5) != 0 {
                return None;
            }
            players
                .iter()
                .copied()
                .filter(eligible)
                .filter(|player| {
                    self.kind != Kind::Ghast || (player.pos[1] - self.pose.pos[1]).abs() <= 4.
                })
                .filter(|&p| visible(p))
                .min_by(|a, b| distance_sq(eyes, a.pos).total_cmp(&distance_sq(eyes, b.pos)))
        };
        // SpiderTargetGoal only starts in the dark. SpiderAttackGoal can
        // keep an existing target in light, with a 1/100 chance to stop.
        let bright = self.kind.spider() && !self.brain.spider_dark;
        if bright && select && self.brain.pursuing && random.next_bounded(100) == 0 {
            self.brain.prey = None;
        }
        if let Some(id) = self.brain.prey
            && let Some(current) = find(self, id, random)
        {
            // A higher-priority player goal can replace village prey. Keep
            // retaliation and equal-priority killer rabbit targets intact.
            if select
                && !bright
                && !self.brain.retaliating
                && self.kind != Kind::Rabbit
                && terrain.residents.is_some()
                && !players.is_empty()
                && !players.iter().any(|p| p.id == id)
                && let Some(player) = nearest_player(random)
            {
                self.brain.prey = Some(player.id);
                self.brain.unseen_ticks = 0;
                return Some((player, true));
            }
            let seen = visible(current);
            if select {
                let breaking = self.kind.zombie()
                    && self
                        .brain
                        .march
                        .as_ref()
                        .is_some_and(|m| m.breach.is_some());
                self.brain.unseen_ticks = if seen || breaking || terrain.unseen_resident == Some(id)
                {
                    0
                } else {
                    self.brain.unseen_ticks + 1
                };
            }
            let memory = if self.brain.retaliating { 300 } else { 60 };
            if self.brain.unseen_ticks <= memory / 2 && (seen || !cube) {
                return Some((current, seen));
            }
        }
        self.brain.prey = None;
        self.brain.retaliating = false;
        self.brain.unseen_ticks = 0;
        if !select || bright {
            return None;
        }
        if let Some(player) = nearest_player(random) {
            self.brain.prey = Some(player.id);
            return Some((player, true));
        }
        let other = terrain.residents?(self, None, random)?;
        self.brain.prey = Some(other.id);
        Some((other, visible(other)))
    }

    /// The player branch of NearestAttackableTargetGoal uses direct
    /// nearest-player queries, without the shulker's mob search AABB.
    pub(crate) fn shulker_target(
        &mut self,
        registry: &RegistrySnapshot,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        players: &[Target],
        select: bool,
        filter: &TargetFilter<'_>,
        residents: &ResidentQuery<'_>,
    ) -> Option<Target> {
        self.ranged_target(registry, block, players, select, filter, Some(residents))
            .map(|(player, _)| player)
    }

    pub(crate) fn blaze_target(
        &mut self,
        registry: &RegistrySnapshot,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        players: &[Target],
        filter: &TargetFilter<'_>,
    ) -> Option<(Target, bool)> {
        let select = self.ticks <= 1 || self.ticks.wrapping_add(self.id) & 1 == 0;
        self.ranged_target(registry, block, players, select, filter, None)
    }

    fn ranged_target(
        &mut self,
        registry: &RegistrySnapshot,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        players: &[Target],
        select: bool,
        filter: &TargetFilter<'_>,
        residents: Option<&ResidentQuery<'_>>,
    ) -> Option<(Target, bool)> {
        let mut terrain = Terrain::for_mob(self, registry, block);
        terrain.target_filter = Some(filter);
        terrain.residents = residents;
        let mut random = self.brain.rng();
        let target = self.select_prey(&terrain, players, select, &mut random);
        self.brain.random = random.state().seed;
        target
    }

    fn spear_weapon(&self) -> Option<&'static KineticWeapon> {
        use crate::item_behaviors_inventory::ItemId;
        use std::sync::OnceLock;
        static IRON: OnceLock<KineticWeapon> = OnceLock::new();
        static GOLD: OnceLock<KineticWeapon> = OnceLock::new();
        if !matches!(
            self.kind,
            Kind::Zombie | Kind::Husk | Kind::ZombifiedPiglin | Kind::Piglin
        ) {
            return None;
        }
        let item = self.equipped_item(0)?;
        if item.components().get("!minecraft:kinetic_weapon").is_some() {
            return None;
        }
        let cache = match item.id.as_str() {
            "minecraft:iron_spear" => &IRON,
            "minecraft:golden_spear" => &GOLD,
            _ => return None,
        };
        Some(cache.get_or_init(|| {
            let data = ItemId::by_name(&item.id)
                .unwrap()
                .item()
                .component("kinetic_weapon")
                .unwrap();
            serde_json::from_str(data).expect("built-in spear kinetic weapon")
        }))
    }

    pub(crate) fn using_spear(&self) -> bool {
        self.health > 0.
            && !self.no_ai
            && self.brain.spear_goal.as_ref().is_some_and(|s| {
                s.phase() == SpearStatus::Charging
                    && self.brain.prey == Some(s.target)
                    && self.spear_weapon() == Some(s.weapon)
            })
    }

    pub(crate) fn spear_ready(&self) -> bool {
        self.brain.attack_delay == 0
            && self.using_spear()
            && self.brain.spear_goal.as_ref().is_some_and(|s| {
                s.weapon.compute_damage_use_duration() - s.state.engagement_ticks()
                    >= s.weapon.delay_ticks
            })
    }

    pub(crate) fn spear_stab(&self, speed: f64, target_speed: f64) -> Option<f32> {
        let s = self.brain.spear_goal.as_ref()?;
        if !self.using_spear() || self.brain.attack_delay > 0 {
            return None;
        }
        let elapsed = s.weapon.compute_damage_use_duration() - s.state.engagement_ticks();
        let base = self.custom_melee().map(f64::from).unwrap_or_else(|| {
            let unarmed = if matches!(self.kind, Kind::Zombie | Kind::Husk) {
                3.
            } else {
                5.
            };
            let bonus = if self
                .equipped_item(0)
                .is_some_and(|it| it.id == "minecraft:iron_spear")
            {
                2.
            } else {
                0.
            };
            (unarmed + bonus + self.effects.attack_damage_modifier()).max(0.)
        });
        let hit = s.weapon.stab(elapsed, speed, target_speed, false, base)?;
        hit.deals_damage.then_some(hit.damage)
    }

    pub(crate) fn stop_spear(&mut self) {
        if self.brain.spear_goal.take().is_some() {
            self.brain.path.clear();
            self.brain.target = None;
            self.brain.pursuing = false;
            self.brain.attack_delay = 0;
        }
    }

    // Both the zombie goal and Piglin fight activity use the same distances.
    // Count item use every game tick and fleeing on reduced goal ticks.
    pub(crate) fn spear_goal(
        &mut self,
        enemy: Target,
        random: &mut LegacyRandomSource,
    ) -> Option<(Point, Point)> {
        let Some(weapon) = self.spear_weapon() else {
            self.stop_spear();
            return None;
        };
        if self
            .brain
            .spear_goal
            .as_ref()
            .is_some_and(|s| s.target != enemy.id || s.weapon != weapon)
        {
            self.stop_spear();
        }
        let s = self.brain.spear_goal.get_or_insert_with(|| {
            Box::new(Spear {
                target: enemy.id,
                weapon,
                state: SpearUseState::default(),
            })
        });
        let pos = self.pose.pos;
        let d = distance_sq(pos, enemy.pos);
        self.brain.pursuing = true;
        self.brain.look_target = Some(enemy.eyes());
        self.brain.look_ticks = 2;
        if s.state.not_engaged_yet() && d <= 100. {
            s.state
                .start_engagement(weapon.compute_damage_use_duration());
        }
        if s.state.tick_and_check_engagement() {
            s.state.begin_retreat();
        }
        let retreat = s.phase() == SpearStatus::Retreat;
        let reached = s
            .state
            .away_position()
            .is_some_and(|p| distance_sq(pos, p) <= 1.);
        if retreat && (reached || self.ticks & 1 == 0 && s.state.tick_and_check_fleeing()) {
            self.stop_spear();
            return Some((pos, enemy.eyes()));
        }
        if reached {
            s.state.set_away_position(None);
        }
        if s.state.away_position().is_none() && (retreat || d < 4.) {
            let radius = if retreat {
                9. + random.next_double() * 2.
            } else {
                6. + random.next_double()
            };
            let radius = radius
                + if self.brain.mob_mount.is_some() {
                    2.
                } else {
                    0.
                };
            let angle = (pos[2] - enemy.pos[2]).atan2(pos[0] - enemy.pos[0])
                + (random.next_double() - 0.5) * 0.6;
            let (sin, cos) = angle.sin_cos();
            s.state.set_away_position(Some([
                enemy.pos[0] + radius * cos,
                pos[1],
                enemy.pos[2] + radius * sin,
            ]));
        }
        Some((s.state.away_position().unwrap_or(enemy.pos), enemy.eyes()))
    }

    /// Spider and wolf goals follow even when line of sight is lost.
    /// The goal start check, route refresh and swing each have their own timer.
    fn pursue(
        &mut self,
        terrain: &mut Terrain<'_>,
        players: &[Target],
        select: bool,
        can_path: bool,
        random: &mut LegacyRandomSource,
    ) -> Option<Strike> {
        let selected = self.select_prey(terrain, players, select, random);
        terrain.fall_limit = self.navigation_fall_limit();
        if self.kind == Kind::Creeper && self.creeper_goal(terrain, selected, select, random) {
            return None;
        }
        if matches!(self.kind, Kind::Zombie | Kind::Husk | Kind::ZombifiedPiglin) {
            if let Some((enemy, _)) = selected
                && let Some((point, _)) = self.spear_goal(enemy, random)
            {
                self.brain.attack_delay = (self.brain.attack_delay - 1).max(0);
                let goal = point.map(|v| v.floor() as i32);
                if can_path
                    && (self.brain.target.map(|p| p.map(|v| v.floor() as i32)) != Some(goal)
                        || self.brain.path.is_empty())
                {
                    self.brain.path =
                        terrain.path(terrain.node_at(self.pose.pos), terrain.node_at(point));
                    self.brain.target = Some(point);
                }
                self.face_player(enemy, false);
                return None;
            }
            self.stop_spear();
        }
        if self.kind.spider() && self.mob_passenger().is_some() {
            self.brain.pursuing = false;
            self.brain.path.clear();
            self.brain.target = None;
            return None;
        }
        let equipped = self.plugin_equipment_slot(0);
        let armed = equipped.map_or_else(|| self.gear.damage_bonus().is_some(), Option::is_some);
        let overridden = if equipped.is_some() {
            let key = crate::attributes::Key::AttackDamage;
            self.native_attribute(key)
                .map(|native| self.attributes.value(key, &native) as f32)
        } else {
            self.custom_melee()
        };
        let brain = &mut self.brain;
        let spider = self.kind.spider();
        let persistent = spider
            || self.kind.zombie()
            || matches!(
                self.kind,
                Kind::Wolf
                    | Kind::Fox
                    | Kind::Panda
                    | Kind::PolarBear
                    | Kind::Ocelot
                    | Kind::IronGolem
                    | Kind::Ravager
                    | Kind::Warden
            );
        brain.melee_check_delay = (brain.melee_check_delay - 1).max(0);
        if brain.pursuing
            && (selected.is_none()
                || !persistent && select && brain.path.is_empty()
                    && brain.ground_recompute.pending.is_none())
        {
            brain.pursuing = false;
            brain.path.clear();
            brain.target = None;
        }
        // LeapAtTargetGoal takes priority over SpiderAttackGoal. Its
        // reducedTickDelay(5) is three full selector ticks.
        if spider || matches!(self.kind, Kind::Wolf | Kind::Ocelot) {
            if brain.leaping && !self.pose.grounded {
                return None;
            }
            brain.leaping = false;
            if select
                && self.pose.grounded
                && let Some((target, _)) = selected
                && (4.0..=16.0).contains(&distance_sq(self.pose.pos, target.pos))
                && random.next_bounded(3) == 0
            {
                let [x, _, z] = self.pose.pos;
                let (mut dx, mut dz) = (target.pos[0] - x, target.pos[2] - z);
                let length_sq = dx * dx + dz * dz;
                if length_sq > 1e-7 {
                    let [vx, _, vz] = self.pose.motion;
                    dx = dx / length_sq.sqrt() * 0.4 + vx * 0.2;
                    dz = dz / length_sq.sqrt() * 0.4 + vz * 0.2;
                }
                let rise = if self.kind == Kind::Ocelot {
                    0.3f32
                } else {
                    0.4f32
                };
                self.pose.motion = [dx, f64::from(rise), dz];
                brain.leaping = true;
                brain.pursuing = false;
                brain.path.clear();
                brain.target = None;
                return None;
            }
        }
        if !brain.pursuing {
            if !select || brain.melee_check_delay > 0 {
                return None;
            }
            brain.melee_check_delay = 20;
        }
        let (player, seen) = selected?;
        let mut strike = Strike {
            kind: self.kind,
            dimensions: terrain.dimensions,
            damage: if let Some(amount) = overridden {
                if self.kind == Kind::Vindicator && brain.raid_enchant > 0 {
                    amount + 0.5 + 0.5 * f32::from(brain.raid_enchant)
                } else {
                    amount
                }
            } else if self.kind == Kind::Rabbit && self.rabbit.variant == 99 {
                (8. + self.effects.attack_damage_modifier()).max(0.) as f32
            } else if self.kind == Kind::ZombifiedPiglin && brain.piglin.spear {
                (5. + self.effects.attack_damage_modifier()).max(0.) as f32
            } else if self.kind == Kind::Vindicator && brain.raid_enchant > 0 {
                self.kind.melee_damage(&self.effects) + 0.5 + 0.5 * f32::from(brain.raid_enchant)
            } else if let Some(bonus) = self.gear.damage_bonus() {
                (3. + bonus + self.effects.attack_damage_modifier()).max(0.) as f32
            } else {
                self.kind.melee_damage(&self.effects)
            },
            target: player.id,
            source: self.id,
            uuid: self.uuid,
            pose: self.pose,
            health: self.health,
            armed,
            trial_knockback: self.gear.trial_knockback(),
            baby_zombie: self.baby_zombie,
            burning: matches!(
                self.kind,
                Kind::Zombie | Kind::ZombieVillager | Kind::Drowned | Kind::Husk
            ) && !armed
                && self.fire_ticks > 0,
        };
        let in_reach = strike.in_reach(&player.body);
        if self.kind == Kind::Ocelot {
            let dist = distance_sq(self.pose.pos, player.pos);
            self.cat.running = !in_reach && dist < 16.;
            self.cat.stalking = !self.cat.running && dist < 225.;
        }
        let start = terrain.node_at(self.pose.pos);
        let goal = terrain.node_at(player.pos);
        let candidate = player.pos.map(|v| v.floor() as i32);
        let route = || {
            if can_path {
                terrain.path_to(start, goal, candidate, 0, Some(player.id))
            } else {
                Some(Vec::new())
            }
        };
        let starting = !brain.pursuing;
        if starting {
            brain.raise_arm_ticks = 0;
            let path = route()?;
            if path.is_empty() && !in_reach && !(spider && can_path) {
                return None;
            }
            brain.pursuing = true;
            brain.path = path;
            brain.target = None;
            brain.cooldown = 100;
            if self.kind != Kind::Creaking {
                brain.attack_delay = 0;
            }
            brain.repath_delay = 0;
        }
        brain.looking_around = false;
        brain.look_target = Some(player.eyes());
        brain.look_ticks = 2;
        brain.repath_delay = (brain.repath_delay - 1).max(0);
        if (seen || persistent)
            && brain.ground_recompute.pending.is_none()
            && brain.repath_delay == 0
            && (brain
                .target
                .is_none_or(|last| last == [0.; 3] || distance_sq(last, player.pos) >= 1.)
                || random.next_float() < 0.05)
        {
            brain.repath_delay = 4 + random.next_bounded(7);
            let distance = distance_sq(self.pose.pos, player.pos);
            if distance > 1024. {
                brain.repath_delay += 10;
            } else if distance > 256. {
                brain.repath_delay += 5;
            }
            let mut accepted = true;
            let reuse = !brain.path.is_empty()
                && brain.target.map(|p| p.map(|v| v.floor() as i32)) == Some(candidate);
            if !starting && can_path && !reuse {
                if let Some(path) = route() {
                    if !path.is_empty() {
                        brain.path = path;
                        brain.cooldown = 100;
                    }
                } else {
                    accepted = false;
                }
            }
            if !spider && (!can_path || brain.path.is_empty()) {
                brain.repath_delay += 15;
            }
            if accepted {
                brain.target = Some(player.pos);
            }
        }
        if self.kind.zombie() {
            brain.raise_arm_ticks = brain.raise_arm_ticks.saturating_add(1);
        }
        brain.attack_delay = (brain.attack_delay - 1).max(0);
        if self.kind == Kind::PolarBear {
            let warn = player.body.max[0] - player.body.min[0] + 3.;
            if brain.attack_delay == 0 && in_reach && seen {
                self.bear_standing = false;
            } else if distance_sq(self.pose.pos, player.pos) < warn * warn {
                if brain.attack_delay == 0 {
                    brain.attack_delay = 20;
                    self.bear_standing = false;
                } else if brain.attack_delay <= 10 {
                    self.bear_standing = true;
                }
            } else {
                brain.attack_delay = 20;
                self.bear_standing = false;
            }
        }
        // Creeper.doHurtTarget returns success without attacking.
        if self.kind != Kind::Creeper && brain.attack_delay == 0 && in_reach && seen {
            brain.attack_delay = match self.kind {
                Kind::Creaking => {
                    brain.creaking.attacks = brain.creaking.attacks.wrapping_add(1);
                    40
                }
                Kind::Warden => 18,
                _ => 20,
            };
            if self.kind == Kind::IronGolem {
                self.golem.swings = self.golem.swings.wrapping_add(1);
                let bound = strike.damage as i32;
                if bound > 0 {
                    strike.damage = strike.damage * 0.5 + random.next_bounded(bound) as f32;
                }
            }
            return Some(strike);
        }
        None
    }

    // CubeMobMoveControl holds forward input in flight and stops between
    // jumps. Contact, unlike a melee goal, has no 20-tick swing timer.
    fn hop(
        &mut self,
        terrain: &Terrain<'_>,
        players: &[Target],
        wet: bool,
        size: u8,
        random: &mut LegacyRandomSource,
    ) -> ([f32; 2], bool, Option<Strike>) {
        let pos = self.pose.pos;
        let target = self
            .select_prey(terrain, players, true, random)
            .and_then(|(target, visible)| visible.then_some(target));
        // The pursuit goal can be vetoed even when the target selector keeps its prey.
        let pursuit = target.filter(|_| {
            (terrain.slime_goal)(self, SlimeGoal::Target) == SlimeGoalDecision::Allow
        });
        let magma = matches!(self.kind, Kind::MagmaCube(_));
        let attacks = size > 1 || magma;
        let strike = pursuit.filter(|_| attacks).and_then(|player| {
            let hit = Strike {
                kind: self.kind,
                dimensions: terrain.dimensions,
                damage: self.melee_damage(),
                target: player.id,
                source: self.id,
                uuid: self.uuid,
                pose: self.pose,
                health: self.health,
                burning: false,
                armed: false,
                trial_knockback: false,
                baby_zombie: false,
            };
            hit.in_reach(&player.body).then_some(hit)
        });
        if let Some(player) = pursuit {
            let yaw = aim_degrees(player.pos[2] - pos[2], player.pos[0] - pos[0]) - 90.;
            self.brain.head_yaw += turn_delta(self.brain.head_yaw, yaw, 10.);
        } else if target.is_none() && (self.pose.grounded || wet) {
            self.brain.look_ticks -= 1;
            if self.brain.look_ticks <= 0 {
                self.brain.look_ticks = 40 + random.next_bounded(60);
                let proposed = random.next_bounded(360) as f32;
                match (terrain.slime_goal)(self, SlimeGoal::ChangeDirection(proposed)) {
                    SlimeGoalDecision::Allow => self.brain.head_yaw = proposed,
                    SlimeGoalDecision::Yaw(yaw) => self.brain.head_yaw = yaw,
                    SlimeGoalDecision::Cancel => {}
                }
            }
        }
        self.pose.rotation[0] += turn_delta(self.pose.rotation[0], self.brain.head_yaw, 90.);
        self.brain.body_yaw = self.pose.rotation[0];
        let swimming =
            wet && (terrain.slime_goal)(self, SlimeGoal::Swim) == SlimeGoalDecision::Allow;
        // Float and keep-jumping compete for the same movement flags.
        if !swimming
            && (self.brain.mob_mount.is_some()
                || self.brain.cart.is_some()
                || (terrain.slime_goal)(self, SlimeGoal::Wander) != SlimeGoalDecision::Allow)
        {
            return ([0.; 2], false, strike);
        }
        let mut jump = swimming && random.next_float() < 0.8;
        let mut input = [0., 1.];
        let brain = &mut self.brain;
        if self.pose.grounded {
            if brain.cooldown <= 0 {
                brain.cooldown = random.next_bounded(20) + 10;
                if magma {
                    brain.cooldown *= 4;
                }
                if attacks && pursuit.is_some() {
                    brain.cooldown /= 3;
                }
                jump = true;
            } else {
                brain.cooldown -= 1;
                input[1] = 0.;
            }
        }
        (input, jump, strike)
    }

    pub(crate) fn village_goal(
        &mut self,
        occupied: &[Cell],
        registry: &RegistrySnapshot,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
    ) -> Option<(Point, Point)> {
        let pos = self.pose.pos;
        let center = |cell: Cell| cell.map(|v| f64::from(v) + 0.5);
        let distance = |cell| distance_sq(pos, center(cell));
        let stop = (4. + self.dimensions()[0]).powi(2);
        let brain = &mut self.brain;
        let busy = brain.pursuing
            || brain.prey.is_some()
            || brain.mob_mount.is_some()
            || brain.cart.is_some()
            || self.no_ai;
        if let Some(patrol) = brain.village_patrol.as_mut()
            && let Some(destination) = patrol.destination
        {
            let done = brain.path.is_empty() || distance(destination) < stop;
            if !busy && !done && occupied.contains(&destination) {
                let point = center(destination);
                return Some((point, point));
            }
            if done && !busy {
                if patrol.visited.len() == 15 {
                    patrol.visited.remove(0);
                }
                patrol.visited.push(destination);
            }
            patrol.destination = None;
            if brain.target == Some(center(destination)) {
                brain.target = None;
                brain.path.clear();
            }
        }
        if busy
            || occupied.is_empty()
            || self.ticks > 1 && self.ticks.wrapping_add(self.id) & 1 != 0
        {
            return None;
        }
        let start = pos.map(|v| v.floor() as i32);
        if !occupied
            .iter()
            .any(|p| (0..3).all(|i| (start[i] >> 4).abs_diff(p[i] >> 4) <= 6))
        {
            return None;
        }
        let terrain = Terrain::for_mob(self, registry, block);
        let brain = &mut self.brain;
        let mut random = brain.rng();
        let patrol = brain.village_patrol.get_or_insert_with(Default::default);
        // LandRandomPos scores ten land samples by distance from the
        // zombie to an unvisited, occupied village POI near each sample.
        let mut best = None;
        for _ in 0..10 {
            let mut sample = [
                start[0] + random.next_int_inclusive(-15, 15),
                start[1] + random.next_int_inclusive(-7, 7),
                start[2] + random.next_int_inclusive(-15, 15),
            ];
            if !terrain
                .cell([sample[0], sample[1] - 1, sample[2]])
                .is_some_and(|(_, m)| m.solid_render)
            {
                continue;
            }
            while sample[1] < start[1] + 7
                && terrain.cell(sample).is_some_and(|(_, m)| m.blocks_motion)
            {
                sample[1] += 1;
            }
            if !terrain.support(sample) || !terrain.clear(sample) || terrain.malus(sample) != 0. {
                continue;
            }
            let sample = center(sample);
            for &poi in occupied {
                if distance_sq(sample, center(poi)) <= 100.
                    && distance(poi) >= stop
                    && !patrol.visited.contains(&poi)
                    && best.is_none_or(|other| {
                        distance(poi) < distance(other)
                            || distance(poi) == distance(other) && poi < other
                    })
                {
                    best = Some(poi);
                }
            }
        }
        brain.random = random.state().seed;
        let next = best?;
        patrol.destination = Some(next);
        let point = center(next);
        Some((point, point))
    }

    /// AcquirePoi must reserve only a reachable ticket. PathFinder checks
    /// the Manhattan distance of a walkable endpoint to the actual POI.
    pub(crate) fn reaches_poi(
        &self,
        registry: &RegistrySnapshot,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        goal: Cell,
        tolerance: u32,
    ) -> bool {
        let terrain = Terrain::for_mob(self, registry, block);
        let start = terrain.node_at(self.pose.pos);
        let Some(path) = terrain.path_to(start, goal, goal, tolerance, None) else {
            return false;
        };
        let end = path.first().copied().unwrap_or(start);
        (0..3).map(|i| end[i].abs_diff(goal[i])).sum::<u32>() <= tolerance
    }

    fn navigation_fall_limit(&self) -> i32 {
        match self.kind {
            Kind::Goat => 10,
            Kind::Creeper if self.brain.prey.is_some() => {
                // Creeper.getMaxFallDistance permits one health point to remain.
                (self.health - 1. + 3.).floor() as i32
            }
            _ => 3,
        }
    }

    pub(crate) fn steer(
        &mut self,
        registry: &RegistrySnapshot,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        players: &[Target],
        family_goal: Option<(Point, Point)>,
    ) -> ([f32; 2], bool, Option<Strike>) {
        self.steer_with_merge(registry, block, players, family_goal, None, None)
    }

    pub(crate) fn steer_with_merge(
        &mut self,
        registry: &RegistrySnapshot,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        players: &[Target],
        family_goal: Option<(Point, Point)>,
        merge: Option<&mut Option<Cell>>,
        filter: Option<&TargetFilter<'_>>,
    ) -> ([f32; 2], bool, Option<Strike>) {
        let mut terrain = Terrain::for_mob(self, registry, block);
        terrain.target_filter = filter;
        self.steer_ground(terrain, players, family_goal, merge)
    }

    pub(crate) fn steer_residents(
        &mut self,
        registry: &RegistrySnapshot,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        players: &[Target],
        family_goal: Option<(Point, Point)>,
        filter: &TargetFilter<'_>,
        residents: &ResidentQuery<'_>,
        unseen_resident: Option<i32>,
    ) -> ([f32; 2], bool, Option<Strike>) {
        let mut terrain = Terrain::for_mob(self, registry, block);
        terrain.target_filter = Some(filter);
        terrain.residents = Some(residents);
        terrain.unseen_resident = unseen_resident;
        self.steer_ground(terrain, players, family_goal, None)
    }

    fn steer_ground(
        &mut self,
        mut terrain: Terrain<'_>,
        players: &[Target],
        family_goal: Option<(Point, Point)>,
        merge: Option<&mut Option<Cell>>,
    ) -> ([f32; 2], bool, Option<Strike>) {
        let (registry, block) = (terrain.registry, terrain.block);
        let start = terrain.node_at(self.pose.pos);
        let mut random = self.brain.rng();
        let select = self.ticks <= 1 || self.ticks.wrapping_add(self.id) & 1 == 0;
        let [water, lava] = self.immersion(registry, block);
        let can_path = self.pose.grounded || water > 0. || lava > 0.;
        if self.brain.ground_recompute.pending != self.brain.target {
            self.brain.ground_recompute.pending = None;
        }
        if let Some(target) = self.brain.ground_recompute.take_due(self.ticks, can_path) {
            terrain.fall_limit = self.navigation_fall_limit();
            let candidate = target.map(|v| v.floor() as i32);
            let adjacent = self.kind == Kind::CopperGolem
                || self.kind == Kind::Villager && self.villager.ai.plan().plot != Some(candidate)
                || self.brain.village_patrol.as_ref()
                    .is_some_and(|patrol| patrol.destination == Some(candidate));
            let target_id = self.brain.prey
                .or_else(|| players.iter().find(|p| p.pos == target).map(|p| p.id));
            self.brain.path = terrain
                .path_to(start, terrain.node_at(target), candidate, u32::from(adjacent), target_id)
                .unwrap_or_default();
        }
        if let Some(size) = self.kind.cube_size() {
            let step = self.hop(
                &terrain,
                players,
                water > 0. || lava > 0.,
                size,
                &mut random,
            );
            self.brain.random = random.state().seed;
            return step;
        }
        let drowned = self.kind == Kind::Drowned;
        let fleeing = self.brain.avoiding
            && (self.kind.spider() || self.kind.skeleton_family() || self.kind == Kind::Wolf);
        let family_goal = if fleeing { None } else { family_goal };
        let strike = if fleeing {
            None
        } else if drowned && self.seek_water(&terrain, start, select, &mut random) {
            None
        } else if drowned
            && self.plugin_equipment_slot(0).map_or_else(
                || self.gear.trident(),
                |item| item.as_ref().is_some_and(|i| i.id == "minecraft:trident"),
            )
        {
            self.trident_goal(&terrain, players, select, &mut random);
            None
        } else if matches!(
            self.kind,
            Kind::Wolf
                | Kind::Fox
                | Kind::Panda
                | Kind::Ocelot
                | Kind::PolarBear
                | Kind::IronGolem
                | Kind::Ravager
                | Kind::Warden
        ) && self.brain.prey.is_some()
            || self.kind == Kind::Rabbit && self.rabbit.variant == 99
            || (self.kind.undead()
                && !self.kind.equine()
                && self.kind != Kind::Zoglin
                && !self.armed_archer())
            || matches!(
                self.kind,
                Kind::Vindicator
                    | Kind::Creeper
                    | Kind::Spider
                    | Kind::CaveSpider
                    | Kind::Enderman
                    | Kind::Creaking
                    | Kind::Endermite
                    | Kind::Silverfish
            )
        {
            self.pursue(
                &mut terrain,
                players,
                select,
                can_path,
                &mut random,
            )
        } else {
            None
        };
        if drowned {
            self.seek_land(&terrain, start, select, &mut random);
        }
        let strider = self.kind == Kind::Strider;
        let mut jump = !strider
            && !matches!(self.kind, Kind::Blaze | Kind::IronGolem)
            && (!self.kind.undead() || matches!(self.kind, Kind::ZombieHorse | Kind::CamelHusk))
            && (water > self.fluid_jump_threshold() || lava > 0.)
            && random.next_float() < 0.8;
        let pos = self.pose.pos;
        let width = terrain.dimensions[0];
        let reach = if width > 0.75 {
            width * 0.5
        } else {
            0.75 - width * 0.5
        };
        let wolf_panics = matches!(
            self.damage_type,
            "minecraft:cactus"
                | "minecraft:freeze"
                | "minecraft:hot_floor"
                | "minecraft:sulfur_cube_hot"
                | "minecraft:in_fire"
                | "minecraft:lava"
                | "minecraft:lightning_bolt"
                | "minecraft:on_fire"
        );
        let mounted = self.kind.horse_family() && self.passenger().is_some();
        let tempt_stop = if self.kind.camel() && !self.baby() {
            3.5 * 3.5
        } else if self.kind == Kind::Armadillo {
            if self.baby() { 1. } else { 4. }
        } else {
            2.5 * 2.5
        };
        let bucking = mounted && !self.horse.tamed;
        let uses_doors = self.interacts_with_doors();
        let brain = &mut self.brain;
        // LivingEntity retains the most recent damage source for 40 ticks.
        let running_panic = brain.panic > 0 && !brain.path.is_empty();
        if self.hurt_ticks == 9
            && !matches!(
                self.kind,
                Kind::IronGolem | Kind::Ocelot | Kind::Armadillo | Kind::SnowGolem
            )
            && (self.kind != Kind::PolarBear || self.age < 0 || self.fire_ticks > 0)
            && (self.kind != Kind::Panda || self.fire_ticks > 0)
            && (self.kind != Kind::Llama || (brain.prey.is_none() && brain.caravan.is_none()))
            && !self.kind.hostile()
            && !(self.kind == Kind::Rabbit && self.rabbit.variant == 99)
            && (self.kind != Kind::Wolf || wolf_panics)
        {
            brain.panic = 40;
            brain.path.clear();
        } else if brain.panic > 0 {
            brain.panic -= 1;
        }
        let mut advanced = None;
        if let Some(&node) = brain.path.last() {
            let [x, y, z] = terrain.waypoint(node);
            let close =
                (x - pos[0]).abs() < reach && (z - pos[2]).abs() < reach && (y - pos[1]).abs() < 0.5;
            if close
                || (brain.path.len() >= 2
                    && terrain.can_skip_waypoint(pos, node, brain.path[brain.path.len() - 2]))
            {
                brain.path.pop();
                if uses_doors {
                    advanced = Some((node, brain.path.last().copied(), brain.target));
                }
            }
        }
        if brain
            .path
            .last()
            .is_some_and(|&p| !terrain.support(p) || !terrain.clear(p))
        {
            brain.ground_recompute.pending = brain.target;
            brain.path.clear();
        }
        // PanicGoal.canContinueToUse only checks whether navigation is
        // finished. Expired damage memory prevents starting the next run.
        if running_panic && !brain.path.is_empty() {
            brain.panic = brain.panic.max(1);
        }
        if let Some((target, eyes)) = family_goal
            && brain.panic <= 0
            && !(self.kind.zombie() && brain.pursuing)
            && !(brain.egg_goal.as_ref().is_some_and(|e| e.target.is_some()) && brain.pursuing)
        {
            brain.graze_ticks = 0;
            if brain.mate.is_some()
                || brain.tempted.is_some()
                || self.wolf.following
                || self.kind == Kind::CopperGolem
            {
                brain.look_target = Some(eyes);
                brain.looking_around = false;
                brain.look_ticks = 2;
            }
            // Navigation reuses a path while its requested block is unchanged.
            let candidate = target.map(|v| v.floor() as i32);
            if brain.tempted.is_some() && distance_sq(pos, target) < tempt_stop {
                brain.target = None;
                brain.path.clear();
            } else if brain.target.map(|p| p.map(|v| v.floor() as i32)) != Some(candidate)
                || (brain.path.is_empty() && brain.ground_recompute.pending.is_none())
            {
                let stop_adjacent = brain
                    .village_patrol
                    .as_ref()
                    .is_some_and(|p| p.destination == Some(candidate))
                    || self.kind == Kind::CopperGolem
                    || self.kind == Kind::Villager
                        && self.villager.ai.plan().plot != Some(candidate);
                let player_at_goal = || {
                    players
                        .iter()
                        .find(|player| player.pos == target && player.eyes() == eyes)
                        .map(|player| player.id)
                };
                let target_id = if target == eyes {
                    None
                } else if self.wolf.following {
                    player_at_goal()
                } else {
                    brain.mate.or(brain.parent).or(brain.tempted).or_else(player_at_goal)
                };
                let path = terrain.path_to(
                    start,
                    terrain.node_at(target),
                    candidate,
                    u32::from(stop_adjacent),
                    target_id,
                );
                if let Some(path) = path {
                    brain.path = path;
                    brain.target = Some(target);
                    brain.cooldown = 100;
                } else {
                    brain.path.clear();
                    brain.target = None;
                }
            }
        }
        if select && !brain.pursuing && !fleeing {
            if brain.path.is_empty() || brain.panic > 0 || family_goal.is_some() {
                brain.avoiding = false;
            }
            if !brain.avoiding
                && brain.panic <= 0
                && family_goal.is_none()
                && let Some(threat) = brain.avoid_target
            {
                brain.avoiding = terrain.flee(brain, pos, threat, &mut random);
            }
        }
        if matches!(self.kind, Kind::Cat | Kind::Ocelot)
            && select
            && brain.panic <= 0
            && family_goal.is_none()
        {
            if brain.path.is_empty() {
                self.cat.fleeing = false;
            }
            if !self.cat.fleeing
                && let Some(threat) = self.cat.threat
            {
                self.cat.fleeing = terrain.flee(brain, pos, threat, &mut random);
            }
        }
        if strider && select && lava == 0. && brain.panic <= 0 && family_goal.is_none() {
            // StriderGoToLavaGoal precedes random stroll. Its start delay
            // counts selector updates only when the mob is outside lava.
            if brain.repath_delay > 0 {
                brain.repath_delay -= 1;
            } else {
                brain.repath_delay = (201 + random.next_bounded(200)) / 2;
                if let Some(goal) = terrain.lava_goal(start) {
                    brain.path = terrain.path(start, goal);
                    brain.target = Some(terrain.waypoint(goal));
                    brain.cooldown = 100;
                    let bound = random.next_bounded(1200) + 1200;
                    random.next_bounded(bound); // MoveToBlockGoal.start maxStayTicks
                }
            }
        }
        if brain.path.is_empty()
            && !fleeing
            && !brain.pursuing
            && !brain.leaping
            && brain.mate.is_none()
            && brain.tempted.is_none()
            && brain.parent.is_none()
            && !self.wolf.following
            && self.cat.rest.as_ref().is_none_or(|r| r.target.is_none())
        {
            brain.target = None;
            // RandomStrollGoal halves the interval for selector updates.
            // SilverfishMergeWithStoneGoal tests the adjacent block
            // before its parent RandomStrollGoal consumes a chance draw.
            let fish = self.kind == Kind::Silverfish;
            let idle = !fish || brain.prey.is_none();
            if select
                && idle
                && let Some(candidate) = merge
                && random.next_bounded(5) == 0
            {
                let direction = random.next_bounded(6) as usize;
                let mut above = start;
                above[1] = (pos[1] + 0.5).floor() as i32;
                let at = crate::redstone::offset(above, direction);
                if terrain.cell(at).is_some_and(|(name, _)| host(name)) {
                    *candidate = Some(at);
                    brain.random = random.state().seed;
                    return ([0.; 2], jump, strike);
                }
            }
            let interval = if fish {
                5
            } else if strider {
                30
            } else {
                60
            };
            let wet = if strider { lava > 0. } else { water > 0. };
            if select
                && idle
                && (bucking || brain.panic > 0 || (!mounted && random.next_bounded(interval) == 0))
                && let Some(goal) =
                    terrain.destination(start, bucking || brain.panic > 0, wet, &mut random)
            {
                brain.path = terrain.path(start, goal);
                if !brain.path.is_empty() {
                    brain.target = Some(terrain.waypoint(goal));
                    brain.cooldown = 100;
                }
            }
        }
        let speed = f64::from(self.movement_speed());
        let brain = &mut self.brain;
        let game_time = brain.navigation_game_time.unwrap_or(i64::from(self.ticks));
        if can_path && let Some(&node) = brain.path.last() {
            let [x, y, z] = node.map(f64::from);
            let timeout_point = [x + 0.5, y, z + 0.5];
            let progress = brain.ground_progress.get_or_insert(GroundProgress {
                check_position: pos,
                check_tick: self.ticks,
                node,
                last_node_check: game_time,
                node_elapsed: 0,
                timeout: GroundProgress::node_timeout(pos, timeout_point, speed),
            });
            if progress.stuck(self.ticks, game_time, pos, speed, node, timeout_point) {
                brain.path.clear();
                brain.target = None;
                brain.ground_progress = None;
            }
        } else if brain.path.is_empty() {
            brain.ground_progress = None;
        }
        if uses_doors {
            let next = brain.path.last().copied();
            let path = brain.door_path.get_or_insert_with(Default::default);
            if let Some((previous, following, target)) = advanced
                && following == next
                && brain.target == target
            {
                path.previous = Some(previous);
            } else if path.next != next || path.previous.is_none() {
                path.previous = Some(start);
            }
            path.next = next;
        }
        let mut input = [0., 0.];
        let next = brain
            .path
            .last()
            .map(|&node| terrain.waypoint(node))
            .or_else(|| {
                // WallClimberNavigation keeps directing the spider toward the
                // target block after the ground path ends at a wall.
                if !self.kind.spider() || !brain.pursuing {
                    return None;
                }
                let width = if brain.mc94054 { width.max(1.) } else { width };
                let block = brain.target?.map(f64::floor);
                let middle = block.map(|v| v + 0.5);
                let mut level = middle;
                level[1] = pos[1].floor() + 0.5;
                (distance_sq(pos, middle) >= width * width
                    && (pos[1] <= block[1] || distance_sq(pos, level) >= width * width))
                    .then_some(block)
            });
        if let Some([x, y, z]) = next {
            let (dx, dz) = (x - pos[0], z - pos[2]);
            let yaw = aim_degrees(dz, dx) - 90.;
            let facing = self.pose.rotation[0] + turn_delta(self.pose.rotation[0], yaw, 90.);
            self.pose.rotation[0] = if facing < 0. {
                facing + 360.
            } else if facing > 360. {
                facing - 360.
            } else {
                facing
            };
            jump |= self.pose.grounded && terrain.should_jump(pos, [x, y, z]);
            input[1] = 1.;
        }
        if drowned && self.drive_drowned(&terrain, players, next, &mut random) {
            jump = false;
        }
        self.look(&terrain, players, select, &mut random);
        self.brain.random = random.state().seed;
        (input, jump, strike)
    }
}

#[cfg(test)]
mod ground_tests {
    use super::*;
    use crate::auxiliary::EntityPose;

    fn actor(kind: Kind, pos: Point) -> Mob {
        Mob::new(
            1,
            kind,
            EntityPose {
                pos,
                grounded: true,
                ..Default::default()
            },
            false,
        )
        .unwrap()
    }

    fn vanilla() -> std::io::Result<RegistrySnapshot> {
        RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)
    }

    #[test]
    fn slime_target_veto_applies_on_acquisition_and_continuation() {
        let mut registry = crate::registry::terrain_registry(&["minecraft:stone"]);
        let air = registry.default_block_state("minecraft:air").unwrap();
        let stone = registry.default_block_state("minecraft:stone").unwrap();
        registry.test_block_shape(air, &[]);
        let block = |_, y, _| Some(if y < 64 { stone } else { air });
        for kind in [Kind::Slime(2), Kind::MagmaCube(2)] {
            let mut mob = actor(kind, [0.5, 64., 0.5]);
            let prey = Target {
                id: 2,
                pos: [0.9, 64., 0.5],
                vulnerable: true,
                lures: 0,
                tempt_range: 0.,
                eye: mob.eyes()[1],
                body: CollisionBox {
                    min: [0.7, 64., 0.2],
                    max: [1.3, 65.8, 0.8],
                },
            };
            let approve = std::cell::Cell::new(false);
            let calls = std::cell::Cell::new(0);
            let event = |mob: &Mob, goal| {
                if goal == SlimeGoal::Target {
                    assert_eq!(mob.brain.prey, Some(prey.id));
                    calls.set(calls.get() + 1);
                    if !approve.get() {
                        return SlimeGoalDecision::Cancel;
                    }
                }
                SlimeGoalDecision::Allow
            };
            for (tick, allowed, yaw) in [(1, false, 0.), (2, true, -10.), (3, false, -10.)] {
                approve.set(allowed);
                let mut terrain = Terrain::for_mob(&mob, &registry, &block);
                terrain.slime_goal = &event;
                let (_, _, strike) = mob.steer_ground(terrain, &[prey], None, None);
                assert_eq!(calls.get(), tick);
                assert_eq!(strike.map(|hit| hit.target), allowed.then_some(prey.id));
                assert_eq!(mob.pose.rotation[0], yaw);
            }
        }
    }

    #[test]
    fn slime_swim_veto_blocks_liquid_jump_and_leaves_wander_eligible() {
        let registry = crate::registry::terrain_registry(&[]);
        let block = |_, _, _| registry.default_block_state("minecraft:air");
        let mut mob = actor(Kind::MagmaCube(2), [0.5, 64., 0.5]);
        mob.pose.grounded = false;
        mob.brain.look_ticks = 10;
        let mut terrain = Terrain::for_mob(&mob, &registry, &block);
        let seen = std::cell::RefCell::new(Vec::new());
        let event = |_: &Mob, goal| {
            seen.borrow_mut().push(goal);
            if goal == SlimeGoal::Swim {
                SlimeGoalDecision::Cancel
            } else {
                SlimeGoalDecision::Allow
            }
        };
        terrain.slime_goal = &event;
        let (input, jump, _) = mob.hop(&terrain, &[], true, 2, &mut LegacyRandomSource::new(0));
        assert!(!jump);
        assert_eq!(input, [0., 1.]);
        assert_eq!(*seen.borrow(), [SlimeGoal::Swim, SlimeGoal::Wander]);

        terrain.slime_goal = &|_, goal| {
            assert_eq!(goal, SlimeGoal::Swim);
            SlimeGoalDecision::Allow
        };
        let (_, jump, _) = mob.hop(&terrain, &[], true, 2, &mut LegacyRandomSource::new(0));
        assert!(jump);
    }

    #[test]
    fn slime_wander_veto_blocks_forward_input_and_preserves_jump_cooldown() {
        let registry = crate::registry::terrain_registry(&[]);
        let block = |_, _, _| registry.default_block_state("minecraft:air");
        let mut mob = actor(Kind::Slime(2), [0.5, 64., 0.5]);
        mob.brain.look_ticks = 10;
        let mut terrain = Terrain::for_mob(&mob, &registry, &block);
        terrain.slime_goal = &|_, goal| {
            assert_eq!(goal, SlimeGoal::Wander);
            SlimeGoalDecision::Cancel
        };
        let mut random = LegacyRandomSource::new(0);
        let (input, jump, _) = mob.hop(&terrain, &[], false, 2, &mut random);
        assert_eq!(input, [0., 0.]);
        assert!(!jump);
        assert_eq!(mob.brain.cooldown, 0);

        terrain.slime_goal = &|_, _| SlimeGoalDecision::Allow;
        let (input, jump, _) = mob.hop(&terrain, &[], false, 2, &mut random);
        assert_eq!(input, [0., 1.]);
        assert!(jump);
        assert!((10..30).contains(&mob.brain.cooldown));
    }

    #[test]
    fn slime_direction_veto_keeps_heading_and_approval_applies_edited_yaw() {
        let registry = crate::registry::terrain_registry(&[]);
        let block = |_, _, _| registry.default_block_state("minecraft:air");
        let mut mob = actor(Kind::Slime(2), [0.5, 64., 0.5]);
        mob.brain.head_yaw = 15.;
        mob.pose.rotation[0] = 15.;
        let mut terrain = Terrain::for_mob(&mob, &registry, &block);
        let decision = std::cell::Cell::new(SlimeGoalDecision::Cancel);
        let event = |_: &Mob, goal| match goal {
            SlimeGoal::ChangeDirection(yaw) => {
                assert!((0. ..360.).contains(&yaw));
                decision.get()
            }
            _ => SlimeGoalDecision::Allow,
        };
        terrain.slime_goal = &event;
        let mut random = LegacyRandomSource::new(0);
        for (reply, yaw) in [
            (SlimeGoalDecision::Cancel, 15.),
            (SlimeGoalDecision::Yaw(73.5), 73.5),
        ] {
            mob.brain.look_ticks = 0;
            decision.set(reply);
            mob.hop(&terrain, &[], false, 2, &mut random);
            assert_eq!(mob.brain.head_yaw, yaw);
            assert_eq!(mob.pose.rotation[0], yaw);
            assert_eq!(mob.brain.body_yaw, yaw);
            assert!((40..100).contains(&mob.brain.look_ticks));
        }
    }

    #[test]
    fn piglin_ground_paths_route_through_closed_interactable_doors() -> std::io::Result<()> {
        let registry = vanilla()?;
        let air = registry.default_block_state("minecraft:air").unwrap();
        let stone = registry.default_block_state("minecraft:stone").unwrap();
        let start = [0, 64, 0];
        let door = [1, 64, 0];
        let goal = [2, 64, 0];
        for kind in [Kind::Piglin, Kind::PiglinBrute, Kind::Cow] {
            let mob = actor(kind, [0.5, 64., 0.5]);
            for name in ["minecraft:oak_door", "minecraft:iron_door"] {
                let half = |half| {
                    registry
                        .resolve_block_state_id(name, &[("half", half), ("open", "false")])
                        .unwrap()
                };
                let block = |x, y, z| {
                    Some(match (x, y, z) {
                        (0..=2, 63, 0) => stone,
                        (1, 64, 0) => half("lower"),
                        (1, 65, 0) => half("upper"),
                        (0..=2, 64..=66, 0) => air,
                        _ => stone,
                    })
                };
                let path = Terrain::for_mob(&mob, &registry, &block).path(start, goal);
                assert_eq!(
                    path == [goal, door],
                    kind != Kind::Cow && name == "minecraft:oak_door",
                    "{kind:?} {name}: {path:?}",
                );
            }
        }
        Ok(())
    }

    #[test]
    fn slab_route_uses_collision_floors_and_effective_step_height() {
        let mut registry = crate::registry::terrain_registry(&[
            "minecraft:stone",
            "minecraft:stone_slab",
        ]);
        let air = registry.default_block_state("minecraft:air").unwrap();
        let stone = registry.default_block_state("minecraft:stone").unwrap();
        let slab = registry.default_block_state("minecraft:stone_slab").unwrap();
        registry.test_block_shape(air, &[]);
        for (id, top) in [(stone, 1.), (slab, 0.5)] {
            registry.test_block_shape(id, &[CollisionBox {
                min: [0.; 3],
                max: [1., top, 1.],
            }]);
        }
        let block = |x, y, z| {
            (z == 0 && (0..=2).contains(&x)).then_some(match (x, y) {
                (0..=1, 64) => slab,
                (2, 64) | (_, 67) => stone,
                _ => air,
            })
        };
        let mut mob = actor(Kind::Cow, [0.5, 64.5, 0.5]);
        let terrain = Terrain::for_mob(&mob, &registry, &block);
        let start = terrain.node_at(mob.pose.pos);
        let middle = [1, 65, 0];
        let goal = [2, 65, 0];
        assert_eq!(start, [0, 65, 0]);
        assert_eq!(terrain.path(start, goal), [goal, middle]);
        assert_eq!(terrain.waypoint(middle), [1.5, 64.5, 0.5]);
        assert_eq!(terrain.waypoint(goal), [2.5, 65., 0.5]);
        assert!(!terrain.can_skip_waypoint(mob.pose.pos, middle, goal));

        let feet = terrain.waypoint(middle);
        assert!(!terrain.should_jump(feet, terrain.waypoint(goal)));
        let step = crate::attributes::Key::Step;
        let native = mob.native_attribute(step).unwrap();
        assert!(mob.attributes.plugin_edit(step, &native, "base 0.25"));
        let terrain = Terrain::for_mob(&mob, &registry, &block);
        assert!(terrain.should_jump(feet, terrain.waypoint(goal)));

        let tall_step = |x, y, z| {
            (z == 0 && (0..=1).contains(&x)).then_some(match (x, y) {
                (0, 64) => slab,
                (1, 64..=65) => stone,
                _ => air,
            })
        };
        let high = [1, 66, 0];
        assert!(
            Terrain::for_mob(&mob, &registry, &tall_step)
                .path(start, high)
                .is_empty()
        );
        assert!(mob.attributes.plugin_edit(step, &native, "base 1.5"));
        let terrain = Terrain::for_mob(&mob, &registry, &tall_step);
        assert_eq!(terrain.path(start, high), [high]);
        assert!(!terrain.should_jump(mob.pose.pos, terrain.waypoint(high)));
    }

    #[test]
    fn pathfind_veto_prevents_search_and_reused_routes_skip_the_event() {
        use std::cell::Cell as Counter;

        let mut registry = crate::registry::terrain_registry(&["minecraft:stone"]);
        let air = registry.default_block_state("minecraft:air").unwrap();
        let stone = registry.default_block_state("minecraft:stone").unwrap();
        registry.test_block_shape(air, &[]);
        let reads = Counter::new(0);
        let block = |_, y, _| {
            reads.set(reads.get() + 1);
            Some(if y == 63 { stone } else { air })
        };
        let mut mob = actor(Kind::Cow, [0.5, 64., 0.5]);
        mob.brain.mate = Some(9);
        let target = [4.5, 64., 0.5];
        let eyes = [4.5, 65., 0.5];
        let goal = [4, 64, 0];
        let calls = Counter::new(0);
        let approve = Counter::new(false);
        let filter = |actor, source: &crate::play::HitMob, candidate, target_id| {
            assert_eq!(
                (actor, source.kind, candidate, target_id),
                (1, Kind::Cow.id(), goal, Some(9))
            );
            calls.set(calls.get() + 1);
            approve.get()
        };
        let terrain = |mob: &Mob| {
            let mut terrain = Terrain::for_mob(mob, &registry, &block);
            terrain.pathfind_filter = &filter;
            terrain
        };
        let view = terrain(&mob);
        reads.set(0);
        assert!(view.path_to([0, 64, 0], goal, goal, 0, Some(9)).is_none());
        assert_eq!(reads.get(), 0);
        mob.steer_ground(terrain(&mob), &[], Some((target, eyes)), None);
        assert_eq!(calls.get(), 2);
        assert!(mob.brain.path.is_empty());

        approve.set(true);
        mob.steer_ground(terrain(&mob), &[], Some((target, eyes)), None);
        assert_eq!(calls.get(), 3);
        assert_eq!(mob.brain.path.first(), Some(&goal));

        approve.set(false);
        mob.steer_ground(terrain(&mob), &[], Some((target, eyes)), None);
        assert_eq!(calls.get(), 3);
        assert_eq!(mob.brain.path.first(), Some(&goal));
    }

    #[test]
    fn walking_path_rejects_rail_entry_and_allows_existing_rail_users() -> std::io::Result<()> {
        let registry = vanilla()?;
        let air = registry.default_block_state("minecraft:air").unwrap();
        let stone = registry.default_block_state("minecraft:stone").unwrap();
        let rail = registry.default_block_state("minecraft:rail").unwrap();
        let block = |x, y, z| {
            (z == 0).then_some(match (x, y) {
                (_, 63) => stone,
                (1..=2, 64) => rail,
                _ => air,
            })
        };
        let walker = actor(Kind::Zombie, [0.5, 64., 0.5]);
        let terrain = Terrain::for_mob(&walker, &registry, &block);
        assert!(terrain.path([0, 64, 0], [3, 64, 0]).is_empty());

        let walker = actor(Kind::Zombie, [1.5, 64., 0.5]);
        let terrain = Terrain::for_mob(&walker, &registry, &block);
        assert_eq!(
            terrain.path([1, 64, 0], [3, 64, 0]),
            [[3, 64, 0], [2, 64, 0]]
        );
        Ok(())
    }

    #[test]
    fn ground_path_grades_hazards_and_keeps_malus_out_of_walked_range() -> std::io::Result<()> {
        let registry = vanilla()?;
        let air = registry.default_block_state("minecraft:air").unwrap();
        let stone = registry.default_block_state("minecraft:stone").unwrap();
        let fire = registry.default_block_state("minecraft:fire").unwrap();
        let cactus = registry.default_block_state("minecraft:cactus").unwrap();
        let water = registry.default_block_state("minecraft:water").unwrap();
        let lava = registry.default_block_state("minecraft:lava").unwrap();
        let block = |x, y, z| {
            Some(match (x, y, z) {
                (_, 63, _) => stone,
                (1, 64, 1) => fire,
                (4, 64, 1) => cactus,
                (7, 64, 1) => water,
                (10, 64, 1) => lava,
                _ => air,
            })
        };
        let mob = actor(Kind::Zombie, [0.5, 64., 0.5]);
        let mut terrain = Terrain::for_mob(&mob, &registry, &block);
        for (x, kind) in [
            (1, PathType::FireInNeighbor),
            (4, PathType::DamagingInNeighbor),
            (7, PathType::WaterBorder),
            (10, PathType::FireInNeighbor),
        ] {
            assert_eq!(terrain.path_type([x, 64, 0]), kind);
            assert_eq!(terrain.malus([x, 64, 0]), 8.);
        }
        terrain.follow_range = 3.;
        assert_eq!(
            terrain.path([0, 64, 0], [2, 64, 0]).first(),
            Some(&[2, 64, 0])
        );
        terrain.follow_range = 16.;
        let path = terrain.path([0, 64, 0], [2, 64, 0]);
        assert!(!path.contains(&[1, 64, 0]));
        assert!(path.iter().any(|p| p[2] < 0));

        let drowned = actor(Kind::Drowned, [0.5, 64., 0.5]);
        let amphibious = Terrain::for_mob(&drowned, &registry, &block);
        assert_eq!(amphibious.malus([7, 64, 1]), 4.);
        assert_eq!(amphibious.malus([0, 64, -4]), 6.);
        Ok(())
    }

    #[test]
    fn creeper_only_plans_health_scaled_drops_with_a_target() -> std::io::Result<()> {
        let registry = vanilla()?;
        let air = registry.default_block_state("minecraft:air").unwrap();
        let stone = registry.default_block_state("minecraft:stone").unwrap();
        let block = |x, y, z| {
            (z == 0).then_some(if y < if x <= 0 { 64 } else { 57 } {
                stone
            } else {
                air
            })
        };
        let mut creeper = actor(Kind::Creeper, [0.5, 64., 0.5]);
        let start = [0, 64, 0];
        let goal = [1, 57, 0];
        assert!(
            Terrain::for_mob(&creeper, &registry, &block)
                .path(start, goal)
                .is_empty()
        );
        creeper.brain.prey = Some(2);
        assert_eq!(
            Terrain::for_mob(&creeper, &registry, &block).path(start, goal),
            [goal]
        );
        creeper.health = 3.;
        assert!(
            Terrain::for_mob(&creeper, &registry, &block)
                .path(start, goal)
                .is_empty()
        );
        Ok(())
    }

    #[test]
    fn ground_waypoint_shortcuts_respect_rails_and_speed_controls_stuck_detection()
    -> std::io::Result<()> {
        let registry = vanilla()?;
        let air = registry.default_block_state("minecraft:air").unwrap();
        let stone = registry.default_block_state("minecraft:stone").unwrap();
        let rail = registry.default_block_state("minecraft:rail").unwrap();
        let position = [0.5, 64., 0.5];
        let current = [0, 64, 1];
        let next = [1, 64, 1];
        let mob = actor(Kind::Zombie, position);
        let flat = |_, y, _| Some(if y == 63 { stone } else { air });
        assert!(
            Terrain::for_mob(&mob, &registry, &flat).can_skip_waypoint(position, current, next)
        );
        let barrier = |x, y, z| {
            if z == 1 && y == 64 {
                Some(rail)
            } else {
                flat(x, y, z)
            }
        };
        assert!(
            !Terrain::for_mob(&mob, &registry, &barrier).can_skip_waypoint(position, current, next)
        );

        let progress = GroundProgress {
            check_position: position,
            check_tick: 0,
            node: next,
            last_node_check: 0,
            node_elapsed: 0,
            timeout: 0.,
        };
        let moved = [0.9, 64., 0.5];
        let waypoint = center(next);
        assert!(progress.clone().stuck(101, 101, moved, 0.3, next, waypoint));
        assert!(!progress.clone().stuck(101, 101, moved, 0.1, next, waypoint));
        Ok(())
    }
}

#[test]
fn village_patrol_rotates_occupied_sites_and_yields_to_combat_and_daylight() -> std::io::Result<()>
{
    let mut mob = Mob::new(1, Kind::Zombie, Default::default(), false)?;
    let sites = [[8, 0, 0], [12, 0, 0]];
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let air = registry.default_block_state("minecraft:air").unwrap();
    let stone = registry.default_block_state("minecraft:stone").unwrap();
    let block = |_, y, _| Some(if y < 0 { stone } else { air });
    mob.brain.random = 123;
    let search = |mob: &mut Mob, sites: &[Cell]| {
        (0..32).find_map(|_| mob.village_goal(sites, &registry, &block))
    };
    assert!(search(&mut mob, &[]).is_none());
    let goal = search(&mut mob, &sites[..1]).unwrap();
    assert_eq!(goal.0, [8.5, 0.5, 0.5]);
    mob.steer(&registry, &block, &[], Some(goal));
    assert!(!mob.brain.path.is_empty());
    mob.pose.pos[0] = 6.;
    assert_eq!(search(&mut mob, &sites).unwrap().0, [12.5, 0.5, 0.5]);
    mob.brain.prey = Some(8);
    assert!(search(&mut mob, &sites).is_none());
    mob.brain.prey = None;
    mob.pose.pos[0] = 0.;
    let next = search(&mut mob, &sites).unwrap().0;
    assert_eq!(next, [12.5, 0.5, 0.5]);
    mob.brain.target = Some(next);
    mob.brain.path.push(sites[1]);
    assert!(search(&mut mob, &[]).is_none());
    assert!(mob.brain.path.is_empty());
    Ok(())
}

#[test]
fn lane_b_navigation_uses_game_time_and_defers_blocked_recomputation() {
    let position = [0.5, 64., 0.5];
    let waypoint = [1.5, 64., 0.5];
    let node = [1, 64, 0];
    let progress = GroundProgress {
        check_position: position,
        check_tick: 0,
        node,
        last_node_check: 100,
        node_elapsed: 0,
        timeout: GroundProgress::node_timeout(position, waypoint, 1.),
    };
    assert!(!progress.clone().stuck(1, 160, position, 1., node, waypoint));
    assert!(progress.clone().stuck(1, 161, position, 1., node, waypoint));
    let mut slow = GroundProgress {
        timeout: GroundProgress::node_timeout(position, waypoint, 0.5),
        ..progress
    };
    assert!(!slow.stuck(1, 161, position, 0.5, node, waypoint));
    assert!(slow.stuck(2, 221, position, 0.5, node, waypoint));

    let mut refresh = GroundRecompute { last_tick: 10, pending: Some(waypoint) };
    assert_eq!(refresh.take_due(30, true), None);
    assert_eq!(refresh.take_due(31, false), None);
    assert_eq!(refresh.take_due(32, true), Some(waypoint));
    refresh.pending = Some(waypoint);
    assert_eq!(refresh.take_due(33, true), None);
    assert_eq!(refresh.take_due(53, true), Some(waypoint));
}
