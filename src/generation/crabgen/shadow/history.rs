//! Compare the same pre-feature columns under two target histories and a
//! common history. These windows are diagnostics, never a live selection rule.

use super::*;
use crate::{
    climate::BiomePreset,
    generation::{Decoration, Generator},
    terrain::DecoratedVolume,
};
use std::io::{BufWriter, Write};

mod recovery;

type Pos = [i32; 3];

struct Trial {
    host: Generator,
    inputs: HashMap<ChunkPos, Inputs>,
}

impl Trial {
    fn new() -> io::Result<Self> {
        Self::with_inputs(ChunkPos::new(0, -16), [6, 8])
    }

    fn with_inputs(nw: ChunkPos, size: [i32; 2]) -> io::Result<Self> {
        Self::seeded(nw, size, 0)
    }

    fn seeded(nw: ChunkPos, [width, depth]: [i32; 2], seed: i64) -> io::Result<Self> {
        let controls = Controls::load();
        let registry = Arc::new(controls.registry);
        let host = Generator::load(Arc::clone(&registry), BiomePreset::Overworld, seed)?
            .fresh_preview(false)?;
        let provider = Provider::open(&controls.data, &registry, seed, 1, false)?;
        let mut worker = provider.worker();
        let mut inputs = HashMap::new();
        for z in nw.z..nw.z + depth {
            for x in nw.x..nw.x + width {
                let pos = ChunkPos::new(x, z);
                inputs.insert(pos, worker.carve(pos)?);
            }
        }
        Ok(Self { host, inputs })
    }

    fn sample(&self, volumes: &[CarvedVolume], north: i32, [x, y, z]: Pos) -> u32 {
        let chunk = ((x >> 4) + 5 * ((z >> 4) - north)) as usize;
        let index = (((x & 15) + 16 * (z & 15)) * 384 + y + 64) as usize;
        volumes[chunk].cells.states[index]
    }

    fn observations(&self, north: i32, depth: usize, expected_floor: i32) -> io::Result<[u32; 8]> {
        let mut volumes = Vec::new();
        let mut floors = Vec::new();
        for z in north..north + depth as i32 {
            for x in 0..5 {
                let input = &self.inputs[&ChunkPos::new(x, z)];
                volumes.push((*input.volume).clone());
                floors.push(Arc::clone(&input.floor));
            }
        }
        let Decoration::Features(features) = &self.host.decoration else {
            return Err(io::Error::other("missing structure-free decoration"));
        };
        let observations = |grid: &[CarvedVolume]| {
            let mut sites = std::array::from_fn(|i| [34, 88 + i as i32, -176]);
            sites[7] = [34, 92, -177];
            sites.map(|p| self.sample(grid, north, p))
        };
        let start = observations(&volumes);
        assert_eq!(
            start[0],
            self.host
                .registry
                .default_block_state("minecraft:grass_block")
                .unwrap()
        );
        assert!(start[1..].iter().all(|&id| {
            id == self
                .host
                .registry
                .default_block_state("minecraft:air")
                .unwrap()
        }));
        let report = features.shared_decoration_control(
            ChunkPos::new(0, north),
            5,
            &mut volumes,
            &floors,
            (&self.host.registry, self.host.sampler.inner()),
            None,
        )?;
        let result = observations(&volumes);
        let states = result.map(|id| self.host.registry.block_state(id).unwrap());
        let first = report
            .attempts
            .iter()
            .find(|a| a.source == ChunkPos::new(2, -11))
            .unwrap();
        assert_eq!((first.draws, first.xz), (3, [34, -176]));
        // Earlier features can raise the live OCEAN_FLOOR independently
        // of the identical grass level checked before decoration.
        assert_eq!(first.floor, expected_floor);
        eprintln!("First attempt {first:?}");
        eprintln!("Z {north} depth {depth} at (34,88..94,-176), north leaf {states:?}");
        Ok(result)
    }
}

