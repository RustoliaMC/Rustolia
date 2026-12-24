//! Motion from ThrowableProjectile and AbstractHurtingProjectile. The owner supplies a
//! loaded block view and the eligible nearby entities.
use crate::auxiliary::EntityPose;
use crate::fluids::Fluids;
use crate::mobs::aim_degrees;
use crate::physics::sin_cos_degrees;
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::random::RandomSource;
use crate::registry::{CollisionBox, RegistrySnapshot};
use crate::targeting::{clip_entity, clip_path};
use std::io;

mod arrow;
pub(crate) mod coating;
#[cfg(test)]
mod comparison;
mod dispense;
mod ominous;
pub(crate) use arrow::Arrow;
mod liquid;
mod portal;
pub(crate) use portal::PortalTouches;
mod rocket;
mod trident;
pub(crate) use trident::ReturnOwner;
mod saved;
mod summon;
mod wind;

type Point = [f64; 3];
type Pos = [i32; 3];

// A player packet can move at most ten blocks before the server corrects
// the pose. Leave room for the launch impulse and bound every swept query.
const MAX_COMPONENT: f64 = 16.;

/// The launch callback returns None for a veto. Only the proposed projectile
/// receives these values, before publication to trackers or the next tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LaunchEdit {
    pub motion: [f64; 3],
    pub properties: LaunchProperties,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LaunchProperties {
    Unchanged,
    Arrow {
        damage: f64,
        critical: bool,
        pickup: u8,
        pierce: Option<u8>,
    },
    Fireball {
        radius: f32,
        incendiary: bool,
    },
}

