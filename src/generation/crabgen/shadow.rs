//! Isolated Java 26.3 control before any holder, feature or simulation work.

use super::*;
use crate::chunk::ChunkData;
use crate::registry::VANILLA_SNAPSHOT;
use std::{env, fs, io::Read, path::PathBuf};

fn read<const N: usize>(input: &mut impl Read) -> [u8; N] {
    let mut bytes = [0; N];
    input.read_exact(&mut bytes).unwrap();
    bytes
}

fn check_block_ids(root: &Path, registry: &RegistrySnapshot) {
    let table = fs::read_to_string(root.join("blocks.tsv")).unwrap();
    assert_eq!(table.lines().count(), registry.block_states().len());
    for (i, line) in table.lines().enumerate() {
        let mut fields = line.split('\t');
        assert_eq!(fields.next().unwrap().parse::<usize>().unwrap(), i);
        let name = fields.next().unwrap();
        let props: Vec<_> = fields
            .next()
            .unwrap()
            .split(',')
            .filter(|v| !v.is_empty())
            .map(|v| v.split_once('=').unwrap())
            .collect();
        assert_eq!(registry.block_state_id(name, &props), Some(i as u32));
    }
}

// Skip complete variable-size records in the 32 by 32 stock control,
// without retaining the square or seeking to an assumed fixed chunk size.
fn capture(root: &Path, case: &str, index: usize) -> io::BufReader<fs::File> {
    let mut raw = io::BufReader::new(fs::File::open(root.join(format!("{case}.bin"))).unwrap());
    assert_eq!(&read::<8>(&mut raw), b"CG263TER");
    assert_eq!(i32::from_be_bytes(read(&mut raw)), DATA_VERSION);
    let count = if matches!(case, "square" | "zero") {
        1024
    } else {
        1
    };
    assert_eq!(u32::from_be_bytes(read(&mut raw)), count);
    for _ in 0..index {
        raw.seek_relative((16 + VOLUME * 3 + VOLUME / 32 + 1024) as i64)
            .unwrap();
        for _ in 0..24 {
            let count = u32::from_be_bytes(read(&mut raw));
            assert!(count <= VOLUME as u32);
            raw.seek_relative(2 * i64::from(count)).unwrap();
        }
    }
    raw
}

struct Controls {
    registry: RegistrySnapshot,
    root: PathBuf,
    data: PathBuf,
    biomes: Vec<u32>,
}

impl Controls {
    fn load() -> Self {
        let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
        let root = PathBuf::from(env::var_os("CRABGEN_TERRAIN_263").unwrap());
        let data = PathBuf::from(env::var_os("CRABGEN_DATA_263").unwrap());
        check_block_ids(&root, &registry);
        let table = fs::read_to_string(root.join("biomes.tsv")).unwrap();
        let biomes: Vec<_> = table
            .lines()
            .enumerate()
            .map(|(i, row)| {
                let (id, name) = row.split_once('\t').unwrap();
                assert_eq!(id.parse::<usize>().unwrap(), i);
                registry.id("minecraft:worldgen/biome", name).unwrap()
            })
            .collect();

        Self {
            registry,
            root,
            data,
            biomes,
        }
    }

