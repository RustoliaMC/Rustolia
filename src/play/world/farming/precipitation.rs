//! ServerLevel.tickPrecipitation. The region's random source selects
//! attempts. Level.getBlockRandomPos uses the worker's own random source.
use super::*;
use crate::random::{PositionalRandomFactory, RandomSource, RandomState};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

// Folia ThreadLocalRandomSource forwards to the JDK's ThreadLocalRandom.
// Worker IDs and startup seeds are local to this process, as on the JVM.
#[derive(Clone)]
pub(in crate::play::world) struct WorkerRandom {
    seed: Rc<Cell<u64>>,
    step: u64,
    gaussian: Option<f64>,
}

impl WorkerRandom {
    fn new(seed: u64, worker: u64) -> Self {
        Self {
            seed: Rc::new(Cell::new(seed)),
            step: 0x9e37_79b9_7f4a_7c15u64.wrapping_add(worker << 1),
            gaussian: None,
        }
    }

    fn next(&mut self) -> u32 {
        let seed = self.seed.get().wrapping_add(self.step);
        self.seed.set(seed);
        let z = (seed ^ (seed >> 33)).wrapping_mul(0xff51_afd7_ed55_8ccd);
        ((z ^ (z >> 33)).wrapping_mul(0xc4ce_b9fe_1a85_ec53) >> 32) as u32
    }
}

// Folia's forks refer back to the same worker stream and ignore reseeding.
impl PositionalRandomFactory for WorkerRandom {
    type Source = Self;

    fn at(&self, _: i32, _: i32, _: i32) -> Self {
        self.clone()
    }

    fn from_hash_of(&self, _: &str) -> Self {
        self.clone()
    }

    fn from_seed(&self, _: i64) -> Self {
        self.clone()
    }
}

impl RandomSource for WorkerRandom {
    type Fork = Self;
    type Factory = Self;
    type State = RandomState<[u64; 2]>;

    fn state(&self) -> Self::State {
        RandomState {
            seed: [self.seed.get(), self.step],
            gaussian: self.gaussian,
        }
    }

    fn from_state(state: Self::State) -> Option<Self> {
        let [seed, step] = state.seed;
        Some(Self {
            seed: Rc::new(Cell::new(seed)),
            step,
            gaussian: state.gaussian,
        })
    }

    fn fork(&mut self) -> Self {
        self.clone()
    }

    fn fork_positional(&mut self) -> Self {
        self.clone()
    }

    fn set_seed(&mut self, _: i64) {}

    // JDK 25 ThreadLocalRandom.nextInt(bound) delegates to Random, so
    // the default next_bounded and BitRandomSource float use these high bits.
    fn next_bits(&mut self, bits: u32) -> u32 {
        self.next() >> (32 - bits)
    }

    fn gaussian_cache(&mut self) -> &mut Option<f64> {
        &mut self.gaussian
    }
}

pub(in crate::play::world) fn with_level_random<T>(
    f: impl FnOnce(&mut WorkerRandom) -> io::Result<T>,
) -> io::Result<T> {
    static NEXT_WORKER: AtomicU64 = AtomicU64::new(1);
    thread_local!(static STREAM: Cell<Option<WorkerRandom>> = const { Cell::new(None) });
    STREAM.with(|stream| {
        let mut rng = if let Some(value) = stream.take() {
            value
        } else {
            let id = NEXT_WORKER.fetch_add(1, Ordering::Relaxed);
            WorkerRandom::new(getrandom::u64().map_err(io::Error::other)?, id)
        };
        stream.set(Some(rng.clone()));
        f(&mut rng)
    })
}

fn level_draw() -> io::Result<u32> {
    with_level_random(|random| Ok(random.next()))
}

fn unit(bits: u32) -> f32 {
    (bits >> 8) as f32 / (1u32 << 24) as f32
}

const EMPTY: &str = "minecraft:cauldron";
const WATER: &str = "minecraft:water_cauldron";
const SNOW: &str = "minecraft:powder_snow_cauldron";

fn receives(state: &BlockState) -> bool {
    [EMPTY, WATER, SNOW].iter().any(|name| state.name() == name)
}

