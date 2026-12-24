//! Modern Canvas chunk compounds. The caller owns file and compression I/O.
//! Parsing moves palette data out of NBT, retaining unrelated fields and key
//! order. No registry, block simulation, DataFixer or lighting engine is run.

mod banner;
pub use banner::{BANNER, Banner};
mod bed;
pub(crate) use bed::Bed;
mod block_entity;
pub(crate) use block_entity::{PUBLIC_BUKKIT_VALUES, command_entity_type, tile_data};
mod bookshelf;
mod command;
mod wooden_shelf;
pub use wooden_shelf::WoodenShelf;
pub(crate) mod pot;
pub use pot::Pot;
mod brewing;
mod campfire;
pub use campfire::Campfire;
pub(crate) mod catalyst;
mod chest;
mod chest_pair;
mod filled;
mod furnace;
mod gateway;
pub(crate) mod heart;
mod heightmap;
mod hive;
pub(crate) use hive::{Hive, Occupant};
pub mod hopper;
mod jukebox;
mod lectern;
mod palette;
mod piston;
pub(crate) use piston::MovingPiston;
mod music;
pub(crate) mod operator;
mod post;
mod section;
mod shrieker;
pub(crate) mod statue;
mod sulfur;
pub(crate) use music::{DAYLIGHT, skull};
mod crafter;
pub(crate) use crafter::CRAFTER;
pub use crafter::Crafter;
mod beacon;
pub(crate) use beacon::BEACON;
pub use beacon::Beacon;
pub(crate) mod brush;
mod conduit;
pub(crate) use conduit::CONDUIT;
mod sign;
mod spawner;
mod spawns {
    // Spawn checks use the scheduler status returned by ChunkData::stage.
    use crate::holder::ChunkStatus;

    include!("chunk/spawns.rs");
}
pub(crate) mod trial;
pub(crate) mod vault;
mod volume;
pub use bookshelf::{SHELF, Shelf};
pub use chest::{CHEST_SLOTS, StorageGrid};
pub use chest_pair::ChestPair;
pub use hopper::{HOPPER, Hopper};
pub(crate) use jukebox::{JUKEBOX, Jukebox};
pub use lectern::{LECTERN, Lectern};
pub use section::{BlockState, ChunkSection};
pub use sign::{HANGING_SIGN, SIGN, Sign, SignText};
pub(crate) use spawner::Spawner;

use crate::holder::ChunkStatus as HolderChunkStatus;
use crate::nbt::{Compound, NbtString, Tag};
use crate::region::ChunkPos;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

/// SharedConstants.getCurrentVersion().dataVersion() for the pinned Canvas build.
pub const DATA_VERSION: i32 = 5023;

const HEIGHTMAPS: [&str; 6] = [
    "WORLD_SURFACE_WG",
    "WORLD_SURFACE",
    "OCEAN_FLOOR_WG",
    "OCEAN_FLOOR",
    "MOTION_BLOCKING",
    "MOTION_BLOCKING_NO_LEAVES",
];

/// Moonrise SaveUtil.STARLIGHT_LIGHT_VERSION.
const LIGHT_VERSION: i32 = 11;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChunkError {
    InvalidField(&'static str),
    DuplicateSection(i8),
    MissingSection(i32),
    MissingPalette(&'static str),
    PaletteSize {
        field: &'static str,
        count: usize,
    },
    DataLength {
        field: &'static str,
        expected: usize,
        actual: usize,
    },
    PaletteIndex {
        field: &'static str,
        index: usize,
        value: usize,
    },
    OutsideChunk,
    InvalidHeight,
}

impl fmt::Display for ChunkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidField(field) => write!(f, "missing or invalid chunk field {field}"),
            Self::DuplicateSection(y) => write!(f, "duplicate chunk section at Y={y}"),
            Self::MissingSection(y) => write!(f, "no stored chunk section at Y={y}"),
            Self::MissingPalette(name) => write!(f, "section lacks {name}"),
            Self::PaletteSize { field, count } => write!(f, "invalid {field} palette size {count}"),
            Self::DataLength {
                field,
                expected,
                actual,
            } => write!(f, "{field} needs {expected} entries, got {actual}"),
            Self::PaletteIndex {
                field,
                index,
                value,
            } => write!(
                f,
                "{field} at index {index} references absent palette entry {value}"
            ),
            Self::OutsideChunk => f.write_str("coordinates belong to another chunk"),
            Self::InvalidHeight => {
                f.write_str("invalid build height, section range or heightmap value")
            }
        }
    }
}

