//! Particle requests and the legacy fluent builder.

use std::any::Any;
use std::sync::Arc;

use super::Location;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataType {
    None,
    Color,
    DustOptions,
    DustTransition,
    Spell,
    ItemStack,
    BlockData,
    Float,
    Integer,
    Vibration,
    Trail,
    Geyser,
    GeyserBase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Particle {
    pub key: &'static str,
    pub data_type: DataType,
}

macro_rules! particles {
    ($($name:ident => ($key:literal, $kind:ident)),* $(,)?) => {
        impl Particle {
            $(pub const $name: Self = Self { key: $key, data_type: DataType::$kind };)*
            pub const ALL: &[Self] = &[$(Self::$name),*];
        }
    };
}

particles! {
    POOF => ("poof", None),
    EXPLOSION => ("explosion", None),
    EXPLOSION_EMITTER => ("explosion_emitter", None),
    FIREWORK => ("firework", None),
    BUBBLE => ("bubble", None),
    SPLASH => ("splash", None),
    FISHING => ("fishing", None),
    UNDERWATER => ("underwater", None),
    CRIT => ("crit", None),
    ENCHANTED_HIT => ("enchanted_hit", None),
    SMOKE => ("smoke", None),
    LARGE_SMOKE => ("large_smoke", None),
    EFFECT => ("effect", Spell),
    INSTANT_EFFECT => ("instant_effect", Spell),
    ENTITY_EFFECT => ("entity_effect", Color),
    WITCH => ("witch", None),
    DRIPPING_WATER => ("dripping_water", None),
    DRIPPING_LAVA => ("dripping_lava", None),
    ANGRY_VILLAGER => ("angry_villager", None),
    HAPPY_VILLAGER => ("happy_villager", None),
    MYCELIUM => ("mycelium", None),
    NOTE => ("note", None),
    PORTAL => ("portal", None),
    ENCHANT => ("enchant", None),
    FLAME => ("flame", None),
    LAVA => ("lava", None),
    CLOUD => ("cloud", None),
    DUST => ("dust", DustOptions),
    ITEM_SNOWBALL => ("item_snowball", None),
    ITEM_SLIME => ("item_slime", None),
    HEART => ("heart", None),
    ITEM => ("item", ItemStack),
    BLOCK => ("block", BlockData),
    RAIN => ("rain", None),
    ELDER_GUARDIAN => ("elder_guardian", None),
    DRAGON_BREATH => ("dragon_breath", Float),
    END_ROD => ("end_rod", None),
    DAMAGE_INDICATOR => ("damage_indicator", None),
    SWEEP_ATTACK => ("sweep_attack", None),
    FALLING_DUST => ("falling_dust", BlockData),
    TOTEM_OF_UNDYING => ("totem_of_undying", None),
    SPIT => ("spit", None),
    SQUID_INK => ("squid_ink", None),
    BUBBLE_POP => ("bubble_pop", None),
    CURRENT_DOWN => ("current_down", None),
    BUBBLE_COLUMN_UP => ("bubble_column_up", None),
    NAUTILUS => ("nautilus", None),
    DOLPHIN => ("dolphin", None),
    SNEEZE => ("sneeze", None),
    CAMPFIRE_COSY_SMOKE => ("campfire_cosy_smoke", None),
    CAMPFIRE_SIGNAL_SMOKE => ("campfire_signal_smoke", None),
    COMPOSTER => ("composter", None),
    FLASH => ("flash", Color),
    FALLING_LAVA => ("falling_lava", None),
    LANDING_LAVA => ("landing_lava", None),
    FALLING_WATER => ("falling_water", None),
    DRIPPING_HONEY => ("dripping_honey", None),
    FALLING_HONEY => ("falling_honey", None),
    LANDING_HONEY => ("landing_honey", None),
    FALLING_NECTAR => ("falling_nectar", None),
    SOUL_FIRE_FLAME => ("soul_fire_flame", None),
    ASH => ("ash", None),
    CRIMSON_SPORE => ("crimson_spore", None),
    WARPED_SPORE => ("warped_spore", None),
    SOUL => ("soul", None),
    DRIPPING_OBSIDIAN_TEAR => ("dripping_obsidian_tear", None),
    FALLING_OBSIDIAN_TEAR => ("falling_obsidian_tear", None),
    LANDING_OBSIDIAN_TEAR => ("landing_obsidian_tear", None),
    REVERSE_PORTAL => ("reverse_portal", None),
    WHITE_ASH => ("white_ash", None),
    DUST_COLOR_TRANSITION => ("dust_color_transition", DustTransition),
    VIBRATION => ("vibration", Vibration),
    FALLING_SPORE_BLOSSOM => ("falling_spore_blossom", None),
    SPORE_BLOSSOM_AIR => ("spore_blossom_air", None),
    SMALL_FLAME => ("small_flame", None),
    SNOWFLAKE => ("snowflake", None),
    DRIPPING_DRIPSTONE_LAVA => ("dripping_dripstone_lava", None),
    FALLING_DRIPSTONE_LAVA => ("falling_dripstone_lava", None),
    DRIPPING_DRIPSTONE_WATER => ("dripping_dripstone_water", None),
    FALLING_DRIPSTONE_WATER => ("falling_dripstone_water", None),
    GLOW_SQUID_INK => ("glow_squid_ink", None),
    GLOW => ("glow", None),
    WAX_ON => ("wax_on", None),
    WAX_OFF => ("wax_off", None),
    ELECTRIC_SPARK => ("electric_spark", None),
    SCRAPE => ("scrape", None),
    SONIC_BOOM => ("sonic_boom", None),
    SCULK_SOUL => ("sculk_soul", None),
    SCULK_CHARGE => ("sculk_charge", Float),
    SCULK_CHARGE_POP => ("sculk_charge_pop", None),
    SHRIEK => ("shriek", Integer),
    CHERRY_LEAVES => ("cherry_leaves", None),
    PALE_OAK_LEAVES => ("pale_oak_leaves", None),
    RED_POPLAR_LEAVES => ("red_poplar_leaves", None),
    ORANGE_POPLAR_LEAVES => ("orange_poplar_leaves", None),
    YELLOW_POPLAR_LEAVES => ("yellow_poplar_leaves", None),
    TINTED_LEAVES => ("tinted_leaves", Color),
    EGG_CRACK => ("egg_crack", None),
    DUST_PLUME => ("dust_plume", None),
    WHITE_SMOKE => ("white_smoke", None),
    GUST => ("gust", None),
    SMALL_GUST => ("small_gust", None),
    GUST_EMITTER_LARGE => ("gust_emitter_large", None),
    GUST_EMITTER_SMALL => ("gust_emitter_small", None),
    TRIAL_SPAWNER_DETECTION => ("trial_spawner_detection", None),
    TRIAL_SPAWNER_DETECTION_OMINOUS => ("trial_spawner_detection_ominous", None),
    VAULT_CONNECTION => ("vault_connection", None),
    INFESTED => ("infested", None),
    ITEM_COBWEB => ("item_cobweb", None),
    DUST_PILLAR => ("dust_pillar", BlockData),
    BLOCK_CRUMBLE => ("block_crumble", BlockData),
    FIREFLY => ("firefly", None),
    TRAIL => ("trail", Trail),
    OMINOUS_SPAWNING => ("ominous_spawning", None),
    RAID_OMEN => ("raid_omen", None),
    TRIAL_OMEN => ("trial_omen", None),
    BLOCK_MARKER => ("block_marker", BlockData),
    COPPER_FIRE_FLAME => ("copper_fire_flame", None),
    PAUSE_MOB_GROWTH => ("pause_mob_growth", None),
    RESET_MOB_GROWTH => ("reset_mob_growth", None),
    NOXIOUS_GAS => ("noxious_gas", None),
    NOXIOUS_GAS_CLOUD => ("noxious_gas_cloud", None),
    SULFUR_CUBE_GOO => ("sulfur_cube_goo", None),
    SULFUR_BUBBLES => ("sulfur_bubbles", None),
    GEYSER => ("geyser", Geyser),
    GEYSER_BASE => ("geyser_base", GeyserBase),
    GEYSER_PLUME => ("geyser_plume", Geyser),
    GEYSER_POOF => ("geyser_poof", GeyserBase),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RandomizationType {
    #[default]
    Default,
    Alternative,
    AlternativeWithSpeed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color(pub u32);

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::argb(255, r, g, b)
    }
    pub const fn argb(a: u8, r: u8, g: u8, b: u8) -> Self {
        Self(u32::from_be_bytes([a, r, g, b]))
    }
    pub const fn packed(value: u32) -> Self {
        if value >> 24 == 0 {
            Self(value | 0xff00_0000)
        } else {
            Self(value)
        }
    }
}

/// Item, block and other game objects are supplied by the backend as shared values.
#[derive(Clone, Debug)]
pub enum ParticleData {
    Color(Color),
    Dust { color: Color, size: f32 },
    DustTransition { from: Color, to: Color, size: f32 },
    Spell { color: Color, power: f32 },
    Float(f32),
    Integer(i32),
    Item(Arc<dyn Any + Send + Sync>),
    Block(Arc<dyn Any + Send + Sync>),
    Vibration(Arc<dyn Any + Send + Sync>),
    Trail(Arc<dyn Any + Send + Sync>),
    Geyser(Arc<dyn Any + Send + Sync>),
    GeyserBase(Arc<dyn Any + Send + Sync>),
}

impl ParticleData {
    pub fn data_type(&self) -> DataType {
        match self {
            Self::Color(_) => DataType::Color,
            Self::Dust { .. } => DataType::DustOptions,
            Self::DustTransition { .. } => DataType::DustTransition,
            Self::Spell { .. } => DataType::Spell,
            Self::Float(_) => DataType::Float,
            Self::Integer(_) => DataType::Integer,
            Self::Item(_) => DataType::ItemStack,
            Self::Block(_) => DataType::BlockData,
            Self::Vibration(_) => DataType::Vibration,
            Self::Trail(_) => DataType::Trail,
            Self::Geyser(_) => DataType::Geyser,
            Self::GeyserBase(_) => DataType::GeyserBase,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParticleError {
    MissingLocation,
    InvalidLocation,
    Count,
    Offset,
    Speed,
    Radius,
    MissingData,
    DataType,
    DustSize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReceiverRange {
    Box([i32; 3]),
    Sphere(i32),
    Cylinder { horizontal: i32, vertical: i32 },
}

#[derive(Clone, Debug)]
pub struct ParticleBuilder<W, P> {
    particle: Particle,
    receivers: Option<Vec<P>>,
    source: Option<P>,
    location: Option<Location<W>>,
    count: i32,
    offset: [f64; 3],
    speed: [f64; 3],
    data: Option<ParticleData>,
    force: bool,
    randomization: RandomizationType,
}

#[derive(Clone, Copy, Debug)]
pub struct ParticleRequest<'a, W, P> {
    pub particle: Particle,
    pub receivers: Option<&'a [P]>,
    pub source: Option<&'a P>,
    pub location: &'a Location<W>,
    pub count: i32,
    pub offset: [f64; 3],
    pub speed: [f64; 3],
    pub data: Option<&'a ParticleData>,
    pub force: bool,
    pub randomization: RandomizationType,
}

pub trait ParticleWorld<W, P> {
    fn players(&self, world: &W) -> Vec<(P, [f64; 3])>;
    fn nearby_players(&self, location: &Location<W>, radii: [i32; 3]) -> Vec<(P, [f64; 3])> {
        self.players(&location.world)
            .into_iter()
            .filter(|(_, position)| {
                position.iter().zip(location.position).zip(radii).all(
                    |((&coordinate, origin), radius)| {
                        (coordinate - origin).abs() <= f64::from(radius)
                    },
                )
            })
            .collect()
    }
    fn spawn_particle(&mut self, request: ParticleRequest<'_, W, P>);
}

impl<W, P> ParticleBuilder<W, P> {
    pub fn new(particle: Particle) -> Self {
        Self {
            particle,
            receivers: None,
            source: None,
            location: None,
            count: 1,
            offset: [0.; 3],
            speed: [1.; 3],
            data: None,
            force: true,
            randomization: RandomizationType::Default,
        }
    }

    pub fn particle(&self) -> Particle {
        self.particle
    }
    pub fn receivers(&self) -> Option<&[P]> {
        self.receivers.as_deref()
    }
    pub fn receivers_mut(&mut self) -> Option<&mut Vec<P>> {
        self.receivers.as_mut()
    }
    pub fn source(&self) -> Option<&P> {
        self.source.as_ref()
    }
    pub fn location(&self) -> Option<&Location<W>> {
        self.location.as_ref()
    }
    pub fn location_mut(&mut self) -> Option<&mut Location<W>> {
        self.location.as_mut()
    }
    pub fn count(&self) -> i32 {
        self.count
    }
    pub fn offset(&self) -> [f64; 3] {
        self.offset
    }
    pub fn speed(&self) -> [f64; 3] {
        self.speed
    }
    pub fn extra(&self) -> f64 {
        self.speed[0]
    }
    pub fn data(&self) -> Option<&ParticleData> {
        self.data.as_ref()
    }
    pub fn force(&self) -> bool {
        self.force
    }
    pub fn randomization_type(&self) -> RandomizationType {
        self.randomization
    }

    pub fn set_particle(&mut self, particle: Particle) -> &mut Self {
        self.particle = particle;
        self
    }
    pub fn all_players(&mut self) -> &mut Self {
        self.set_receivers(None)
    }
    pub fn set_receivers(&mut self, players: Option<Vec<P>>) -> &mut Self {
        self.receivers = players;
        self
    }
    pub fn set_source(&mut self, player: Option<P>) -> &mut Self {
        self.source = player;
        self
    }
    pub fn set_location(&mut self, location: Location<W>) -> &mut Self {
        self.location = Some(location);
        self
    }
    pub fn set_count(&mut self, count: i32) -> Result<&mut Self, ParticleError> {
        if count < 0 {
            return Err(ParticleError::Count);
        }
        self.count = count;
        Ok(self)
    }
    pub fn set_offset(&mut self, offset: [f64; 3]) -> Result<&mut Self, ParticleError> {
        if !wire_vector(offset) {
            return Err(ParticleError::Offset);
        }
        self.offset = offset;
        Ok(self)
    }
    pub fn set_speed(&mut self, speed: [f64; 3]) -> Result<&mut Self, ParticleError> {
        if !wire_vector(speed) {
            return Err(ParticleError::Speed);
        }
        self.speed = speed;
        Ok(self)
    }
    pub fn set_extra(&mut self, extra: f64) -> Result<&mut Self, ParticleError> {
        self.set_speed([extra; 3])
    }
    pub fn set_data(&mut self, data: Option<ParticleData>) -> &mut Self {
        self.data = data;
        self
    }
    pub fn set_force(&mut self, force: bool) -> &mut Self {
        self.force = force;
        self
    }
    pub fn set_randomization_type(&mut self, randomization: RandomizationType) -> &mut Self {
        self.randomization = randomization;
        self
    }

    pub fn color(&mut self, color: Option<Color>) -> Result<&mut Self, ParticleError> {
        if self.particle.data_type == DataType::Color {
            return Ok(self.set_data(color.map(ParticleData::Color)));
        }
        self.color_with_value(color, 1.)
    }

    pub fn color_with_value(
        &mut self,
        color: Option<Color>,
        value: f32,
    ) -> Result<&mut Self, ParticleError> {
        if let Some(color) = color {
            self.data = Some(match self.particle.data_type {
                DataType::DustOptions => ParticleData::Dust {
                    color,
                    size: dust_size(value)?,
                },
                DataType::Spell => ParticleData::Spell {
                    color,
                    power: value,
                },
                _ => return Err(ParticleError::DataType),
            });
        } else if matches!(
            self.data,
            Some(
                ParticleData::Dust { .. }
                    | ParticleData::DustTransition { .. }
                    | ParticleData::Spell { .. }
            )
        ) {
            self.data = None;
        }
        Ok(self)
    }

    pub fn color_transition(
        &mut self,
        from: Color,
        to: Color,
        size: f32,
    ) -> Result<&mut Self, ParticleError> {
        if self.particle != Particle::DUST_COLOR_TRANSITION {
            return Err(ParticleError::DataType);
        }
        self.data = Some(ParticleData::DustTransition {
            from,
            to,
            size: dust_size(size)?,
        });
        Ok(self)
    }

    pub fn has_receivers(&self, world: &impl ParticleWorld<W, P>) -> bool {
        self.receivers.as_ref().map_or_else(
            || {
                self.location
                    .as_ref()
                    .is_some_and(|loc| !world.players(&loc.world).is_empty())
            },
            |players| !players.is_empty(),
        )
    }

    pub fn select_receivers(
        &mut self,
        world: &impl ParticleWorld<W, P>,
        range: ReceiverRange,
    ) -> Result<&mut Self, ParticleError> {
        let location = self
            .location
            .as_ref()
            .ok_or(ParticleError::MissingLocation)?;
        let radii = match range {
            ReceiverRange::Box(radii) => radii,
            ReceiverRange::Sphere(radius) => [radius; 3],
            ReceiverRange::Cylinder {
                horizontal,
                vertical,
            } => [horizontal, vertical, horizontal],
        };
        if radii.iter().any(|radius| *radius < 0) {
            return Err(ParticleError::Radius);
        }
        let players = world
            .nearby_players(location, radii)
            .into_iter()
            .filter_map(|(player, pos)| {
                let [x, y, z] =
                    std::array::from_fn(|axis| (pos[axis] - location.position[axis]).abs());
                let inside = match range {
                    ReceiverRange::Box(_) => true,
                    ReceiverRange::Sphere(radius) => {
                        x * x + y * y + z * z <= f64::from(radius).powi(2)
                    }
                    ReceiverRange::Cylinder {
                        horizontal,
                        vertical,
                    } => y <= f64::from(vertical) && x * x + z * z <= f64::from(horizontal).powi(2),
                };
                inside.then_some(player)
            })
            .collect();
        Ok(self.set_receivers(Some(players)))
    }

    pub fn request(&self) -> Result<ParticleRequest<'_, W, P>, ParticleError> {
        let location = self
            .location
            .as_ref()
            .ok_or(ParticleError::MissingLocation)?;
        if !location.position.iter().all(|value| value.is_finite()) {
            return Err(ParticleError::InvalidLocation);
        }
        if self.data.is_none() && self.particle.data_type != DataType::None {
            return Err(ParticleError::MissingData);
        }
        if let Some(data) = &self.data {
            let actual = data.data_type();
            let expected = self.particle.data_type;
            if actual != expected
                && !(actual == DataType::DustTransition && expected == DataType::DustOptions)
            {
                return Err(ParticleError::DataType);
            }
            match data {
                ParticleData::Dust { size, .. } | ParticleData::DustTransition { size, .. } => {
                    dust_size(*size)?;
                }
                _ => {}
            }
        }
        Ok(ParticleRequest {
            particle: self.particle,
            receivers: self.receivers(),
            source: self.source(),
            location,
            count: self.count,
            offset: self.offset,
            speed: self.speed,
            data: self.data(),
            force: self.force,
            randomization: self.randomization,
        })
    }

    pub fn spawn(&self, world: &mut impl ParticleWorld<W, P>) -> Result<&Self, ParticleError> {
        world.spawn_particle(self.request()?);
        Ok(self)
    }
}

fn dust_size(size: f32) -> Result<f32, ParticleError> {
    (0.01..=4.)
        .contains(&size)
        .then_some(size)
        .ok_or(ParticleError::DustSize)
}

fn wire_vector(vector: [f64; 3]) -> bool {
    vector.into_iter().all(|value| (value as f32).is_finite())
}
