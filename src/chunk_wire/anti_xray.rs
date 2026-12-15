//! Capture the original palettes and let Paper rewrite the packed block words.

use super::{ChunkIds, ChunkWireError, put_varint};
use crate::chunk::{ChunkData, ChunkSection};
use crate::config::AntiXraySettings;
use crate::level::BuiltinDimension;
use crate::paper_server_runtime::antixray::{
    BitStorageWriter, BlockKind, ChunkPacketBlockControllerAntiXray, ChunkPacketInfo,
    ChunkSnapshot, Environment, Error, Palette, SECTION_VOLUME, Section, SectionPacket,
    StatePhysics,
};
use crate::protocol::varint;
use crate::registry::RegistrySnapshot;
use std::{collections::HashMap, io, num::NonZeroU32, ops::Range, sync::Arc};

/// Per-packet input captured from the dimension and recipient. Neighbors are
/// optional loaded snapshots in west, east, north, south order.
pub struct ChunkAntiXray<'a> {
    pub controller: &'a ChunkPacketBlockControllerAntiXray,
    pub dimension: BuiltinDimension,
    pub neighbors: [Option<&'a ChunkData>; 4],
    pub bypass_permission: bool,
    /// Fresh randomness for a new packet in engine modes 2 and 3.
    pub seed: NonZeroU32,
}

impl ChunkAntiXray<'_> {
    pub(super) fn environment(&self) -> Environment {
        match self.dimension {
            BuiltinDimension::Overworld => Environment::Overworld,
            BuiltinDimension::Nether => Environment::Nether,
            BuiltinDimension::End => Environment::End,
        }
    }

    pub(super) fn finish(
        &self,
        ids: &impl ChunkIds,
        chunk: &ChunkData,
        ys: Range<i32>,
        sections: Vec<Option<SectionPacket>>,
        buffer: Vec<u8>,
    ) -> Result<Vec<u8>, ChunkWireError> {
        if sections.iter().all(Option::is_none) {
            return Ok(buffer);
        }
        let pos = chunk.pos();
        // Eligible center sections are decoded from the encoded packet by
        // Paper. Capture the unencoded sections bordering each run separately.
        let center = snapshot(ids, chunk, ys.clone(), |index| {
            sections[index].is_none()
                && (index
                    .checked_sub(1)
                    .is_some_and(|prev| sections[prev].is_some())
                    || sections.get(index + 1).is_some_and(Option::is_some))
        })?;
        let mut sides = [const { Vec::new() }; 4];
        for ((slot, side), (dx, dz)) in
            sides
                .iter_mut()
                .zip(self.neighbors)
                .zip([(-1, 0), (1, 0), (0, -1), (0, 1)])
        {
            let Some(side) = side else {
                continue;
            };
            if pos.x.checked_add(dx) != Some(side.pos().x)
                || pos.z.checked_add(dz) != Some(side.pos().z)
            {
                return Err(ChunkWireError::AntiXrayNeighbor);
            }
            *slot = snapshot(ids, side, ys.clone(), |index| sections[index].is_some())?;
        }
        let center = section_refs(&center);
        let sides = sides.each_ref().map(|side| section_refs(side));
        let mut packet = ChunkPacketInfo {
            min_section_y: ys.start,
            sections,
            buffer,
        };
        self.controller.obfuscate(
            &mut packet,
            &ChunkSnapshot {
                center: &center,
                west: &sides[0],
                east: &sides[1],
                north: &sides[2],
                south: &sides[3],
            },
            self.environment(),
            self.seed,
        )?;
        Ok(packet.buffer)
    }
}

impl<'a> ChunkAntiXray<'a> {
    pub(crate) fn from_snapshots(
        controller: &'a ChunkPacketBlockControllerAntiXray,
        dimension: BuiltinDimension,
        pos: crate::region::ChunkPos,
        chunks: &'a [Arc<ChunkData>],
        bypass_permission: bool,
    ) -> io::Result<Option<Self>> {
        if !controller.should_modify(bypass_permission) {
            return Ok(None);
        }
        let neighbors = [(-1, 0), (1, 0), (0, -1), (0, 1)].map(|(dx, dz)| {
            let x = pos.x.checked_add(dx)?;
            let z = pos.z.checked_add(dz)?;
            chunks
                .iter()
                .find(|chunk| chunk.pos().x == x && chunk.pos().z == z)
                .map(AsRef::as_ref)
        });
        let seed = getrandom::u32().map_err(io::Error::other)?;
        Ok(Some(Self {
            controller,
            dimension,
            neighbors,
            bypass_permission: false,
            seed: NonZeroU32::new(seed).unwrap_or(NonZeroU32::MIN),
        }))
    }
}

fn section_refs(sections: &[Option<Box<Section>>]) -> Vec<Option<&Section>> {
    sections.iter().map(Option::as_deref).collect()
}

