use super::{ChunkIds, ChunkWireError, put_varint};
use crate::chunk::{BlockState, ChunkData, ChunkSection};
use crate::nbt::NbtString;
use crate::worldgen_core::heightmap::{HeightmapType, Opacity};

// The only Heightmap.Types with CLIENT usage, in enum order.
const HEIGHTMAPS: [(usize, &str); 3] = [
    (1, "WORLD_SURFACE"),
    (4, "MOTION_BLOCKING"),
    (5, "MOTION_BLOCKING_NO_LEAVES"),
];

pub(super) struct Heightmaps([[u16; 256]; 3]);

impl Default for Heightmaps {
    fn default() -> Self {
        Self([[0; 256]; 3])
    }
}

impl Heightmaps {
    pub(super) fn write(&self, out: &mut Vec<u8>, chunk: &ChunkData, height: u32) {
        let bits = (u32::BITS - height.leading_zeros()) as usize;
        let per_word = 64 / bits;
        let count = 256usize.div_ceil(per_word);
        put_varint(out, HEIGHTMAPS.len());
        for ((id, name), calculated) in HEIGHTMAPS.into_iter().zip(&self.0) {
            put_varint(out, id);
            put_varint(out, count);
            let stored = chunk.stored_heightmap(name);
            let valid = stored.filter(|stored| {
                stored.len() == count
                    && (0..256).all(|i| {
                        ((stored[i / per_word] as u64 >> ((i % per_word) * bits))
                            & ((1 << bits) - 1))
                            <= u64::from(height)
                    })
            });
            if let Some(words) = valid {
                for word in words {
                    out.extend_from_slice(&word.to_be_bytes());
                }
            } else {
                pack(out, bits, 256, |i| calculated[i] as u32);
            }
        }
    }
}

fn pack(out: &mut Vec<u8>, bits: usize, count: usize, value: impl Fn(usize) -> u32) {
    let per_word = 64 / bits;
    for first in (0..count).step_by(per_word) {
        let mut word = 0u64;
        for offset in 0..per_word.min(count - first) {
            word |= u64::from(value(first + offset)) << (offset * bits);
        }
        out.extend_from_slice(&word.to_be_bytes());
    }
}

// PalettedContainer writes the width followed by either one value, a local
// palette, or direct registry IDs. Section longs are fixed-size with no prefix.
fn palette(
    out: &mut Vec<u8>,
    entries: &[u32],
    storage: (u32, &[i64]),
    width: u8,
    blocks: bool,
    index: impl Fn(usize) -> usize,
) -> Result<(), ChunkWireError> {
    let (bits, words) = storage;
    let local_limit = if blocks { 8 } else { 3 };
    if width > 31 || entries.iter().any(|&id| id >= 1u32 << width) {
        return Err(ChunkWireError::InvalidRegistryWidth(width));
    }
    if entries.len() > 1 << local_limit {
        if u32::from(width) <= local_limit {
            return Err(ChunkWireError::InvalidRegistryWidth(width));
        }
        out.push(width);
        pack(
            out,
            usize::from(width),
            if blocks { 4096 } else { 64 },
            |i| entries[index(i)],
        );
    } else {
        // A small palette may have used more bits on disk than the wire
        // format allows for local IDs.
        let wire_bits = if bits > local_limit {
            let minimum = if blocks { 4 } else { 1 };
            (usize::BITS - (entries.len() - 1).leading_zeros()).max(minimum)
        } else {
            bits
        };
        out.push(wire_bits as u8);
        if wire_bits != 0 {
            put_varint(out, entries.len());
        }
        for &id in entries {
            put_varint(out, id as usize);
        }
        if wire_bits == bits {
            for &word in words {
                out.extend_from_slice(&word.to_be_bytes());
            }
        } else {
            pack(
                out,
                wire_bits as usize,
                if blocks { 4096 } else { 64 },
                |i| index(i) as u32,
            );
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct Flags {
    nonempty: bool,
    fluid: bool,
    maps: [bool; 3],
}

impl Flags {
    fn new(state: &BlockState, ids: &impl ChunkIds) -> Self {
        let opacity = Opacity::from_block(state, ids);
        Self {
            nonempty: opacity.non_air,
            fluid: opacity.fluid,
            maps: [
                HeightmapType::WorldSurface,
                HeightmapType::MotionBlocking,
                HeightmapType::MotionBlockingNoLeaves,
            ]
            .map(|kind| opacity.matches(kind)),
        }
    }
}

pub(super) fn encode(
    out: &mut Vec<u8>,
    ids: &impl ChunkIds,
    section: Option<&ChunkSection>,
    layer: usize,
    heights: &mut Heightmaps,
) -> Result<(), ChunkWireError> {
    let mut block_ids = Vec::new();
    let mut flags = Vec::new();
    let blocks = section.and_then(ChunkSection::block_palette);
    let fallback;
    let states = if let Some(blocks) = blocks {
        blocks
    } else {
        fallback = [BlockState::new("minecraft:air")];
        &fallback
    };
    for state in states {
        block_ids.push(
            ids.block_id(state)
                .ok_or_else(|| ChunkWireError::UnknownBlock(state.name().to_string_lossy()))?,
        );
        flags.push(Flags::new(state, ids));
    }

    let block_index = |i| section.and_then(|s| s.block_index(i)).unwrap_or(0);
    let base = layer as u16 * 16;
    let (mut nonempty, mut fluids) = (0u16, 0u16);
    // Ascending sections overwrite each column with its highest match. Air
    // and other uniform sections avoid visiting all 4096 positions.
    if flags.len() == 1 {
        let entry = flags[0];
        nonempty = u16::from(entry.nonempty) * 4096;
        fluids = u16::from(entry.fluid) * 4096;
        for (map, matches) in heights.0.iter_mut().zip(entry.maps) {
            if matches {
                map.fill(base + 16);
            }
        }
    } else {
        for index in 0..4096 {
            let entry = flags[block_index(index)];
            nonempty += u16::from(entry.nonempty);
            fluids += u16::from(entry.fluid);
            for (map, matches) in heights.0.iter_mut().zip(entry.maps) {
                if matches {
                    map[index & 255] = base + (index >> 8) as u16 + 1;
                }
            }
        }
    }
    out.extend_from_slice(&nonempty.to_be_bytes());
    out.extend_from_slice(&fluids.to_be_bytes());
    let blocks = section
        .and_then(ChunkSection::block_storage)
        .unwrap_or((0, &[]));
    palette(out, &block_ids, blocks, ids.block_bits(), true, block_index)?;
    encode_biomes(out, ids, section)
}

pub(super) fn encode_biomes(
    out: &mut Vec<u8>,
    ids: &impl ChunkIds,
    section: Option<&ChunkSection>,
) -> Result<(), ChunkWireError> {
    let mut biome_ids = Vec::new();
    let fallback = [NbtString::from("minecraft:plains")];
    for biome in section
        .and_then(ChunkSection::biome_palette)
        .unwrap_or(&fallback)
    {
        let name = String::from_utf16(biome.as_utf16())
            .map_err(|_| ChunkWireError::UnknownBiome(biome.to_string_lossy()))?;
        biome_ids.push(
            ids.biome_id(&name)
                .ok_or(ChunkWireError::UnknownBiome(name))?,
        );
    }

    let biome_index = |i| section.and_then(|s| s.biome_index(i)).unwrap_or(0);
    let biomes = section
        .and_then(ChunkSection::biome_storage)
        .unwrap_or((0, &[]));
    palette(
        out,
        &biome_ids,
        biomes,
        ids.biome_bits(),
        false,
        biome_index,
    )
}
