use super::{BlockState, ChunkData, ChunkSection, HEIGHTMAPS};
use crate::level::BuiltinDimension;
use crate::nbt::{Compound, Tag};
use crate::registry::RegistrySnapshot;
use crate::worldgen_core::heightmap::{Heightmap, LIVE_TYPES, Opacity, update_heightmaps};
use std::fmt;
use std::sync::{Arc, LazyLock};

static AIR: LazyLock<BlockState> = LazyLock::new(|| BlockState::new("minecraft:air"));

#[derive(Clone)]
pub(super) struct LiveBlocks {
    registry: Arc<RegistrySnapshot>,
    dimension: BuiltinDimension,
    validated_maps: bool,
}

impl fmt::Debug for LiveBlocks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LiveBlocks")
            .field("dimension", &self.dimension)
            .field("validated_maps", &self.validated_maps)
            .finish_non_exhaustive()
    }
}

impl ChunkData {
    pub(crate) fn bind_live_blocks(
        &mut self,
        dimension: BuiltinDimension,
        registry: Arc<RegistrySnapshot>,
    ) {
        self.live_blocks.get_or_insert_with(|| {
            Arc::new(LiveBlocks {
                registry,
                dimension,
                validated_maps: false,
            })
        });
    }

    pub(crate) fn has_live_blocks(&self) -> bool {
        self.live_blocks.is_some()
    }