fn receives_precipitation(patch: &Patch<'_>, state: &BlockState) -> bool {
    use crate::canvas_runtime::world::block::BlockTags;

    let tags = patch
        .sim
        .fluids
        .as_ref()
        .and_then(|table| table.block_tags(patch.registry.block_id(state)?));
    tags.map_or_else(
        || receives(state),
        |flags| {
            flags & (BlockTags::INTERACTS_WITH_PRECIPITATION | BlockTags::FLUID)
                == BlockTags::INTERACTS_WITH_PRECIPITATION
        },
    )
}

fn fill(state: &BlockState, rain: bool, roll: f32) -> Option<BlockState> {
    let (kind, chance) = if rain { (WATER, 0.05) } else { (SNOW, 0.1) };
    if roll >= chance {
        return None;
    }
    layer(state, kind)
}

pub(super) fn water_layer(state: &BlockState) -> Option<BlockState> {
    layer(state, WATER)
}

fn layer(state: &BlockState, kind: &str) -> Option<BlockState> {
    let next = if *state.name() == EMPTY {
        "1"
    } else if *state.name() == kind {
        match state.property("level").map(|n| n.as_utf16()) {
            None | Some(&[49]) => "2",
            Some(&[50]) => "3",
            _ => return None,
        }
    } else {
        return None;
    };
    Some(BlockState::new(kind).with_property("level", next))
}

// Scan the selected column when the stored heightmap is unavailable.
// Fluids and glass block precipitation even if they transmit light.
pub(in crate::play::world) fn surface(
    chunk: &ChunkData,
    registry: &RegistrySnapshot,
    x: i32,
    z: i32,
) -> i32 {
    if let Ok(Some(top)) = chunk.heightmap("MOTION_BLOCKING", x, z, 384) {
        return top - 1;
    }
    for layer in (-4..20).rev() {
        let Some(section) = chunk.section(layer) else {
            continue;
        };
        if section
            .block_palette()
            .is_none_or(|p| matches!(p, [s] if *s.name() == "minecraft:air"))
        {
            continue;
        }
        for y in (layer * 16..layer * 16 + 16).rev() {
            let Some(state) = chunk.block(x, y, z) else {
                continue;
            };
            if *state.name() != "minecraft:air"
                && registry
                    .chunk_metadata(state)
                    .is_none_or(|m| m.motion_blocking)
            {
                return y;
            }
        }
    }
    -65
}

pub(super) fn tick<'a>(
    patch: &mut Option<Patch<'a>>,
    sim: &'a mobs::Simulation,
    chunks: &Chunks,
    ground: &'a ground::Ground,
    key: ChunkPos,
    speed: i32,
    random: &mut FastRandom,
) -> io::Result<()> {
    if sim.environment.disable_ice_and_snow {
        return Ok(());
    }
    let (x0, z0) = (key.x << 4, key.z << 4);
    let raining = sim.is_raining();
    let mut heights = [None; 256];
    for _ in 0..speed {
        if random.next_bounded(48) != 0 {
            continue;
        }
        // Freezing can occur in clear weather. Even a dry chunk consumes
        // these draws before optimiseRandomTick selects any plant positions.
        let bits = level_draw()? >> 2;
        let (dx, dz) = ((bits & 15) as i32, ((bits >> 8) & 15) as i32);
        let (x, z) = (x0 + dx, z0 + dz);
        let staged = patch.get_or_insert_with(|| Patch::for_tick(sim, chunks, ground));
        let Some(chunk) = staged.terrain.get(&key) else {
            continue;
        };
        let cached = &mut heights[(dz * 16 + dx) as usize];
        let y = *cached.get_or_insert_with(|| surface(chunk, staged.registry, x, z));
        let top = [x, y + 1, z];
        let before = staged.batch.edits.len();
        frost::precipitation(staged, top, raining)?;
        if staged.batch.edits.len() != before {
            *cached = None;
        }
        if !raining {
            continue;
        }
        let chunk = &staged.terrain[&key];
        let Some(state) = chunk
            .block(x, y, z)
            .filter(|state| receives_precipitation(staged, state))
        else {
            continue;
        };
        let Some(rain) = sim.precipitation_at(&staged.terrain, top) else {
            continue;
        };
        // LayeredCauldronBlock draws before checking level and precipitation type.
        let roll = unit(level_draw()?);
        if let Some(new) = fill(state, rain, roll) {
            let state = state.clone();
            natural_fill(staged, [x, y, z], &state, new)?;
        }
    }
    Ok(())
}