impl std::error::Error for ChunkError {}

fn field_string<'a>(fields: &'a Compound, name: &'static str) -> Result<&'a NbtString, ChunkError> {
    match fields.get(name) {
        Some(Tag::String(value)) => Ok(value),
        _ => Err(ChunkError::InvalidField(name)),
    }
}

fn field_int(fields: &Compound, name: &'static str) -> Result<i32, ChunkError> {
    match fields.get(name) {
        Some(&Tag::Int(value)) => Ok(value),
        Some(&Tag::Short(value)) => Ok(i32::from(value)),
        Some(&Tag::Byte(value)) => Ok(i32::from(value)),
        Some(&Tag::Long(value)) => i32::try_from(value).map_err(|_| ChunkError::InvalidField(name)),
        _ => Err(ChunkError::InvalidField(name)),
    }
}

/// Ordered stages represented by the chunk's persisted generation status.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ChunkStatus {
    Empty,
    StructureStarts,
    StructureReferences,
    Biomes,
    Noise,
    Surface,
    Carvers,
    Features,
    InitializeLight,
    Light,
    Spawn,
    Full,
}

impl ChunkStatus {
    pub fn parse(status: &str) -> Option<Self> {
        Some(match status.strip_prefix("minecraft:").unwrap_or(status) {
            "empty" => Self::Empty,
            "structure_starts" => Self::StructureStarts,
            "structure_references" => Self::StructureReferences,
            "biomes" => Self::Biomes,
            "noise" => Self::Noise,
            "surface" => Self::Surface,
            // The merged terrain stage ends at the former carvers stage.
            "carvers" | "terrain" => Self::Carvers,
            "features" => Self::Features,
            "initialize_light" => Self::InitializeLight,
            "light" => Self::Light,
            "spawn" => Self::Spawn,
            "full" => Self::Full,
            _ => return None,
        })
    }

    pub fn is_at_least(self, min: Self) -> bool {
        self >= min
    }
}

#[derive(Clone, Debug)]
pub struct ChunkData {
    fields: Arc<Compound>,
    version: i32,
    pos: ChunkPos,
    min_y: i32,
    status: NbtString,
    // Section payloads are shared independently, keeping sections() a slice.
    sections: Arc<Vec<ChunkSection>>,
    by_y: Arc<BTreeMap<i8, usize>>,
    invalidated: bool,
    block_revision: u64,
    live_blocks: Option<Arc<heightmap::LiveBlocks>>,
    // Transient block-entity state carried by immutable packet snapshots.
    brush_faces: Option<Arc<std::collections::HashMap<[i32; 3], u8>>>,
}

impl ChunkData {
    pub(crate) fn persistent_data(&self) -> crate::auxiliary::PersistentData {
        crate::auxiliary::PersistentData::read(&self.fields, "ChunkBukkitValues")
    }

    pub(crate) fn set_persistent_data(&mut self, data: &crate::auxiliary::PersistentData) {
        data.write(Arc::make_mut(&mut self.fields), "ChunkBukkitValues");
    }

