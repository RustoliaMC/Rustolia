use super::site::Level;
use super::*;
use crate::random::{PositionalRandomFactory, XoroshiroRandomSource};
use std::collections::BTreeMap;

fn key([x, y, z]: [i32; 3]) -> [i32; 3] {
    [y, z, x]
}
fn packed([x, y, z]: [i32; 3]) -> i64 {
    (i64::from(x) << 38) | (i64::from(z & 0x3ff_ffff) << 12) | i64::from(y & 4095)
}
fn inside(chunk: ChunkPos, [x, y, z]: [i32; 3]) -> bool {
    (-63..=319).contains(&y) && x >> 4 == chunk.x && z >> 4 == chunk.z
}

impl TempleStart {
    /// Place a fresh start in a rectangular area anchored at its source
    /// chunk. Supply one chunk for a jungle temple, or four in northwest,
    /// northeast, southwest, southeast order for a desert pyramid.
    pub fn place(
        &self,
        catalog: &TempleCatalog,
        registry: &RegistrySnapshot,
        chunks: &mut [SurfaceChunk],
    ) -> io::Result<Vec<TempleSlice>> {
        let width = if self.kind == TempleKind::Jungle {
            1
        } else {
            2
        };
        if chunks.len() != width * width {
            return Err(invalid("incorrect temple chunk area"));
        }
        for cells in &mut *chunks {
            Level::new(cells, registry)?;
        }
        let height = self.ground(|x, z| {
            let dx = (x >> 4) - self.source.x;
            let dz = (z >> 4) - self.source.z;
            column_height(registry, &chunks[dx as usize + width * dz as usize], x, z)
        });
        let mut progress = Progress::default();
        let mut slices = Vec::new();
        for (i, cells) in chunks.iter_mut().enumerate() {
            let target = ChunkPos::new(
                self.source.x + (i % width) as i32,
                self.source.z + (i / width) as i32,
            );
            slices.push(self.place_in(
                catalog,
                registry,
                target,
                cells,
                height,
                &mut progress,
                None,
            )?);
        }
        Ok(slices)
    }