    pub(super) fn implicit_air(&self, x: i32, y: i32, z: i32) -> Option<&'static BlockState> {
        let live = self.live_blocks.as_ref()?;
        (self.contains(x, z) && live.dimension.build_range().contains(&y)).then_some(&AIR)
    }

    pub(super) fn materialize_section(&mut self, y: i32) {
        let layer = (y >> 4) as i8;
        // Match the biome used to stream omitted section palettes.
        let biome = "minecraft:plains";
        if let Some(&index) = self.by_y.get(&layer) {
            Arc::make_mut(&mut self.sections)[index].fill_missing_palettes(&AIR, biome);
        } else {
            Arc::make_mut(&mut self.by_y).insert(layer, self.sections.len());
            Arc::make_mut(&mut self.sections).push(ChunkSection::flat(layer, &[&*AIR; 16], biome));
        }
    }

    pub(super) fn refresh_heightmaps(&mut self, [x, y, z]: [i32; 3], state: &BlockState) {
        let Some(live) = self.live_blocks.as_ref() else {
            if let Some(Tag::Compound(maps)) = Arc::make_mut(&mut self.fields).get_mut("Heightmaps")
            {
                for name in HEIGHTMAPS {
                    maps.remove(name);
                }
            }
            return;
        };

        let range = live.dimension.build_range();
        let height = range.end - range.start;
        let mut maps = LIVE_TYPES.map(|kind| Heightmap::new(kind, range.start, height));
        if range.contains(&y)
            && maps.iter_mut().all(|map| {
                self.stored_heightmap(map.kind.name())
                    .is_some_and(|words| map.load_packed(words, !live.validated_maps))
            })
        {
            let ids = live.registry.as_ref();
            update_heightmaps(
                maps.each_mut(),
                [x & 15, y, z & 15],
                Opacity::from_block(state, ids),
                |[_, below, _]| {
                    let state = self.block(x, below, z).unwrap_or(&AIR);
                    Opacity::from_block(state, ids)
                },
            );
        } else {
            maps = self.prime_live_heightmaps(live);
        }
        if !matches!(self.fields.get("Heightmaps"), Some(Tag::Compound(_))) {
            Arc::make_mut(&mut self.fields).insert("Heightmaps", Tag::Compound(Compound::new()));
        }
        let Some(Tag::Compound(stored)) = Arc::make_mut(&mut self.fields).get_mut("Heightmaps")
        else {
            unreachable!()
        };
        for map in maps {
            let words = map.raw_data();
            if let Some(Tag::LongArray(saved)) = stored.get_mut(map.kind.name())
                && saved.len() == words.len()
            {
                for (saved, &word) in saved.iter_mut().zip(words) {
                    *saved = word as i64;
                }
            } else {
                stored.insert(
                    map.kind.name(),
                    Tag::LongArray(words.iter().map(|&word| word as i64).collect()),
                );
            }
        }
        Arc::make_mut(self.live_blocks.as_mut().unwrap()).validated_maps = true;
    }

    fn prime_live_heightmaps(&self, live: &LiveBlocks) -> [Heightmap; 4] {
        let range = live.dimension.build_range();
        let mut maps =
            LIVE_TYPES.map(|kind| Heightmap::new(kind, range.start, range.end - range.start));
        let ids = live.registry.as_ref();
        for layer in live.dimension.section_range() {
            let Some(section) = self.section(layer) else {
                continue;
            };
            let Some(palette) = section.block_palette() else {
                continue;
            };
            let matches: Vec<_> = palette
                .iter()
                .map(|state| {
                    let flags = Opacity::from_block(state, ids);
                    LIVE_TYPES.map(|kind| flags.matches(kind))
                })
                .collect();
            if let [only] = matches.as_slice() {
                for (map, opaque) in maps.iter_mut().zip(only) {
                    if *opaque {
                        for z in 0..16 {
                            for x in 0..16 {
                                map.set_height(x, z, (layer + 1) * 16);
                            }
                        }
                    }
                }
            } else {
                for index in 0..4096 {
                    let flags = matches[section.block_index(index).unwrap()];
                    for (map, opaque) in maps.iter_mut().zip(flags) {
                        if opaque {
                            map.set_height(
                                (index & 15) as i32,
                                ((index >> 4) & 15) as i32,
                                layer * 16 + (index >> 8) as i32 + 1,
                            );
                        }
                    }
                }
            }
        }
        maps
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::region::ChunkPos;

    const POS: ChunkPos = ChunkPos::new(-1, 0);

    fn set(chunk: &mut ChunkData, y: i32, name: &str) {
        chunk.set_block(-1, y, 7, BlockState::new(name)).unwrap();
    }

    fn first(chunk: &ChunkData) -> [i32; 4] {
        LIVE_TYPES.map(|kind| chunk.heightmap(kind.name(), -1, 7, 384).unwrap().unwrap())
    }

    #[test]
    fn live_heightmap_updates_match_prime_and_preserve_packed_padding() {
        let registry = Arc::new(crate::registry::heightmap_registry());
        let mut chunk = ChunkData::new_flat(POS, -4, 24, &[], "minecraft:plains").unwrap();
        chunk.bind_live_blocks(BuiltinDimension::Overworld, registry.clone());
        set(&mut chunk, -34, "minecraft:stone"); // Prime missing maps.
        let mut fields = chunk.into_nbt();
        let Some(Tag::Compound(maps)) = fields.get_mut("Heightmaps") else {
            panic!("missing primed maps");
        };
        for kind in LIVE_TYPES {
            let Some(Tag::LongArray(words)) = maps.get_mut(kind.name()) else {
                panic!("missing {:?}", kind);
            };
            words[0] |= i64::MIN;
        }
        let mut chunk = ChunkData::from_nbt(fields).unwrap();
        chunk.bind_live_blocks(BuiltinDimension::Overworld, registry);
        for (y, name, expected) in [
            (1, "minecraft:water", [2, 2, -33, 2]),
            (15, "minecraft:oak_leaves", [16, 2, 16, 16]),
            (17, "minecraft:torch", [16, 2, 16, 18]),
            (319, "minecraft:stone", [320; 4]),
            (319, "minecraft:air", [16, 2, 16, 18]),
            (17, "minecraft:air", [16, 2, 16, 16]),
            (15, "minecraft:air", [2, 2, -33, 2]),
            (1, "minecraft:air", [-33; 4]),
            (-34, "minecraft:air", [-64; 4]),
        ] {
            set(&mut chunk, y, name);
            assert_eq!(first(&chunk), expected, "{name} at {y}");
            let primed = chunk.prime_live_heightmaps(chunk.live_blocks.as_ref().unwrap());
            for map in &primed {
                let mut words = chunk.stored_heightmap(map.kind.name()).unwrap().to_vec();
                assert_ne!(words[0] & i64::MIN, 0, "edit unexpectedly re-primed maps");
                words[0] &= i64::MAX;
                assert!(
                    words
                        .iter()
                        .map(|&word| word as u64)
                        .eq(map.raw_data().iter().copied())
                );
            }
        }
    }

    #[test]
    fn live_heightmaps_survive_terrain_preview_reload() {
        let registry = Arc::new(crate::registry::heightmap_registry());
        let mut chunk = ChunkData::new_flat(POS, -4, 24, &[], "minecraft:plains").unwrap();
        Arc::make_mut(&mut chunk.fields).insert("rustolia:terrain", Tag::String("density".into()));
        chunk.bind_live_blocks(BuiltinDimension::Overworld, registry);
        set(&mut chunk, 68, "minecraft:stone");

        let mut fields = chunk.preview_nbt();
        let Some(Tag::Compound(maps)) = fields.get_mut("Heightmaps") else {
            panic!("missing saved preview maps");
        };
        maps.insert("WORLD_SURFACE_WG", Tag::LongArray(vec![0; 37]));
        let mut reopened = ChunkData::from_nbt(fields).unwrap();
        reopened.prepare_preview("density").unwrap();
        assert!(reopened.stored_heightmap("WORLD_SURFACE_WG").is_none());
        for kind in LIVE_TYPES {
            assert_eq!(
                reopened.stored_heightmap(kind.name()),
                chunk.stored_heightmap(kind.name())
            );
        }
    }

    #[test]
    fn live_heightmap_rebuilds_missing_malformed_and_out_of_range_data() {
        let registry = Arc::new(crate::registry::heightmap_registry());
        let mut chunk = ChunkData::new_flat(POS, -4, 24, &[], "minecraft:plains").unwrap();
        chunk.bind_live_blocks(BuiltinDimension::Overworld, registry.clone());
        set(&mut chunk, -34, "minecraft:stone");
        for corrupt in [
            None,
            Some(Tag::Int(1)),
            Some(Tag::LongArray(vec![1])),
            Some(Tag::LongArray(vec![511; 37])),
        ] {
            let mut fields = chunk.to_nbt();
            let Some(Tag::Compound(maps)) = fields.get_mut("Heightmaps") else {
                panic!("missing primed maps");
            };
            let name = "MOTION_BLOCKING_NO_LEAVES";
            maps.remove(name);
            if let Some(tag) = corrupt {
                maps.insert(name, tag);
            }
            let mut loaded = ChunkData::from_nbt(fields).unwrap();
            loaded.bind_live_blocks(BuiltinDimension::Overworld, registry.clone());
            crate::chunk_wire::encode_chunk_with(
                &loaded,
                registry.as_ref(),
                24,
                crate::chunk_wire::Lighting::Stored,
            )
            .unwrap();
            set(&mut loaded, 19, "minecraft:water");
            assert_eq!(first(&loaded), [20, 20, -33, 20]);
            for map in loaded.prime_live_heightmaps(loaded.live_blocks.as_ref().unwrap()) {
                let stored = loaded.stored_heightmap(map.kind.name()).unwrap();
                assert!(
                    stored
                        .iter()
                        .map(|&word| word as u64)
                        .eq(map.raw_data().iter().copied())
                );
            }
        }
    }
}