    /// Parse the current named-palette layout without upgrading the file's
    /// data version or resolving names against a potentially different registry.
    pub fn from_nbt(mut fields: Compound) -> Result<Self, ChunkError> {
        let version = field_int(&fields, "DataVersion")?;
        let pos = ChunkPos::new(field_int(&fields, "xPos")?, field_int(&fields, "zPos")?);
        let min_y = field_int(&fields, "yPos")?;
        let status = match fields.get("Status") {
            None => "minecraft:empty".into(),
            Some(Tag::String(value)) => value.clone(),
            _ => return Err(ChunkError::InvalidField("Status")),
        };
        // Derived heightmaps can be repaired independently of the section data.
        let raw = match fields.get_mut("sections") {
            None => Vec::new(),
            Some(Tag::List(tags)) => std::mem::take(tags),
            _ => return Err(ChunkError::InvalidField("sections")),
        };
        if raw.len() > 256 {
            return Err(ChunkError::InvalidField("sections"));
        }
        let mut sections = Vec::with_capacity(raw.len());
        let mut by_y = BTreeMap::new();
        for value in raw {
            let Tag::Compound(data) = value else {
                return Err(ChunkError::InvalidField("sections[]"));
            };
            let section = ChunkSection::from_nbt(data)?;
            if by_y.insert(section.y(), sections.len()).is_some() {
                return Err(ChunkError::DuplicateSection(section.y()));
            }
            sections.push(section);
        }
        Ok(Self {
            fields: Arc::new(fields),
            version,
            pos,
            min_y,
            status,
            sections: Arc::new(sections),
            by_y: Arc::new(by_y),
            invalidated: false,
            block_revision: 0,
            live_blocks: None,
            brush_faces: None,
        })
    }

    /// Build a disposable flat or void chunk. Layers are (thickness, state)
    /// from the bottom up. Remaining space is air. Light and height data are
    /// deliberately absent until a world computes them.
    pub fn new_flat(
        pos: ChunkPos,
        min_section_y: i32,
        section_count: u16,
        layers: &[(u16, BlockState)],
        biome: &str,
    ) -> Result<Self, ChunkError> {
        if section_count == 0
            || !(-128..=127).contains(&min_section_y)
            || min_section_y + i32::from(section_count) > 128
        {
            return Err(ChunkError::InvalidHeight);
        }
        let height = usize::from(section_count) * 16;
        let mut rows = Vec::with_capacity(height);
        for (thickness, state) in layers {
            let end = rows.len() + usize::from(*thickness);
            if end > height {
                return Err(ChunkError::InvalidHeight);
            }
            rows.resize(end, state);
        }
        let air = BlockState::new("minecraft:air");
        rows.resize(height, &air);
        let fields = [
            ("DataVersion", Tag::Int(DATA_VERSION)),
            ("xPos", Tag::Int(pos.x)),
            ("yPos", Tag::Int(min_section_y)),
            ("zPos", Tag::Int(pos.z)),
            ("LastUpdate", Tag::Long(0)),
            ("InhabitedTime", Tag::Long(0)),
            ("Status", Tag::String("minecraft:full".into())),
            ("sections", Tag::List(Vec::new())),
            ("block_entities", Tag::List(Vec::new())),
            ("block_ticks", Tag::List(Vec::new())),
            ("fluid_ticks", Tag::List(Vec::new())),
            ("PostProcessing", Tag::List(Vec::new())),
            ("structures", Tag::Compound(Compound::new())),
        ]
        .into_iter()
        .collect();
        let mut result = Self::from_nbt(fields)?;
        for (index, section_rows) in rows.as_chunks::<16>().0.iter().enumerate() {
            let y = (min_section_y + index as i32) as i8;
            Arc::make_mut(&mut result.by_y).insert(y, index);
            Arc::make_mut(&mut result.sections).push(ChunkSection::flat(y, section_rows, biome));
        }
        Ok(result)
    }

    pub fn into_nbt(self) -> Compound {
        let mut fields = Arc::unwrap_or_clone(self.fields);
        if !self.sections.is_empty() {
            let sections = Arc::unwrap_or_clone(self.sections)
                .into_iter()
                .map(|s| Tag::Compound(s.into_nbt()))
                .collect();
            fields.insert("sections", Tag::List(sections));
        }
        fields
    }

