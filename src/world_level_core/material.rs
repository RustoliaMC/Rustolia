//! Fluid identity and state, map palette, fog, and piston reactions.

use super::{Aabb, BlockPos, Direction, Vec3};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MapColor {
    id: u8,
    pub rgb: u32,
}

impl MapColor {
    const fn new(id: u8, rgb: u32) -> Self {
        Self { id, rgb }
    }

    pub const NONE: Self = Self::new(0, 0x000000);
    pub const GRASS: Self = Self::new(1, 0x7fb238);
    pub const SAND: Self = Self::new(2, 0xf7e9a3);
    pub const WOOL: Self = Self::new(3, 0xc7c7c7);
    pub const FIRE: Self = Self::new(4, 0xff0000);
    pub const ICE: Self = Self::new(5, 0xa0a0ff);
    pub const METAL: Self = Self::new(6, 0xa7a7a7);
    pub const PLANT: Self = Self::new(7, 0x007c00);
    pub const SNOW: Self = Self::new(8, 0xffffff);
    pub const CLAY: Self = Self::new(9, 0xa4a8b8);
    pub const DIRT: Self = Self::new(10, 0x976d4d);
    pub const STONE: Self = Self::new(11, 0x707070);
    pub const WATER: Self = Self::new(12, 0x4040ff);
    pub const WOOD: Self = Self::new(13, 0x8f7748);
    pub const QUARTZ: Self = Self::new(14, 0xfffcf5);
    pub const COLOR_ORANGE: Self = Self::new(15, 0xd87f33);
    pub const COLOR_MAGENTA: Self = Self::new(16, 0xb24cd8);
    pub const COLOR_LIGHT_BLUE: Self = Self::new(17, 0x6699d8);
    pub const COLOR_YELLOW: Self = Self::new(18, 0xe5e533);
    pub const COLOR_LIGHT_GREEN: Self = Self::new(19, 0x7fcc19);
    pub const COLOR_PINK: Self = Self::new(20, 0xf27fa5);
    pub const COLOR_GRAY: Self = Self::new(21, 0x4c4c4c);
    pub const COLOR_LIGHT_GRAY: Self = Self::new(22, 0x999999);
    pub const COLOR_CYAN: Self = Self::new(23, 0x4c7f99);
    pub const COLOR_PURPLE: Self = Self::new(24, 0x7f3fb2);
    pub const COLOR_BLUE: Self = Self::new(25, 0x334cb2);
    pub const COLOR_BROWN: Self = Self::new(26, 0x664c33);
    pub const COLOR_GREEN: Self = Self::new(27, 0x667f33);
    pub const COLOR_RED: Self = Self::new(28, 0x993333);
    pub const COLOR_BLACK: Self = Self::new(29, 0x191919);
    pub const GOLD: Self = Self::new(30, 0xfaee4d);
    pub const DIAMOND: Self = Self::new(31, 0x5cdbd5);
    pub const LAPIS: Self = Self::new(32, 0x4a80ff);
    pub const EMERALD: Self = Self::new(33, 0x00d93a);
    pub const PODZOL: Self = Self::new(34, 0x815631);
    pub const NETHER: Self = Self::new(35, 0x700200);
    pub const TERRACOTTA_WHITE: Self = Self::new(36, 0xd1b1a1);
    pub const TERRACOTTA_ORANGE: Self = Self::new(37, 0x9f5224);
    pub const TERRACOTTA_MAGENTA: Self = Self::new(38, 0x95576c);
    pub const TERRACOTTA_LIGHT_BLUE: Self = Self::new(39, 0x706c8a);
    pub const TERRACOTTA_YELLOW: Self = Self::new(40, 0xba8524);
    pub const TERRACOTTA_LIGHT_GREEN: Self = Self::new(41, 0x677535);
    pub const TERRACOTTA_PINK: Self = Self::new(42, 0xa04d4e);
    pub const TERRACOTTA_GRAY: Self = Self::new(43, 0x392923);
    pub const TERRACOTTA_LIGHT_GRAY: Self = Self::new(44, 0x876b62);
    pub const TERRACOTTA_CYAN: Self = Self::new(45, 0x575c5c);
    pub const TERRACOTTA_PURPLE: Self = Self::new(46, 0x7a4958);
    pub const TERRACOTTA_BLUE: Self = Self::new(47, 0x4c3e5c);
    pub const TERRACOTTA_BROWN: Self = Self::new(48, 0x4c3223);
    pub const TERRACOTTA_GREEN: Self = Self::new(49, 0x4c522a);
    pub const TERRACOTTA_RED: Self = Self::new(50, 0x8e3c2e);
    pub const TERRACOTTA_BLACK: Self = Self::new(51, 0x251610);
    pub const CRIMSON_NYLIUM: Self = Self::new(52, 0xbd3031);
    pub const CRIMSON_STEM: Self = Self::new(53, 0x943f61);
    pub const CRIMSON_HYPHAE: Self = Self::new(54, 0x5c191d);
    pub const WARPED_NYLIUM: Self = Self::new(55, 0x167e86);
    pub const WARPED_STEM: Self = Self::new(56, 0x3a8e8c);
    pub const WARPED_HYPHAE: Self = Self::new(57, 0x562c3e);
    pub const WARPED_WART_BLOCK: Self = Self::new(58, 0x14b485);
    pub const DEEPSLATE: Self = Self::new(59, 0x646464);
    pub const RAW_IRON: Self = Self::new(60, 0xd8af93);
    pub const GLOW_LICHEN: Self = Self::new(61, 0x7fa796);
    pub const ALL: [Self; 62] = [
        Self::NONE,
        Self::GRASS,
        Self::SAND,
        Self::WOOL,
        Self::FIRE,
        Self::ICE,
        Self::METAL,
        Self::PLANT,
        Self::SNOW,
        Self::CLAY,
        Self::DIRT,
        Self::STONE,
        Self::WATER,
        Self::WOOD,
        Self::QUARTZ,
        Self::COLOR_ORANGE,
        Self::COLOR_MAGENTA,
        Self::COLOR_LIGHT_BLUE,
        Self::COLOR_YELLOW,
        Self::COLOR_LIGHT_GREEN,
        Self::COLOR_PINK,
        Self::COLOR_GRAY,
        Self::COLOR_LIGHT_GRAY,
        Self::COLOR_CYAN,
        Self::COLOR_PURPLE,
        Self::COLOR_BLUE,
        Self::COLOR_BROWN,
        Self::COLOR_GREEN,
        Self::COLOR_RED,
        Self::COLOR_BLACK,
        Self::GOLD,
        Self::DIAMOND,
        Self::LAPIS,
        Self::EMERALD,
        Self::PODZOL,
        Self::NETHER,
        Self::TERRACOTTA_WHITE,
        Self::TERRACOTTA_ORANGE,
        Self::TERRACOTTA_MAGENTA,
        Self::TERRACOTTA_LIGHT_BLUE,
        Self::TERRACOTTA_YELLOW,
        Self::TERRACOTTA_LIGHT_GREEN,
        Self::TERRACOTTA_PINK,
        Self::TERRACOTTA_GRAY,
        Self::TERRACOTTA_LIGHT_GRAY,
        Self::TERRACOTTA_CYAN,
        Self::TERRACOTTA_PURPLE,
        Self::TERRACOTTA_BLUE,
        Self::TERRACOTTA_BROWN,
        Self::TERRACOTTA_GREEN,
        Self::TERRACOTTA_RED,
        Self::TERRACOTTA_BLACK,
        Self::CRIMSON_NYLIUM,
        Self::CRIMSON_STEM,
        Self::CRIMSON_HYPHAE,
        Self::WARPED_NYLIUM,
        Self::WARPED_STEM,
        Self::WARPED_HYPHAE,
        Self::WARPED_WART_BLOCK,
        Self::DEEPSLATE,
        Self::RAW_IRON,
        Self::GLOW_LICHEN,
    ];

