//! ServerLevel.optimiseRandomTick and the farm subset of Moonrise's
//! per-section ticking block list. Locations are packed in YZX order.
use super::{berries, crops, grass, leaves, saplings};
use crate::chunk::{BlockState, ChunkData, ChunkSection};
use crate::random::{
    PositionalRandomFactory, RandomSource, RandomState, XoroshiroRandomSource, position_seed,
};
use std::collections::BTreeMap;
use std::io;

#[derive(Default)]
pub(in crate::play::world) struct Index {
    revision: Option<u64>,
    sections: BTreeMap<i8, Vec<u16>>,
}

pub(super) fn eligible(state: &BlockState) -> bool {
    *state.name() == "minecraft:farmland"
        || *state.name() == "minecraft:lava"
        || *state.name() == "minecraft:nether_portal"
        || *state.name() == super::dripstone::POINTED
        || *state.name() == "minecraft:snow"
        || *state.name() == super::turtle::EGGS
        || *state.name() == super::DRIED_GHAST
        || *state.name() == "minecraft:ice"
        || grass::ticks(state)
        || crops::ticks(state)
        || berries::ticks(state)
        || super::eyeblossom::ticks(state)
        || leaves::ticks(state)
        || saplings::ticks(state)
        || super::copper::weathering(state).is_some()
}

/// SimpleBitStorage.countBlocks groups by the first occurrence of each
/// palette id, then visits that group's coordinates in ascending order.
fn initial(section: &ChunkSection, ticks: &[bool]) -> Vec<u16> {
    if ticks.len() == 1 {
        return (0..4096).collect();
    }
    let mut groups = Vec::<Vec<u16>>::new();
    let mut ids = vec![None; ticks.len()];
    for location in 0..4096 {
        let id = section
            .block_index(location)
            .expect("section with block palette");
        if ticks[id] {
            let group = ids[id].get_or_insert_with(|| {
                groups.push(Vec::new());
                groups.len() - 1
            });
            groups[*group].push(location as u16);
        }
    }
    groups.into_iter().flatten().collect()
}

/// Age and moisture changes leave a ticking location in its original slot.
/// Reconcile external edits and new adjacent growth on the next revision.
fn reconcile(section: &ChunkSection, ticks: &[bool], cells: &mut Vec<u16>) {
    let active = |i| ticks[section.block_index(i).expect("section with block palette")];
    let mut present = [false; 4096];
    let mut i = 0;
    while i < cells.len() {
        let location = usize::from(cells[i]);
        if active(location) {
            present[location] = true;
            i += 1;
        } else {
            cells.swap_remove(i);
        }
    }
    for (location, already) in present.into_iter().enumerate() {
        if !already && active(location) {
            cells.push(location as u16);
        }
    }
}

impl Index {
    fn refresh(&mut self, chunk: &ChunkData) {
        if self.revision == Some(chunk.block_revision()) {
            return;
        }
        let mut previous = std::mem::take(&mut self.sections);
        for section in chunk.sections() {
            let Some(palette) = section.block_palette() else {
                continue;
            };
            if !palette.iter().any(eligible) {
                continue;
            }
            let ticks: Vec<_> = palette.iter().map(eligible).collect();
            let cells = match previous.remove(&section.y()) {
                Some(mut cells) => {
                    reconcile(section, &ticks, &mut cells);
                    cells
                }
                None => initial(section, &ticks),
            };
            if !cells.is_empty() {
                self.sections.insert(section.y(), cells);
            }
        }
        self.revision = Some(chunk.block_revision());
    }

    /// The callback reads the live block and returns whether it still ticks.
    /// Growth draws use the selection stream before the next word is fetched.
    pub(in crate::play::world) fn tick<R: RandomSource>(
        &mut self,
        chunk: &ChunkData,
        speed: i32,
        random: &mut R,
        mut visit: impl FnMut([i32; 3], &mut R) -> io::Result<bool>,
    ) -> io::Result<()> {
        if speed <= 0 {
            return Ok(());
        }
        self.refresh(chunk);
        let base_x = chunk.pos().x << 4;
        let base_z = chunk.pos().z << 4;
        for (&y, cells) in &mut self.sections {
            let count = cells.len();
            if count == 0 {
                continue;
            }
            let mut zero = None;
            let mut left = speed;
            while left > 0 {
                let word = random.next_long() as u64;
                // Five high-to-low 12-bit samples, discarding four low bits.
                for shift in [52, 40, 28, 16, 4].into_iter().take(left as usize) {
                    let index = ((word >> shift) & 0xfff) as usize;
                    if index >= count {
                        continue;
                    }
                    // Java snapshots the count once. ShortList.remove swaps
                    // in the last slot and clears the old tail to location 0.
                    let index = if index < cells.len() {
                        index
                    } else {
                        let Some(i) =
                            *zero.get_or_insert_with(|| cells.iter().position(|&p| p == 0))
                        else {
                            continue;
                        };
                        i
                    };
                    let p = i32::from(cells[index]);
                    let pos = [
                        base_x | (p & 15),
                        (i32::from(y) << 4) | (p >> 8),
                        base_z | ((p >> 4) & 15),
                    ];
                    match visit(pos, random) {
                        Ok(true) => {}
                        Ok(false) => {
                            cells.swap_remove(index);
                            zero = None;
                        }
                        Err(error) => {
                            // An aborted batch may discard earlier removals.
                            self.revision = None;
                            return Err(error);
                        }
                    }
                }
                left -= 5;
            }
        }
        Ok(())
    }
}