    pub fn to_nbt(&self) -> Compound {
        self.clone().into_nbt()
    }

    pub(crate) fn structure_records(&self) -> Option<&Compound> {
        match self.fields.get("structures")? {
            Tag::Compound(records) => Some(records),
            _ => None,
        }
    }

    pub fn data_version(&self) -> i32 {
        self.version
    }
    pub fn pos(&self) -> ChunkPos {
        self.pos
    }
    pub fn min_section_y(&self) -> i32 {
        self.min_y
    }
    pub fn status(&self) -> &NbtString {
        &self.status
    }

    /// Return the generation status, treating unknown values as empty.
    pub fn parsed_status(&self) -> ChunkStatus {
        ChunkStatus::parse(&self.status.to_string_lossy()).unwrap_or(ChunkStatus::Empty)
    }

    pub fn stage(&self) -> Option<HolderChunkStatus> {
        use HolderChunkStatus::*;
        let name = self.status.to_string_lossy();
        Some(match name.strip_prefix("minecraft:").unwrap_or(&name) {
            "empty" => Empty,
            "structure_starts" => StructureStarts,
            "structure_references" => StructureReferences,
            "biomes" => Biomes,
            "terrain" => Terrain,
            "features" => Features,
            "initialize_light" => InitializeLight,
            "light" => Light,
            "spawn" => Spawn,
            "full" => Full,
            _ => return None,
        })
    }

    /// Includes light-only sections and preserves the source list order.
    pub fn sections(&self) -> &[ChunkSection] {
        &self.sections
    }

    pub fn section(&self, section_y: i32) -> Option<&ChunkSection> {
        // Generated columns usually store consecutive layers in height
        // order. Sparse, light-only and out-of-order sections use the index.
        if let Some(section) = self
            .sections
            .get(section_y.wrapping_sub(self.min_y) as usize)
            && i32::from(section.y()) == section_y
        {
            return Some(section);
        }
        let index = self.by_y.get(&i8::try_from(section_y).ok()?)?;
        self.sections.get(*index)
    }

    fn contains(&self, x: i32, z: i32) -> bool {
        self.pos == ChunkPos::new(x >> 4, z >> 4)
    }

    fn at(&self, x: i32, y: i32, z: i32) -> Option<&ChunkSection> {
        if !self.contains(x, z) {
            return None;
        }
        self.section(y >> 4)
    }

    fn at_mut(&mut self, x: i32, y: i32, z: i32) -> Result<&mut ChunkSection, ChunkError> {
        if !self.contains(x, z) {
            return Err(ChunkError::OutsideChunk);
        }
        let index = i8::try_from(y >> 4)
            .ok()
            .and_then(|key| self.by_y.get(&key))
            .ok_or(ChunkError::MissingSection(y >> 4))?;
        Ok(&mut Arc::make_mut(&mut self.sections)[*index])
    }

    /// Accessors use absolute coordinates. Active chunks treat omitted
    /// sections inside the build range as air, as the wire encoder does.
    pub fn block(&self, x: i32, y: i32, z: i32) -> Option<&BlockState> {
        self.at(x, y, z)
            .and_then(|section| section.block(x, y, z))
            .or_else(|| self.implicit_air(x, y, z))
    }

    pub fn biome(&self, x: i32, y: i32, z: i32) -> Option<&NbtString> {
        self.at(x, y, z)?.biome(x, y, z)
    }

    pub fn block_light(&self, x: i32, y: i32, z: i32) -> Option<u8> {
        self.at(x, y, z)?.light("BlockLight", x, y, z)
    }

    pub fn sky_light(&self, x: i32, y: i32, z: i32) -> Option<u8> {
        self.at(x, y, z)?.light("SkyLight", x, y, z)
    }

    pub(crate) fn block_revision(&self) -> u64 {
        self.block_revision
    }