#[test]
#[ignore = "requires local Java 26.3 registry, data and terrain captures"]
fn compare_adjacent_tree_histories() -> io::Result<()> {
    let trial = Trial::new()?;
    let north = trial.observations(-14, 5, 89)?;
    let south = trial.observations(-13, 5, 94)?;
    let joint = trial.observations(-14, 6, 89)?;
    // A second run on pristine inputs must produce the same history.
    assert_eq!(trial.observations(-14, 6, 89)?, joint);
    let log = trial
        .host
        .registry
        .default_block_state("minecraft:birch_log")
        .unwrap();
    let score = |states: &[u32; 8]| states[1..6].iter().filter(|&&id| id == log).count();
    assert_eq!([score(&north), score(&south), score(&joint)], [5, 0, 5]);
    assert_eq!(north, joint);
    let leaf = trial.host.registry.block_state(joint[7]).unwrap();
    assert_eq!(leaf.name, "minecraft:birch_leaves");
    assert!(leaf.pairs().any(|p| p == ("distance", "1")));
    Ok(())
}

impl Trial {
    fn isolated(
        &self,
        sources: &[ChunkPos],
        expected_draws: &[i32],
        sites: [u32; 3],
    ) -> io::Result<()> {
        let mut volumes = Vec::new();
        let mut floors = Vec::new();
        for z in -16..=-13 {
            for x in 2..=4 {
                let input = &self.inputs[&ChunkPos::new(x, z)];
                volumes.push((*input.volume).clone());
                floors.push(Arc::clone(&input.floor));
            }
        }
        let Decoration::Features(features) = &self.host.decoration else {
            return Err(io::Error::other("missing structure-free decoration"));
        };
        let trace = features.shared_decoration_control(
            ChunkPos::new(2, -16),
            3,
            &mut volumes,
            &floors,
            (&self.host.registry, self.host.sampler.inner()),
            Some((sources, &[(9, 28)])),
        )?;
        let sample = |[x, y, z]: Pos| {
            let chunk = ((x >> 4) - 2 + 3 * ((z >> 4) + 16)) as usize;
            let index = (((x & 15) + 16 * (z & 15)) * 384 + y + 64) as usize;
            volumes[chunk].cells.states[index]
        };
        let actual = [[57, 78, -223], [62, 79, -215], [55, 78, -225]].map(sample);
        let counts = trace
            .draws
            .iter()
            .map(|&(_, count)| count)
            .collect::<Vec<_>>();
        let mut south = trace
            .attempts
            .iter()
            .filter(|a| a.source == ChunkPos::new(3, -14));
        let first = south.next().unwrap();
        let second = south.next().unwrap();
        eprintln!("{sources:?} states {actual:?} draws {counts:?} {first:?} {second:?}");
        assert_eq!((first.draws, first.xz, first.floor), (3, [57, -223], 78));
        if sites[0] == 33703 {
            assert_eq!((first.state, first.surface, first.y), (33703, 79, None));
            assert_eq!(
                (second.draws, second.xz, second.y),
                (5, [62, -215], Some(79))
            );
            for y in 79..=84 {
                assert_eq!(sample([62, y, -215]), 140);
            }
            for y in 78..=82 {
                assert_eq!(sample([55, y, -225]), 140);
            }
        } else {
            assert_eq!((first.state, first.surface, first.y), (0, 78, Some(78)));
            for y in 78..=81 {
                assert_eq!(sample([57, y, -223]), 140);
            }
        }
        assert_eq!(actual, sites);
        assert_eq!(counts, expected_draws);
        Ok(())
    }
}

#[test]
#[ignore = "requires local Java 26.3 registry and data"]
fn seed_zero_cross_border_litter_observes_source_order() -> io::Result<()> {
    let trial = Trial::new()?;
    let north = ChunkPos::new(3, -15);
    let south = ChunkPos::new(3, -14);
    let alone = trial.isolated(&[south], &[3944], [140, 0, 33698]);
    let forward = trial.isolated(&[north, south], &[4732, 3952], [33703, 140, 140]);
    let reversed = trial.isolated(&[south, north], &[3944, 5499], [140, 0, 33698]);
    alone.and(forward).and(reversed)
}

