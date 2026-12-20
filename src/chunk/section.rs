use super::palette::Palette;
use super::{ChunkError, field_string};
use crate::nbt::{Compound, NbtString, Tag};
use std::sync::Arc;

static EMPTY_LAYER: [u8; 2048] = [0; 2048];
const BLOCK_STATE: &str = "starlight.blocklight_state";
const SKY_STATE: &str = "starlight.skylight_state";

/// Registry names and properties remain strings. A missing modded registry
/// entry should survive a round trip without being replaced by air.
#[derive(Clone, Debug)]
pub struct BlockState {
    name: NbtString,
    // BlockState.CODEC uses a plain registry ID for a default state.
    fields: Option<Compound>,
    // Derived only. Neither palette equality nor serialization uses this.
    runtime: std::sync::OnceLock<(u64, u32)>,
}

impl PartialEq for BlockState {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
            && self.fields.as_ref().filter(|f| f.len() > 1)
                == other.fields.as_ref().filter(|f| f.len() > 1)
    }
}

impl Eq for BlockState {}

impl BlockState {
    pub fn new(name: impl Into<NbtString>) -> Self {
        Self {
            name: name.into(),
            fields: None,
            runtime: Default::default(),
        }
    }

    pub fn from_nbt(fields: Compound) -> Result<Self, ChunkError> {
        // Preserve the spelling of older named palettes. DataFixer migration
        // is a separate operation at the world boundary.
        let (key, properties) = if fields.get("id").is_some() {
            ("id", "properties")
        } else {
            ("Name", "Properties")
        };
        let name = field_string(&fields, key)?.clone();
        if let Some(value) = fields.get(properties) {
            let Tag::Compound(values) = value else {
                return Err(ChunkError::InvalidField(properties));
            };
            if values.iter().any(|(_, tag)| !matches!(tag, Tag::String(_))) {
                return Err(ChunkError::InvalidField(properties));
            }
        }
        Ok(Self {
            name,
            fields: Some(fields),
            runtime: Default::default(),
        })
    }

    pub(crate) fn runtime_id(
        &self,
        table: u64,
        resolve: impl FnOnce() -> Option<u32>,
    ) -> Option<u32> {
        if let Some(&(cached, id)) = self.runtime.get() {
            return if cached == table { Some(id) } else { resolve() };
        }
        let id = resolve()?;
        let _ = self.runtime.set((table, id));
        Some(id)
    }

    pub fn into_tag(self) -> Tag {
        match self.fields {
            Some(fields) => Tag::Compound(fields),
            None => Tag::String(self.name),
        }
    }

    pub fn name(&self) -> &NbtString {
        &self.name
    }

    /// Change only a compatible block's identifier. Preserve the original
    /// palette spelling and fields when copper changes finish.
    pub(crate) fn with_name(mut self, name: impl Into<NbtString>) -> Self {
        self.runtime.take();
        self.name = name.into();
        if let Some(fields) = &mut self.fields {
            let key = if fields.get("id").is_some() {
                "id"
            } else {
                "Name"
            };
            fields.insert(key, Tag::String(self.name.clone()));
        }
        self
    }

    pub fn properties(&self) -> Option<&Compound> {
        let fields = self.fields.as_ref()?;
        let key = if fields.get("id").is_some() {
            "properties"
        } else {
            "Properties"
        };
        match fields.get(key)? {
            Tag::Compound(properties) => Some(properties),
            _ => None,
        }
    }

    pub fn property(&self, key: &str) -> Option<&NbtString> {
        match self.properties()?.get(key)? {
            Tag::String(value) => Some(value),
            _ => None,
        }
    }

    pub fn with_property(mut self, key: impl Into<NbtString>, value: impl Into<NbtString>) -> Self {
        self.runtime.take();
        let fields = self.fields.get_or_insert_with(|| {
            [("id", Tag::String(self.name.clone()))]
                .into_iter()
                .collect()
        });
        let property_key = if fields.get("id").is_some() {
            "properties"
        } else {
            "Properties"
        };
        let value = Tag::String(value.into());
        if let Some(Tag::Compound(properties)) = fields.get_mut(property_key) {
            properties.insert(key, value);
        } else {
            let mut properties = Compound::new();
            properties.insert(key, value);
            fields.insert(property_key, Tag::Compound(properties));
        }
        self
    }
}

#[derive(Clone, Debug)]
pub struct ChunkSection {
    y: i8,
    // Optional palettes allow light-only sections outside the build limits.
    blocks: Option<Arc<Palette<BlockState>>>,
    // Copied barrel viewers change the live palette only. Keep the exact
    // original palette (including unknown fields and unused entries) for disk.
    saved_blocks: Option<Arc<Palette<BlockState>>>,
    biomes: Option<Arc<Palette<NbtString>>>,
    fields: Arc<Compound>,
}

pub(super) fn index(x: i32, y: i32, z: i32) -> usize {
    (((y & 15) << 8) | ((z & 15) << 4) | (x & 15)) as usize
}