    /// Supply a complete pair of packed nibble arrays at an absolute
    /// section Y. A missing channel clears the former layer. An explicit
    /// zero-filled channel is distinct from a missing one. Manual edits
    /// cannot by themselves mark the whole chunk as correctly lit.
    pub fn set_section_light(
        &mut self,
        section_y: i32,
        block: Option<Vec<u8>>,
        sky: Option<Vec<u8>>,
    ) -> Result<bool, ChunkError> {
        let y = i8::try_from(section_y).map_err(|_| ChunkError::InvalidHeight)?;
        for (field, data) in [("BlockLight", &block), ("SkyLight", &sky)] {
            if let Some(bytes) = data
                && bytes.len() != 2048
            {
                return Err(ChunkError::DataLength {
                    field,
                    expected: 2048,
                    actual: bytes.len(),
                });
            }
        }
        let index = match self.by_y.get(&y) {
            Some(&index) => index,
            None if block.is_none() && sky.is_none() => return Ok(false),
            None => {
                let index = self.sections.len();
                Arc::make_mut(&mut self.sections).push(ChunkSection::light_only(y));
                Arc::make_mut(&mut self.by_y).insert(y, index);
                index
            }
        };
        let changed = Arc::make_mut(&mut self.sections)[index].set_light(block, sky);
        if changed {
            let fields = Arc::make_mut(&mut self.fields);
            fields.remove("isLightOn");
            fields.remove("starlight.light_version");
            self.invalidated = false;
        }
        Ok(changed)
    }

    /// Remove saved light without re-encoding the terrain or its sections.
    pub(crate) fn discard_saved_light(fields: &mut Compound) -> bool {
        let mut changed = false;
        for key in ["isLightOn", "starlight.light_version"] {
            changed |= fields.remove(key).is_some();
        }
        for key in ["sections", "Sections"] {
            if let Some(Tag::List(sections)) = fields.get_mut(key) {
                for section in sections {
                    if let Tag::Compound(section) = section {
                        for key in [
                            "BlockLight",
                            "SkyLight",
                            "starlight.blocklight_state",
                            "starlight.skylight_state",
                        ] {
                            changed |= section.remove(key).is_some();
                        }
                    }
                }
            }
        }
        if let Some(Tag::Compound(level)) = fields.get_mut("Level") {
            changed |= Self::discard_saved_light(level);
        }
        changed
    }

    pub(crate) fn is_lit(&self) -> bool {
        !self.invalidated
            && (self.fields.get("isLightOn") == Some(&Tag::Byte(1))
                || self.fields.get("starlight.light_version") == Some(&Tag::Int(LIGHT_VERSION)))
    }

    pub(crate) fn mark_lit(&mut self) -> bool {
        // SerializableChunkData.write sets isLightOn to false deliberately.
        // Canvas checks for presence and a matching version. Vanilla will
        // relight a Starlight chunk instead of trusting its sparse layers.
        let changed = self.fields.get("isLightOn") != Some(&Tag::Byte(0))
            || self.fields.get("starlight.light_version") != Some(&Tag::Int(LIGHT_VERSION));
        if changed {
            let fields = Arc::make_mut(&mut self.fields);
            fields.insert("isLightOn", Tag::Byte(0));
            fields.insert("starlight.light_version", Tag::Int(LIGHT_VERSION));
        }
        self.invalidated = false;
        changed
    }

    pub fn stored_heightmap(&self, name: &str) -> Option<&[i64]> {
        let Tag::Compound(maps) = self.fields.get("Heightmaps")? else {
            return None;
        };
        match maps.get(name)? {
            Tag::LongArray(words) => Some(words),
            _ => None,
        }
    }

    /// Java SavedTick records, relative to the save's current game time.
    pub fn block_ticks(&self) -> Result<&[Tag], ChunkError> {
        match self.fields.get("block_ticks") {
            None => Ok(&[]),
            Some(Tag::List(entries)) => Ok(entries),
            _ => Err(ChunkError::InvalidField("block_ticks")),
        }
    }