    fn check(
        &self,
        raw: &mut impl Read,
        request: &mut Request<'_>,
        seed: i64,
        pos: ChunkPos,
    ) -> usize {
        let input = request.carve(pos).unwrap();
        assert_eq!(i64::from_be_bytes(read(raw)), seed);
        assert_eq!(i32::from_be_bytes(read(raw)), pos.x);
        assert_eq!(i32::from_be_bytes(read(raw)), pos.z);
        let cells = &input.volume.cells;
        let host = |i: usize| (i % 256) * HEIGHT + i / 256;
        for i in 0..VOLUME {
            let state = u32::from(u16::from_be_bytes(read(raw)));
            assert_eq!(cells.states[host(i)], state, "{pos:?} block {i}");
        }
        for &biome in input.volume.biomes.iter().flatten() {
            assert_eq!(
                biome,
                self.biomes[usize::from(u16::from_be_bytes(read(raw)))]
            );
        }
        for i in 0..VOLUME {
            assert_eq!(
                u8::from(cells.updates[host(i)]),
                read::<1>(raw)[0],
                "{pos:?} flag {i}"
            );
        }
        let chunk = ChunkData::from_noise(
            pos,
            -4,
            &cells.states,
            &cells.updates,
            &input.volume.biomes,
            &self.registry,
        )
        .unwrap();
        for name in ["WORLD_SURFACE_WG", "OCEAN_FLOOR_WG"] {
            for i in 0..256 {
                let height = chunk.heightmap(name, pos.x * 16 + i % 16, pos.z * 16 + i / 16, 384);
                assert_eq!(
                    height.unwrap(),
                    Some(i32::from(i16::from_be_bytes(read(raw))))
                );
            }
        }
        for section in input.marks.iter() {
            assert_eq!(section.len(), u32::from_be_bytes(read(raw)) as usize);
            for offset in section {
                assert_eq!(*offset, u16::from_be_bytes(read(raw)));
            }
        }

        input.marks.iter().map(Vec::len).sum()
    }
}

#[test]
#[ignore = "requires stock 26.3 snapshots, CrabGen data and isolated terrain captures"]
fn stock_terrain_enters_host_in_column_order() {
    let controls = Controls::load();
    for (case, seed, x, z, index, count) in [
        ("pilot", 12345, 1024, 1024, 0, 11),
        ("negative", 0, -1, -1, 0, 14),
        // Legacy flag projection drops 665 of this target's 2,080 requests.
        ("square", 12345, 1036, 1016, 8 * 32 + 28, 2080),
    ] {
        let provider = Provider::open(&controls.data, &controls.registry, seed, 1, false).unwrap();
        let raw = &mut capture(&controls.root, case, index);
        let pos = ChunkPos::new(x, z);
        assert_eq!(
            controls.check(raw, &mut provider.worker(), seed, pos),
            count
        );
        if case != "square" {
            assert_eq!(raw.read(&mut [0]).unwrap(), 0);
        }
    }
}

#[test]
#[ignore = "requires both 512-block stock squares, registry snapshots and CrabGen reports"]
fn stock_terrain_across_region_boundaries() {
    let controls = Controls::load();
    for (case, seed, start, count) in [("square", 12345, 1008, 80_923), ("zero", 0, -16, 20_810)] {
        let provider = Provider::open(&controls.data, &controls.registry, seed, 1, false).unwrap();
        let mut worker = provider.worker();
        let raw = &mut capture(&controls.root, case, 0);
        let mut marks = 0;
        for z in start..start + 32 {
            for x in start..start + 32 {
                marks += controls.check(raw, &mut worker, seed, ChunkPos::new(x, z));
            }
        }
        assert_eq!(raw.read(&mut [0]).unwrap(), 0);
        assert_eq!(marks, count);
    }
}

mod chamber;
mod history;
mod performance;

#[test]
fn cache_failure_keeps_its_engine_and_io_causes() {
    use std::error::Error as _;
    let dir = tempfile::tempdir().unwrap();
    let error = super::open_cache(dir.path()).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    assert!(
        error
            .to_string()
            .contains(&dir.path().display().to_string())
    );
    let engine = error
        .source()
        .unwrap()
        .downcast_ref::<crabgen_engine::Error>()
        .unwrap();
    assert_eq!(
        engine.class(),
        crabgen_engine::ErrorClass::GenerationFailure
    );
    let data = engine
        .source()
        .unwrap()
        .downcast_ref::<crabgen_engine::DataError>()
        .unwrap();
    assert!(data.source().unwrap().is::<std::io::Error>());
}
