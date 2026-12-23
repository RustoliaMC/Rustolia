//! Protocol 777 ClientboundLevelChunkWithLightPacket body. Framing, packet ID
//! and compression are the caller's responsibility. Block entity delivery
//! requires separate client update tags, so raw world tags are never sent.

mod anti_xray;
mod entities;
mod section;

use crate::chunk::{BlockState, ChunkData};
use crate::lighting::ChunkLight;
use crate::protocol::put_varint;
use crate::region::ChunkPos;
pub use anti_xray::ChunkAntiXray;
pub(crate) use entities::block_entity_update;
use std::fmt;

/// Resolve palette names against the recipient's runtime registries. The
/// default block predicates cover simple flat terrain. Servers with registry
/// metadata should supply their actual block tags and fluid state flags.
pub trait ChunkIds {
    /// Supply the dimension- and recipient-specific context, when enabled.
    fn anti_xray(&self, _chunk: &ChunkData) -> Option<ChunkAntiXray<'_>> {
        None
    }
    fn item_registry(&self) -> Option<&crate::registry::RegistrySnapshot> {
        None
    }
    fn block_id(&self, state: &BlockState) -> Option<u32>;
    fn block_entity_id(&self, _name: &str) -> Option<u32> {
        None
    }
    fn biome_id(&self, name: &str) -> Option<u32>;
    fn block_bits(&self) -> u8;
    fn biome_bits(&self) -> u8;

    fn is_air(&self, state: &BlockState) -> bool {
        ["minecraft:air", "minecraft:cave_air", "minecraft:void_air"]
            .iter()
            .any(|id| state.name() == id)
    }

    fn has_fluid(&self, state: &BlockState) -> bool {
        *state.name() == "minecraft:water"
            || *state.name() == "minecraft:lava"
            || state.property("waterlogged").is_some_and(|v| *v == "true")
    }

    fn blocks_motion(&self, state: &BlockState) -> bool {
        !self.is_air(state)
    }

    fn blocks_motion_no_leaves(&self, state: &BlockState) -> bool {
        self.blocks_motion(state) && !state.name().to_string_lossy().ends_with("_leaves")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lighting {
    /// Include only the stored sky and block data layers.
    Stored,
    /// Disposable flat-world lighting. All sky nibbles are 15 and all block
    /// light is empty, including the extra layer above and below the world.
    FullSky,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ChunkWireError {
    InvalidSections,
    UnknownBlock(String),
    UnknownBiome(String),
    InvalidRegistryWidth(u8),
    InvalidHeightmap(&'static str),
    BlockEntities,
    AntiXray(crate::paper_server_runtime::antixray::Error),
    AntiXrayNeighbor,
    TooLarge,
}

impl fmt::Display for ChunkWireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSections => f.write_str("chunk sections do not fit the dimension"),
            Self::UnknownBlock(name) => write!(f, "unregistered block state {name}"),
            Self::UnknownBiome(name) => write!(f, "unregistered biome {name}"),
            Self::InvalidRegistryWidth(bits) => write!(f, "invalid global registry width {bits}"),
            Self::InvalidHeightmap(name) => write!(f, "invalid client heightmap {name}"),
            Self::BlockEntities => f.write_str("chunk requires block entity update tags"),
            Self::AntiXray(error) => write!(f, "invalid Anti-Xray section storage: {error:?}"),
            Self::AntiXrayNeighbor => {
                f.write_str("Anti-Xray neighbor is outside its expected chunk position")
            }
            Self::TooLarge => f.write_str("section payload exceeds the two MiB protocol limit"),
        }
    }
}

impl std::error::Error for ChunkWireError {}

impl From<crate::paper_server_runtime::antixray::Error> for ChunkWireError {
    fn from(value: crate::paper_server_runtime::antixray::Error) -> Self {
        Self::AntiXray(value)
    }
}

impl From<ChunkWireError> for std::io::Error {
    fn from(value: ChunkWireError) -> Self {
        Self::new(std::io::ErrorKind::InvalidData, value)
    }
}

/// ClientboundChunksBiomesPacket contains just the section palettes,
/// prefixed by a packed chunk coordinate and their combined byte length.
pub(crate) fn biome_updates(
    chunks: &[std::sync::Arc<ChunkData>],
    ids: &impl ChunkIds,
    section_count: u16,
) -> Result<Vec<u8>, ChunkWireError> {
    let mut out = Vec::new();
    let mut data = Vec::new();
    put_varint(&mut out, chunks.len());
    for chunk in chunks {
        data.clear();
        let bottom = chunk.min_section_y();
        for y in bottom..bottom + i32::from(section_count) {
            section::encode_biomes(&mut data, ids, chunk.section(y))?;
        }
        if data.len() > 2 * 1024 * 1024 {
            return Err(ChunkWireError::TooLarge);
        }
        out.extend_from_slice(&chunk.pos().packed().to_be_bytes());
        put_varint(&mut out, data.len());
        out.extend_from_slice(&data);
    }
    Ok(out)
}

