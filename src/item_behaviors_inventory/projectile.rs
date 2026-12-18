use super::{InteractionResult, Item, ItemId, ItemInstance, ItemStack};

pub type Vec3 = [f64; 3];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    Down,
    Up,
    North,
    South,
    West,
    East,
}

impl Direction {
    pub const fn step(self) -> [i32; 3] {
        match self {
            Self::Down => [0, -1, 0],
            Self::Up => [0, 1, 0],
            Self::North => [0, 0, -1],
            Self::South => [0, 0, 1],
            Self::West => [-1, 0, 0],
            Self::East => [1, 0, 0],
        }
    }

    pub const fn opposite(self) -> Self {
        match self {
            Self::Down => Self::Up,
            Self::Up => Self::Down,
            Self::North => Self::South,
            Self::South => Self::North,
            Self::West => Self::East,
            Self::East => Self::West,
        }
    }

    pub const fn vertical(self) -> bool {
        matches!(self, Self::Up | Self::Down)
    }
}

fn normalize(vector: Vec3) -> Vec3 {
    let length = vector[0].hypot(vector[1]).hypot(vector[2]);
    if !length.is_finite() || length < 1.0e-5 {
        [0.0; 3]
    } else {
        vector.map(|axis| axis / length)
    }
}

fn cross([ax, ay, az]: Vec3, [bx, by, bz]: Vec3) -> Vec3 {
    [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx]
}

fn rotate_about_axis(vector: Vec3, axis: Vec3, angle: f64) -> Vec3 {
    let axis = normalize(axis);
    if axis == [0.0; 3] || !angle.is_finite() {
        return vector;
    }
    let tangent = cross(axis, vector);
    let dot = axis
        .iter()
        .zip(vector)
        .map(|(axis, value)| axis * value)
        .sum::<f64>();
    let (sine, cosine) = angle.sin_cos();
    std::array::from_fn(|index| {
        vector[index] * cosine + tangent[index] * sine + axis[index] * dot * (1.0 - cosine)
    })
}

fn perturb(direction: Vec3, spread: f64, random: &mut impl FnMut() -> f64) -> Vec3 {
    direction.map(|axis| axis + spread * (random() - random()))
}