    pub const fn id(self) -> u8 {
        self.id
    }

    pub fn by_id(id: u8) -> Option<Self> {
        match id {
            0..=61 => Self::ALL.get(usize::from(id)).copied(),
            62..=63 => Some(Self::NONE),
            _ => None,
        }
    }

    pub const fn packed(self, brightness: Brightness) -> u8 {
        (self.id << 2) | brightness as u8
    }

    pub fn argb(self, brightness: Brightness) -> u32 {
        if self.id == 0 {
            return 0;
        }
        let component = |shift: u32| {
            (((self.rgb >> shift) & 255_u32) * brightness.modifier() / 255_u32) << shift
        };
        0xff00_0000 | component(16) | component(8) | component(0)
    }

    pub fn from_packed(packed: i32) -> u32 {
        let packed = packed as u8;
        Self::by_id(packed >> 2)
            .unwrap_or(Self::NONE)
            .argb(Brightness::ALL[usize::from(packed & 3)])
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Brightness {
    Low,
    Normal,
    High,
    Lowest,
}

impl Brightness {
    pub const ALL: [Self; 4] = [Self::Low, Self::Normal, Self::High, Self::Lowest];
    pub fn by_id(id: u8) -> Option<Self> {
        Self::ALL.get(usize::from(id)).copied()
    }
    pub const fn modifier(self) -> u32 {
        [180, 220, 255, 135][self as usize]
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FogType {
    Lava,
    Water,
    PowderSnow,
    Atmospheric,
    None,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PushReaction {
    PushPull,
    Push,
    Popped,
    Immoveable,
    IgnoreEntity,
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
#[repr(u8)]
pub enum Fluid {
    #[default]
    Empty,
    FlowingWater,
    Water,
    FlowingLava,
    Lava,
}

pub struct FluidIds;

impl FluidIds {
    pub const EMPTY: &str = "minecraft:empty";
    pub const FLOWING_WATER: &str = "minecraft:flowing_water";
    pub const WATER: &str = "minecraft:water";
    pub const FLOWING_LAVA: &str = "minecraft:flowing_lava";
    pub const LAVA: &str = "minecraft:lava";
}

pub struct Fluids;

impl Fluids {
    pub const EMPTY: Fluid = Fluid::Empty;
    pub const FLOWING_WATER: Fluid = Fluid::FlowingWater;
    pub const WATER: Fluid = Fluid::Water;
    pub const FLOWING_LAVA: Fluid = Fluid::FlowingLava;
    pub const LAVA: Fluid = Fluid::Lava;
    pub const ALL: [Fluid; 5] = [
        Self::EMPTY,
        Self::FLOWING_WATER,
        Self::WATER,
        Self::FLOWING_LAVA,
        Self::LAVA,
    ];
}

pub struct EmptyFluid;

impl EmptyFluid {
    pub const STATE: FluidState = FluidState::EMPTY;
    pub const FLOW: Vec3 = [0.0; 3];
}

impl Fluid {
    pub const fn key(self) -> &'static str {
        [
            FluidIds::EMPTY,
            FluidIds::FLOWING_WATER,
            FluidIds::WATER,
            FluidIds::FLOWING_LAVA,
            FluidIds::LAVA,
        ][self as usize]
    }

    pub fn by_key(key: &str) -> Option<Self> {
        Fluids::ALL.into_iter().find(|fluid| fluid.key() == key)
    }

    pub const fn is_water(self) -> bool {
        matches!(self, Self::Water | Self::FlowingWater)
    }
    pub const fn is_lava(self) -> bool {
        matches!(self, Self::Lava | Self::FlowingLava)
    }

    pub fn is_same(self, other: Self) -> bool {
        self == other
            || (self.is_water() && other.is_water())
            || (self.is_lava() && other.is_lava())
    }

    pub const fn bucket(self) -> &'static str {
        if self.is_water() {
            "minecraft:water_bucket"
        } else if self.is_lava() {
            "minecraft:lava_bucket"
        } else {
            "minecraft:air"
        }
    }

    pub const fn tick_delay(self, fast_lava: bool) -> u32 {
        match self {
            Self::Empty => 0,
            Self::Water | Self::FlowingWater => 5,
            _ if fast_lava => 10,
            _ => 30,
        }
    }

    pub const fn default_state(self) -> FluidState {
        let amount = match self {
            Self::Empty => 0,
            Self::Water | Self::Lava => 8,
            _ => 1,
        };
        FluidState {
            fluid: self,
            falling: !matches!(self, Self::Empty),
            amount,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct FluidState {
    fluid: Fluid,
    falling: bool,
    amount: u8,
}

impl FluidState {
    pub const EMPTY: Self = Fluid::Empty.default_state();

    pub const fn new(fluid: Fluid, falling: bool, amount: u8) -> Option<Self> {
        match fluid {
            Fluid::Empty if !falling && amount == 0 => Some(Self::EMPTY),
            Fluid::Water | Fluid::Lava if amount == 8 => Some(Self {
                fluid,
                falling,
                amount,
            }),
            Fluid::FlowingWater | Fluid::FlowingLava if amount >= 1 && amount <= 8 => Some(Self {
                fluid,
                falling,
                amount,
            }),
            _ => None,
        }
    }

    pub const fn fluid(self) -> Fluid {
        self.fluid
    }
    pub const fn amount(self) -> u8 {
        self.amount
    }
    pub const fn falling(self) -> bool {
        self.falling
    }
    pub const fn is_source(self) -> bool {
        matches!(self.fluid, Fluid::Water | Fluid::Lava)
    }
    pub const fn is_empty(self) -> bool {
        matches!(self.fluid, Fluid::Empty)
    }
    pub const fn is_full(self) -> bool {
        self.amount == 8
    }
    pub const fn own_height(self) -> f32 {
        self.amount as f32 / 9.0
    }
    pub const fn is_randomly_ticking(self) -> bool {
        self.fluid.is_lava()
    }

    pub fn height(self, above: Self) -> f32 {
        if !self.is_empty() && self.fluid.is_same(above.fluid) {
            1.0
        } else {
            self.own_height()
        }
    }

    pub fn camera_height(self, above: Self, sturdy_above: bool) -> f32 {
        if self.is_source() && sturdy_above {
            1.0
        } else {
            self.height(above)
        }
    }

    pub fn shape(self, above: Self) -> Option<Aabb> {
        (!self.is_empty()).then(|| Aabb::new([0.0; 3], [1.0, f64::from(self.height(above)), 1.0]))
    }

    pub const fn legacy_block(self) -> (&'static str, u8) {
        if self.is_empty() {
            return ("minecraft:air", 0);
        }
        let block = if self.fluid.is_water() {
            "minecraft:water"
        } else {
            "minecraft:lava"
        };
        let level = if self.is_source() {
            0
        } else {
            8 - self.amount + if self.falling { 8 } else { 0 }
        };
        (block, level)
    }

    pub const fn explosion_resistance(self) -> f32 {
        if self.is_empty() { 0.0 } else { 100.0 }
    }

    pub fn can_be_replaced_with(self, above: Self, other: Fluid, direction: Direction) -> bool {
        if self.is_empty() {
            true
        } else if self.fluid.is_water() {
            direction == Direction::Down && !other.is_water()
        } else {
            self.height(above) >= 0.444_444_45 && other.is_water()
        }
    }

    pub fn registry_id(self) -> u8 {
        let standing = u8::from(!self.falling);
        match self.fluid {
            Fluid::Empty => 0,
            Fluid::FlowingWater => 1 + standing * 8 + self.amount - 1,
            Fluid::Water => 17 + standing,
            Fluid::FlowingLava => 19 + standing * 8 + self.amount - 1,
            Fluid::Lava => 35 + standing,
        }
    }

    pub fn by_registry_id(id: u8) -> Option<Self> {
        match id {
            0 => Some(Self::EMPTY),
            1..=16 => Self::new(Fluid::FlowingWater, id <= 8, (id - 1) % 8 + 1),
            17..=18 => Self::new(Fluid::Water, id == 17, 8),
            19..=34 => Self::new(Fluid::FlowingLava, id <= 26, (id - 19) % 8 + 1),
            35..=36 => Self::new(Fluid::Lava, id == 35, 8),
            _ => None,
        }
    }
}

/// Queries used by the fluid state without coupling it to a chunk store.
pub trait FluidView {
    fn fluid_at(&self, pos: BlockPos) -> FluidState;
    fn blocks_fluid_flow(&self, pos: BlockPos) -> bool;
    fn is_ice(&self, pos: BlockPos) -> bool;
    fn is_face_sturdy(&self, pos: BlockPos, direction: Direction) -> bool;
    fn is_solid_render(&self, pos: BlockPos) -> bool;
}

pub trait FluidEvents {
    type Error;
    fn tick_fluid(&mut self, pos: BlockPos, fluid: FluidState) -> Result<(), Self::Error>;
    fn animate_fluid(&mut self, pos: BlockPos, fluid: FluidState);
    fn random_tick_fluid(&mut self, pos: BlockPos, fluid: FluidState) -> Result<(), Self::Error>;
    fn entity_inside_fluid(&mut self, pos: BlockPos, fluid: FluidState, entity: u64);
}

/// Flowing fluid shapes are cached by state. The owner controls the lifetime
/// of the cache, which makes independent simulations deterministic.
pub struct FluidShapeCache([std::sync::OnceLock<Aabb>; 37]);

impl Default for FluidShapeCache {
    fn default() -> Self {
        Self(std::array::from_fn(|_| std::sync::OnceLock::new()))
    }
}

impl FluidShapeCache {
    pub fn shape(&self, state: FluidState, above: FluidState) -> Option<Aabb> {
        if state.is_empty() {
            return None;
        }
        let slot = self.0.get(usize::from(state.registry_id()))?;
        Some(*slot.get_or_init(|| Aabb::new([0.0; 3], [1.0, f64::from(state.height(above)), 1.0])))
    }
}

impl Fluid {
    pub const fn drip_particle(self) -> Option<&'static str> {
        if self.is_water() {
            Some("minecraft:dripping_water")
        } else if self.is_lava() {
            Some("minecraft:dripping_lava")
        } else {
            None
        }
    }

    pub const fn pickup_sound(self) -> Option<&'static str> {
        if self.is_water() {
            Some("minecraft:item.bucket.fill")
        } else if self.is_lava() {
            Some("minecraft:item.bucket.fill_lava")
        } else {
            None
        }
    }
}

impl FluidState {
    pub fn is_source_of(self, fluid: Fluid) -> bool {
        self.is_source() && self.fluid == fluid
    }

    pub fn bounds_at(self, pos: BlockPos, above: Self) -> Option<Aabb> {
        if self.is_empty() {
            return None;
        }
        let min = pos.map(f64::from);
        let max = [
            min[0] + 1.0,
            f64::from(pos[1] as f32 + self.height(above)),
            min[2] + 1.0,
        ];
        Some(Aabb::new(min, max))
    }

    pub fn should_render_backward_up_face(self, level: &impl FluidView, above: BlockPos) -> bool {
        (-1..=1).any(|x| {
            (-1..=1).any(|z| {
                let pos = [above[0].wrapping_add(x), above[1], above[2].wrapping_add(z)];
                !self.fluid.is_same(level.fluid_at(pos).fluid) && !level.is_solid_render(pos)
            })
        })
    }

    pub fn flow(self, level: &impl FluidView, pos: BlockPos) -> Vec3 {
        if self.is_empty() {
            return EmptyFluid::FLOW;
        }
        let directions = [
            Direction::North,
            Direction::East,
            Direction::South,
            Direction::West,
        ];
        let affects = |state: Self| state.is_empty() || self.fluid.is_same(state.fluid);
        let mut flow = [0.0; 3];
        for direction in directions {
            let neighbor = direction.offset(pos);
            let adjacent = level.fluid_at(neighbor);
            if !affects(adjacent) {
                continue;
            }
            let height = adjacent.own_height();
            let distance = if height > 0.0 {
                self.own_height() - height
            } else if !level.blocks_fluid_flow(neighbor) {
                let below = level.fluid_at(Direction::Down.offset(neighbor));
                if affects(below) && below.own_height() > 0.0 {
                    self.own_height() - (below.own_height() - 0.888_888_9)
                } else {
                    0.0
                }
            } else {
                0.0
            };
            for (axis, step) in direction.step().into_iter().enumerate() {
                flow[axis] += f64::from(step as f32 * distance);
            }
        }

        if self.falling
            && directions.into_iter().any(|direction| {
                let neighbor = direction.offset(pos);
                [neighbor, Direction::Up.offset(neighbor)]
                    .into_iter()
                    .any(|at| {
                        !self.fluid.is_same(level.fluid_at(at).fluid)
                            && !level.is_ice(at)
                            && level.is_face_sturdy(at, direction)
                    })
            })
        {
            flow = normalized(flow);
            flow[1] -= 6.0;
        }
        normalized(flow)
    }

    pub fn tick<W: FluidEvents>(self, level: &mut W, pos: BlockPos) -> Result<(), W::Error> {
        if !self.is_empty() {
            level.tick_fluid(pos, self)?;
        }
        Ok(())
    }

    pub fn animate_tick(self, level: &mut impl FluidEvents, pos: BlockPos) {
        if !self.is_empty() {
            level.animate_fluid(pos, self);
        }
    }

    pub fn random_tick<W: FluidEvents>(self, level: &mut W, pos: BlockPos) -> Result<(), W::Error> {
        if self.is_randomly_ticking() {
            level.random_tick_fluid(pos, self)?;
        }
        Ok(())
    }

    pub fn entity_inside(self, level: &mut impl FluidEvents, pos: BlockPos, entity: u64) {
        if !self.is_empty() {
            level.entity_inside_fluid(pos, self, entity);
        }
    }
}

fn normalized(vector: Vec3) -> Vec3 {
    let length = vector
        .into_iter()
        .map(|component| component * component)
        .sum::<f64>()
        .sqrt();
    if length < f64::from(1.0e-5_f32) {
        [0.0; 3]
    } else {
        vector.map(|component| component / length)
    }
}
