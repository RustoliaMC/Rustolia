//! `org.bukkit.structure` structure contracts.
//!
//! [`Structure`] is a saved multi-palette structure with entities; the
//! world/placement operations are host-supplied, so the pure structure queries
//! are modelled. [`StructureManager`] is the registry of structures keyed by
//! [`NamespacedKey`](crate::bukkit_api_misc::persistence::NamespacedKey).

/// `Palette`: one block palette inside a structure. Blocks are opaque
/// `BlockState` identifiers (block-state string ids).
pub trait Palette {
    fn blocks(&self) -> &[String];
    fn block_count(&self) -> usize {
        self.blocks().len()
    }
}

/// `Structure`: a stored structure of size, palettes and entities.
pub trait Structure {
    /// The structure size as `(x, y, z)`.
    fn size(&self) -> (i32, i32, i32);
    fn palette_count(&self) -> usize;
    fn entity_count(&self) -> usize;
}

/// `StructureManager`: loads, registers and saves structures. Structures and
/// files are host objects, so the registry operations are trait methods keyed
/// by a namespaced key string (`namespace:key`).
pub trait StructureManager {
    /// `getStructures`: the registered structure keys.
    fn structure_keys(&self) -> Vec<String>;
    /// `getStructure`: the structure for `key`, if registered.
    fn get_structure(&self, key: &str) -> Option<&dyn Structure>;
    /// `registerStructure`: register `structure`, returning the prior one.
    fn register_structure(
        &mut self,
        key: &str,
        structure: Box<dyn Structure>,
    ) -> Option<Box<dyn Structure>>;
    /// `unregisterStructure`: remove a registration, returning it.
    fn unregister_structure(&mut self, key: &str) -> Option<Box<dyn Structure>>;
    /// `createStructure`: a fresh empty structure.
    fn create_structure(&self) -> Box<dyn Structure>;
}