/// Use the highest stored block or biome section as the dimension top. For
/// sparse worlds supply the actual dimension height to encode_chunk_with.
pub fn encode_chunk(chunk: &ChunkData, ids: &impl ChunkIds) -> Result<Vec<u8>, ChunkWireError> {
    let top = chunk
        .sections()
        .iter()
        .filter(|s| s.block_palette().is_some() || s.biome_palette().is_some())
        .map(|s| i32::from(s.y()))
        .max()
        .ok_or(ChunkWireError::InvalidSections)?;
    let count = (top + 1)
        .checked_sub(chunk.min_section_y())
        .and_then(|c| u16::try_from(c).ok())
        .ok_or(ChunkWireError::InvalidSections)?;
    encode_chunk_with(chunk, ids, count, Lighting::Stored)
}

/// Encode the section range beginning at the chunk's yPos. Empty sections
/// inherit the PalettedContainerFactory defaults of air and plains.
pub fn encode_chunk_with(
    chunk: &ChunkData,
    ids: &impl ChunkIds,
    section_count: u16,
    lighting: Lighting,
) -> Result<Vec<u8>, ChunkWireError> {
    encode_chunk_with_anti_xray(chunk, ids, section_count, lighting, ids.anti_xray(chunk))
}

/// Initial level chunk and ordered BlockEntityData bodies, before framing.
#[derive(Default)]
pub struct ChunkPackets {
    pub initial: Vec<u8>,
    pub updates: Vec<Vec<u8>>,
}

/// Encode with an explicit world and recipient context. Servers can pass the
/// same registry to every dimension and use a different controller per world.
pub fn encode_chunk_with_anti_xray(
    chunk: &ChunkData,
    ids: &impl ChunkIds,
    section_count: u16,
    lighting: Lighting,
    anti_xray: Option<ChunkAntiXray<'_>>,
) -> Result<Vec<u8>, ChunkWireError> {
    Ok(encode_chunk_packets(chunk, ids, section_count, lighting, anti_xray)?.initial)
}

/// Use this for delivery so overflow updates follow the initial packet.
pub fn encode_chunk_packets(
    chunk: &ChunkData,
    ids: &impl ChunkIds,
    section_count: u16,
    lighting: Lighting,
    anti_xray: Option<ChunkAntiXray<'_>>,
) -> Result<ChunkPackets, ChunkWireError> {
    let mut packets = chunk_data(chunk, ids, section_count, anti_xray, 0)?;
    write_lighting(&mut packets.initial, chunk, section_count, lighting);
    Ok(packets)
}

fn chunk_data(
    chunk: &ChunkData,
    ids: &impl ChunkIds,
    section_count: u16,
    anti_xray: Option<ChunkAntiXray<'_>>,
    light_len: usize,
) -> Result<ChunkPackets, ChunkWireError> {
    let bottom = chunk.min_section_y();
    if section_count == 0
        || !(-128..=127).contains(&bottom)
        || bottom + i32::from(section_count) > 128
    {
        return Err(ChunkWireError::InvalidSections);
    }
    let range = bottom..bottom + i32::from(section_count);
    if chunk.sections().iter().any(|s| {
        !range.contains(&i32::from(s.y()))
            && (s.block_palette().is_some() || s.biome_palette().is_some())
    }) {
        return Err(ChunkWireError::InvalidSections);
    }
    let mut sections = Vec::new();
    let mut maps = section::Heightmaps::default();
    let anti_xray =
        anti_xray.filter(|context| context.controller.should_modify(context.bypass_permission));
    let mut packets = Vec::new();
    for (index, y) in range.clone().enumerate() {
        let start = sections.len();
        let section = chunk.section(y);
        section::encode(&mut sections, ids, section, index, &mut maps)?;
        if let Some(context) = &anti_xray {
            let metadata = context
                .controller
                .preset_states(context.environment(), y)
                .map(|presets| {
                    anti_xray::reserve(&mut sections, start, section, presets, ids.block_bits())
                })
                .transpose()?
                .flatten();
            packets.push(metadata);
        }
        if sections.len() > 2 * 1024 * 1024 {
            return Err(ChunkWireError::TooLarge);
        }
    }
    if let Some(context) = anti_xray {
        sections = context.finish(ids, chunk, range, packets, sections)?;
    }
    let mut out = Vec::new();
    out.extend_from_slice(&chunk.pos().x.to_be_bytes());
    out.extend_from_slice(&chunk.pos().z.to_be_bytes());
    maps.write(&mut out, chunk, u32::from(section_count) * 16);
    // Reserve the section and light bodies together. Leave room for the
    // section length and block entity count VarInts.
    out.reserve(sections.len() + light_len + 10);
    bytes(&mut out, &sections);
    let mut result = ChunkPackets {
        initial: out,
        updates: Vec::new(),
    };
    entities::append(&mut result, chunk, ids, section_count, *entities::BLOCK_ENTITY_LIMIT)?;
    Ok(result)
}