/// Rain, snow and stalactite drips share CauldronLevelChangeEvent.
pub(super) fn natural_fill(
    staged: &mut Patch<'_>,
    pos: Pos,
    state: &BlockState,
    mut new: BlockState,
) -> io::Result<bool> {
    if staged.writing.contains(&cell(pos)) {
        return Ok(false);
    }
    if let Some(handler) = &staged.sim.cauldron_events {
        let Some(owner) = staged.sim.owner.upgrade() else {
            return Ok(false);
        };
        let event = events::CauldronEvent {
            source: events::CauldronSource::Natural,
            pos,
            old: state.clone(),
            new,
            chunk: staged.terrain[&cell(pos)].clone(),
            owner,
        };
        let Some(approved) = handler(event, crate::fluids::containers::Reason::NaturalFill)
            .and_then(|value| liquid::approved_cauldron(staged.registry, state, &value))
        else {
            return Ok(false);
        };
        new = approved;
    }
    staged.set(pos, new)
}

#[test]
fn level_random_uses_high_bits_and_shares_forks() {
    // The first four JDK words of precipitation_draws_match_jdk_worker.
    let mut random = WorkerRandom::new(0, 3);
    assert_eq!(random.next_bounded(10), 8);
    assert_eq!(random.next_bounded(1), 0);
    assert_eq!(random.fork().next_bounded(2), 0);
    assert_eq!(random.next_float().to_bits(), 0x3ef9_ec84);
}

#[test]
fn precipitation_draws_match_jdk_worker() {
    // JDK 25 ThreadLocalRandom, threadId 3, threadLocalRandomSeed reset to
    // zero after initialization. Interleave nextInt and nextFloat as in rain.
    let mut rng = WorkerRandom::new(0, 3);
    for (integer, float) in [
        (0x1f77_f484, 0x3eb8_2788),
        (0x509c_30b7, 0x3ef9_ec84),
        (0x7e0e_739a, 0x3efc_c6ac),
        (0xf81a_fe0f, 0x3db0_1b50),
        (0xa93d_895a, 0x3d85_a590),
    ] {
        assert_eq!(rng.next(), integer);
        assert_eq!(unit(rng.next()).to_bits(), float);
    }
}

#[test]
fn precipitation_chances_and_matching_cauldron_layers() {
    let empty = BlockState::new(EMPTY);
    for (rain, kind, chance) in [(true, WATER, 0.05f32), (false, SNOW, 0.1f32)] {
        assert_eq!(fill(&empty, rain, chance), None);
        let mut state = empty.clone();
        for level in ["1", "2", "3"] {
            state = fill(&state, rain, chance.next_down()).unwrap();
            assert_eq!(state, BlockState::new(kind).with_property("level", level));
            assert_eq!(fill(&state, !rain, 0.), None);
        }
        assert_eq!(fill(&state, rain, 0.), None);
    }
}

#[test]
#[ignore = "requires the pinned vanilla registry and fluids snapshots"]
fn cached_precipitation_dispatch_preserves_cauldron_and_liquid_behavior() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let fluids = crate::fluids::Fluids::load(crate::fluids::VANILLA_FLUIDS, &registry)?;
    crops::with_owner(
        PlaySettings {
            fluids: Some(Arc::new(fluids)),
            ..Default::default()
        },
        |patch| {
            for name in [EMPTY, WATER, SNOW] {
                assert!(
                    receives_precipitation(patch, &BlockState::new(name)),
                    "{name}"
                );
            }
            for name in [
                "minecraft:air",
                "minecraft:lava_cauldron",
                "minecraft:water",
                "minecraft:lava",
            ] {
                assert!(
                    !receives_precipitation(patch, &BlockState::new(name)),
                    "{name}"
                );
            }
            Ok(())
        },
    )
}
