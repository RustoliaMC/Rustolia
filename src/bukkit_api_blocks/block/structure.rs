//! Structure block capture, transform choices, and usage modes.

use super::{BlockPosition, EntityId, TileState};

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum Mirror {
    #[default]
    None,
    LeftRight,
    FrontBack,
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum StructureRotation {
    #[default]
    None,
    Clockwise90,
    Clockwise180,
    Counterclockwise90,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum UsageMode {
    Save,
    Load,
    Corner,
    Data,
}

pub trait Structure: TileState {
    fn structure_name(&self) -> &str;
    fn set_structure_name(&mut self, name: String);
    fn author(&self) -> &str;
    fn set_author(&mut self, author: String);
    fn set_author_entity(&mut self, author: EntityId);
    fn relative_position(&self) -> BlockPosition;
    fn set_relative_position(&mut self, position: BlockPosition);
    fn structure_size(&self) -> BlockPosition;
    fn set_structure_size(&mut self, size: BlockPosition);
    fn mirror(&self) -> Mirror;
    fn set_mirror(&mut self, mirror: Mirror);
    fn rotation(&self) -> StructureRotation;
    fn set_rotation(&mut self, rotation: StructureRotation);
    fn usage_mode(&self) -> UsageMode;
    fn set_usage_mode(&mut self, mode: UsageMode);
    fn ignores_entities(&self) -> bool;
    fn set_ignore_entities(&mut self, ignore: bool);
    fn shows_air(&self) -> bool;
    fn set_show_air(&mut self, show: bool);
    fn is_bounding_box_visible(&self) -> bool;
    fn set_bounding_box_visible(&mut self, show: bool);
    fn integrity(&self) -> f32;
    fn set_integrity(&mut self, integrity: f32);
    fn seed(&self) -> i64;
    fn set_seed(&mut self, seed: i64);
    fn structure_metadata(&self) -> &str;
    fn set_structure_metadata(&mut self, metadata: String);
}