/// ClientboundLightUpdatePacket body. Chunk coordinates here are signed
/// VarInts, unlike the fixed width fields in the initial chunk packet.
pub fn encode_light_update(
    chunk: &ChunkData,
    section_count: u16,
) -> Result<Vec<u8>, ChunkWireError> {
    let bottom = chunk.min_section_y();
    if section_count == 0
        || !(-128..=127).contains(&bottom)
        || bottom + i32::from(section_count) > 128
    {
        return Err(ChunkWireError::InvalidSections);
    }
    let mut out = light_position(chunk.pos());
    write_lighting(&mut out, chunk, section_count, Lighting::Stored);
    Ok(out)
}

fn light_position(pos: ChunkPos) -> Vec<u8> {
    let mut out = Vec::new();
    for coord in [pos.x, pos.z] {
        put_varint(&mut out, coord as u32 as usize);
    }
    out
}

/// Both chunk delivery and later updates use the same light masks and arrays.
/// Build them directly from the computed layers, leaving the save untouched.
pub(crate) struct LightPacket {
    pos: ChunkPos,
    count: u16,
    offset: usize,
    pub(crate) update: Vec<u8>,
}

impl LightPacket {
    pub(crate) fn new(light: &ChunkLight) -> Self {
        Self::from_layers(light.pos(), light.layers())
    }

    pub(crate) fn from_layers<'a>(
        pos: ChunkPos,
        layers: impl ExactSizeIterator<Item = (Option<&'a [u8]>, Option<&'a [u8]>)>,
    ) -> Self {
        let mut update = light_position(pos);
        let offset = update.len();
        let count = (layers.len() - 2) as u16;
        write_layers(&mut update, layers);
        Self {
            pos,
            count,
            offset,
            update,
        }
    }

    #[cfg(test)]
    pub(crate) fn chunk(
        &self,
        chunk: &ChunkData,
        ids: &impl ChunkIds,
    ) -> Result<Vec<u8>, ChunkWireError> {
        Ok(self.chunk_with_anti_xray(chunk, ids, ids.anti_xray(chunk))?.initial)
    }

    pub(crate) fn chunk_with_anti_xray(
        &self,
        chunk: &ChunkData,
        ids: &impl ChunkIds,
        anti_xray: Option<ChunkAntiXray<'_>>,
    ) -> Result<ChunkPackets, ChunkWireError> {
        if self.pos != chunk.pos() {
            return Err(ChunkWireError::InvalidSections);
        }
        let light = self.chunk_layers();
        let mut out = chunk_data(chunk, ids, self.count, anti_xray, light.len())?;
        out.initial.extend_from_slice(light);
        Ok(out)
    }

    pub(crate) fn chunk_layers(&self) -> &[u8] {
        &self.update[self.offset..]
    }
}

fn bytes(out: &mut Vec<u8>, value: &[u8]) {
    put_varint(out, value.len());
    out.extend_from_slice(value);
}

// ByteBufCodecs.BIT_SET uses BitSet.toByteArray(), low bit first, with no
// zero bytes after the most significant set bit.
fn mark(mask: &mut Vec<u8>, index: usize) {
    mask.resize(index / 8 + 1, 0);
    mask[index / 8] |= 1 << (index % 8);
}

fn write_lighting(out: &mut Vec<u8>, chunk: &ChunkData, section_count: u16, lighting: Lighting) {
    let layers = (0..i32::from(section_count) + 2).map(|i| {
        if lighting == Lighting::FullSky {
            return (Some(&[0xff; 2048][..]), Some(&[][..]));
        }
        let Some(section) = chunk.section(chunk.min_section_y() - 1 + i) else {
            return (None, None);
        };
        (section.sky_light_bytes(), section.block_light_bytes())
    });
    write_layers(out, layers);
}

fn write_layers<'a>(
    out: &mut Vec<u8>,
    layers: impl Iterator<Item = (Option<&'a [u8]>, Option<&'a [u8]>)>,
) {
    let mut sky = Vec::new();
    let mut block = Vec::new();
    let mut sky_data = Vec::new();
    let mut block_data = Vec::new();
    let mut empty_block = Vec::new();
    let mut empty_sky = Vec::new();
    for (i, (sky_light, block_light)) in layers.enumerate() {
        if let Some(layer) = sky_light {
            if layer.iter().all(|&b| b == 0) {
                mark(&mut empty_sky, i);
            } else {
                mark(&mut sky, i);
                sky_data.push(layer);
            }
        }
        if let Some(layer) = block_light {
            if layer.iter().all(|&b| b == 0) {
                mark(&mut empty_block, i);
            } else {
                mark(&mut block, i);
                block_data.push(layer);
            }
        }
    }
    bytes(out, &sky);
    bytes(out, &block);
    bytes(out, &empty_sky);
    bytes(out, &empty_block);
    for layers in [sky_data, block_data] {
        put_varint(out, layers.len());
        for layer in layers {
            bytes(out, layer);
        }
    }
}