impl Trial {
    fn lower_rocks(&self, sources: &[ChunkPos]) -> io::Result<Vec<u32>> {
        let Decoration::Features(features) = &self.host.decoration else {
            return Err(io::Error::other("missing structure-free decoration"));
        };
        let mut volumes = Vec::new();
        let mut floors = Vec::new();
        for z in -13..=-10 {
            for x in 2..=4 {
                let input = &self.inputs[&ChunkPos::new(x, z)];
                volumes.push((*input.volume).clone());
                floors.push(Arc::clone(&input.floor));
            }
        }
        // Granite, diorite and andesite in their normal biome-gated source loop.
        let trace = features.shared_decoration_control(
            ChunkPos::new(2, -13),
            3,
            &mut volumes,
            &floors,
            (&self.host.registry, self.host.sampler.inner()),
            Some((sources, &[(6, 3), (6, 5), (6, 7)])),
        )?;
        assert_eq!(trace.attempts.len(), 6 * sources.len());
        assert_eq!(trace.draws.len(), 3 * sources.len());
        eprintln!("Lower rock draws {:?}", trace.draws);
        for (&source, attempts) in sources.iter().zip(trace.attempts.chunks_exact(6)) {
            assert!(attempts.iter().all(|a| a.source == source));
            let origins = attempts
                .iter()
                .map(|a| {
                    let [x, z] = a.xz;
                    [x, a.y.unwrap(), z]
                })
                .collect::<Vec<_>>();
            eprintln!("{source:?} lower granite, diorite, andesite {origins:?}");
            if source.z == -11 {
                assert_eq!(origins[..2], [[61, 17, -170], [52, 14, -170]]);
            } else {
                assert_eq!([origins[3], origins[5]], [[61, 18, -184], [49, 17, -180]]);
            }
        }
        // Center (3, -12) has grid index 4. Host storage is Y-fastest.
        Ok(volumes.swap_remove(4).cells.states)
    }
}

#[test]
#[ignore = "requires local Java 26.3 registry and data"]
fn seed_zero_lower_rocks_observe_source_order() -> io::Result<()> {
    let north = ChunkPos::new(3, -12);
    let south = ChunkPos::new(3, -11);
    let trial = Trial::with_inputs(ChunkPos::new(2, -13), [3, 4])?;
    let before = &trial.inputs[&north].volume.cells.states;
    // Two distinct JFR orders, plus pristine single-source controls.
    let a = trial.lower_rocks(&[south, north])?;
    let b = trial.lower_rocks(&[north, south])?;
    let n = trial.lower_rocks(&[north])?;
    let s = trial.lower_rocks(&[south])?;
    let mut rows = Vec::new();
    let mut counts = [0, 0];
    // Every changed position below Y 64, in ascending Y/Z/X order.
    for y in -64..64 {
        for z in -192..-176 {
            for x in 48..64 {
                let i = (x - 48 + 16 * (z + 192)) as usize * HEIGHT + (y + 64) as usize;
                if a[i] == b[i] {
                    continue;
                }
                let pair = (a[i], b[i]);
                assert_eq!(before[i], 1, "expected stone at {x} {y} {z}");
                assert_eq!(pair, (n[i], s[i]), "last writer at {x} {y} {z}");
                match pair {
                    (4, 2) => counts[0] += 1, // diorite / granite
                    (6, 2) => counts[1] += 1, // andesite / granite
                    _ => panic!("unexpected {pair:?} at {x} {y} {z}"),
                }
                writeln!(rows, "{x}\t{y}\t{z}\t{}\t{}\t{}", before[i], a[i], b[i])?;
            }
        }
    }
    // Optional raw rows give the first divergent coordinate. The digest
    // pins all rows even without local copies of the two frozen saves.
    if let Some(path) = env::var_os("CRABGEN_ROCK_263") {
        let expected = fs::read_to_string(path)?;
        let actual = std::str::from_utf8(&rows).unwrap();
        for (i, (row, want)) in actual.lines().zip(expected.lines()).enumerate() {
            assert_eq!(row, want, "rock evidence line {}", i + 1);
        }
        assert_eq!(actual.lines().count(), expected.lines().count());
    }
    assert_eq!(counts, [50, 11]);
    assert_eq!(
        crate::crypto::sha256(&rows),
        [
            0x21, 0x41, 0xa9, 0x41, 0x5a, 0xa4, 0x85, 0x20, 0x86, 0x53, 0xd5, 0x7d, 0xa6, 0xc4,
            0x86, 0x51, 0x17, 0x6e, 0x51, 0x64, 0x61, 0x15, 0xd3, 0xd7, 0x1f, 0x90, 0xfa, 0x1b,
            0x75, 0x9b, 0x87, 0x4f,
        ]
    );
    Ok(())
}