fn snapshot(
    ids: &impl ChunkIds,
    chunk: &ChunkData,
    ys: Range<i32>,
    needed: impl Fn(usize) -> bool,
) -> Result<Vec<Option<Box<Section>>>, ChunkWireError> {
    ys.enumerate()
        .map(|(index, y)| {
            let Some(section) = chunk.section(y).filter(|_| needed(index)) else {
                return Ok(None);
            };
            let Some(states) = section.block_palette() else {
                return Ok(None);
            };
            let palette = states
                .iter()
                .map(|state| {
                    ids.block_id(state)
                        .ok_or_else(|| ChunkWireError::UnknownBlock(state.name().to_string_lossy()))
                })
                .collect::<Result<Vec<_>, _>>()?;
            let mut cells = Box::new([palette[0]; SECTION_VOLUME]);
            if palette.len() > 1 {
                for (i, cell) in cells.iter_mut().enumerate() {
                    *cell = palette[section.block_index(i).expect("validated block palette")];
                }
            }
            Ok(Some(cells))
        })
        .collect()
}

fn word_bytes(bits: u8) -> usize {
    if bits == 0 {
        0
    } else {
        SECTION_VOLUME.div_ceil(64 / usize::from(bits)) * 8
    }
}

/// Reserve controller presets in the encoded block palette and record the
/// offset of its storage. The two counters and biome bytes remain untouched.
pub(super) fn reserve(
    out: &mut Vec<u8>,
    start: usize,
    section: Option<&ChunkSection>,
    presets: &[u32],
    registry_bits: u8,
) -> Result<Option<SectionPacket>, ChunkWireError> {
    let start = start + 4;
    if out[start - 4..start - 2] == [0, 0] {
        return Ok(None);
    }
    let original_bits = out[start];
    if original_bits > 8 {
        return Ok(Some(SectionPacket {
            bits: original_bits,
            offset: start + 1,
            palette: Palette::Global,
            has_presets: true,
        }));
    }
    let mut input = &out[start + 1..];
    let mut read = || varint(&mut input, 5).map_err(|_| Error::Truncated);
    let count = if original_bits == 0 { 1 } else { read()? };
    let mut entries = (0..count).map(|_| read()).collect::<Result<Vec<_>, _>>()?;
    let offset = out.len() - input.len();
    for &preset in presets {
        if preset >= 1u32 << registry_bits {
            return Err(ChunkWireError::InvalidRegistryWidth(registry_bits));
        }
        if !entries.contains(&preset) {
            entries.push(preset);
        }
    }
    if entries.len() == 1 {
        return Ok(None);
    }
    if entries.len() == count as usize {
        return Ok(Some(SectionPacket {
            bits: original_bits,
            offset,
            palette: Palette::Local(entries),
            has_presets: true,
        }));
    }

    let direct = entries.len() > 256;
    if direct && registry_bits <= 8 {
        return Err(ChunkWireError::InvalidRegistryWidth(registry_bits));
    }
    let bits = if direct {
        registry_bits
    } else {
        ((usize::BITS - (entries.len() - 1).leading_zeros()) as u8).max(4)
    };
    let mut storage = vec![0; word_bytes(bits)];
    if bits == original_bits {
        storage.copy_from_slice(&out[offset..offset + word_bytes(bits)]);
    } else {
        let mut writer = BitStorageWriter::new(&mut storage, bits, 0)?;
        for index in 0..SECTION_VOLUME {
            let slot = section
                .and_then(|section| section.block_index(index))
                .unwrap_or(0);
            writer.write(if direct { entries[slot] } else { slot as u32 })?;
        }
        writer.flush()?;
    }
    let biomes = out.split_off(offset + word_bytes(original_bits));
    out.truncate(start);
    out.push(bits);
    let palette = if direct {
        Palette::Global
    } else {
        put_varint(out, entries.len());
        for &id in &entries {
            put_varint(out, id as usize);
        }
        Palette::Local(entries)
    };
    let offset = out.len();
    out.extend(storage);
    out.extend(biomes);
    Ok(Some(SectionPacket {
        bits,
        offset,
        palette,
        has_presets: true,
    }))
}

impl AntiXraySettings {
    /// Resolve block families and Paper's occlusion rules from a server registry.
    pub fn registry_controller(
        &self,
        registry: &RegistrySnapshot,
    ) -> io::Result<Option<ChunkPacketBlockControllerAntiXray>> {
        if !self.enabled {
            return Ok(None);
        }
        let mut families = HashMap::<&str, Vec<u32>>::new();
        let mut physics = Vec::with_capacity(registry.block_states().len());
        for (index, state) in registry.block_states().iter().enumerate() {
            let id = index as u32;
            let name = state.name.as_str();
            let metadata = registry.block_metadata(id).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("missing Anti-Xray state metadata for {name}"),
                )
            })?;
            families.entry(name).or_default().push(id);
            physics.push(StatePhysics {
                id,
                redstone_conductor: metadata.redstone_conductor,
                excluded_conductor: matches!(
                    name,
                    "minecraft:spawner"
                        | "minecraft:barrier"
                        | "minecraft:slime_block"
                        | "minecraft:mangrove_roots"
                        | "minecraft:shulker_box"
                ) || name
                    .strip_prefix("minecraft:")
                    .is_some_and(|name| name.ends_with("_shulker_box")),
                stationary_lava: name == "minecraft:lava"
                    && state.pairs().any(|pair| pair == ("level", "0")),
            });
        }
        self.controller(
            |name| {
                let default = registry.default_block_state(name).ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("unregistered Anti-Xray block {name}"),
                    )
                })?;
                let metadata = registry
                    .block_metadata(default)
                    .expect("validated state metadata");
                Ok(BlockKind {
                    default,
                    states: &families[name],
                    air: metadata.is_air,
                    entity_block: metadata.has_block_entity,
                })
            },
            physics,
        )
    }
}