fn biome_index(x: i32, y: i32, z: i32) -> usize {
    (((y & 12) << 2) | (z & 12) | ((x & 12) >> 2)) as usize
}

impl ChunkSection {
    pub fn from_nbt(mut fields: Compound) -> Result<Self, ChunkError> {
        let Some(&Tag::Byte(y)) = fields.get("Y") else {
            return Err(ChunkError::InvalidField("sections[].Y"));
        };
        let blocks = Palette::take_from(&mut fields)?;
        let biomes = Palette::take_from(&mut fields)?;
        for field in ["BlockLight", "SkyLight"] {
            match fields.get(field) {
                Some(Tag::ByteArray(data)) if data.len() == 2048 => {}
                Some(Tag::ByteArray(data)) => {
                    return Err(ChunkError::DataLength {
                        field,
                        expected: 2048,
                        actual: data.len(),
                    });
                }
                None => {}
                _ => return Err(ChunkError::InvalidField(field)),
            }
        }
        Ok(Self {
            y,
            blocks: blocks.map(Arc::new),
            saved_blocks: None,
            biomes: biomes.map(Arc::new),
            fields: Arc::new(fields),
        })
    }

    pub fn into_nbt(self) -> Compound {
        let mut fields = Arc::unwrap_or_clone(self.fields);
        if let Some(blocks) = self.saved_blocks.or(self.blocks) {
            Arc::unwrap_or_clone(blocks).store(&mut fields);
        }
        if let Some(biomes) = self.biomes {
            Arc::unwrap_or_clone(biomes).store(&mut fields);
        }
        fields
    }

    pub(super) fn flat(y: i8, rows: &[&BlockState], biome: &str) -> Self {
        let mut blocks = Palette::single(rows[0].clone());
        for (row, block) in rows.iter().enumerate().skip(1) {
            if *block != rows[0] {
                for column in 0..256 {
                    blocks.set(row * 256 + column, block);
                }
            }
        }
        let mut fields = Compound::new();
        fields.insert("Y", Tag::Byte(y));
        Self {
            y,
            blocks: Some(Arc::new(blocks)),
            saved_blocks: None,
            biomes: Some(Arc::new(Palette::single(biome.into()))),
            fields: Arc::new(fields),
        }
    }

    pub(super) fn fill_missing_palettes(&mut self, air: &BlockState, biome: &str) {
        self.blocks
            .get_or_insert_with(|| Arc::new(Palette::single(air.clone())));
        self.biomes
            .get_or_insert_with(|| Arc::new(Palette::single(biome.into())));
    }

    pub(super) fn generated(
        y: i8,
        blocks: &[u32; 4096],
        biomes: &[u32; 64],
        registry: &crate::registry::RegistrySnapshot,
    ) -> Result<Self, ChunkError> {
        let blocks = Palette::indexed(blocks, |id| {
            let state = registry.block_state(id)?;
            let mut block = BlockState::new(state.name.as_str());
            if registry.default_block_state(&state.name) != Some(id) {
                for (k, v) in state.pairs() {
                    block = block.with_property(k, v);
                }
            }
            Some(block)
        })?;
        let biomes = Palette::indexed(biomes, |id| {
            registry
                .name("minecraft:worldgen/biome", id)
                .map(NbtString::from)
        })?;
        Ok(Self {
            y,
            blocks: Some(Arc::new(blocks)),
            saved_blocks: None,
            biomes: Some(Arc::new(biomes)),
            fields: Arc::new([("Y", Tag::Byte(y))].into_iter().collect()),
        })
    }

    pub(super) fn light_only(y: i8) -> Self {
        Self {
            y,
            blocks: None,
            saved_blocks: None,
            biomes: None,
            fields: Arc::new([("Y", Tag::Byte(y))].into_iter().collect()),
        }
    }

    pub fn y(&self) -> i8 {
        self.y
    }

    pub fn block_palette(&self) -> Option<&[BlockState]> {
        self.blocks.as_deref().map(Palette::entries)
    }

    pub fn biome_palette(&self) -> Option<&[NbtString]> {
        self.biomes.as_deref().map(Palette::entries)
    }

    /// The in-memory palette IDs use YZX order with X varying fastest.
    /// Serialization can renumber these IDs when compacting an edited palette.
    pub fn block_index(&self, index: usize) -> Option<usize> {
        self.blocks.as_ref()?.palette_id(index)
    }

    /// Biome indices address the 64 cells of the section's 4 by 4 by 4 grid.
    pub fn biome_index(&self, index: usize) -> Option<usize> {
        self.biomes.as_ref()?.palette_id(index)
    }

    pub fn block_at(&self, index: usize) -> Option<&BlockState> {
        self.block_palette()?.get(self.block_index(index)?)
    }

    pub fn biome_at(&self, index: usize) -> Option<&NbtString> {
        self.biome_palette()?.get(self.biome_index(index)?)
    }