#[test]
#[ignore = "requires local Java 26.3 registry and data"]
fn seed_zero_grass_uses_terrain_height_after_earlier_writes() -> io::Result<()> {
    let nw = ChunkPos::new(2, -14);
    let trial = Trial::with_inputs(nw, [3, 4])?;
    let Decoration::Features(features) = &trial.host.decoration else {
        return Err(io::Error::other("missing structure-free decoration"));
    };
    let sources = [ChunkPos::new(3, -13), ChunkPos::new(3, -12)];
    let state = |name| trial.host.registry.default_block_state(name).unwrap();
    let index = |[x, y, z]: Pos| {
        let chunk = ((x >> 4) - nw.x + 3 * ((z >> 4) - nw.z)) as usize;
        let cell = ((x & 15) + 16 * (z & 15)) as usize * HEIGHT + (y + 64) as usize;
        (chunk, cell)
    };
    let targets = [
        [55, 85, -189],
        [59, 82, -190],
        [48, 87, -185],
        [48, 87, -186],
        [54, 85, -184],
        [48, 87, -183],
    ];
    for raised in [false, true] {
        let mut volumes = Vec::new();
        let mut floors = Vec::new();
        for z in nw.z..nw.z + 4 {
            for x in nw.x..nw.x + 3 {
                let input = &trial.inputs[&ChunkPos::new(x, z)];
                volumes.push((*input.volume).clone());
                floors.push(Arc::clone(&input.floor));
            }
        }
        for p in targets {
            let (chunk, cell) = index(p);
            assert_eq!(volumes[chunk].cells.states[cell], state("minecraft:air"));
            assert_eq!(
                volumes[chunk].cells.states[cell - 1],
                state("minecraft:grass_block")
            );
        }
        if raised {
            // Controlled blockers at the two patch origins. No canopy or
            // litter scatter RNG is needed for this heightmap-only witness.
            for (p, cover) in [
                ([58, 87, -193], "minecraft:oak_leaves"),
                ([49, 87, -185], "minecraft:leaf_litter"),
            ] {
                let (chunk, cell) = index(p);
                assert_eq!(volumes[chunk].cells.states[cell], state("minecraft:air"));
                volumes[chunk].cells.states[cell] = state(cover);
            }
        }
        let trace = features.shared_decoration_control(
            nw,
            3,
            &mut volumes,
            &floors,
            (&trial.host.registry, trial.host.sampler.inner()),
            Some((&sources, &[(9, 62)])),
        )?;
        assert_eq!(trace.attempts.len(), 4);
        // Sample coordinates are independently derived from the slot seed.
        for (event, xz, y) in [(1, [58, -193], 83), (3, [49, -185], 87)] {
            let a = &trace.attempts[event];
            assert_eq!((a.xz, a.y), (xz, Some(y)));
            assert_eq!(a.surface, if raised { 88 } else { y });
        }
        for p in targets {
            let (chunk, cell) = index(p);
            assert_eq!(
                volumes[chunk].cells.states[cell],
                state("minecraft:short_grass"),
                "{p:?}, raised={raised}"
            );
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires local Java 26.3 registry and terrain"]
fn source_plan_preserves_actual_tree_and_terrain_histories() -> io::Result<()> {
    let trial = Trial::new()?;
    let Decoration::Features(features) = &trial.host.decoration else {
        return Err(io::Error::other("missing structure-free decoration"));
    };
    let compare = |nw: ChunkPos, size, slots: Option<&[ChunkPos]>| {
        features.check_feature_plan(
            nw,
            size,
            slots,
            |pos| {
                let input = &trial.inputs[&pos];
                (Arc::clone(&input.volume), Arc::clone(&input.floor))
            },
            (&trial.host.registry, trial.host.sampler.inner()),
        )
    };
    let north = ChunkPos::new(3, -15);
    let south = ChunkPos::new(3, -14);
    let nw = ChunkPos::new(2, -16);
    compare(nw, [3, 4], Some(&[south]))?;
    compare(nw, [3, 4], Some(&[north, south]))?;
    compare(nw, [3, 4], Some(&[south, north]))?;
    // Full decoration, first the birch witness, then a wider neighborhood
    // permitting parallel windows at opposite edges of the grid.
    let nw = ChunkPos::new(0, -14);
    compare(nw, [5, 6], None)?;
    compare(nw, [6, 6], None)
}

impl Trial {
    fn continuation(&self, centers: [ChunkPos; 2], radius: i32) -> io::Result<Vec<CarvedVolume>> {
        let Decoration::Features(features) = &self.host.decoration else {
            return Err(io::Error::other("missing structure-free decoration"));
        };
        features.check_feature_continuation(
            centers,
            radius,
            |pos| {
                let input = &self.inputs[&pos];
                (Arc::clone(&input.volume), Arc::clone(&input.floor))
            },
            (&self.host.registry, self.host.sampler.inner()),
        )
    }
}

#[test]
#[ignore = "requires local Java 26.3 registry, data and terrain captures"]
fn feature_steps_continue_birch_history_in_both_directions() -> io::Result<()> {
    let start = std::time::Instant::now();
    let trial = Trial::with_inputs(ChunkPos::new(0, -14), [5, 6])?;
    eprintln!("Seed 0 setup and 30 carved inputs: {:?}", start.elapsed());
    let north = ChunkPos::new(2, -12);
    let south = ChunkPos::new(2, -11);
    let log = trial
        .host
        .registry
        .default_block_state("minecraft:birch_log")
        .unwrap();
    for (centers, expected) in [([north, south], 5), ([south, north], 0)] {
        // The second request adds just one source row. Its order in the
        // serial control follows all nine sources of the first request.
        let volumes = trial.continuation(centers, 0)?;
        assert_eq!(volumes.len(), 30);
        let logs = (89..=93)
            .filter(|&y| trial.sample(&volumes, -14, [34, y, -176]) == log)
            .count();
        let state = trial.sample(&volumes, -14, [34, 92, -177]);
        let leaf = trial.host.registry.block_state(state).unwrap();
        eprintln!("{centers:?} logs={logs} northern leaf={leaf:?}");
        assert_eq!(logs, expected);
        if expected == 5 {
            assert_eq!(leaf.name, "minecraft:birch_leaves");
            assert!(leaf.pairs().any(|p| p == ("distance", "1")));
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires local Java 26.3 registry, data and terrain captures"]
fn feature_steps_continue_a_five_by_five_view_one_chunk_east() -> io::Result<()> {
    let start = std::time::Instant::now();
    let trial = Trial::with_inputs(ChunkPos::new(0, -16), [10, 9])?;
    eprintln!("Seed 0 setup and 90 carved inputs: {:?}", start.elapsed());
    let volumes = trial.continuation([ChunkPos::new(4, -12), ChunkPos::new(5, -12)], 2)?;
    assert_eq!(volumes.len(), 90);
    Ok(())
}

fn read_order(path: &Path, expected: &[ChunkPos]) -> io::Result<Vec<ChunkPos>> {
    let mut text = String::new();
    fs::File::open(path)?.take(4097).read_to_string(&mut text)?;
    if text.len() > 4096 || !text.is_ascii() {
        return Err(invalid("expected a small ASCII feature order"));
    }
    let mut order = Vec::with_capacity(expected.len());
    for (index, line) in text.lines().enumerate() {
        let mut fields = line.split_ascii_whitespace();
        let bad = || {
            invalid(format!(
                "invalid source at {}:{}",
                path.display(),
                index + 1
            ))
        };
        let x = fields.next().ok_or_else(bad)?.parse().map_err(invalid)?;
        let z = fields.next().ok_or_else(bad)?.parse().map_err(invalid)?;
        let at = ChunkPos::new(x, z);
        if fields.next().is_some() || !expected.contains(&at) || order.contains(&at) {
            return Err(bad());
        }
        order.push(at);
    }
    if order.len() != expected.len() {
        return Err(invalid(format!("incomplete order at {}", path.display())));
    }
    Ok(order)
}

fn order_destination(path: &Path) -> io::Result<PathBuf> {
    let allowed = Path::new(option_env!("CARGO_MANIFEST_DIR").unwrap_or("."))
        .join("target/probes")
        .canonicalize()?;
    let parent = path
        .parent()
        .ok_or_else(|| invalid("missing capture parent"))?
        .canonicalize()?;
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| invalid("missing capture folder name"))?;
    if !parent.starts_with(allowed)
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
        || name.ends_with('.')
    {
        return Err(invalid("use a fresh local directory under target/probes"));
    }
    let root = parent.join(name);
    fs::create_dir(&root)?;
    Ok(root)
}

const BIOME_TABLE: &str = "minecraft:worldgen/biome";

fn write_biome_table(root: &Path, registry: &RegistrySnapshot) -> io::Result<()> {
    let mut table = BufWriter::new(fs::File::create_new(root.join("biomes.tsv"))?);
    for (id, name) in registry.entries(BIOME_TABLE).unwrap().iter().enumerate() {
        assert_eq!(registry.id(BIOME_TABLE, name), Some(id as u32));
        writeln!(table, "{id}\t{name}")?;
    }
    table.flush()
}

// columns.bin uses little-endian <8siqI (magic, DataVersion, seed, count).
// Each <ii chunk X,Z is followed by 98,304 u32 block states and 1,536 u32
// unzoomed quart biomes. Both arrays are X-fast, then Z, then ascending Y
// from -64 blocks or -16 quarts. Controls::load verifies the block ID table.
fn write_order_capture(
    directory: &Path,
    seed: i64,
    order: &[ChunkPos],
    columns: &[(ChunkPos, DecoratedVolume)],
) -> io::Result<()> {
    fs::create_dir(directory)?;
    let mut sources = BufWriter::new(fs::File::create_new(directory.join("order.txt"))?);
    for pos in order {
        writeln!(sources, "{} {}", pos.x, pos.z)?;
    }
    sources.flush()?;
    let mut file = BufWriter::new(fs::File::create_new(directory.join("columns.bin"))?);
    let mut ticks = BufWriter::new(fs::File::create_new(directory.join("block_ticks.tsv"))?);
    file.write_all(b"CG263ORD")?;
    file.write_all(&DATA_VERSION.to_le_bytes())?;
    file.write_all(&seed.to_le_bytes())?;
    file.write_all(&25_u32.to_le_bytes())?;
    for (pos, column) in columns {
        file.write_all(&pos.x.to_le_bytes())?;
        file.write_all(&pos.z.to_le_bytes())?;
        let states = &column.volume.cells.states;
        for i in 0..VOLUME {
            file.write_all(&states[(i % 256) * HEIGHT + i / 256].to_le_bytes())?;
        }
        for biome in column.volume.biomes.iter().flatten() {
            file.write_all(&biome.to_le_bytes())?;
        }
        // Raw requests before activation or queue coalescing. Indices restart
        // at zero for each destination chunk. An absent chunk has no requests.
        for (index, tick) in column.block_ticks.iter().enumerate() {
            let [x, y, z] = tick.pos;
            assert_eq!((x >> 4, z >> 4), (pos.x, pos.z));
            writeln!(
                ticks,
                "{}\t{}\t{index}\t{x}\t{y}\t{z}\t{}\t{}\t{}",
                pos.x, pos.z, tick.id, tick.delay, tick.priority
            )?;
        }
    }
    ticks.flush()?;
    file.flush()?;
    assert_eq!(file.get_ref().metadata()?.len(), 9_984_224);
    Ok(())
}

impl Trial {
    fn observed_order(
        &self,
        center: ChunkPos,
        order: &[ChunkPos],
    ) -> io::Result<Vec<(ChunkPos, DecoratedVolume)>> {
        let Decoration::Features(features) = &self.host.decoration else {
            return Err(invalid("missing structure-free decoration"));
        };
        let columns = features.replay_observed_order(
            center,
            order,
            |pos| {
                let input = self
                    .inputs
                    .get(&pos)
                    .expect("input outside observed 9×9 terrain");
                (Arc::clone(&input.volume), Arc::clone(&input.floor))
            },
            (&self.host.registry, self.host.sampler.inner()),
        )?;
        let registry = &self.host.registry;
        let state_count = registry.block_states().len();
        let biome_count = registry.entries(BIOME_TABLE).unwrap().len();
        assert_eq!(columns.len(), 25);
        for (i, (at, column)) in columns.iter().enumerate() {
            assert_eq!(
                *at,
                ChunkPos::new(center.x - 2 + (i % 5) as i32, center.z - 2 + (i / 5) as i32)
            );
            let volume = &column.volume;
            assert_eq!(volume.cells.states.len(), VOLUME);
            assert!(
                volume
                    .cells
                    .states
                    .iter()
                    .all(|&v| (v as usize) < state_count)
            );
            assert_eq!(volume.biomes.len(), 24);
            assert_eq!(volume.biomes, self.inputs[at].volume.biomes);
            assert!(
                volume
                    .biomes
                    .iter()
                    .flatten()
                    .all(|&v| (v as usize) < biome_count)
            );
        }
        Ok(columns)
    }
}

#[test]
#[ignore = "requires local Java 26.3 terrain captures and observed feature orders"]
fn observed_feature_orders_seed_zero_forest() -> io::Result<()> {
    replay_recording(ChunkPos::new(3, -12), 0, "CRABGEN_ORDER")
}

#[test]
#[ignore = "requires Java 26.3 spruce recordings and verified inputs"]
fn observed_feature_orders_snowy_spruce() -> io::Result<()> {
    replay_recording(ChunkPos::new(1011, 1032), 12345, "CRABGEN_SPRUCE")
}

fn replay_recording(center: ChunkPos, seed: i64, prefix: &str) -> io::Result<()> {
    let source = env::var_os(format!("{prefix}_263")).map(PathBuf::from);
    let output = env::var_os(format!("{prefix}_CAPTURE_263")).map(PathBuf::from);
    if source.is_none() && output.is_none() {
        return Ok(());
    }
    let root = source.ok_or_else(|| invalid(format!("capture requires {prefix}_263")))?;
    let baseline: Vec<_> = (center.z - 3..=center.z + 3)
        .flat_map(|z| (center.x - 3..=center.x + 3).map(move |x| ChunkPos::new(x, z)))
        .collect();
    let cases = [
        (
            "01-frozen",
            read_order(&root.join("01-frozen/order.txt"), &baseline)?,
        ),
        (
            "02-frozen",
            read_order(&root.join("02-frozen/order.txt"), &baseline)?,
        ),
        ("x-fast", baseline),
    ];
    let output = output.as_deref().map(order_destination).transpose()?;
    let trial = Trial::seeded(ChunkPos::new(center.x - 4, center.z - 4), [9, 9], seed)?;
    assert_eq!(trial.inputs.len(), 81);
    assert_eq!(trial.host.registry.data_version(), DATA_VERSION as u32);
    if let Some(path) = &output {
        write_biome_table(path, &trial.host.registry)?;
    }
    for (name, order) in cases {
        eprintln!("Seed {seed}, structure-free {center:?}, {name}");
        let columns = trial.observed_order(center, &order)?;
        if let Some(path) = &output {
            write_order_capture(&path.join(name), seed, &order, &columns)?;
        }
    }
    Ok(())
}

mod chamber_plan;