impl LaunchEdit {
    pub fn velocity(motion: [f64; 3]) -> Self {
        Self {
            motion,
            properties: LaunchProperties::Unchanged,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Kind {
    Snowball,
    Spit,
    Egg,
    Pearl,
    Splash,
    Lingering,
    Experience,
    WindCharge,
    BreezeWindCharge,
    DragonFireball,
    Arrow(Arrow),
    SmallFireball {
        incendiary: bool,
    },
    LargeFireball {
        incendiary: bool,
        power: i8,
        reflected: bool,
    },
    WitherSkull {
        dangerous: bool,
    },
    Firework {
        lifetime: i32,
        stars: u16,
        horizontal: bool,
    },
}

// AbstractHurtingProjectile.accelerationPower.
pub(crate) const FIREBALL_POWER: f64 = 0.1;
// SmallFireball's default stack. DragonFireball and WitherSkull use the
// same private placeholder in memory only, never as a carried stack.
const FIREBALL_PLACEHOLDER: &str = "minecraft:fire_charge";

/// ProjectileDeflection.REVERSE keeps the owner for block/entity contacts.
pub(crate) fn reverse(pose: &mut EntityPose, power: f64, random: &mut impl RandomSource) {
    pose.rotation[0] += 170. + random.next_float() * 20.;
    pose.motion = pose.motion.map(|v| v * (-power * 0.5));
}

fn acceleration(direction: Point, power: f64) -> Point {
    let [x, y, z] = direction;
    let length = (x * x + y * y + z * z).sqrt();
    if length < f64::from(1.0e-5f32) {
        [0.; 3]
    } else {
        direction.map(|v| v / length * power)
    }
}

impl Kind {
    pub(crate) fn buffered_sweep(self) -> bool {
        matches!(
            self,
            Self::Arrow(_) | Self::Snowball | Self::Egg | Self::Pearl
                | Self::Splash | Self::Lingering | Self::Experience
        )
    }

    pub(crate) fn fireball(self) -> bool {
        matches!(
            self,
            Self::DragonFireball
                | Self::SmallFireball { .. }
                | Self::LargeFireball { .. }
                | Self::WitherSkull { .. }
        )
    }

    pub(crate) fn redirectable(self) -> bool {
        self.wind() || matches!(self, Self::LargeFireball { .. })
    }

    pub(crate) fn wind(self) -> bool {
        matches!(self, Self::WindCharge | Self::BreezeWindCharge)
    }

    pub(crate) fn hurting(self) -> bool {
        self.wind() || self.fireball()
    }

    pub(crate) fn power(self) -> f64 {
        if self.fireball() { FIREBALL_POWER } else { 0. }
    }

    pub(crate) fn size(self) -> f64 {
        if matches!(self, Self::DragonFireball | Self::LargeFireball { .. }) {
            1.
        } else if matches!(self, Self::Arrow(_)) {
            0.5
        } else if self.wind()
            || matches!(self, Self::SmallFireball { .. } | Self::WitherSkull { .. })
        {
            0.3125
        } else {
            0.25
        }
    }

    pub fn is_potion(self) -> bool {
        matches!(self, Self::Splash | Self::Lingering)
    }

    pub fn has_level_event(self) -> bool {
        self.is_potion() || self == Self::Experience
    }

    pub fn knocks_back(self, combat: &crate::config::Combat) -> bool {
        match self {
            Self::Snowball => combat.snowball_can_knockback_players,
            Self::Egg => combat.egg_can_knockback_players,
            Self::Pearl
            | Self::Spit
            | Self::Splash
            | Self::Lingering
            | Self::Experience
            | Self::Arrow(_)
            | Self::WindCharge
            | Self::BreezeWindCharge
            | Self::DragonFireball
            | Self::SmallFireball { .. }
            | Self::LargeFireball { .. }
            | Self::WitherSkull { .. }
            | Self::Firework { .. } => false,
        }
    }

    pub fn for_item(item: &str) -> Option<Self> {
        match item {
            "minecraft:experience_bottle" => Some(Self::Experience),
            "minecraft:wind_charge" => Some(Self::WindCharge),
            "minecraft:snowball" => Some(Self::Snowball),
            "minecraft:ender_pearl" => Some(Self::Pearl),
            "minecraft:splash_potion" => Some(Self::Splash),
            "minecraft:lingering_potion" => Some(Self::Lingering),
            "minecraft:egg" | "minecraft:blue_egg" | "minecraft:brown_egg" => Some(Self::Egg),
            _ => None,
        }
    }

    pub(crate) fn has_fireball_item(self) -> bool {
        matches!(self, Self::SmallFireball { .. } | Self::LargeFireball { .. })
    }

    fn matches_stack(self, item: &Item) -> bool {
        if let Self::Firework {
            lifetime,
            horizontal,
            ..
        } = self
        {
            Self::rocket(item, lifetime, horizontal) == Some(self)
        } else if let Self::Arrow(arrow) = self {
            if arrow.trident {
                return item.id == "minecraft:trident"
                    && item.count == 1
                    && (arrow.source_pickup() != 0 || !item.has_components());
            }
            item.count == 1
                && coating::item_id(item).is_some()
                && arrow.spectral == (item.id == "minecraft:spectral_arrow")
                && (arrow.source_pickup() != 0
                    || matches!(
                        item.id.as_str(),
                        "minecraft:arrow" | "minecraft:spectral_arrow"
                    ) && !item.has_components())
        } else if self == Self::BreezeWindCharge {
            item.id == Self::WindCharge.id() && item.count == 1 && !item.has_components()
        } else if self.has_fireball_item() {
            item.count == 1
        } else if self.fireball() || self == Self::Spit {
            item.id == FIREBALL_PLACEHOLDER && item.count == 1 && !item.has_components()
        } else {
            Self::for_item(&item.id) == Some(self)
        }
    }

    // Only the unmodified empty prototype and a recognized, fully supported
    // effect list can enter play, including when resuming a checkpoint.
    pub fn supports(self, item: &Item, brewing: Option<&crate::brewing::Brewing>) -> bool {
        if !self.matches_stack(item) || !crate::menu::supported(item) {
            return false;
        }
        if let Self::Arrow(arrow) = self {
            return arrow.trident || coating::valid(item, brewing);
        }
        if !self.is_potion() {
            return true;
        }
        if item.count != 1 {
            return false;
        }
        crate::consumption::drink::Bottle::from_item(item)
            .and_then(|b| b.raw_effects(brewing))
            .is_some()
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Arrow(a) if a.trident => "minecraft:trident",
            Self::Arrow(a) if a.spectral => "minecraft:spectral_arrow",
            Self::Arrow(_) => "minecraft:arrow",
            Self::WindCharge => "minecraft:wind_charge",
            Self::BreezeWindCharge => "minecraft:breeze_wind_charge",
            Self::DragonFireball => "minecraft:dragon_fireball",
            Self::SmallFireball { .. } => "minecraft:small_fireball",
            Self::LargeFireball { .. } => "minecraft:fireball",
            Self::WitherSkull { .. } => "minecraft:wither_skull",
            Self::Firework { .. } => crate::crafting::fireworks::ROCKET,
            Self::Experience => "minecraft:experience_bottle",
            Self::Snowball => "minecraft:snowball",
            Self::Spit => "minecraft:llama_spit",
            Self::Pearl => "minecraft:ender_pearl",
            Self::Splash => "minecraft:splash_potion",
            Self::Lingering => "minecraft:lingering_potion",
            Self::Egg => "minecraft:egg",
        }
    }
}

#[test]
fn thrown_knockback_defaults_off_and_is_independent_for_each_projectile() {
    let mut combat = crate::config::Combat::default();
    assert!(!Kind::Snowball.knocks_back(&combat));
    assert!(!Kind::Egg.knocks_back(&combat));
    combat.snowball_can_knockback_players = true;
    assert!(Kind::Snowball.knocks_back(&combat));
    assert!(!Kind::Egg.knocks_back(&combat));
    combat.snowball_can_knockback_players = false;
    combat.egg_can_knockback_players = true;
    assert!(!Kind::Snowball.knocks_back(&combat));
    assert!(Kind::Egg.knocks_back(&combat));
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Hit {
    Block(Pos, usize),
    Border(Pos, usize),
    Entity(i32),
    Fuse,
}

// CollisionGetter clips terrain first, then clamps the hit location if
// the sweep started inside and the terrain hit (or miss) is outside.
fn border_contact(edges: [[f64; 2]; 2], from: Point, end: Point) -> Option<(Point, Hit)> {
    if !inside_border(edges, from) || inside_border(edges, end) {
        return None;
    }
    let mut point = end;
    for (axis, [min, max]) in [0, 2].into_iter().zip(edges) {
        point[axis] = end[axis].max(min).min(max - f64::from(1e-5f32));
    }
    let [x, y, z]: [f32; 3] = std::array::from_fn(|i| (end[i] - from[i]) as f32);
    let mut face = 2;
    let mut highest = f32::MIN_POSITIVE;
    for (i, dot) in [-y, y, -z, z, -x, x].into_iter().enumerate() {
        if dot > highest {
            face = i;
            highest = dot;
        }
    }
    Some((point, Hit::Border(point.map(|v| v.floor() as i32), face)))
}

fn inside_border(edges: [[f64; 2]; 2], point: Point) -> bool {
    [0, 2].into_iter().zip(edges).all(|(axis, [min, max])| {
        point[axis] >= min && point[axis] < max
    })
}

#[derive(Clone, Debug, Default)]
struct Piercing {
    victims: Vec<i32>,
    end: Option<Point>,
}

#[derive(Clone, Debug)]
pub(crate) struct Thrown {
    pub(crate) event_data: crate::auxiliary::EventData,
    pub id: i32,
    pub uuid: [u8; 16],
    pub owner: i32,
    pub kind: Kind,
    pub item: Item,
    pub(crate) bow: Option<Box<Item>>,
    piercing: Option<Box<Piercing>>,
    pub(crate) witch: bool,
    pub(crate) snow_golem: bool,
    pub(crate) villager: bool,
    pub(crate) shot_at_angle: bool,
    pub(crate) attached_to: Option<[u8; 16]>,
    pub(crate) attached_id: i32,
    pub(crate) dimension: crate::level::BuiltinDimension,
    // An explicit command owner is resolved by UUID on publication.
    pub(crate) explicit_owner: Option<[u8; 16]>,
    pub pose: EntityPose,
    pub ticks: i32,
    pub hit: Option<Hit>,
    // ExpBottleEvent.getShowEffect applies only to the terminal snapshot.
    pub show_effect: bool,
    // ServerEntity.needsSync, observed independently by each viewer.
    pub impulse_revision: u32,
    // AbstractHurtingProjectile.onDeflection edits the current power.
    pub acceleration_power: f64,
    pub(crate) explosion: Option<(f32, bool)>,
    // Projectile.lastDeflectedBy is a reference to the last live entity.
    pub last_deflector: Option<[u8; 16]>,
    pub left_owner: bool,
    pub(crate) in_water: bool,
    pub(crate) last_state: Option<Box<crate::chunk::BlockState>>,
    pub portal_cooldown: u16,
    unsupported_portal: bool,
}

pub(crate) fn rotation([x, y, z]: Point) -> [f32; 2] {
    [aim_degrees(x, z), aim_degrees(y, (x * x + z * z).sqrt())]
}

pub(crate) fn turn(previous: f32, target: f32) -> f32 {
    // Paper's Math.round chooses the positive direction on a half-turn.
    let turns = (f64::from((target - previous) / 360.) + 0.5).floor() as f32;
    let start = previous + turns * 360.;
    start + 0.2 * (target - start)
}

fn body(pos: Point) -> CollisionBox {
    bounds(pos, 0.25)
}

fn bounds([x, y, z]: Point, size: f64) -> CollisionBox {
    let half = size * 0.5;
    CollisionBox {
        min: [x - half, y, z - half],
        max: [x + half, y + size, z + half],
    }
}

fn inflate(bounds: CollisionBox, distance: f64) -> CollisionBox {
    CollisionBox {
        min: bounds.min.map(|p| p - distance),
        max: bounds.max.map(|p| p + distance),
    }
}

impl Thrown {
    pub(crate) fn apply_launch(&mut self, edit: LaunchEdit) -> bool {
        if !edit.motion.iter().all(|d| d.abs() <= MAX_COMPONENT) {
            return false;
        }
        match (&mut self.kind, edit.properties) {
            (_, LaunchProperties::Unchanged) => (),
            (
                Kind::Arrow(arrow),
                LaunchProperties::Arrow {
                    damage,
                    critical,
                    pickup,
                    pierce,
                },
            ) if damage.is_finite()
                && damage >= 0.
                && pickup <= 2
                && pierce.is_none_or(|p| p <= 127) =>
            {
                arrow.apply_launch(damage, critical, pickup, pierce);
            }
            (kind, LaunchProperties::Fireball { radius, incendiary })
                if radius.is_finite() && radius >= 0. && kind.hurting() =>
            {
                self.explosion = Some((radius, incendiary));
                if let Kind::SmallFireball { incendiary: fire }
                | Kind::LargeFireball {
                    incendiary: fire, ..
                } = kind
                {
                    *fire = incendiary;
                }
            }
            _ => return false,
        }
        self.replace_motion(edit.motion)
    }

    /// Shooter position is at the feet, motion is the last known movement.
    /// Rotation uses the noisy shot before adding shooter velocity.
    pub fn launch(
        id: i32,
        owner: i32,
        mut item: Item,
        mut shooter: EntityPose,
        eye: f64,
        random: &mut impl RandomSource,
    ) -> io::Result<Self> {
        let kind = Kind::for_item(&item.id).ok_or_else(|| invalid("unsupported thrown stack"))?;
        if id <= 0
            || owner < 0
            || id == owner
            || item.count == 0
            || (kind.is_potion() && item.count != 1)
            || !eye.is_finite()
        {
            return Err(invalid("invalid projectile launch"));
        }
        if !shooter.motion.into_iter().all(f64::is_finite) {
            shooter.motion = [0.; 3];
        }
        shooter.validate()?;
        let [yaw, pitch] = shooter.rotation;
        let (sy, cy) = sin_cos_degrees(yaw);
        let (sp, cp) = sin_cos_degrees(pitch);
        // Both bottle launches offset only the vertical sine. The speed
        // comes from a Java float before multiplication by the noisy vector.
        let (vertical, power) = match kind {
            Kind::Arrow(_)
            | Kind::Spit
            | Kind::BreezeWindCharge
            | Kind::DragonFireball
            | Kind::SmallFireball { .. }
            | Kind::LargeFireball { .. }
            | Kind::WitherSkull { .. }
            | Kind::Firework { .. } => {
                return Err(invalid("not a throwable item"));
            }
            Kind::Experience => (-sin_cos_degrees(pitch - 20.).0, f64::from(0.7f32)),
            Kind::Splash | Kind::Lingering => (-sin_cos_degrees(pitch - 20.).0, 0.5),
            Kind::Egg | Kind::Snowball | Kind::Pearl | Kind::WindCharge => (-sp, 1.5),
        };
        let direction = [-sy * cp, vertical, cy * cp].map(f64::from);
        let length = direction.into_iter().map(|v| v * v).sum::<f64>().sqrt();
        let shot = direction.map(|d| (d / length + random.triangle(0., 0.0172275)) * power);
        if shooter.grounded {
            shooter.motion[1] = 0.;
        }
        let [x, y, z] = shooter.pos;
        let pose = EntityPose {
            pos: [
                x,
                y + eye - if kind.wind() { 0. } else { f64::from(0.1f32) },
                z,
            ],
            motion: std::array::from_fn(|i| shot[i] + shooter.motion[i]),
            rotation: rotation(shot),
            grounded: false,
        };
        item.count = 1;
        Self::fresh(id, owner, kind, item, pose)
    }

    pub(crate) fn small_fireball(
        id: i32,
        owner: i32,
        volley: crate::mobs::Volley,
        incendiary: bool,
    ) -> io::Result<Self> {
        if id <= 0 || owner <= 0 || id == owner {
            return Err(invalid("invalid small fireball launch"));
        }
        Self::fresh(
            id,
            owner,
            Kind::SmallFireball { incendiary },
            Item::new(FIREBALL_PLACEHOLDER, 1)?,
            EntityPose {
                pos: volley.pos,
                motion: acceleration(volley.direction, FIREBALL_POWER),
                rotation: volley.rotation,
                grounded: false,
            },
        )
    }

    pub(crate) fn dragon_fireball(
        id: i32,
        owner: i32,
        pos: Point,
        direction: Point,
    ) -> io::Result<Self> {
        if id <= 0 || owner <= 0 || id == owner {
            return Err(invalid("invalid dragon fireball launch"));
        }
        // DragonStrafePlayerPhase snaps to 0,0 after assigning the velocity.
        let pose = EntityPose {
            pos,
            motion: acceleration(direction, FIREBALL_POWER),
            rotation: [0.; 2],
            grounded: false,
        };
        Self::fresh(
            id,
            owner,
            Kind::DragonFireball,
            Item::new(FIREBALL_PLACEHOLDER, 1)?,
            pose,
        )
    }

    pub(crate) fn llama_spit(
        id: i32,
        mob: &crate::mobs::Mob,
        target: crate::mobs::Target,
        random: &mut impl RandomSource,
    ) -> io::Result<Self> {
        let radius = f64::from(mob.dimensions()[0] as f32 + 1.) * 0.5;
        let (sin, cos) = sin_cos_degrees(mob.brain.body_yaw);
        let mut pos = mob.eyes();
        pos[0] -= f64::from(sin) * radius;
        pos[1] -= f64::from(0.1f32);
        pos[2] += f64::from(cos) * radius;
        let dx = target.pos[0] - mob.pose.pos[0];
        let dz = target.pos[2] - mob.pose.pos[2];
        let dy = target.pos[1] + (target.body.max[1] - target.body.min[1]) / 3. - pos[1]
            + dx.hypot(dz) * f64::from(0.2f32);
        let direction = [dx, dy, dz];
        let length = direction.into_iter().map(|v| v * v).sum::<f64>().sqrt();
        let scale = if length < 1.0e-4 { 0. } else { 1. / length };
        let motion = direction.map(|v| (v * scale + random.triangle(0., 0.0172275 * 10.)) * 1.5);
        let pose = EntityPose {
            pos,
            motion,
            rotation: rotation(motion),
            grounded: false,
        };
        Self::fresh(
            id,
            mob.id,
            Kind::Spit,
            Item::new(FIREBALL_PLACEHOLDER, 1)?,
            pose,
        )
    }

    pub(crate) fn golem_ball(
        id: i32,
        mob: &crate::mobs::Mob,
        target: crate::mobs::Target,
        random: &mut impl RandomSource,
    ) -> io::Result<Self> {
        let mut pos = mob.eyes();
        pos[1] -= f64::from(0.1f32);
        let dx = target.pos[0] - pos[0];
        let dz = target.pos[2] - pos[2];
        let dy = target.eye - f64::from(1.1f32) + dx.hypot(dz) * f64::from(0.2f32) - pos[1];
        let direction = [dx, dy, dz];
        let length = direction.into_iter().map(|v| v * v).sum::<f64>().sqrt();
        let scale = if length < 1.0e-4 { 0. } else { 1. / length };
        let motion = direction
            .map(|v| (v * scale + random.triangle(0., 0.0172275 * 12.)) * f64::from(1.6f32));
        let pose = EntityPose {
            pos,
            motion,
            rotation: rotation(motion),
            grounded: false,
        };
        let mut shot = Self::fresh(
            id,
            mob.id,
            Kind::Snowball,
            Item::new("minecraft:snowball", 1)?,
            pose,
        )?;
        shot.snow_golem = true;
        Ok(shot)
    }

    /// Witch.performRangedAttack calls spawnProjectileUsingShoot, without
    /// inheriting the thrower's own movement or the player pitch offset.
    pub(crate) fn witch_potion(
        id: i32,
        witch: &crate::mobs::Mob,
        item: Item,
        direction: Point,
        near: bool,
        random: &mut impl RandomSource,
    ) -> io::Result<Self> {
        let length = direction.into_iter().map(|v| v * v).sum::<f64>().sqrt();
        let scale = if length < 1.0e-4 { 0. } else { 1. / length };
        let speed = f64::from(if near { 0.45f32 } else { 0.75f32 });
        let motion = direction.map(|v| (v * scale + random.triangle(0., 0.0172275 * 8.)) * speed);
        let mut pos = witch.eyes();
        pos[1] -= f64::from(0.1f32);
        let pose = EntityPose {
            pos,
            motion,
            rotation: rotation(motion),
            grounded: false,
        };
        let mut shot = Self::fresh(id, witch.id, Kind::Splash, item, pose)?;
        shot.witch = true;
        Ok(shot)
    }

    fn fresh(id: i32, owner: i32, kind: Kind, item: Item, pose: EntityPose) -> io::Result<Self> {
        pose.validate()?;
        if pose.motion.into_iter().any(|n| n.abs() > MAX_COMPONENT) {
            return Err(invalid("projectile exceeds supported movement"));
        }
        let mut uuid = [0; 16];
        getrandom::fill(&mut uuid).map_err(io::Error::other)?;
        uuid[6] = (uuid[6] & 15) | 64;
        uuid[8] = (uuid[8] & 63) | 128;
        Ok(Self::with_uuid(id, uuid, owner, kind, item, pose))
    }

    fn with_uuid(
        id: i32,
        uuid: [u8; 16],
        owner: i32,
        kind: Kind,
        item: Item,
        pose: EntityPose,
    ) -> Self {
        Self {
            id,
            uuid,
            owner,
            kind,
            item,
            pose,
            ticks: 0,
            hit: None,
            show_effect: true,
            impulse_revision: 0,
            acceleration_power: kind.power(),
            explosion: None,
            last_deflector: None,
            left_owner: owner == 0,
            bow: None,
            piercing: None,
            witch: false,
            snow_golem: false,
            villager: false,
            shot_at_angle: false,
            attached_to: None,
            attached_id: 0,
            dimension: crate::level::BuiltinDimension::Overworld,
            explicit_owner: None,
            last_state: None,
            in_water: false,
            event_data: crate::auxiliary::EventData::new(id, uuid),
            portal_cooldown: 0,
            unsupported_portal: false,
        }
    }

    pub(crate) fn body(&self) -> CollisionBox {
        let mut pos = self.pose.pos;
        if self.kind.wind() {
            pos[1] -= f64::from(0.15f32);
        }
        bounds(pos, self.kind.size())
    }

    pub(crate) fn bounce_at_border(&mut self, random: &mut impl RandomSource) {
        debug_assert!(matches!(self.hit, Some(Hit::Border(..))));
        reverse(&mut self.pose, 0.2, random);
        self.hit = None;
        self.impulse_revision = self.impulse_revision.wrapping_add(1);
        self.arrow_drag();
    }

    pub(crate) fn arrive_gateway(&mut self, pose: EntityPose) {
        self.pose = pose;
        if self.kind == Kind::Pearl {
            self.pose.motion = [0.; 3];
        }
        self.in_water = false;
        self.impulse_revision = self.impulse_revision.wrapping_add(1);
    }

    pub(crate) fn push_from_explosion(&mut self, impulse: Point) {
        if self.kind.wind() {
            return; // AbstractWindCharge.push is empty.
        }
        let motion: Point = std::array::from_fn(|i| self.pose.motion[i] + impulse[i]);
        // Reject an unsupported sweep instead of corrupting a checkpoint
        // or suspending the flight forever on its next movement test.
        if motion.into_iter().all(|v| v.abs() <= MAX_COMPONENT) {
            self.pose.motion = motion;
            self.impulse_revision = self.impulse_revision.wrapping_add(1);
        }
    }

    /// Pure movement without an owner cannot resolve a portal. A live
    /// world instead collects the swept contacts in PortalTouches.
    pub fn unsupported_portal(&self) -> bool {
        self.unsupported_portal
    }

    #[cfg(test)]
    pub fn step(
        &mut self,
        registry: &RegistrySnapshot,
        fluids: Option<&Fluids>,
        read: impl FnMut(Pos) -> Option<u32>,
        targets: impl IntoIterator<Item = (i32, CollisionBox)>,
    ) -> bool {
        self.step_checked(registry, fluids, read, targets, |_| {})
    }

    // Without a world callback no portal destination can be resolved.
    #[cfg(test)]
    pub fn step_checked(
        &mut self,
        registry: &RegistrySnapshot,
        fluids: Option<&Fluids>,
        read: impl FnMut(Pos) -> Option<u32>,
        targets: impl IntoIterator<Item = (i32, CollisionBox)>,
        unavailable: impl FnOnce(Point),
    ) -> bool {
        self.step_in_world(registry, fluids, read, targets, unavailable, None)
    }

    #[cfg(test)]
    pub fn step_in_world(
        &mut self,
        registry: &RegistrySnapshot,
        fluids: Option<&Fluids>,
        read: impl FnMut(Pos) -> Option<u32>,
        targets: impl IntoIterator<Item = (i32, CollisionBox)>,
        unavailable: impl FnOnce(Point),
        portals: Option<&mut PortalTouches>,
    ) -> bool {
        self.step_with_border(
            registry, fluids, read, targets, unavailable, (portals, None),
        )
    }

    /// Include the owner in targets for the departure check. A missing ray
    /// cell can inform the owner's setPos budget, never authorize movement.
    pub fn step_with_border(
        &mut self,
        registry: &RegistrySnapshot,
        fluids: Option<&Fluids>,
        mut terrain: impl FnMut(Pos) -> Option<u32>,
        targets: impl IntoIterator<Item = (i32, CollisionBox)>,
        unavailable: impl FnOnce(Point),
        (mut portals, border): (Option<&mut PortalTouches>, Option<[[f64; 2]; 2]>),
    ) -> bool {
        if self.hit.is_some()
            || self.unsupported_portal
            || self.pose.validate().is_err()
            || self
                .pose
                .motion
                .into_iter()
                .any(|n| n.abs() > MAX_COMPONENT)
        {
            return false;
        }
        let from = self.pose.pos;
        let started_inside = border.filter(|&edges| inside_border(edges, from));
        let mut read = |pos: Pos| {
            terrain(pos).or_else(|| {
                // Near the hard limit, a ray or the projectile's collision
                // box can sample wholly exterior cells with no loaded column.
                let edges = started_inside?;
                let outside = [0, 2].into_iter().zip(edges).any(|(axis, [min, max])| {
                    let cell = f64::from(pos[axis]);
                    cell + 1. <= min || cell >= max
                });
                if outside {
                    registry.default_block_state("minecraft:air")
                } else {
                    None
                }
            })
        };
        let arrow = matches!(self.kind, Kind::Arrow(_));
        let spit = self.kind == Kind::Spit;
        let remaining = self.piercing.as_ref().and_then(|ray| ray.end);
        let piercing = matches!(self.kind, Kind::Arrow(a) if a.pierce > 0 && !a.trident);
        if arrow && remaining.is_none() {
            match self.tick_embedding(registry, &mut read) {
                Some(true) => return true,
                Some(false) => {}
                None => return false,
            }
        }
        let ticks = self.ticks.saturating_add(i32::from(remaining.is_none()));
        let mut motion = self.pose.motion;
        let hurting = self.kind.hurting();
        let rocket = matches!(self.kind, Kind::Firework { .. });
        if let Kind::Firework { horizontal, .. } = self.kind {
            if !self.shot_at_angle {
                motion = rocket::accelerate(motion, horizontal);
            }
        } else if hurting {
            // AbstractWindCharge has unit inertia. A redirected charge can
            // have nonzero acceleration despite launching without it.
            let drag = if self.kind.wind() {
                1.
            } else if self.in_water {
                f64::from(0.8f32)
            } else if self.kind == (Kind::WitherSkull { dangerous: true }) {
                // WitherSkull overrides only dry getInertia().
                f64::from(0.73f32)
            } else {
                f64::from(0.95f32)
            };
            let gain = acceleration(motion, self.acceleration_power);
            motion = std::array::from_fn(|i| (motion[i] + gain[i]) * drag);
        } else if !arrow && !spit {
            if ticks == 1 && liquid::bubbles(registry, from, &mut motion, &mut read).is_none() {
                return false;
            }
            motion[1] -= match self.kind {
                Kind::Experience => 0.07,
                Kind::Splash | Kind::Lingering => 0.05,
                _ => 0.03,
            };
            let drag = f64::from(if self.in_water { 0.8f32 } else { 0.99f32 });
            motion = motion.map(|v| v * drag);
        }
        let end = remaining.unwrap_or_else(|| std::array::from_fn(|i| from[i] + motion[i]));
        // BlockGetter.clip reports a miss at an unloaded cell. Account
        // for closer entity collisions before testing the actual destination.
        let trace = clip_path(registry, from, end, &mut read);
        let block = trace.flatten();
        let to = block.map_or(end, |b| b.location);
        let (to, mut hit) = border
            .and_then(|edges| border_contact(edges, from, to))
            .map_or_else(
                || (to, block.map(|b| Hit::Block(b.pos, b.face as usize))),
                |(point, hit)| (point, Some(hit)),
            );
        let mut pos = to;

        // AbstractHurtingProjectile clips before super.tick. Ordinary
        // throwables call commonTick before ProjectileUtil chooses its margin.
        let age = if hurting || arrow {
            ticks.saturating_sub(1)
        } else {
            ticks
        };
        let margin = f64::from(((age - 2) as f32 / 20.).clamp(0., 0.3));
        let search = inflate(self.body().swept(motion), 1.);
        let mut nearest = f64::INFINITY;
        let mut owner_bounds = None;
        let spent = matches!(self.kind, Kind::Arrow(a) if a.dealt_damage);
        for (id, bounds) in targets {
            if id == self.owner && (!self.left_owner || self.kind == Kind::DragonFireball) {
                owner_bounds = Some(bounds);
                continue;
            }
            if spent
                || id <= 0
                || id == self.id
                || !search.intersects_entity(&bounds)
                || self
                    .piercing
                    .as_ref()
                    .is_some_and(|ray| ray.victims.contains(&id))
            {
                continue;
            }
            let contact = if arrow {
                let Some(point) = arrow::clip(registry, from, to, bounds, margin, &mut read) else {
                    return false;
                };
                point
            } else {
                clip_entity(from, to, inflate(bounds, margin))
            };
            if let Some(p) = contact {
                // AbstractArrow orders by the victim's position rather than the
                // clipped point. Use ray order for successive piercing contacts.
                let at = if arrow && !piercing {
                    [
                        (bounds.min[0] + bounds.max[0]) * 0.5,
                        bounds.min[1],
                        (bounds.min[2] + bounds.max[2]) * 0.5,
                    ]
                } else {
                    p
                };
                let dd = (0..3).map(|i| (from[i] - at[i]).powi(2)).sum::<f64>();
                if dd < nearest {
                    nearest = dd;
                    pos = p;
                    hit = Some(Hit::Entity(id));
                }
            }
        }
        if trace.is_none() {
            unavailable(pos);
            return false;
        }
        let mut horizontal = false;
        let mut grounded = false;
        // LlamaSpit.onHitEntity deals damage without stopping its flight.
        if spit && !matches!(hit, Some(Hit::Block(..) | Hit::Border(..))) {
            pos = end;
        }
        if rocket && !matches!(hit, Some(Hit::Border(..))) {
            // The hit ray and the physical body travel independently.
            let Some(delta) = rocket::travel(registry, self.body(), motion, &mut read) else {
                unavailable(end);
                return false;
            };
            horizontal = [0, 2]
                .into_iter()
                .any(|i| (delta[i] - motion[i]).abs() >= f64::from(1e-5f32));
            grounded = motion[1] < 0. && delta[1] != motion[1];
            pos = std::array::from_fn(|i| from[i] + delta[i]);
        }
        if self.kind == Kind::Pearl || portals.is_some() {
            let Some(crossed) = portal::crossed(
                registry,
                from,
                pos,
                &mut read,
                self.kind,
                motion,
                portals.as_deref_mut(),
            ) else {
                return false;
            };
            if crossed {
                self.unsupported_portal = true;
                return false;
            }
        }
        let [yaw, pitch] = if hurting {
            // ProjectileUtil.rotateTowardsMovement uses the opposite
            // horizontal convention to Projectile.updateRotation.
            let [x, y, z] = motion;
            if x * x + y * y + z * z == 0. {
                self.pose.rotation
            } else {
                [
                    aim_degrees(z, x) + 90.,
                    aim_degrees((x * x + z * z).sqrt(), y) - 90.,
                ]
            }
        } else {
            rotation(motion)
        };
        let [last_yaw, last_pitch] = self.pose.rotation;
        let rotation = [
            turn(last_yaw, yaw),
            turn(last_pitch, pitch).clamp(-90., 90.),
        ];
        if arrow && remaining.is_none() && self.in_water {
            let inertia = if matches!(self.kind, Kind::Arrow(a) if a.trident) {
                0.99f32
            } else {
                0.6f32
            };
            motion = motion.map(|d| d * f64::from(inertia));
        }
        let intended = motion;
        let mut fluid_origin = if spit { from } else { pos };
        if self.kind.wind() {
            fluid_origin[1] -= f64::from(0.15f32);
        }
        let Some(wet) = liquid::finish(
            registry,
            fluids,
            fluid_origin,
            self.kind.size(),
            &mut motion,
            &mut read,
        ) else {
            return false;
        };
        let mut submerged = wet;
        if spit {
            // This projectile checks its old bounds after a hit and expires
            // both in water and when the entire body has left the air.
            let bounds = self.body();
            let [x0, y0, z0] = bounds.min.map(|v| v.floor() as i32);
            let [x1, y1, z1] = bounds.max.map(|v| v.floor() as i32);
            let mut air = false;
            for y in y0..=y1 {
                for z in z0..=z1 {
                    for x in x0..=x1 {
                        let Some(meta) = read([x, y, z]).and_then(|id| registry.block_metadata(id))
                        else {
                            return false;
                        };
                        air |= meta.is_air;
                    }
                }
            }
            submerged |= !air;
            motion = intended.map(|v| v * f64::from(0.99f32));
            motion[1] -= 0.06;
        }
        if let Kind::Firework {
            horizontal: previous,
            ..
        } = &mut self.kind
        {
            *previous = horizontal;
            // FireworkRocketEntity restores the accelerated delta after move.
            motion = intended;
            if hit.is_some() {
                self.impulse_revision = self.impulse_revision.wrapping_add(1);
            }
        }
        self.pose = EntityPose {
            pos,
            motion,
            rotation,
            grounded,
        };
        if hurting && ticks == 1 {
            // assignDirectionalMovement marks the launch for an early sync.
            self.impulse_revision = self.impulse_revision.wrapping_add(1);
        }
        if piercing && matches!(hit, Some(Hit::Entity(_))) {
            self.piercing.get_or_insert_default().end = Some(end);
        }
        let loyal = self.loyalty() > 0;
        if let Kind::Arrow(arrow) = &mut self.kind {
            if remaining.is_none() {
                arrow.shake = arrow.shake.saturating_sub(1);
            }
            if remaining.is_none() && self.ticks > 200 && !(loyal && arrow.pickup == 1) {
                arrow.life += 1;
            }
            if hit.is_some() || ticks == 1 {
                self.impulse_revision = self.impulse_revision.wrapping_add(1);
            }
        }
        self.ticks = ticks;
        self.hit = hit;
        self.in_water = submerged;
        if arrow && hit.is_none() {
            // A successful stepMoveAndHit portal returns before drag.
            if let Some(touches) = portals.filter(|cells| !cells.portals.is_empty()) {
                touches.arrow_motion = Some(self.pose.motion);
            }
            self.arrow_drag();
        }
        self.left_owner |= owner_bounds.is_none_or(|bounds| {
            !inflate(self.body().swept(motion), 1.).intersects_entity(&bounds)
        });
        true
    }
}

#[test]
fn border_contact_only_clamps_inside_to_outside_sweeps() {
    let edges = [[-5., 5.], [-4., 4.]];
    let from = [4., 70., 1.];
    let end = [6., 71., 2.];
    let (point, hit) = border_contact(edges, from, end).unwrap();
    assert_eq!(point, [5. - f64::from(1e-5f32), 71., 2.]);
    assert_eq!(hit, Hit::Border([4, 71, 2], 5));
    assert_eq!(border_contact(edges, end, from), None);
    assert_eq!(border_contact(edges, from, [4.5, 72., 1.]), None);
}

#[test]
fn angled_fireworks_keep_their_launch_velocity_across_ticks() -> io::Result<()> {
    let mut registry = crate::registry::heightmap_registry();
    registry.test_block_shape(0, &[]);
    let kind = Kind::Firework { lifetime: 20, stars: 0, horizontal: false };
    let item = Item::new("minecraft:firework_rocket", 1)?;
    let motion = [1., 0., 0.];
    let pose = EntityPose { pos: [0.5, 70., 0.5], motion, ..Default::default() };
    let mut ordinary = Thrown::fresh(1, 0, kind, item, pose)?;
    let mut angled = ordinary.clone();
    angled.shot_at_angle = true;
    for tick in 1..=3 {
        assert!(angled.step(&registry, None, |_| Some(0), []));
        assert_eq!(angled.hit, None);
        assert_eq!(angled.pose.motion, motion);
        assert_eq!(angled.pose.pos, [0.5 + f64::from(tick), 70., 0.5]);
    }
    assert!(ordinary.step(&registry, None, |_| Some(0), []));
    assert_eq!(ordinary.pose.motion, rocket::accelerate(motion, false));
    Ok(())
}
