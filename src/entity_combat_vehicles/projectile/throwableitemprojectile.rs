//! Carried item data and server-side snowball and potion impact behavior.

use super::{
    super::{BlockPos, Vec3},
    ItemSupplier,
};

pub trait ProjectileItem: Clone {
    fn copy_one(&self) -> Self;
    fn is_empty(&self) -> bool;
}

#[derive(Clone, Debug, PartialEq)]
pub struct ThrowableItemProjectile<I> {
    pub position: Vec3,
    pub owner: Option<u128>,
    item: I,
}

impl<I: ProjectileItem> ThrowableItemProjectile<I> {
    pub const ITEM_TAG: &str = "Item";

    pub fn new(position: Vec3, default_item: I) -> Self {
        Self {
            position,
            owner: None,
            item: default_item,
        }
    }

    pub fn thrown(position: Vec3, item: &I) -> Self {
        Self {
            position,
            owner: None,
            item: item.copy_one(),
        }
    }

    pub fn from_owner(owner: u128, x: f64, eye_y: f64, z: f64, item: &I) -> Self {
        let mut projectile = Self::thrown(Vec3::new(x, eye_y - f64::from(0.1_f32), z), item);
        projectile.owner = Some(owner);
        projectile
    }

    pub fn set_item(&mut self, item: &I) {
        self.item = item.copy_one();
    }

    pub fn load_item(&mut self, item: Option<I>, default_item: impl FnOnce() -> I) {
        self.set_item(&item.unwrap_or_else(default_item));
    }
}