    fn ground(&self, mut height: impl FnMut(i32, i32) -> i32) -> i32 {
        let [x0, _, z0, x1, _, z1] = self.bounds(64);
        let (mut sum, mut lowest) = (0, 320);
        for z in z0..=z1 {
            for x in x0..=x1 {
                let y = height(x, z);
                sum += y;
                lowest = lowest.min(y);
            }
        }
        match self.kind {
            TempleKind::Jungle => sum / ((x1 - x0 + 1) * (z1 - z0 + 1)),
            TempleKind::Desert => lowest,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn place_in<'a>(
        &self,
        catalog: &TempleCatalog,
        registry: &'a RegistrySnapshot,
        target: ChunkPos,
        cells: &'a mut SurfaceChunk,
        height: i32,
        progress: &mut Progress,
        placement: Option<crate::terrain::structure::SurfacePlacement<'a>>,
    ) -> io::Result<TempleSlice> {
        let mut level = Level::new(cells, registry)?;
        level.placement = placement;
        let mut random = WorldgenRandom::new(XoroshiroRandomSource::new(0));
        let seed = random.set_decoration_seed(self.seed, target.x << 4, target.z << 4);
        random.set_feature_seed(seed, self.index, self.step);
        let mut region = XoroshiroRandomSource::new(self.seed)
            .fork_positional()
            .from_hash_of("minecraft:worldgen_region_random")
            .fork_positional()
            .at(target.x << 4, 0, target.z << 4);
        let desert = self.kind == TempleKind::Desert;
        let geometry = if desert {
            &catalog.desert
        } else {
            &catalog.jungle
        };
        let palette = &catalog.palette;
        // The offset draw still happens in subsequent chunks, though only
        // the first chunk can move this shared piece's bounding box.
        let offset = if desert { random.next_bounded(3) } else { 0 };
        if progress.height.is_none() {
            progress.height = Some(height);
            progress.base = height - offset;
        }
        let mut containers = BTreeMap::new();
        let variant = desert && region.next_boolean();
        for cell in &geometry.cells {
            let mut state = cell.states[self.direction];
            // Selector and level randomness run before the clipping check.
            match cell.op {
                Op::Moss if random.next_float() >= 0.4 => state = palette.moss,
                Op::Variant(other) if variant => state = other,
                Op::Roof(other) if region.next_float() >= 0.33 => state = other,
                _ => {}
            }
            let pos = self.world(progress.base, cell.local);
            if !inside(target, pos) {
                continue;
            }
            match cell.op {
                Op::Solid if registry.block_metadata(level.get(pos)).unwrap().is_air => continue,
                Op::Column => {
                    let mut p = pos;
                    while p[1] > -63 && level.replaceable(p) {
                        level.set(p, state);
                        p[1] -= 1;
                    }
                    continue;
                }
                Op::Chest(slot) | Op::Dispenser(slot) => {
                    let (id, loot_table) = if matches!(cell.op, Op::Chest(_)) {
                        state = palette.chests[level.facing(pos)];
                        (
                            "minecraft:chest",
                            if desert {
                                "minecraft:chests/desert_pyramid"
                            } else {
                                "minecraft:chests/jungle_temple"
                            },
                        )
                    } else {
                        (
                            "minecraft:dispenser",
                            "minecraft:chests/jungle_temple_dispenser",
                        )
                    };
                    if progress.placed[slot] || level.name(level.get(pos)) == id {
                        continue;
                    }
                    progress.placed[slot] = true;
                    containers.insert(
                        key(pos),
                        TempleContainer {
                            pos,
                            id,
                            loot_table,
                            loot_seed: random.next_long(),
                        },
                    );
                }
                _ => {
                    containers.remove(&key(pos));
                }
            }
            level.set(pos, state);
        }
        if desert {
            self.archaeology(progress.base, target, &mut level, catalog, &mut containers);
        }
        Ok(TempleSlice {
            source: self.source,
            chunk: target,
            kind: self.kind,
            start: self.nbt(*progress),
            containers: containers.into_values().collect(),
            random_draws: random.count(),
        })
    }

    fn archaeology(
        &self,
        base: i32,
        target: ChunkPos,
        level: &mut Level<'_>,
        catalog: &TempleCatalog,
        containers: &mut BTreeMap<[i32; 3], TempleContainer>,
    ) {
        let mut place = |p, suspicious| {
            if !inside(target, p) {
                return;
            }
            if suspicious {
                level.set(p, catalog.palette.suspicious);
                containers.insert(
                    key(p),
                    TempleContainer {
                        pos: p,
                        id: "minecraft:brushable_block",
                        loot_table: "minecraft:archaeology/desert_pyramid",
                        loot_seed: packed(p),
                    },
                );
            } else {
                level.set(p, catalog.palette.sand);
                containers.remove(&key(p));
            }
        };
        let factory = LegacyRandomSource::new(self.seed).fork_positional();
        let [x, y, z] = self.world(base, [14, 0, 11]);
        let mut roof = factory.at(x, y, z);
        let local = [14 + roof.next_bounded(5), 0, 11 + roof.next_bounded(5)];
        place(self.world(base, local), true);
        let mut sand = catalog
            .desert
            .sand
            .iter()
            .map(|&p| self.world(base, p))
            .collect::<Vec<_>>();
        sand.sort_unstable_by_key(|&p| key(p));
        sand.dedup();
        let mut shuffle = factory.at(
            (self.source.x << 4) + 10,
            base + 7,
            (self.source.z << 4) + 10,
        );
        for i in (2..=sand.len()).rev() {
            sand.swap(i - 1, shuffle.next_bounded(i as i32) as usize);
        }
        let count = shuffle.next_int_between(5, 8) as usize;
        for (i, p) in sand.into_iter().enumerate() {
            place(p, i < count);
        }
    }
}

pub(in crate::terrain) fn column_height(
    registry: &RegistrySnapshot,
    cells: &SurfaceChunk,
    x: i32,
    z: i32,
) -> i32 {
    let index = ((x & 15) + 16 * (z & 15)) as usize * 384;
    cells.states[index..index + 384]
        .iter()
        .rposition(|&state| {
            registry
                .block_metadata(state)
                .unwrap()
                .motion_blocking_no_leaves
        })
        .map_or(-64, |i| i as i32 - 63)
}

/// Hold one base elevation and offset across all chunks of a pyramid.
/// A target-only replay can begin in an adjacent chunk. Resolve the same
/// northwest offset even when that origin is outside the replay interior.
pub(in crate::terrain) struct TempleReplay {
    start: TempleStart,
    height: i32,
    progress: Progress,
}

impl TempleReplay {
    pub(in crate::terrain) fn new(start: TempleStart, column: impl FnMut(i32, i32) -> i32) -> Self {
        let height = start.ground(column);
        let mut progress = Progress::default();
        if start.kind == TempleKind::Desert {
            let mut random = WorldgenRandom::new(XoroshiroRandomSource::new(0));
            let seed =
                random.set_decoration_seed(start.seed, start.source.x << 4, start.source.z << 4);
            random.set_feature_seed(seed, start.index, start.step);
            progress.height = Some(height);
            progress.base = height - random.next_bounded(3);
        }
        Self {
            start,
            height,
            progress,
        }
    }

    pub(in crate::terrain) fn touches(&self, kind: TempleKind, chunk: ChunkPos) -> bool {
        if self.start.kind != kind {
            return false;
        }
        let span = i32::from(kind == TempleKind::Desert);
        (0..=span).contains(&(chunk.x - self.start.source.x))
            && (0..=span).contains(&(chunk.z - self.start.source.z))
    }

    pub(in crate::terrain) fn source(&self) -> ChunkPos {
        self.start.source
    }

    pub(in crate::terrain) fn apply<'a>(
        &mut self,
        catalog: &TempleCatalog,
        registry: &'a RegistrySnapshot,
        target: ChunkPos,
        cells: &'a mut SurfaceChunk,
        placement: Option<crate::terrain::structure::SurfacePlacement<'a>>,
    ) -> io::Result<TempleSlice> {
        self.start.place_in(
            catalog,
            registry,
            target,
            cells,
            self.height,
            &mut self.progress,
            placement,
        )
    }
}