    pub(crate) fn set_block_ticks(&mut self, entries: Vec<Tag>) {
        Arc::make_mut(&mut self.fields).insert("block_ticks", Tag::List(entries));
    }

    /// The caller has checked the field and duplicates through block_ticks.
    pub(crate) fn push_block_tick(&mut self, entry: Tag) {
        match Arc::make_mut(&mut self.fields).get_mut("block_ticks") {
            Some(Tag::List(entries)) => entries.push(entry),
            None => self.set_block_ticks(vec![entry]),
            _ => unreachable!("validated block_ticks"),
        }
    }

    /// Java SavedTick records, relative to the save's current game time.
    pub fn fluid_ticks(&self) -> Result<&[Tag], ChunkError> {
        match self.fields.get("fluid_ticks") {
            None => Ok(&[]),
            Some(Tag::List(entries)) => Ok(entries),
            _ => Err(ChunkError::InvalidField("fluid_ticks")),
        }
    }

    pub(crate) fn set_fluid_ticks(&mut self, entries: Vec<Tag>) {
        Arc::make_mut(&mut self.fields).insert("fluid_ticks", Tag::List(entries));
    }

    pub fn block_entities(&self) -> Result<&[Tag], ChunkError> {
        match self.fields.get("block_entities") {
            None => Ok(&[]),
            Some(Tag::List(items)) => Ok(items),
            _ => Err(ChunkError::InvalidField("block_entities")),
        }
    }

    /// Live edits maintain the four heightmaps using the dimension and registry
    /// bound at activation. Offline edits clear built-in maps. Block entities
    /// and adjacent chunks are outside this API.
    pub fn set_block(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        state: BlockState,
    ) -> Result<BlockState, ChunkError> {
        if self.has_live_blocks()
            && self
                .at(x, y, z)
                .and_then(ChunkSection::block_palette)
                .is_none()
            && let Some(air) = self.implicit_air(x, y, z)
        {
            if &state == air {
                return Ok(air.clone());
            }
            self.materialize_section(y);
        }
        let old = self.at_mut(x, y, z)?.replace_block(x, y, z, &state)?;
        if old == state {
            return Ok(old);
        }
        if old.name() != state.name() && brush::is_brushable(&old) {
            self.set_brush_face([x, y, z], None);
        }
        self.block_revision = self.block_revision.wrapping_add(1);
        self.refresh_heightmaps([x, y, z], &state);
        if !self.invalidated {
            let fields = Arc::make_mut(&mut self.fields);
            fields.remove("isLightOn");
            fields.remove("starlight.light_version");
            for section in Arc::make_mut(&mut self.sections) {
                section.invalidate_light();
            }
            self.invalidated = true;
        }
        Ok(old)
    }

    /// Biome entries cover four blocks along each axis.
    pub fn set_biome(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        biome: impl Into<NbtString>,
    ) -> Result<NbtString, ChunkError> {
        self.at_mut(x, y, z)?.replace_biome(x, y, z, &biome.into())
    }