/// RegionizedWorldData.simpleUnsafeLocalRandom normally uses Canvas's
/// FasterRandomSource. Its JDK Xoroshiro128PlusPlus has the same seed and
/// word stream as the Minecraft source, but uses the high int and JDK bounds.
#[derive(Clone)]
pub(in crate::play::world) struct FastRandom(XoroshiroRandomSource);

impl FastRandom {
    pub(in crate::play::world) fn new(seed: i64) -> Self {
        Self(XoroshiroRandomSource::new(seed))
    }
}

impl RandomSource for FastRandom {
    type Fork = Self;
    type Factory = FastFactory;
    type State = RandomState<[u64; 2]>;

    fn state(&self) -> Self::State {
        self.0.state()
    }

    fn from_state(state: Self::State) -> Option<Self> {
        XoroshiroRandomSource::from_state(state).map(Self)
    }

    fn fork(&mut self) -> Self {
        Self::new(self.next_long())
    }

    fn fork_positional(&mut self) -> FastFactory {
        FastFactory(self.next_long())
    }

    fn set_seed(&mut self, seed: i64) {
        self.0.set_seed(seed);
    }

    fn next_bits(&mut self, bits: u32) -> u32 {
        self.0.next_bits(bits)
    }

    fn next_long(&mut self) -> i64 {
        self.0.next_long()
    }

    fn next_bounded(&mut self, bound: i32) -> i32 {
        assert!(bound > 0);
        let mask = bound - 1;
        if bound & mask == 0 {
            return self.next_int() & mask;
        }
        loop {
            let u = self.next_bits(31) as i32;
            let candidate = u % bound;
            if (u - candidate).wrapping_add(mask) >= 0 {
                return candidate;
            }
        }
    }

    fn next_double(&mut self) -> f64 {
        (self.next_long() as u64 >> 11) as f64 / (1u64 << 53) as f64
    }

    fn gaussian_cache(&mut self) -> &mut Option<f64> {
        self.0.gaussian_cache()
    }
}

pub(in crate::play::world) struct FastFactory(i64);

impl PositionalRandomFactory for FastFactory {
    type Source = FastRandom;

    fn at(&self, x: i32, y: i32, z: i32) -> FastRandom {
        FastRandom::new(self.0 ^ position_seed(x, y, z))
    }

    fn from_hash_of(&self, name: &str) -> FastRandom {
        let hash = name
            .encode_utf16()
            .fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(i32::from(c)));
        FastRandom::new(self.0 ^ i64::from(hash))
    }

    fn from_seed(&self, seed: i64) -> FastRandom {
        FastRandom::new(seed)
    }
}

#[test]
fn jdk_farm_selection_interleaves_growth_draws_across_three_words() {
    use crate::region::ChunkPos;

    // JDK 25 RandomGeneratorFactory.of("Xoroshiro128PlusPlus").create(0).
    let mut random = FastRandom::new(0);
    assert_eq!(random.next_long() as u64, 0x2a2c_a488_f66f_517e);
    assert_eq!(random.next_long() as u64, 0xccbc_22d7_2e97_c372);
    assert_eq!(random.next_bounded(8), 0);
    assert_eq!(random.next_bounded(1_500_000_001), 251_523_796);
    assert_eq!(random.next_float().to_bits(), 0x3dcc_3608);
    assert_eq!(random.next_double().to_bits(), 0x3fe8_36b8_6fbf_a5d1);

    // Move farmland ahead of wheat in first-occurrence order. The Java
    // optimiseRandomTick loop draws nextInt(3) only on the nine hits.
    let mut chunk = ChunkData::new_flat(
        ChunkPos::new(-2, 3),
        -1,
        1,
        &[
            (1, BlockState::new("minecraft:wheat")),
            (2, BlockState::new("minecraft:air")),
            (3, BlockState::new("minecraft:farmland")),
            (4, BlockState::new("minecraft:wheat")),
            (1, BlockState::new("minecraft:air")),
            (2, BlockState::new("minecraft:nether_wart")),
        ],
        "minecraft:plains",
    )
    .unwrap();
    chunk
        .set_block(-32, -16, 48, BlockState::new("minecraft:farmland"))
        .unwrap();
    let mut random = FastRandom::new(0);
    let mut hits = Vec::new();
    Index::default()
        .tick(&chunk, 12, &mut random, |pos, random| {
            hits.push((pos, random.next_bounded(3)));
            Ok(true)
        })
        .unwrap();
    assert_eq!(
        hits,
        [
            ([-31, -11, 58], 2),
            ([-17, -5, 56], 0),
            ([-17, -8, 54], 1),
            ([-25, -9, 49], 1),
            ([-29, -9, 60], 2),
            ([-17, -7, 61], 1),
            ([-28, -5, 58], 0),
            ([-30, -4, 60], 0),
            ([-18, -8, 62], 2),
        ]
    );
    assert_eq!(random.next_long() as u64, 0x1363_7663_ceeb_432d);
}
