//! Standalone NBT migrations from Canvas 26.3.
//!
//! The registry addresses individual rewrites by Java source name. Each call
//! takes a node of the specified schema reference. Save traversal and version
//! scheduling belong to the caller. Configure parameterized rules with [Options].
#![forbid(unsafe_code)]

mod chunk;
mod components;
mod entity;
mod item;
mod level;
mod mob_effect;
mod nbt;
mod registry;
mod text;
mod uuid;

pub use nbt::{Dynamic, MapTag};
pub use registry::{FIXES, Fix, find};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Target {
    Entity,
    EntityTree,
    BlockEntity,
    Player,
    ItemStack,
    ItemName,
    EntityName,
    Recipe,
    Biome,
    GameEventName,
    MultiNoiseBiomeSourceParameterList,
    BlockName,
    BlockState,
    FlatBlockState,
    DataComponents,
    Equipment,
    Chunk,
    PoiChunk,
    Level,
    LightweightLevel,
    WorldGenSettings,
    StructureFeature,
    MapData,
    MapIndex,
    Tickets,
    Spawner,
    TextComponent,
    Objective,
    Other,
}

pub type Transform = fn(&mut Dynamic);
pub type Rename = fn(&str) -> String;

/// Constructor arguments for parameterized rules. The rewrite callback
/// supplies the subclass transform or codec round trip where applicable.
/// Choice rules use the serialized id and the caller's schema reference.
/// Feature flag removal defaults to the set of flags retired by Canvas.
/// Pass a specific set to reproduce an individual registration.
#[derive(Clone, Copy, Default)]
pub struct Options<'a> {
    pub choice: Option<&'a str>,
    pub field: Option<&'a str>,
    pub new_field: Option<&'a str>,
    pub item_filter: Option<fn(&str) -> bool>,
    pub rename: Option<Rename>,
    pub variant_name: Option<fn(i32) -> String>,
    pub rewrite: Option<Transform>,
    pub remove_flags: Option<&'a [&'a str]>,
    pub clear_armor_items: bool,
    /// Supplies a profession in 0..6 when an old zombie has no valid profession.
    pub zombie_profession: Option<fn() -> i32>,
}

pub trait DataFix {
    fn name(&self) -> &'static str;
    fn targets(&self) -> &'static [Target];
    fn apply_with(&self, target: Target, tag: &mut Dynamic, options: &Options<'_>);

    fn apply(&self, target: Target, tag: &mut Dynamic) {
        self.apply_with(target, tag, &Options::default());
    }
}

#[cfg(test)]
mod tests;
