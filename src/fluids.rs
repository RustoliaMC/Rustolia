//! Canvas liquid simulation over an immutable registry and a loaded block view.
//! The visitor applies changes in order and schedules the returned requests
//! on the owning chunk. A missing block never causes a chunk load.

pub mod containers;
mod engine;
mod read;
mod ticks;

pub use engine::{FluidBody, FluidContact};
pub use ticks::{FluidTick, FluidTicks};

use crate::protocol::invalid;
use std::io;
use std::sync::Arc;

pub const VANILLA_FLUIDS: &str = "target/registry/fluids.bin";
type Pos = [i32; 3];

/// Tick identity uses the precise registry fluid, including flowing variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum FluidKind {
    Water,
    FlowingWater,
    Lava,
    FlowingLava,
}

impl FluidKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Water => "minecraft:water",
            Self::FlowingWater => "minecraft:flowing_water",
            Self::Lava => "minecraft:lava",
            Self::FlowingLava => "minecraft:flowing_lava",
        }
    }
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name.strip_prefix("minecraft:").unwrap_or(name) {
            "water" => Self::Water,
            "flowing_water" => Self::FlowingWater,
            "lava" => Self::Lava,
            "flowing_lava" => Self::FlowingLava,
            _ => return None,
        })
    }
    pub fn water(self) -> bool {
        matches!(self, Self::Water | Self::FlowingWater)
    }
    pub fn source(self) -> bool {
        matches!(self, Self::Water | Self::Lava)
    }
    pub fn flowing(self) -> Self {
        if self.water() {
            Self::FlowingWater
        } else {
            Self::FlowingLava
        }
    }
    pub fn still(self) -> Self {
        if self.water() {
            Self::Water
        } else {
            Self::Lava
        }
    }
    pub fn delay(self, settings: &FluidSettings) -> i32 {
        if self.water() {
            5
        } else if settings.fast_lava {
            10
        } else {
            30
        }
    }
    fn drop_off(self, settings: &FluidSettings) -> u8 {
        if self.water() || settings.fast_lava {
            1
        } else {
            2
        }
    }
    fn slope(self, settings: &FluidSettings) -> u8 {
        4 / self.drop_off(settings)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FluidSettings {
    pub fast_lava: bool,
    pub water_source_conversion: bool,
    pub lava_source_conversion: bool,
    pub water_over_lava_delay: i32,
}
impl Default for FluidSettings {
    fn default() -> Self {
        Self {
            fast_lava: false,
            water_source_conversion: true,
            lava_source_conversion: false,
            water_over_lava_delay: 5,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FluidState {
    pub kind: FluidKind,
    pub amount: u8,
    pub falling: bool,
}
impl FluidState {
    pub fn own_height(self) -> f32 {
        f32::from(self.amount) / 9.
    }
    pub fn legacy_level(self) -> u8 {
        if self.kind.source() {
            0
        } else {
            8 - self.amount.min(8) + u8::from(self.falling) * 8
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FluidChange {
    pub pos: Pos,
    pub old: u32,
    pub new: u32,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct FluidUpdate {
    /// Successive changes to a cell may include immediate lava hardening.
    pub changes: Vec<FluidChange>,
    /// Deduplicated by exact fluid and position, retaining the first delay.
    pub ticks: Vec<FluidTick>,
    pub fizz: Vec<Pos>,
    /// Ordinary blocks removed by water. The owner can resolve loot from
    /// the original state. Block entities are protected by the simulation.
    pub washed: Vec<FluidChange>,
}
impl FluidUpdate {
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
            && self.ticks.is_empty()
            && self.fizz.is_empty()
            && self.washed.is_empty()
    }
}

#[derive(Clone, Copy)]
struct State {
    fluid: Option<FluidState>,
    flags: u16,
    wet: Option<u32>,
    faces: [u16; 6],
    liquid: bool,
}
impl State {
    fn solid(self) -> bool {
        self.flags & 2 != 0
    }
    fn container(self) -> bool {
        self.flags & 16 != 0
    }
    fn holds(self, kind: FluidKind) -> bool {
        self.flags & (32 << kind as u8) != 0
    }
    fn same(self, kind: FluidKind) -> bool {
        self.fluid.is_some_and(|f| f.kind.water() == kind.water())
    }
    fn source(self, kind: FluidKind) -> bool {
        self.fluid.is_some_and(|f| f.kind == kind.still())
    }
}

#[derive(Clone)]
pub struct Fluids {
    block_tags: Arc<crate::canvas_runtime::world::block::BlockTagCache>,
    states: Arc<[State]>,
    face_count: usize,
    pass: Arc<[u8]>,
    // Standalone evaluations use only the caller's view. A live level
    // distinguishes missing chunks from void air beyond the build limits.
    dimension: Option<crate::level::BuiltinDimension>,
    void_air: u32,
    water: [u32; 16],
    lava: [u32; 16],
    air: u32,
    obsidian: u32,
    cobblestone: u32,
    stone: u32,
    basalt: u32,
    soul_soil: u32,
    blue_ice: u32,
}

impl Fluids {
    /// DimensionTypes enables FAST_LAVA only in the Nether. Bind the
    /// setting once per world, sharing the immutable registry tables.
    pub(crate) fn for_dimension(
        mut self: Arc<Self>,
        dimension: crate::level::BuiltinDimension,
    ) -> Arc<Self> {
        if self.dimension != Some(dimension) {
            Arc::make_mut(&mut self).dimension = Some(dimension);
        }
        self
    }

    pub(crate) fn fast_lava(&self) -> bool {
        self.dimension == Some(crate::level::BuiltinDimension::Nether)
    }

    fn in_height(&self, y: i32) -> bool {
        self.dimension
            .is_none_or(|dimension| dimension.build_range().contains(&y))
    }

    pub(crate) fn solid(&self, id: u32) -> Option<bool> {
        Some(self.states.get(id as usize)?.solid())
    }
    pub fn state(&self, id: u32) -> Option<FluidState> {
        self.states.get(id as usize)?.fluid
    }
    /// The canonical liquid block. Waterlogged solids also expose a fluid
    /// state, but retain their block state during source ticks.
    pub fn block(&self, state: FluidState) -> io::Result<u32> {
        if !(1..=8).contains(&state.amount) || (state.kind.source() && state.amount != 8) {
            return Err(invalid("invalid fluid level"));
        }
        let ids = if state.kind.water() {
            &self.water
        } else {
            &self.lava
        };
        Ok(ids[usize::from(state.legacy_level())])
    }
    pub fn source_block(&self, kind: FluidKind) -> u32 {
        if kind.water() {
            self.water[0]
        } else {
            self.lava[0]
        }
    }
    /// Protocol face order. Returned geometry is computed from Java's
    /// clamped collision faces, independent of light occlusion.
    pub fn can_pass_wall(&self, from: u32, to: u32, face: u8) -> Option<bool> {
        let a = *self.states.get(from as usize)?.faces.get(face as usize)?;
        let b = self.states.get(to as usize)?.faces[(face ^ 1) as usize];
        Some(self.passes(a, b))
    }
    fn passes(&self, a: u16, b: u16) -> bool {
        self.pass[usize::from(a) * self.face_count + usize::from(b)] != 0
    }
}

#[test]
#[ignore = "requires vanilla registry and fluids snapshots"]
fn builtin_lava_spread_uses_world_delay_drop_and_search_radius() -> io::Result<()> {
    use crate::level::BuiltinDimension::{End, Nether, Overworld};
    use crate::random::LegacyRandomSource;
    use crate::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT)?;
    let source = Arc::new(Fluids::load(VANILLA_FLUIDS, &registry)?);
    let air = registry.default_block_state("minecraft:air").unwrap();
    let stone = registry.default_block_state("minecraft:stone").unwrap();
    let lava = source.source_block(FluidKind::Lava);
    for (dimension, delay, level, count) in
        [(Nether, 10, 1, 1), (Overworld, 30, 2, 2), (End, 30, 2, 2)]
    {
        let flows = source.clone().for_dimension(dimension);
        assert!(Arc::ptr_eq(&flows.states, &source.states));
        assert!(Arc::ptr_eq(&flows.pass, &source.pass));
        let settings = FluidSettings {
            fast_lava: flows.fast_lava(),
            ..Default::default()
        };
        // The hole four cells east is visible only to the longer search.
        // With the shorter search both directions are tied.
        let update = flows.tick(
            &registry,
            &settings,
            FluidTick::new([0, 64, 0], FluidKind::Lava, 0),
            &mut LegacyRandomSource::new(7),
            |x, y, z| {
                Some(match [x, y, z] {
                    [0, 64, 0] => lava,
                    [_, 64, 0] | [4, 63, 0] => air,
                    _ => stone,
                })
            },
        )?;
        assert_eq!(update.changes.len(), count);
        assert!(update.changes.iter().any(|edit| edit.pos == [1, 64, 0]));
        assert!(
            update
                .changes
                .iter()
                .all(|edit| flows.state(edit.new).unwrap().legacy_level() == level)
        );
        assert!(
            update
                .ticks
                .iter()
                .any(|tick| tick.kind == FluidKind::FlowingLava)
        );
        assert!(update.ticks.iter().all(|tick| tick.delay == delay));
    }
    Ok(())
}

#[test]
#[ignore = "requires vanilla registry and fluids snapshots"]
fn fluid_build_limits_distinguish_void_air_from_unloaded_cells() -> io::Result<()> {
    use crate::level::BuiltinDimension::{End, Nether, Overworld};
    use crate::random::LegacyRandomSource;
    use crate::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT)?;
    let tables = Arc::new(Fluids::load(VANILLA_FLUIDS, &registry)?);
    for (dim, min, max) in [(Nether, 0, 256), (End, 0, 256), (Overworld, -64, 320)] {
        let flows = tables.clone().for_dimension(dim);
        assert_eq!(dim.build_range(), min..max);
        for kind in [FluidKind::Water, FluidKind::Lava] {
            let current = flows.source_block(kind);
            let settings = FluidSettings {
                fast_lava: flows.fast_lava(),
                ..Default::default()
            };
            let tick = |y, near_sources: bool| {
                flows.tick(
                    &registry,
                    &settings,
                    FluidTick::new([0, y, 0], kind, 0),
                    &mut LegacyRandomSource::new(7),
                    |x, h, z| {
                        assert!((min..max).contains(&h));
                        Some(
                            if h == y
                                && ((x == 0 && z == 0)
                                    || (near_sources
                                        && matches!([x, z], [-1, 0] | [0, -1] | [0, 1])))
                            {
                                current
                            } else {
                                flows.air
                            },
                        )
                    },
                )
            };
            // FlowingFluid chooses the downward branch at the bottom.
            // Level.setBlock refuses it but three sources still allow side flow.
            assert!(tick(min, false)?.is_empty());
            let side = tick(min, true)?;
            assert_eq!(side.changes.len(), 1);
            assert_eq!(side.changes[0].pos, [1, min, 0]);
            assert!(side.ticks.iter().all(|t| t.pos[1] == min));
            let roof = tick(max - 1, false)?;
            assert_eq!(roof.changes.len(), 1);
            assert_eq!(roof.changes[0].pos, [0, max - 2, 0]);
            for y in [min - 1, max, i32::MAX] {
                assert!(tick(y, false)?.is_empty());
            }
        }
    }
    Ok(())
}