impl<I> ItemSupplier for ThrowableItemProjectile<I> {
    type Item = I;
    fn item(&self) -> &I {
        &self.item
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnowballTarget {
    Blaze,
    ServerPlayer,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SnowballAction {
    ThrownDamage { amount: u8, owner: Option<u128> },
    Knockback { strength: f32, x: f64, z: f64 },
    SyncVelocity,
    BroadcastDeath,
    DiscardHit,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SnowballParticle<'a, I> {
    Snowball,
    Item(&'a I),
}

pub struct Snowball<I>(pub ThrowableItemProjectile<I>);

impl<I: ProjectileItem> Snowball<I> {
    pub const DEFAULT_ITEM: &str = "minecraft:snowball";

    pub fn death_particles(&self, mut emit: impl FnMut(SnowballParticle<'_, I>, Vec3)) {
        let item = self.item();
        for _ in 0..8 {
            let particle = if item.is_empty() {
                SnowballParticle::Snowball
            } else {
                SnowballParticle::Item(item)
            };
            emit(particle, self.0.position);
        }
    }

    pub fn hit(
        &self,
        server: bool,
        target: Option<(SnowballTarget, Vec3)>,
        knockback_players: bool,
        mut emit: impl FnMut(SnowballAction),
    ) {
        if let Some((kind, position)) = target {
            emit(SnowballAction::ThrownDamage {
                amount: if kind == SnowballTarget::Blaze { 3 } else { 0 },
                owner: self.0.owner,
            });
            if knockback_players && kind == SnowballTarget::ServerPlayer {
                let offset = self.0.position - position;
                emit(SnowballAction::Knockback {
                    strength: 0.4,
                    x: offset.x,
                    z: offset.z,
                });
                emit(SnowballAction::SyncVelocity);
            }
        }
        if server {
            emit(SnowballAction::BroadcastDeath);
            emit(SnowballAction::DiscardHit);
        }
    }
}

impl<I> ItemSupplier for Snowball<I> {
    type Item = I;
    fn item(&self) -> &I {
        self.0.item()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Face {
    Down,
    Up,
    North,
    South,
    West,
    East,
}

impl Face {
    fn offset(self, pos: BlockPos) -> BlockPos {
        match self {
            Self::Down => pos.offset(0, -1, 0),
            Self::Up => pos.offset(0, 1, 0),
            Self::North => pos.offset(0, 0, -1),
            Self::South => pos.offset(0, 0, 1),
            Self::West => pos.offset(-1, 0, 0),
            Self::East => pos.offset(1, 0, 0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PotionHit {
    Entity { position: Vec3, id: u128 },
    Block { position: BlockPos, face: Face },
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PotionContents {
    pub hurts_water_sensitive: bool,
    pub extinguishes_entities: bool,
    pub rehydrates_axolotls: bool,
    pub douses_fire: bool,
    pub has_effects: bool,
    /// Instant effects on the base potion holder determine splash visuals.
    pub base_has_instant_effects: bool,
    pub color: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LivingSplashTarget {
    pub id: u128,
    pub position: Vec3,
    pub alive: bool,
    pub water_sensitive: bool,
    pub on_fire: bool,
    pub axolotl: bool,
}

#[derive(Debug, Default, PartialEq)]
pub struct WaterSplash {
    pub damage: Vec<u128>,
    pub extinguish: Vec<u128>,
    pub rehydrate: Vec<u128>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DouseBlock {
    Fire,
    LitCandle,
    LitCampfire,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PotionAction {
    Douse {
        position: BlockPos,
        block: DouseBlock,
    },
    WaterDamage {
        id: u128,
        amount: f32,
        owner: Option<u128>,
    },
    Extinguish(u128),
    Rehydrate(u128),
    Particles {
        position: BlockPos,
        instant: bool,
        color: u32,
    },
    Sound {
        position: BlockPos,
        instant: bool,
    },
    DiscardHit,
}

pub trait PotionWorld {
    /// Returns living entities intersecting the projectile bounding box inflated by (4, 2, 4).
    fn living_splash_targets(&mut self, position: Vec3) -> Vec<LivingSplashTarget>;
    fn water_splash_event(&mut self, hit: Option<PotionHit>, splash: &mut WaterSplash) -> bool;
    fn douse_block(&self, position: BlockPos) -> Option<DouseBlock>;
    fn allow_douse(&mut self, position: BlockPos, block: DouseBlock) -> bool;
    fn apply(&mut self, action: PotionAction);
}

pub struct AbstractThrownPotion<I>(pub ThrowableItemProjectile<I>);

impl<I> ItemSupplier for AbstractThrownPotion<I> {
    type Item = I;
    fn item(&self) -> &I {
        self.0.item()
    }
}

impl<I> AbstractThrownPotion<I> {
    pub const GRAVITY: f64 = 0.05;
    pub const SPLASH_RANGE: f64 = 4.;

    pub fn horizontal_hurt_knockback(&self, target_position: Vec3) -> (f64, f64) {
        let delta = target_position - self.0.position;
        (delta.x, delta.z)
    }

    pub fn splash<W: PotionWorld>(
        &self,
        world: &mut W,
        hit: Option<PotionHit>,
        contents: PotionContents,
        silent: bool,
        on_hit_as_potion: impl FnOnce(&mut W, Option<PotionHit>, &I) -> bool,
    ) {
        let water_effects = self.affect_entities(world, hit, contents);
        let potion_effects = on_hit_as_potion(world, hit, self.item());
        if water_effects || potion_effects {
            let position = BlockPos::containing(self.0.position);
            let instant = contents.base_has_instant_effects;
            world.apply(PotionAction::Particles {
                position,
                instant,
                color: contents.color,
            });
            if !silent {
                world.apply(PotionAction::Sound { position, instant });
            }
        }
        world.apply(PotionAction::DiscardHit);
    }

    fn affect_entities(
        &self,
        world: &mut impl PotionWorld,
        hit: Option<PotionHit>,
        contents: PotionContents,
    ) -> bool {
        let mut splash = WaterSplash::default();
        if contents.hurts_water_sensitive
            || contents.extinguishes_entities
            || contents.rehydrates_axolotls
        {
            for entity in world.living_splash_targets(self.0.position) {
                if contents.rehydrates_axolotls && entity.axolotl {
                    splash.rehydrate.push(entity.id);
                }
                if (entity.position - self.0.position).length_squared() < 16. {
                    if contents.hurts_water_sensitive && entity.water_sensitive {
                        splash.damage.push(entity.id);
                    }
                    if contents.extinguishes_entities && entity.on_fire && entity.alive {
                        splash.extinguish.push(entity.id);
                    }
                }
            }
        }
        if !world.water_splash_event(hit, &mut splash) {
            return false;
        }
        if contents.douses_fire
            && let Some(PotionHit::Block { position, face }) = hit
        {
            let next = face.offset(position);
            let positions = [
                next,
                position,
                Face::North.offset(next),
                Face::East.offset(next),
                Face::South.offset(next),
                Face::West.offset(next),
            ];
            for position in positions {
                if let Some(block) = world.douse_block(position)
                    && world.allow_douse(position, block)
                {
                    world.apply(PotionAction::Douse { position, block });
                }
            }
        }
        for id in splash.damage {
            world.apply(PotionAction::WaterDamage {
                id,
                amount: 1.,
                owner: self.0.owner,
            });
        }
        for id in splash.extinguish {
            world.apply(PotionAction::Extinguish(id));
        }
        for id in splash.rehydrate {
            world.apply(PotionAction::Rehydrate(id));
        }
        true
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LingeringCloud<I> {
    pub position: Vec3,
    pub owner: Option<u128>,
    pub radius: f32,
    pub radius_on_use: f32,
    pub duration: u16,
    pub wait_time: u16,
    pub radius_per_tick: f32,
    pub item_components: I,
    pub has_effects: bool,
    pub removed: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LingeringSplashDecision {
    pub cancelled: bool,
    pub allows_empty_creation: bool,
}

pub trait LingeringPotionWorld<I>: PotionWorld {
    fn lingering_splash_event(
        &mut self,
        hit: Option<PotionHit>,
        cloud: &mut LingeringCloud<I>,
    ) -> LingeringSplashDecision;
    fn add_cloud(&mut self, cloud: LingeringCloud<I>);
    fn discard_cloud(&mut self, cloud: LingeringCloud<I>);
}

pub struct ThrownLingeringPotion<I>(pub AbstractThrownPotion<I>);

impl<I: Clone> ThrownLingeringPotion<I> {
    pub const DEFAULT_ITEM: &str = "minecraft:lingering_potion";

    pub fn splash(
        &self,
        world: &mut impl LingeringPotionWorld<I>,
        hit: Option<PotionHit>,
        contents: PotionContents,
        silent: bool,
        living_owner: Option<u128>,
    ) {
        self.0
            .splash(world, hit, contents, silent, |world, hit, item| {
                let position = match hit {
                    Some(PotionHit::Entity { position, .. }) => position,
                    _ => self.0.0.position,
                };
                let mut cloud = LingeringCloud {
                    position,
                    owner: living_owner,
                    radius: 3.,
                    radius_on_use: -0.5,
                    duration: 600,
                    wait_time: 10,
                    radius_per_tick: -3. / 600.,
                    item_components: item.clone(),
                    has_effects: contents.has_effects,
                    removed: false,
                };
                let decision = world.lingering_splash_event(hit, &mut cloud);
                if decision.cancelled
                    || cloud.removed
                    || !(decision.allows_empty_creation
                        || contents.has_effects
                        || cloud.has_effects)
                {
                    world.discard_cloud(cloud);
                } else {
                    world.add_cloud(cloud);
                }
                !decision.cancelled
            });
    }
}

impl<I> ItemSupplier for ThrownLingeringPotion<I> {
    type Item = I;
    fn item(&self) -> &I {
        self.0.item()
    }
}
