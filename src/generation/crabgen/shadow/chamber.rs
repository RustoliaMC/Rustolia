//! Two-source controls for the Java 26.3 trial-chamber window.
//!
//! Seed 12345, normal Overworld. The expected block names and ordered
//! gravel keys come from both full-structures frozen Java saves at
//! (1022, 1029) and its neighbors. Two independent single-ticket stock
//! recordings observed southwest before northeast in all three pairs.
//! Also check each source in isolation and the reverse order.

use super::*;
use crate::climate::BiomePreset;
use crate::generation::{Decoration, Generator};

type Pos = [i32; 3];

struct Pair {
    host: Generator,
    provider: Provider,
    inputs: Vec<Inputs>,
    // Each source needs its own 3x3 neighborhood. Their union fits 4x4.
    nw: ChunkPos,
    sw: ChunkPos,
    ne: ChunkPos,
}

struct Replay {
    volumes: Vec<CarvedVolume>,
    posts: Vec<Pos>,
}

struct Profile {
    slots: &'static [(i32, i32)],
    per_source: usize,
    // Zero-based ordinal within each source's selected slots, SW then NE.
    origins: [(usize, Pos); 2],
}

impl Pair {
    fn new(x: i32, z: i32, structures: bool) -> io::Result<Self> {
        let controls = Controls::load();
        let registry = Arc::new(controls.registry);
        let host = Generator::load(Arc::clone(&registry), BiomePreset::Overworld, 12345)?
            .fresh_preview(structures)?;
        let provider = Provider::open(&controls.data, &registry, 12345, 1, structures)?;
        let nw = ChunkPos::new(x - 1, z - 2);
        let mut inputs = Vec::with_capacity(16);
        {
            let mut worker = provider.worker();
            for dz in 0..4 {
                for dx in 0..4 {
                    inputs.push(worker.carve(ChunkPos::new(nw.x + dx, nw.z + dz))?);
                }
            }
        }
        Ok(Self {
            host,
            provider,
            inputs,
            nw,
            sw: ChunkPos::new(x, z),
            ne: ChunkPos::new(x + 1, z - 1),
        })
    }

    fn index(&self, [x, y, z]: Pos) -> (usize, usize) {
        let (dx, dz) = ((x >> 4) - self.nw.x, (z >> 4) - self.nw.z);
        assert!((0..4).contains(&dx) && (0..4).contains(&dz));
        assert!((-64..320).contains(&y));
        let cell = ((x & 15) + 16 * (z & 15)) as usize * HEIGHT + (y + 64) as usize;
        ((dx + dz * 4) as usize, cell)
    }

    fn before(&self, p: Pos) -> u32 {
        let (owner, cell) = self.index(p);
        self.inputs[owner].volume.cells.states[cell]
    }

    fn after(&self, result: &Replay, p: Pos) -> u32 {
        let (owner, cell) = self.index(p);
        result.volumes[owner].cells.states[cell]
    }

    fn check(&self, state: u32, pos: Pos, name: &str) {
        let actual = self.host.registry.block_state(state).unwrap();
        assert_eq!(actual.name, name, "{pos:?} state {state}");
    }

    fn replay(&self, profile: &Profile, sources: &[ChunkPos]) -> io::Result<Replay> {
        let features = match &self.host.decoration {
            Decoration::Features(f) | Decoration::Structures(f, _) => f,
            _ => return Err(invalid("expected biome features")),
        };
        let mut volumes = self
            .inputs
            .iter()
            .map(|input| (*input.volume).clone())
            .collect::<Vec<_>>();
        let floors = self
            .inputs
            .iter()
            .map(|input| Arc::clone(&input.floor))
            .collect::<Vec<_>>();
        // Structure-enabled inputs retain the full terrain influence.
        // Isolate only these biome feature slots, without template writes.
        let trace = features.shared_decoration_control(
            self.nw,
            4,
            &mut volumes,
            &floors,
            (&self.host.registry, self.host.sampler.inner()),
            Some((sources, profile.slots)),
        )?;
        assert_eq!(trace.draws.len(), sources.len() * profile.slots.len());
        assert_eq!(trace.attempts.len(), sources.len() * profile.per_source);
        for (&source, attempts) in sources
            .iter()
            .zip(trace.attempts.chunks_exact(profile.per_source))
        {
            assert!(attempts.iter().all(|a| a.source == source));
            let (index, [x, y, z]) = profile.origins[usize::from(source == self.ne)];
            let a = &attempts[index];
            assert_eq!((a.xz, a.y), ([x, z], Some(y)), "{source:?}");
        }
        eprintln!(
            "Selected slots {:?}, source draws {:?}",
            profile.slots, trace.draws
        );
        Ok(Replay {
            volumes,
            posts: trace.post_processing,
        })
    }
}

// X-fast owner order and original within-owner order, as preserved by
// both stopped structure-enabled saves. Final item is the depth of sand
// immediately beneath that gravel. The 13 replacements affect 8 columns.
const GRAVEL: [(Pos, i32); 8] = [
    ([16365, 49, 16478], 2),
    ([16366, 49, 16478], 1),
    ([16364, 49, 16479], 2),
    ([16365, 49, 16479], 2),
    ([16366, 49, 16479], 2),
    ([16365, 49, 16480], 2),
    ([16366, 48, 16480], 1),
    ([16365, 48, 16481], 1),
];