    /// First available absolute Y at the given column. The dimension's total
    /// build height determines the bit width and cannot be inferred from sparse
    /// sections or light-only sections.
    pub fn heightmap(
        &self,
        name: &str,
        x: i32,
        z: i32,
        height: u32,
    ) -> Result<Option<i32>, ChunkError> {
        if !self.contains(x, z) {
            return Err(ChunkError::OutsideChunk);
        }
        if height == 0 {
            return Err(ChunkError::InvalidHeight);
        }
        let Some(Tag::Compound(maps)) = self.fields.get("Heightmaps") else {
            return Ok(None);
        };
        let Some(tag) = maps.get(name) else {
            return Ok(None);
        };
        let Tag::LongArray(words) = tag else {
            return Err(ChunkError::InvalidField("Heightmaps.*"));
        };
        let bits = u32::BITS - height.leading_zeros();
        let expected = palette::word_count(bits, 256);
        if words.len() != expected {
            return Err(ChunkError::DataLength {
                field: "Heightmaps.*",
                expected,
                actual: words.len(),
            });
        }
        let index = ((z & 15) * 16 + (x & 15)) as usize;
        let offset = palette::read(words, bits, index);
        if offset > height as usize {
            return Err(ChunkError::InvalidHeight);
        }
        let absolute = i64::from(self.min_y) * 16 + offset as i64;
        Ok(Some(
            i32::try_from(absolute).map_err(|_| ChunkError::InvalidHeight)?,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunk_clone_shares_storage_and_isolates_block_edits() {
        let mut original =
            ChunkData::new_flat(ChunkPos::new(0, 0), -4, 24, &[], "minecraft:plains").unwrap();
        original.bind_live_blocks(
            crate::level::BuiltinDimension::Overworld,
            Arc::new(crate::registry::heightmap_registry()),
        );
        original
            .set_section_light(0, None, Some(vec![255; 2048]))
            .unwrap();
        let before = original.to_nbt();
        let mut edited = original.clone();

        assert!(Arc::ptr_eq(&original.fields, &edited.fields));
        assert!(Arc::ptr_eq(&original.sections, &edited.sections));
        assert!(Arc::ptr_eq(&original.by_y, &edited.by_y));
        assert!(Arc::ptr_eq(
            original.live_blocks.as_ref().unwrap(),
            edited.live_blocks.as_ref().unwrap(),
        ));

        let [x, y, z] = [1, 2, 3];
        let air = BlockState::new("minecraft:air");
        let stone = BlockState::new("minecraft:stone");
        assert_eq!(edited.set_block(x, y, z, stone.clone()).unwrap(), air);
        assert_eq!(edited.block(x, y, z), Some(&stone));
        assert_eq!(original.block(x, y, z), Some(&air));
        assert_eq!(original.to_nbt(), before);
        assert_eq!(original.block_revision(), 0);
        assert_eq!(edited.block_revision(), 1);
        assert!(!Arc::ptr_eq(&original.sections, &edited.sections));
        assert!(Arc::ptr_eq(&original.by_y, &edited.by_y));
        assert!(std::ptr::eq(
            original
                .section(1)
                .unwrap()
                .block_palette()
                .unwrap()
                .as_ptr(),
            edited.section(1).unwrap().block_palette().unwrap().as_ptr(),
        ));
    }

    #[test]
    fn chunk_status_orders_generation_stages_and_preserves_raw_names() {
        use ChunkStatus::*;
        let stages = [
            ("empty", Empty),
            ("structure_starts", StructureStarts),
            ("structure_references", StructureReferences),
            ("biomes", Biomes),
            ("noise", Noise),
            ("surface", Surface),
            ("carvers", Carvers),
            ("features", Features),
            ("initialize_light", InitializeLight),
            ("light", Light),
            ("spawn", Spawn),
            ("full", Full),
        ];
        for (index, (name, status)) in stages.into_iter().enumerate() {
            assert_eq!(ChunkStatus::parse(name), Some(status));
            assert_eq!(
                ChunkStatus::parse(&format!("minecraft:{name}")),
                Some(status)
            );
            for (min_index, (_, min)) in stages.into_iter().enumerate() {
                assert_eq!(status.is_at_least(min), index >= min_index);
            }
        }
        assert_eq!(ChunkStatus::parse("mod:full"), None);
        for (name, status) in [
            ("mod:full", Empty),
            ("terrain", Carvers),
            ("carvers", Carvers),
        ] {
            let fields: Compound = [
                ("DataVersion", Tag::Int(DATA_VERSION)),
                ("xPos", Tag::Int(0)),
                ("yPos", Tag::Int(0)),
                ("zPos", Tag::Int(0)),
                ("Status", Tag::String(name.into())),
            ]
            .into_iter()
            .collect();
            let chunk = ChunkData::from_nbt(fields.clone()).unwrap();
            assert_eq!(chunk.parsed_status(), status);
            assert_eq!(chunk.into_nbt(), fields);
        }
    }
}
