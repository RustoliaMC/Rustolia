//! Compare the same pre-feature columns under two target histories and a
//! common history. These windows are diagnostics, never a live selection rule.

use super::*;
use crate::{
    climate::BiomePreset,
    generation::{Decoration, Generator},
};

type Pos = [i32; 3];

struct Trial {
    host: Generator,
    inputs: HashMap<ChunkPos, Inputs>,
}

impl Trial {
    fn new() -> io::Result<Self> {
        let controls = Controls::load();
        let registry = Arc::new(controls.registry);
        let host = Generator::load(Arc::clone(&registry), BiomePreset::Overworld, 0)?
            .fresh_preview(false)?;
        let provider = Provider::open(&controls.data, &registry, 0, 1, false)?;
        let mut worker = provider.worker();
        let mut inputs = HashMap::new();
        for z in -16..=-9 {
            for x in 0..=5 {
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
            Some(sources),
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