impl Pair {
    fn gravel(&self, result: &Replay, expect_sand: bool) -> io::Result<()> {
        let witnesses = GRAVEL
            .iter()
            .flat_map(|&([x, y, z], _)| [[x, y, z], [x, y + 1, z]])
            .collect::<Vec<_>>();
        let actual = result
            .posts
            .iter()
            .copied()
            .filter(|p| witnesses.contains(p))
            .collect::<Vec<_>>();
        if expect_sand {
            assert_eq!(actual, witnesses);
        } else {
            assert!(actual.is_empty());
        }
        // Only the observed disk marks, with no pre-existing queue keys.
        // Keep the original per-section order and use the actual post-ore
        // read border. The planner does not execute a scheduled tick.
        let mut rows: [Marks; 2] = Default::default();
        for [x, y, z] in actual {
            assert_eq!(x >> 4, 1022);
            let offset = (x & 15) | ((y & 15) << 4) | ((z & 15) << 8);
            rows[((z >> 4) - 1029) as usize][((y + 64) >> 4) as usize].push(offset as u16);
        }
        let columns = [0, 1].map(|i| Column {
            chunk: [1022, 1029 + i as i32],
            marks: &rows[i],
        });
        let activated = self
            .provider
            .activation
            .transition_window(
                &columns,
                |p| self.provider.source[self.after(result, p) as usize],
                |_, _| false,
                |_| panic!("no mushroom light needed"),
            )
            .map_err(invalid)?;
        assert!(activated.changes.is_empty());
        let plan = activated.queues;
        let expected = if expect_sand { 8 } else { 0 };
        assert_eq!(plan.attempts, expected * 6);
        assert_eq!(plan.ticks.len(), expected as usize);
        for (i, tick) in plan.ticks.iter().enumerate() {
            assert_eq!(tick.position, GRAVEL[i].0);
            assert_eq!(tick.kind.id(), "minecraft:gravel");
            assert_eq!(tick.kind.delay(), 2);
            assert_eq!(tick.order, 6 * i as u32);
        }
        Ok(())
    }
}

#[test]
#[ignore = "requires Java 26.3 registry, CrabGen data and stock block table"]
fn chamber_disk_sand_marks_and_gravel_requests_follow_dirt() -> io::Result<()> {
    let pair = Pair::new(1022, 1030, false)?;
    let profile = Profile {
        slots: &[(6, 0), (6, 30)],
        per_source: 10,
        origins: [(2, [16364, 50, 16480]), (9, [16370, 48, 16479])],
    };
    let (sw, ne) = (pair.sw, pair.ne);
    for (sources, target) in [
        (&[sw][..], "minecraft:dirt"),
        (&[ne][..], "minecraft:stone"),
        (&[ne, sw][..], "minecraft:dirt"),
        (&[sw, ne][..], "minecraft:sand"),
    ] {
        let result = pair.replay(&profile, sources)?;
        for ([x, y, z], depth) in GRAVEL {
            for (dy, name) in [(0, "minecraft:gravel"), (1, "minecraft:water")] {
                let p = [x, y + dy, z];
                pair.check(pair.before(p), p, name);
                pair.check(pair.after(&result, p), p, name);
            }
            for dy in 1..=depth {
                let p = [x, y - dy, z];
                pair.check(pair.before(p), p, "minecraft:stone");
                pair.check(pair.after(&result, p), p, target);
            }
        }
        pair.gravel(&result, target == "minecraft:sand")?;
    }
    Ok(())
}

#[test]
#[ignore = "requires Java 26.3 registry, CrabGen data and stock block table"]
fn chamber_lower_rocks_last_writer() -> io::Result<()> {
    let pair = Pair::new(1022, 1028, false)?;
    let profile = Profile {
        slots: &[(6, 3), (6, 5)],
        per_source: 4,
        origins: [(0, [16365, 11, 16455]), (2, [16371, 17, 16447])],
    };
    let (sw, ne) = (pair.sw, pair.ne);
    for (sources, target) in [
        (&[sw][..], "minecraft:granite"),
        (&[ne][..], "minecraft:diorite"),
        (&[ne, sw][..], "minecraft:granite"),
        (&[sw, ne][..], "minecraft:diorite"),
    ] {
        let result = pair.replay(&profile, sources)?;
        for p in [[16369, 13, 16448], [16369, 13, 16450]] {
            pair.check(pair.before(p), p, "minecraft:stone");
            pair.check(pair.after(&result, p), p, target);
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires Java 26.3 registry, CrabGen data and structured terrain"]
fn chamber_buried_lapis_uses_existing_rock_class() -> io::Result<()> {
    let pair = Pair::new(1021, 1030, true)?;
    let profile = Profile {
        slots: &[(6, 3), (6, 23)],
        per_source: 6,
        origins: [(0, [16344, 0, 16480]), (3, [16352, -1, 16479])],
    };
    let (sw, ne) = (pair.sw, pair.ne);
    let points = [[16351, -4, 16478], [16351, -3, 16479], [16352, -3, 16479]];
    eprintln!(
        "Structure-shaped input {:?}",
        points.map(|p| pair.before(p))
    );
    for (sources, target) in [
        (&[sw][..], "minecraft:granite"),
        (&[ne][..], "minecraft:deepslate_lapis_ore"),
        (&[ne, sw][..], "minecraft:deepslate_lapis_ore"),
        (&[sw, ne][..], "minecraft:lapis_ore"),
    ] {
        let result = pair.replay(&profile, sources)?;
        for p in points {
            pair.check(pair.before(p), p, "minecraft:deepslate");
            pair.check(pair.after(&result, p), p, target);
        }
    }
    Ok(())
}