    /// Bits per entry and padded longs. The words hold local palette IDs,
    /// including when the Java network representation uses global IDs.
    pub fn block_storage(&self) -> Option<(u32, &[i64])> {
        self.blocks.as_deref().map(Palette::storage)
    }

    pub fn biome_storage(&self) -> Option<(u32, &[i64])> {
        self.biomes.as_deref().map(Palette::storage)
    }

    pub fn block_light_bytes(&self) -> Option<&[u8]> {
        self.light_bytes("BlockLight")
    }

    pub fn sky_light_bytes(&self) -> Option<&[u8]> {
        self.light_bytes("SkyLight")
    }

    fn light_bytes(&self, field: &str) -> Option<&[u8]> {
        let state = if field == "SkyLight" {
            SKY_STATE
        } else {
            BLOCK_STATE
        };
        match self.fields.get(field) {
            Some(Tag::ByteArray(bytes)) => Some(bytes),
            None if self.fields.get(state) == Some(&Tag::Int(1)) => Some(&EMPTY_LAYER),
            _ => None,
        }
    }

    pub(super) fn set_light(&mut self, block: Option<Vec<u8>>, sky: Option<Vec<u8>>) -> bool {
        let mut changed = false;
        for (field, key, bytes) in [
            ("BlockLight", BLOCK_STATE, block),
            ("SkyLight", SKY_STATE, sky),
        ] {
            let Some(bytes) = bytes else {
                if self.fields.get(field).is_some() || self.fields.get(key).is_some() {
                    let fields = Arc::make_mut(&mut self.fields);
                    fields.remove(field);
                    fields.remove(key);
                    changed = true;
                }
                continue;
            };
            // SWMRNibbleArray.getSaveState collapses initialized all-zero
            // layers to uninitialized (state 1) with no byte array on disk.
            let state = if bytes == EMPTY_LAYER { 1 } else { 2 };
            if self.fields.get(key) == Some(&Tag::Int(state))
                && self.light_bytes(field) == Some(bytes.as_slice())
            {
                continue;
            }
            let fields = Arc::make_mut(&mut self.fields);
            fields.insert(key, Tag::Int(state));
            if state == 1 {
                fields.remove(field);
            } else {
                fields.insert(field, Tag::ByteArray(bytes));
            }
            changed = true;
        }
        changed
    }

    pub(crate) fn block(&self, x: i32, y: i32, z: i32) -> Option<&BlockState> {
        Some(self.blocks.as_ref()?.get(index(x, y, z)))
    }

    pub(super) fn biome(&self, x: i32, y: i32, z: i32) -> Option<&NbtString> {
        Some(self.biomes.as_ref()?.get(biome_index(x, y, z)))
    }

    pub(super) fn display_barrel(
        &mut self,
        [x, y, z]: [i32; 3],
        state: &BlockState,
    ) -> Result<BlockState, ChunkError> {
        let blocks = self
            .blocks
            .as_mut()
            .ok_or(ChunkError::MissingPalette("block_states"))?;
        let slot = index(x, y, z);
        let old = blocks.get(slot).clone();
        if *old.name() != "minecraft:barrel" || old.name() != state.name() {
            return Err(ChunkError::InvalidField("barrel"));
        }
        self.saved_blocks.get_or_insert_with(|| Arc::clone(blocks));
        if &old != state {
            Arc::make_mut(blocks).set(slot, state);
        }
        Ok(old)
    }

    pub(super) fn replace_block(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        state: &BlockState,
    ) -> Result<BlockState, ChunkError> {
        let blocks = self
            .blocks
            .as_mut()
            .ok_or(ChunkError::MissingPalette("block_states"))?;
        let slot = index(x, y, z);
        let old = blocks.get(slot).clone();
        if &old != state {
            Arc::make_mut(blocks).set(slot, state);
        }
        if let Some(saved) = &mut self.saved_blocks
            && saved.get(slot) != state
        {
            Arc::make_mut(saved).set(slot, state);
        }
        Ok(old)
    }

    pub(super) fn replace_biome(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        biome: &NbtString,
    ) -> Result<NbtString, ChunkError> {
        let biomes = self
            .biomes
            .as_mut()
            .ok_or(ChunkError::MissingPalette("biomes"))?;
        let slot = biome_index(x, y, z);
        let old = biomes.get(slot).clone();
        if &old != biome {
            Arc::make_mut(biomes).set(slot, biome);
        }
        Ok(old)
    }

    pub(super) fn light(&self, field: &str, x: i32, y: i32, z: i32) -> Option<u8> {
        let bytes = self.light_bytes(field)?;
        let slot = index(x, y, z);
        Some((bytes[slot / 2] >> (4 * (slot & 1))) & 15)
    }

    pub(super) fn invalidate_light(&mut self) {
        for field in [
            "BlockLight",
            "SkyLight",
            "starlight.blocklight_state",
            "starlight.skylight_state",
        ] {
            if self.fields.get(field).is_some() {
                Arc::make_mut(&mut self.fields).remove(field);
            }
        }
    }
}
