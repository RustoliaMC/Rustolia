//! FlatLevelGeneratorSettings.adjustGenerationSettings builds a single
//! biome's ordered feature list. Layer fills run after other decorations.
use super::*;
use crate::registry::RegistrySnapshot;
use crate::terrain::{TerrainSettings, read::anchor};
use serde_json::Value;

/// WorldGenerationContext uses max(level minimum, generator minimum) for
/// relative anchors. The actual writable columns still begin at Y -64.
pub(super) fn resolve_heights(rows: &[Value], features: &mut [Placed]) -> io::Result<()> {
    let settings = TerrainSettings {
        min_y: 0,
        height: 384,
        sea_level: -63,
    };
    for (row, placed) in rows.iter().zip(features) {
        let (low, high) = match &mut placed.placement {
            Placement::Range(h) | Placement::OriginRange(h) => (&mut h.low, &mut h.high),
            Placement::VeryBiased { low, high, .. } => (low, high),
            _ => continue,
        };
        if let Some(range) = row["placement"].as_array().and_then(|placement| {
            placement
                .iter()
                .find(|modifier| modifier["type"] == "minecraft:height_range")
        }) {
            let height = &range["height"];
            *low = anchor(&height["min_inclusive"], settings)?;
            *high = anchor(&height["max_inclusive"], settings)?;
        }
    }
    Ok(())
}

pub(super) enum Layer {
    Fill { offset: i32, state: u32 },
    Platform { stone: u32, cobble: u32 },
}

impl Layer {
    pub(super) fn place(&self, grid: &mut Grid, [x, y, z]: [i32; 3]) -> bool {
        match *self {
            Self::Fill { offset, state } => {
                for u in x..x + 16 {
                    for v in z..z + 16 {
                        let p = [u, y + offset, v];
                        if grid.air(p) {
                            grid.set(p, state);
                        }
                    }
                }
            }
            Self::Platform { stone, cobble } => {
                for v in z.max(-8)..=(z + 15).min(24) {
                    for u in x.max(-8)..=(x + 15).min(24) {
                        grid.set([u, y + 3, v], if u == 8 && v == 8 { cobble } else { stone });
                    }
                }
            }
        }
        true
    }
}

impl TerrainDecorator {
    pub(crate) fn adjust_flat(
        &mut self,
        biome: u32,
        decorate: bool,
        lakes: bool,
        deferred: &[(i32, u32)],
        platform: bool,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        let biome = biome as usize;
        if biome >= self.0.biome_count {
            return Err(invalid("invalid flat biome"));
        }
        let mut indices = [0; 33];
        for placed in &mut self.0.features {
            let active = if placed.step == 1 && lakes {
                matches!(placed.kind, Feature::Lake(_))
            } else {
                decorate && !matches!(placed.step, 3 | 4) && placed.biomes[biome]
            };
            // Village feature pieces still need access to compiled tree and
            // plant providers when the biome has no ambient decorations.
            placed.biomes.fill(false);
            if active {
                let next = &mut indices[placed.step as usize];
                placed.index = *next;
                *next += 1;
                placed.biomes[biome] = true;
            }
        }
        let mut add = |layer| {
            let mut biomes = vec![false; self.0.biome_count];
            biomes[biome] = true;
            self.0.features.push(Placed {
                name: String::new(),
                step: 10,
                index: indices[10],
                biomes,
                count: Count::Fixed(1),
                placement: Placement::ChunkOrigin,
                kind: Feature::Flat(layer),
            });
            indices[10] += 1;
        };
        if platform {
            let state = |id| {
                registry
                    .default_block_state(id)
                    .ok_or_else(|| invalid("missing void platform block"))
            };
            add(Layer::Platform {
                stone: state("minecraft:stone")?,
                cobble: state("minecraft:cobblestone")?,
            });
        }
        for &(offset, state) in deferred {
            add(Layer::Fill { offset, state });
        }
        Ok(())
    }
}