fn shot_velocity(
    direction: Vec3,
    power: f32,
    uncertainty: f32,
    random: &mut impl FnMut() -> f64,
) -> Vec3 {
    perturb(
        normalize(direction),
        0.0172275 * f64::from(uncertainty),
        random,
    )
    .map(|axis| axis * f64::from(power))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectileKind {
    Arrow,
    SpectralArrow,
    Snowball,
    Egg,
    EnderPearl,
    ExperienceBottle,
    SplashPotion,
    LingeringPotion,
    WindCharge,
    SmallFireball,
    FireworkRocket,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProjectileSpawn {
    pub kind: ProjectileKind,
    pub position: Vec3,
    pub velocity: Vec3,
    pub payload: ItemStack,
    pub critical: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DispenseConfig {
    pub distance: f64,
    pub offset: Vec3,
    pub uncertainty: f32,
    pub power: f32,
    pub event: Option<u16>,
}

impl Default for DispenseConfig {
    fn default() -> Self {
        Self {
            distance: 0.7,
            offset: [0.0, 0.1, 0.0],
            uncertainty: 6.0,
            power: 1.1,
            event: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThrowConfig {
    pub pitch_offset: f32,
    pub power: f32,
    pub uncertainty: f32,
    pub cooldown_ticks: u16,
}

impl ThrowConfig {
    pub fn velocity(
        self,
        pitch: f32,
        yaw: f32,
        source_velocity: Vec3,
        on_ground: bool,
        inherit_velocity: bool,
        mut random: impl FnMut() -> f64,
    ) -> Vec3 {
        let pitch_rad = pitch.to_radians();
        let yaw_rad = yaw.to_radians();
        let aim = [
            f64::from(-yaw_rad.sin() * pitch_rad.cos()),
            f64::from(-(pitch + self.pitch_offset).to_radians().sin()),
            f64::from(yaw_rad.cos() * pitch_rad.cos()),
        ];
        let mut velocity = shot_velocity(aim, self.power, self.uncertainty, &mut random);
        if inherit_velocity && source_velocity.iter().all(|v| v.is_finite()) {
            velocity[0] += source_velocity[0];
            if !on_ground {
                velocity[1] += source_velocity[1];
            }
            velocity[2] += source_velocity[2];
        }
        velocity
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectileItem {
    ArrowItem,
    SpectralArrowItem,
    TippedArrowItem,
    SnowballItem,
    EggItem,
    EnderpearlItem,
    ExperienceBottleItem,
    SplashPotionItem,
    LingeringPotionItem,
    WindChargeItem,
    FireChargeItem,
    FireworkRocketItem,
}

impl ProjectileItem {
    pub fn for_item(item: &Item) -> Option<Self> {
        Some(match item.behavior {
            "ArrowItem" => Self::ArrowItem,
            "SpectralArrowItem" => Self::SpectralArrowItem,
            "TippedArrowItem" => Self::TippedArrowItem,
            "SnowballItem" => Self::SnowballItem,
            "EggItem" => Self::EggItem,
            "EnderpearlItem" => Self::EnderpearlItem,
            "ExperienceBottleItem" => Self::ExperienceBottleItem,
            "SplashPotionItem" => Self::SplashPotionItem,
            "LingeringPotionItem" => Self::LingeringPotionItem,
            "WindChargeItem" => Self::WindChargeItem,
            "FireChargeItem" => Self::FireChargeItem,
            "FireworkRocketItem" => Self::FireworkRocketItem,
            _ => return None,
        })
    }

    pub fn kind(self) -> ProjectileKind {
        match self {
            Self::ArrowItem | Self::TippedArrowItem => ProjectileKind::Arrow,
            Self::SpectralArrowItem => ProjectileKind::SpectralArrow,
            Self::SnowballItem => ProjectileKind::Snowball,
            Self::EggItem => ProjectileKind::Egg,
            Self::EnderpearlItem => ProjectileKind::EnderPearl,
            Self::ExperienceBottleItem => ProjectileKind::ExperienceBottle,
            Self::SplashPotionItem => ProjectileKind::SplashPotion,
            Self::LingeringPotionItem => ProjectileKind::LingeringPotion,
            Self::WindChargeItem => ProjectileKind::WindCharge,
            Self::FireChargeItem => ProjectileKind::SmallFireball,
            Self::FireworkRocketItem => ProjectileKind::FireworkRocket,
        }
    }

    pub fn throw_config(self) -> Option<ThrowConfig> {
        let (pitch_offset, power, cooldown_ticks) = match self {
            Self::EggItem | Self::SnowballItem => (0.0, 1.5, 0),
            Self::EnderpearlItem => (0.0, 1.5, 20),
            Self::WindChargeItem => (
                0.0,
                WindChargeItem::PROJECTILE_SHOOT_POWER,
                WindChargeItem::COOLDOWN_TICKS,
            ),
            Self::ExperienceBottleItem => (-20.0, 0.7, 0),
            Self::SplashPotionItem | Self::LingeringPotionItem => {
                return Some(ThrowablePotionItem::THROW);
            }
            _ => return None,
        };
        Some(ThrowConfig {
            pitch_offset,
            power,
            uncertainty: 1.0,
            cooldown_ticks,
        })
    }

    pub fn dispense_config(self) -> Option<DispenseConfig> {
        Some(match self {
            Self::EnderpearlItem => return None,
            Self::WindChargeItem | Self::FireChargeItem => DispenseConfig {
                distance: 1.0,
                offset: [0.0; 3],
                uncertainty: 6.6666665,
                power: 1.0,
                event: Some(if self == Self::WindChargeItem {
                    1051
                } else {
                    1018
                }),
            },
            Self::FireworkRocketItem => DispenseConfig {
                distance: 0.5000099999997474,
                offset: [0.0; 3],
                uncertainty: 1.0,
                power: 0.5,
                event: Some(1004),
            },
            Self::ExperienceBottleItem | Self::SplashPotionItem | Self::LingeringPotionItem => {
                let default = DispenseConfig::default();
                DispenseConfig {
                    uncertainty: default.uncertainty * 0.5,
                    power: default.power * 1.25,
                    ..default
                }
            }
            _ => DispenseConfig::default(),
        })
    }

    pub fn dispense(
        self,
        stack: &ItemStack,
        center: Vec3,
        facing: Direction,
        mut random: impl FnMut() -> f64,
    ) -> Option<ProjectileSpawn> {
        let config = self.dispense_config()?;
        if stack.is_empty() {
            return None;
        }
        let step = facing.step().map(f64::from);
        let position =
            std::array::from_fn(|i| center[i] + step[i] * config.distance + config.offset[i]);
        let velocity = match self {
            Self::WindChargeItem => WindChargeItem::dispensed_velocity(facing, random),
            Self::FireChargeItem => normalize(perturb(step, 0.11485000000000001, &mut random)),
            _ => shot_velocity(step, config.power, config.uncertainty, &mut random),
        };
        Some(ProjectileSpawn {
            kind: self.kind(),
            position,
            velocity,
            payload: stack.copy_with_count(1),
            critical: false,
        })
    }

    pub fn throw(
        self,
        stack: &ItemStack,
        origin: ThrowOrigin,
        random: impl FnMut() -> f64,
    ) -> Option<ProjectileSpawn> {
        let config = self.throw_config()?;
        if stack.is_empty() {
            return None;
        }
        let velocity = config.velocity(
            origin.pitch,
            origin.yaw,
            origin.motion,
            origin.on_ground,
            origin.inherit_velocity,
            random,
        );
        Some(ProjectileSpawn {
            kind: self.kind(),
            position: origin.position,
            velocity,
            payload: stack.copy_with_count(1),
            critical: false,
        })
    }
    pub fn launch(
        self,
        stack: &mut ItemStack,
        origin: ThrowOrigin,
        infinite_materials: bool,
        random: impl FnMut() -> f64,
        spawn: impl FnOnce(ProjectileSpawn) -> Option<bool>,
    ) -> InteractionResult {
        let Some(projectile) = self.throw(stack, origin, random) else {
            return InteractionResult::Fail;
        };
        let Some(consume) = spawn(projectile) else {
            return InteractionResult::Fail;
        };
        if consume && !infinite_materials {
            stack.split(1);
        }
        InteractionResult::Success
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThrowOrigin {
    pub position: Vec3,
    pub pitch: f32,
    pub yaw: f32,
    pub motion: Vec3,
    pub on_ground: bool,
    pub inherit_velocity: bool,
}

pub struct WindChargeItem;

impl WindChargeItem {
    pub const PROJECTILE_SHOOT_POWER: f32 = 1.5;
    pub const COOLDOWN_TICKS: u16 = 10;

    pub fn dispensed_velocity(facing: Direction, mut random: impl FnMut() -> f64) -> Vec3 {
        perturb(
            facing.step().map(f64::from),
            0.11485000000000001,
            &mut random,
        )
    }
}

pub struct ThrowablePotionItem;

impl ThrowablePotionItem {
    pub const THROW: ThrowConfig = ThrowConfig {
        pitch_offset: -20.0,
        power: 0.5,
        uncertainty: 1.0,
        cooldown_ticks: 0,
    };
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectileWeaponItem {
    Bow,
    Crossbow,
}

impl ProjectileWeaponItem {
    pub fn supports(self, projectile: &ItemStack, held: bool) -> bool {
        matches!(
            projectile.item_id(),
            ItemId::ARROW | ItemId::SPECTRAL_ARROW | ItemId::TIPPED_ARROW
        ) || (self == Self::Crossbow && held && projectile.item_id() == ItemId::FIREWORK_ROCKET)
    }

    pub fn held_projectile<'a>(
        self,
        main_hand: &'a ItemStack,
        off_hand: &'a ItemStack,
    ) -> Option<&'a ItemStack> {
        [off_hand, main_hand]
            .into_iter()
            .find(|stack| self.supports(stack, true))
    }

    /// Draw the enchantment-adjusted number of projectiles, consuming ammo only
    /// for the first one. Additional or free projectiles cannot be picked up.
    pub fn draw(
        self,
        ammo: &mut ItemStack,
        projectiles: usize,
        ammo_to_use: u32,
    ) -> Vec<ItemStack> {
        if ammo.is_empty() || !self.supports(ammo, true) {
            return Vec::new();
        }
        let mut drawn = Vec::new();
        if drawn.try_reserve_exact(projectiles).is_err() {
            return drawn;
        }
        let mut copy = ammo.copy_with_count(1);
        copy.patch_mut().set("intangible_projectile", "{}");

        for index in 0..projectiles {
            if index > 0 || ammo_to_use == 0 {
                drawn.push(copy.clone());
            } else if ammo_to_use <= ammo.count() {
                drawn.push(ammo.split(ammo_to_use));
            }
        }
        drawn
    }

    pub fn spread(projectiles: &[ItemStack], max_angle: f32) -> Vec<(usize, f32)> {
        let max_angle = if max_angle.is_finite() {
            max_angle
        } else {
            0.0
        };
        let size = projectiles.len();
        let step = if size <= 1 {
            0.0
        } else {
            2.0 * max_angle / (size - 1) as f32
        };
        let offset = if size.is_multiple_of(2) {
            step / 2.0
        } else {
            0.0
        };
        let mut direction = 1.0;
        projectiles
            .iter()
            .enumerate()
            .filter_map(|(index, stack)| {
                if stack.is_empty() {
                    return None;
                }
                let angle = offset + direction * index.div_ceil(2) as f32 * step;
                direction = -direction;
                Some((index, angle))
            })
            .collect()
    }

    pub fn create_projectile(
        self,
        projectile: &ItemStack,
        position: Vec3,
        velocity: Vec3,
        critical: bool,
    ) -> Option<ProjectileSpawn> {
        if projectile.is_empty() {
            return None;
        }
        let kind = match projectile.item_id() {
            ItemId::FIREWORK_ROCKET if self == Self::Crossbow => ProjectileKind::FireworkRocket,
            ItemId::SPECTRAL_ARROW => ProjectileKind::SpectralArrow,
            _ => ProjectileKind::Arrow,
        };
        Some(ProjectileSpawn {
            kind,
            position,
            velocity,
            payload: projectile.copy_with_count(1),
            critical: critical && kind != ProjectileKind::FireworkRocket,
        })
    }

    pub fn default_range(self) -> u8 {
        match self {
            Self::Bow => BowItem::DEFAULT_RANGE,
            Self::Crossbow => CrossbowItem::DEFAULT_RANGE,
        }
    }
}

pub struct BowItem;

impl BowItem {
    pub const MAX_DRAW_DURATION: i32 = 20;
    pub const DEFAULT_RANGE: u8 = 15;

    pub fn get_power_for_time(ticks: i32) -> f32 {
        let progress = ticks.max(0) as f32 / 20.0;
        ((progress * progress + progress * 2.0) / 3.0).min(1.0)
    }

    pub fn release(ticks: i32) -> Option<BowShot> {
        let power = Self::get_power_for_time(ticks);
        (power >= 0.1).then_some(BowShot {
            strength: power,
            speed: power * 3.0,
            uncertainty: 1.0,
            critical: power == 1.0,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BowShot {
    pub strength: f32,
    pub speed: f32,
    pub uncertainty: f32,
    pub critical: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CrossbowUse {
    Fire,
    Charge,
    Fail,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CrossbowLoadingSound {
    Start,
    QuickCharge(u8),
    Middle,
    End,
}

#[derive(Clone, Debug, Default)]
pub struct CrossbowItem {
    charged: Vec<ItemStack>,
    played_start: bool,
    played_middle: bool,
}

impl CrossbowItem {
    pub const DEFAULT_RANGE: u8 = 8;
    pub const BASE_CHARGE_SECONDS: f32 = 1.25;
    pub const FIREWORK_POWER: f32 = 1.6;
    pub const MOB_ARROW_POWER: f32 = 1.6;
    pub const ARROW_POWER: f32 = 3.15;

    pub fn get_charge_duration(quick_charge: u8) -> u32 {
        Self::charge_duration_from_seconds(
            Self::BASE_CHARGE_SECONDS - 0.25 * f32::from(quick_charge),
        )
    }

    pub fn charge_duration_from_seconds(seconds: f32) -> u32 {
        if !seconds.is_finite() || seconds <= 0.0 {
            return 0;
        }
        (seconds * 20.0).floor().min(i32::MAX as f32) as i32 as u32
    }

    pub fn power_for_time(ticks: i32, duration: u32) -> f32 {
        if ticks <= 0 {
            0.0
        } else if duration == 0 {
            1.0
        } else {
            (ticks as f32 / duration as f32).min(1.0)
        }
    }

    pub fn use_action(&mut self, has_ammo: bool) -> CrossbowUse {
        if self.is_charged() {
            CrossbowUse::Fire
        } else if has_ammo {
            self.played_start = false;
            self.played_middle = false;
            CrossbowUse::Charge
        } else {
            CrossbowUse::Fail
        }
    }

    pub fn load_tick(
        &mut self,
        ticks: i32,
        quick_charge: u8,
        ammo: &mut ItemStack,
        projectiles: usize,
        ammo_to_use: u32,
    ) -> Vec<CrossbowLoadingSound> {
        self.load_tick_with_event(ticks, quick_charge, ammo, projectiles, ammo_to_use, || {
            Some(true)
        })
    }

    pub fn load_tick_with_event(
        &mut self,
        ticks: i32,
        quick_charge: u8,
        ammo: &mut ItemStack,
        projectiles: usize,
        ammo_to_use: u32,
        load_event: impl FnOnce() -> Option<bool>,
    ) -> Vec<CrossbowLoadingSound> {
        let power = Self::power_for_time(ticks, Self::get_charge_duration(quick_charge));
        let mut sounds = Vec::new();
        if power < 0.2 {
            self.played_start = false;
            self.played_middle = false;
        }
        if power >= 0.2 && !self.played_start {
            self.played_start = true;
            sounds.push(if quick_charge == 0 {
                CrossbowLoadingSound::Start
            } else {
                CrossbowLoadingSound::QuickCharge(quick_charge.min(3))
            });
        }
        if power >= 0.5 && !self.played_middle {
            self.played_middle = true;
            if quick_charge == 0 {
                sounds.push(CrossbowLoadingSound::Middle);
            }
        }
        if power >= 1.0
            && !self.is_charged()
            && let Some(consume) = load_event()
        {
            let ammo_to_use = if consume { ammo_to_use } else { 0 };
            self.charged = ProjectileWeaponItem::Crossbow.draw(ammo, projectiles, ammo_to_use);
            if self.is_charged() && consume {
                sounds.push(CrossbowLoadingSound::End);
            }
        }
        sounds
    }

    pub fn is_charged(&self) -> bool {
        !self.charged.is_empty()
    }

    pub fn release(&self, ticks: i32, duration: u32) -> bool {
        Self::power_for_time(ticks, duration) >= 1.0 && self.is_charged()
    }

    pub fn shooting_power(projectiles: &[ItemStack]) -> f32 {
        if projectiles
            .iter()
            .any(|stack| stack.item_id() == ItemId::FIREWORK_ROCKET)
        {
            Self::FIREWORK_POWER
        } else {
            Self::ARROW_POWER
        }
    }

    pub fn durability_use(projectile: &ItemStack) -> u8 {
        if projectile.item_id() == ItemId::FIREWORK_ROCKET {
            3
        } else {
            1
        }
    }

    pub fn shot_pitch(index: usize, random_sample: f32) -> f32 {
        if index == 0 {
            1.0
        } else {
            let range = if index.is_multiple_of(2) { 0.43 } else { 0.63 };
            1.0 / (random_sample * 0.5 + 1.8) + range
        }
    }

    pub fn shot_velocity(
        aim: Vec3,
        up: Vec3,
        angle: f32,
        power: f32,
        uncertainty: f32,
        mut random: impl FnMut() -> f64,
    ) -> Vec3 {
        let angle = f64::from(angle.to_radians());
        let direction = rotate_about_axis(aim, up, angle);
        shot_velocity(direction, power, uncertainty, &mut random)
    }

    pub fn target_aim(
        shooter: Vec3,
        projectile_y: f64,
        target: Vec3,
        target_height: f64,
        body_up: Vec3,
    ) -> (Vec3, Vec3) {
        let dx = target[0] - shooter[0];
        let dz = target[2] - shooter[2];
        let dy = target[1] + target_height / 3.0 - projectile_y + dx.hypot(dz) * f64::from(0.2_f32);
        let aim = normalize([dx, dy, dz]);
        let mut right = cross(aim, [0.0, 1.0, 0.0]);
        if right.iter().map(|axis| axis * axis).sum::<f64>() <= 1.0e-7 {
            right = cross(aim, body_up);
        }
        let up = rotate_about_axis(aim, right, std::f64::consts::FRAC_PI_2);
        (aim, up)
    }

    pub fn take_projectiles(&mut self) -> Vec<ItemStack> {
        std::mem::take(&mut self.charged)
    }
}

pub struct MaceItem;

impl MaceItem {
    pub const ATTACK_DAMAGE: f32 = 5.0;
    pub const ATTACK_SPEED: f32 = -3.4;
    pub const DAMAGE_PER_BLOCK: u8 = 2;
    pub const SMASH_ATTACK_FALL_THRESHOLD: f64 = 1.5;
    pub const SMASH_ATTACK_KNOCKBACK_RADIUS: f64 = 3.5;

    pub fn smash_bonus(distance: f64) -> f64 {
        if !distance.is_finite() || distance <= 0.0 {
            return 0.0;
        }
        4.0 * distance.min(3.0) + 2.0 * (distance - 3.0).clamp(0.0, 5.0) + (distance - 8.0).max(0.0)
    }

    pub fn can_smash_attack(distance: f64, fall_flying: bool) -> bool {
        distance.is_finite() && distance > Self::SMASH_ATTACK_FALL_THRESHOLD && !fall_flying
    }

    pub fn attack_damage_bonus(
        distance: f64,
        fall_flying: bool,
        ignore_distance: bool,
        limit: Option<f64>,
        enchantment_per_block: f64,
    ) -> f64 {
        if !Self::can_smash_attack(distance, fall_flying) {
            return 0.0;
        }
        let distance = if ignore_distance {
            1.0
        } else {
            limit
                .filter(|limit| limit.is_finite() && *limit >= 0.0)
                .map_or(distance, |limit| distance.min(limit))
        };
        Self::smash_bonus(distance) + distance * enchantment_per_block
    }

    pub fn impact(
        position: Vec3,
        previous_impact: Option<Vec3>,
        target_on_ground: bool,
        fall_distance: f64,
        fall_flying: bool,
        event: SmashEvent,
    ) -> Option<MaceImpact> {
        if event == SmashEvent::Deny
            || (event == SmashEvent::Default && !Self::can_smash_attack(fall_distance, fall_flying))
        {
            return None;
        }
        let sound = if !target_on_ground {
            "minecraft:item.mace.smash_air"
        } else if fall_distance > 5.0 {
            "minecraft:item.mace.smash_ground_heavy"
        } else {
            "minecraft:item.mace.smash_ground"
        };
        Some(MaceImpact {
            sound,
            reset_fall_distance: Self::can_smash_attack(fall_distance, fall_flying),
            vertical_movement: f64::from(0.01_f32),
            impact_position: previous_impact
                .filter(|previous| previous[1] <= position[1])
                .unwrap_or(position),
            extra_landing_particles: target_on_ground,
        })
    }

    pub fn knockback(distance: f64, attacker_fall_distance: f64, resistance: f64) -> f64 {
        if !distance.is_finite()
            || !(0.0..Self::SMASH_ATTACK_KNOCKBACK_RADIUS).contains(&distance)
            || !resistance.is_finite()
        {
            return 0.0;
        }
        let multiplier = if attacker_fall_distance.is_finite() && attacker_fall_distance > 5.0 {
            2.0
        } else {
            1.0
        };
        (Self::SMASH_ATTACK_KNOCKBACK_RADIUS - distance)
            * f64::from(0.7_f32)
            * multiplier
            * (1.0 - resistance.clamp(0.0, 1.0))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SmashEvent {
    Default,
    Allow,
    Deny,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaceImpact {
    pub sound: &'static str,
    pub reset_fall_distance: bool,
    pub vertical_movement: f64,
    pub impact_position: Vec3,
    pub extra_landing_particles: bool,
}

/// The live inventory uses NBT ItemStackTemplate values for loaded ammunition.
pub(crate) mod charged {
    use crate::nbt::{Compound, Tag};
    use crate::player_data::Item;
    use crate::protocol::invalid;
    use std::io;

    pub(crate) const INTANGIBLE: &str = "minecraft:intangible_projectile";

    pub(crate) fn accepts(id: &str) -> bool {
        matches!(
            id,
            "minecraft:arrow"
                | "minecraft:spectral_arrow"
                | "minecraft:tipped_arrow"
                | "minecraft:firework_rocket"
        )
    }

    pub(crate) fn read(weapon: &Item) -> io::Result<Vec<(Item, bool)>> {
        let Some(tag) = weapon.components().get(Item::CHARGED_ARROW) else {
            return Ok(Vec::new());
        };
        let Tag::List(entries) = tag else {
            return Err(invalid("invalid charged projectiles"));
        };
        if weapon.id != "minecraft:crossbow" || entries.len() > 3 {
            return Err(invalid("invalid crossbow charge"));
        }
        entries
            .iter()
            .map(|entry| {
                let Tag::Compound(fields) = entry else {
                    return Err(invalid("invalid charged projectile"));
                };
                let mut fields = fields.clone();
                let intangible = match fields.get_mut("components") {
                    Some(Tag::Compound(components)) => match components.remove(INTANGIBLE) {
                        None => false,
                        Some(Tag::Compound(value)) if value.is_empty() => true,
                        Some(_) => return Err(invalid("invalid intangible projectile")),
                    },
                    _ => false,
                };
                let projectile = Item::parse(&fields)?;
                if projectile.count != 1 || !accepts(&projectile.id) {
                    return Err(invalid("invalid crossbow ammunition"));
                }
                Ok((projectile, intangible))
            })
            .collect()
    }

    pub(crate) fn write(weapon: &Item, ammo: &[(Item, bool)]) -> io::Result<Item> {
        let Tag::Compound(mut fields) = weapon.compound(None) else {
            unreachable!()
        };
        let mut components = weapon.components().clone();
        if ammo.is_empty() {
            components.remove(Item::CHARGED_ARROW);
        } else {
            let entries = ammo
                .iter()
                .map(|(item, intangible)| {
                    let Tag::Compound(mut template) = item.compound(None) else {
                        unreachable!()
                    };
                    template.remove("count");
                    if *intangible {
                        let mut patch = item.components().clone();
                        patch.insert(INTANGIBLE, Tag::Compound(Compound::new()));
                        template.insert("components", Tag::Compound(patch));
                    }
                    Tag::Compound(template)
                })
                .collect();
            components.insert(Item::CHARGED_ARROW, Tag::List(entries));
        }
        fields.insert("components", Tag::Compound(components));
        Item::parse(&fields)
    }

    pub(crate) fn angles(count: usize) -> &'static [f32] {
        match count {
            1 => &[0.],
            2 => &[-5., 5.],
            3 => &[0., -10., 10.],
            _ => &[],
        }
    }

    pub(crate) fn wear(ammo: &[(Item, bool)]) -> u32 {
        ammo.iter()
            .map(|(item, _)| {
                if item.id == "minecraft:firework_rocket" {
                    3
                } else {
                    1
                }
            })
            .sum::<u32>()
            .max(1)
    }
}
