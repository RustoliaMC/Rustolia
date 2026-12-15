use std::collections::BTreeMap;

use super::super::material::{Material, MaterialData};
use super::{Biome, BlockFace, BlockType, NamespacedKey, PistonMoveReaction};

pub type WorldId = u64;
pub type Uuid = [u8; 16];
pub type BlockPosition = [i32; 3];
pub type Vector = [f64; 3];

/// An opaque Adventure component payload, owned by the caller or host.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Component(pub String);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Location {
    pub world: Option<WorldId>,
    pub position: Vector,
    pub yaw: f32,
    pub pitch: f32,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct BlockLocation {
    pub world: WorldId,
    pub position: BlockPosition,
}
impl BlockLocation {
    pub fn relative(self, face: BlockFace, distance: i32) -> Self {
        Self {
            world: self.world,
            position: std::array::from_fn(|axis| {
                self.position[axis].wrapping_add(face.offset()[axis].wrapping_mul(distance))
            }),
        }
    }
    pub fn face(self, block: Self) -> Option<BlockFace> {
        // Bukkit's Block.getFace compares block coordinates across handles.
        BlockFace::from_offset(std::array::from_fn(|axis| {
            block.position[axis].wrapping_sub(self.position[axis])
        }))
    }
    pub fn location(self) -> Location {
        Location {
            world: Some(self.world),
            position: self.position.map(f64::from),
            yaw: 0.,
            pitch: 0.,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct BlockKey(pub i64);
impl BlockKey {
    pub const fn pack([x, y, z]: BlockPosition) -> Self {
        Self(((x as i64) & 0x7ff_ffff) | (((z as i64) & 0x7ff_ffff) << 27) | ((y as i64) << 54))
    }
    pub const fn unpack(self) -> BlockPosition {
        [
            (self.0 << 37 >> 37) as i32,
            (self.0 >> 54) as i32,
            (self.0 << 10 >> 37) as i32,
        ]
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BlockData {
    pub block_type: BlockType,
    pub properties: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Tag {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    String(String),
    Bytes(Vec<i8>),
    Ints(Vec<i32>),
    Longs(Vec<i64>),
    List(Vec<Tag>),
    Compound(BTreeMap<String, Tag>),
}
pub type PersistentData = BTreeMap<NamespacedKey, Tag>;

#[derive(Clone, Debug, PartialEq)]
pub struct ItemStack {
    pub material: Material,
    pub amount: i32,
    pub components: PersistentData,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct EntityId(pub Uuid);
pub type PlayerId = EntityId;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoundingBox {
    pub min: Vector,
    pub max: Vector,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FluidCollisionMode {
    Never,
    SourceOnly,
    Always,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayTraceResult {
    pub position: Vector,
    pub face: Option<BlockFace>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BlockSoundGroup {
    pub volume: f32,
    pub pitch: f32,
    pub break_sound: NamespacedKey,
    pub step_sound: NamespacedKey,
    pub place_sound: NamespacedKey,
    pub hit_sound: NamespacedKey,
    pub fall_sound: NamespacedKey,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BreakOptions {
    pub trigger_effect: bool,
    pub drop_experience: bool,
    pub force_effect: bool,
}

pub trait Metadatable {
    fn metadata(&self, key: &str) -> Vec<(&str, &Tag)>;
    fn set_metadata(&mut self, plugin: &str, key: &str, value: Tag);
    fn remove_metadata(&mut self, plugin: &str, key: &str);
    fn has_metadata(&self, key: &str) -> bool {
        !self.metadata(key).is_empty()
    }
}

pub trait Block: Metadatable {
    fn data(&self) -> u8;
    fn block_data(&self) -> BlockData;
    fn material(&self) -> Material;
    fn light_level(&self) -> u8;
    fn light_from_sky(&self) -> u8;
    fn light_from_blocks(&self) -> u8;
    fn locator(&self) -> BlockLocation;
    fn world(&self) -> WorldId {
        self.locator().world
    }
    fn position(&self) -> BlockPosition {
        self.locator().position
    }
    fn location(&self) -> Location {
        self.locator().location()
    }
    fn chunk(&self) -> [i32; 2] {
        let [x, _, z] = self.position();
        [x.div_euclid(16), z.div_euclid(16)]
    }
    fn block_key(&self) -> BlockKey {
        BlockKey::pack(self.position())
    }
    fn relative_at(&self, offset: BlockPosition) -> Box<dyn Block>;
    fn relative(&self, face: BlockFace, distance: i32) -> Box<dyn Block> {
        self.relative_at(face.offset().map(|step| step.wrapping_mul(distance)))
    }
    fn face(&self, block: &dyn Block) -> Option<BlockFace> {
        self.locator().face(block.locator())
    }
    fn is_valid_tool(&self, tool: &ItemStack) -> bool;
    fn set_block_data(&mut self, data: BlockData, apply_physics: bool);
    fn set_type(&mut self, material: Material, apply_physics: bool);
    fn state(&self, use_snapshot: bool) -> Box<dyn BlockState>;
    fn biome(&self) -> Biome;
    fn computed_biome(&self) -> Biome;
    fn set_biome(&mut self, biome: Biome);
    fn is_block_powered(&self) -> bool;
    fn is_block_indirectly_powered(&self) -> bool;
    fn is_block_face_powered(&self, face: BlockFace) -> bool;
    fn is_block_face_indirectly_powered(&self, face: BlockFace) -> bool;
    fn power_at(&self, face: BlockFace) -> i32;
    fn power(&self) -> i32 {
        self.power_at(BlockFace::SelfFace)
    }
    fn is_empty(&self) -> bool;
    fn is_liquid(&self) -> bool;
    fn is_buildable(&self) -> bool;
    fn is_burnable(&self) -> bool;
    fn is_replaceable(&self) -> bool;
    fn is_solid(&self) -> bool;
    fn is_collidable(&self) -> bool;
    fn temperature(&self) -> f64;
    fn humidity(&self) -> f64;
    fn piston_move_reaction(&self) -> PistonMoveReaction;
    fn break_naturally(&mut self, tool: Option<&ItemStack>, options: BreakOptions) -> bool;
    fn tick(&mut self);
    fn fluid_tick(&mut self);
    fn random_tick(&mut self);
    fn apply_bone_meal(&mut self, face: BlockFace) -> bool;
    fn drops(&self, tool: Option<&ItemStack>, entity: Option<EntityId>) -> Vec<ItemStack>;
    fn is_preferred_tool(&self, tool: &ItemStack) -> bool;
    fn break_speed(&self, player: PlayerId) -> f32;
    fn is_passable(&self) -> bool;
    fn ray_trace(
        &self,
        start: Location,
        direction: Vector,
        max_distance: f64,
        fluids: FluidCollisionMode,
    ) -> Option<RayTraceResult>;
    fn bounding_box(&self) -> BoundingBox;
    fn collision_shape(&self) -> Vec<BoundingBox>;
    fn can_place(&self, data: &BlockData) -> bool;
    fn sound_group(&self) -> BlockSoundGroup;
    fn translation_key(&self) -> &str;
    fn destroy_speed(&self, item: &ItemStack, consider_enchants: bool) -> f32;
    fn is_suffocating(&self) -> bool;
}

pub trait BlockState: Metadatable {
    /// Unplaced captures may have a location but have no live block.
    fn block(&self) -> Option<Box<dyn Block>>;
    fn material_data(&self) -> MaterialData;
    fn block_data(&self) -> BlockData;
    fn copy(&self, location: Option<Location>) -> Box<dyn BlockState>;
    fn material(&self) -> Material;
    fn light_level(&self) -> Option<u8>;
    fn location(&self) -> Location;
    fn world(&self) -> Option<WorldId>;
    fn position(&self) -> BlockPosition;
    fn chunk(&self) -> Option<[i32; 2]> {
        self.world()?;
        let [x, _, z] = self.position();
        Some([x.div_euclid(16), z.div_euclid(16)])
    }
    fn set_material_data(&mut self, data: MaterialData);
    fn set_block_data(&mut self, data: BlockData);
    fn set_type(&mut self, material: Material);
    /// A detached capture returns success. For a placed capture, a change in
    /// live material prevents the update unless force is enabled.
    fn update_with(&mut self, force: bool, apply_physics: bool) -> bool;
    fn update(&mut self) -> bool {
        self.update_with(false, true)
    }
    fn raw_data(&self) -> u8;
    fn set_raw_data(&mut self, data: u8);
    fn is_placed(&self) -> bool;
    fn is_collidable(&self) -> bool;
    fn drops(&self, tool: Option<&ItemStack>, entity: Option<EntityId>) -> Vec<ItemStack>;
    fn is_suffocating(&self) -> bool;
}

pub trait TileState: BlockState {
    fn persistent_data(&self) -> &PersistentData;
    fn persistent_data_mut(&mut self) -> &mut PersistentData;
    fn is_snapshot(&self) -> bool;
}
