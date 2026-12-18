//! Bukkit world event payloads.

use super::{
    BoundingBox, Cancellable, Chunk, Event, EventKind, EventPayload, Handle, ItemStack, Key,
    Location,
};

java_enum!(StructureGenerateCause {
    Command => "COMMAND",
    WorldGeneration => "WORLD_GENERATION",
    Custom => "CUSTOM",
});

event!(AsyncStructureGenerateEvent: WorldEvent, async = base, cancel = none, {
    cause: StructureGenerateCause,
    structure: Handle,
    bounding_box: BoundingBox,
    chunk_x: i32,
    chunk_z: i32,
    block_transformers: Vec<(Key, Handle)>,
    entity_transformers: Vec<(Key, Handle)>,
});
impl AsyncStructureGenerateEvent {
    pub fn new(
        world: Handle,
        asynchronous: bool,
        cause: StructureGenerateCause,
        structure: Handle,
        bounding_box: BoundingBox,
        chunk_x: i32,
        chunk_z: i32,
    ) -> Self {
        Self {
            base: WorldEvent::with_async(world, asynchronous),
            cause,
            structure,
            bounding_box,
            chunk_x,
            chunk_z,
            block_transformers: Vec::new(),
            entity_transformers: Vec::new(),
        }
    }
    pub fn cause(&self) -> StructureGenerateCause {
        self.cause
    }
    pub fn structure(&self) -> Handle {
        self.structure
    }
    pub fn bounding_box(&self) -> BoundingBox {
        self.bounding_box
    }
    pub fn chunk_x(&self) -> i32 {
        self.chunk_x
    }
    pub fn chunk_z(&self) -> i32 {
        self.chunk_z
    }
    pub fn block_transformers(&self) -> &[(Key, Handle)] {
        &self.block_transformers
    }
    pub fn entity_transformers(&self) -> &[(Key, Handle)] {
        &self.entity_transformers
    }

    pub fn block_transformer(&self, key: &str) -> Option<Handle> {
        self.block_transformers
            .iter()
            .find_map(|(name, handle)| (name == key).then_some(*handle))
    }
    pub fn entity_transformer(&self, key: &str) -> Option<Handle> {
        self.entity_transformers
            .iter()
            .find_map(|(name, handle)| (name == key).then_some(*handle))
    }

    pub fn set_block_transformer(&mut self, key: Key, transformer: Handle) {
        set_transformer(&mut self.block_transformers, key, transformer);
    }
    pub fn set_entity_transformer(&mut self, key: Key, transformer: Handle) {
        set_transformer(&mut self.entity_transformers, key, transformer);
    }
    pub fn remove_block_transformer(&mut self, key: &str) {
        self.block_transformers.retain(|(name, _)| name != key);
    }
    pub fn remove_entity_transformer(&mut self, key: &str) {
        self.entity_transformers.retain(|(name, _)| name != key);
    }
    pub fn clear_block_transformers(&mut self) {
        self.block_transformers.clear();
    }
    pub fn clear_entity_transformers(&mut self) {
        self.entity_transformers.clear();
    }
}

event!(AsyncStructureSpawnEvent: WorldEvent, async = base, cancel = yes(flag), {
    structure: Handle,
    bounding_box: BoundingBox,
    chunk_x: i32,
    chunk_z: i32,
    cancelled: bool,
});
impl AsyncStructureSpawnEvent {
    pub fn new(
        world: Handle,
        structure: Handle,
        bounding_box: BoundingBox,
        chunk_x: i32,
        chunk_z: i32,
    ) -> Self {
        Self {
            base: WorldEvent::with_async(world, true),
            structure,
            bounding_box,
            chunk_x,
            chunk_z,
            cancelled: false,
        }
    }
    pub fn structure(&self) -> Handle {
        self.structure
    }
    pub fn bounding_box(&self) -> BoundingBox {
        self.bounding_box
    }
    pub fn chunk_x(&self) -> i32 {
        self.chunk_x
    }
    pub fn chunk_z(&self) -> i32 {
        self.chunk_z
    }
}

event!(ChunkEvent: WorldEvent, async = base, cancel = none, {
    chunk: Chunk,
});
impl ChunkEvent {
    pub(crate) fn new(chunk: Chunk) -> Self {
        Self {
            base: WorldEvent::new(chunk.world),
            chunk,
        }
    }
    pub fn chunk(&self) -> Chunk {
        self.chunk
    }
}

event!(ChunkLoadEvent: ChunkEvent, async = base, cancel = none, {
    new_chunk: bool,
});
impl ChunkLoadEvent {
    pub fn new(chunk: Chunk, new_chunk: bool) -> Self {
        Self {
            base: ChunkEvent::new(chunk),
            new_chunk,
        }
    }
    pub fn is_new_chunk(&self) -> bool {
        self.new_chunk
    }
}

event!(ChunkPopulateEvent: ChunkEvent, async = base, cancel = none, {
});
impl ChunkPopulateEvent {
    pub fn new(chunk: Chunk) -> Self {
        Self {
            base: ChunkEvent::new(chunk),
        }
    }
}

event!(ChunkUnloadEvent: ChunkEvent, async = base, cancel = none, {
    save_chunk: bool,
});
impl ChunkUnloadEvent {
    pub fn with_save(chunk: Chunk, save: bool) -> Self {
        Self {
            base: ChunkEvent::new(chunk),
            save_chunk: save,
        }
    }
    pub fn is_save_chunk(&self) -> bool {
        self.save_chunk
    }
    pub fn set_save_chunk(&mut self, value: bool) {
        self.save_chunk = value;
    }
    pub fn new(chunk: Chunk) -> Self {
        Self::with_save(chunk, true)
    }
}

event!(EntitiesLoadEvent: ChunkEvent, async = base, cancel = none, {
    entities: Vec<Handle>,
});
impl EntitiesLoadEvent {
    pub fn new(chunk: Chunk, entities: Vec<Handle>) -> Self {
        Self {
            base: ChunkEvent::new(chunk),
            entities,
        }
    }
    pub fn entities(&self) -> &[Handle] {
        &self.entities
    }
}

event!(EntitiesUnloadEvent: ChunkEvent, async = base, cancel = none, {
    entities: Vec<Handle>,
});
impl EntitiesUnloadEvent {
    pub fn new(chunk: Chunk, entities: Vec<Handle>) -> Self {
        Self {
            base: ChunkEvent::new(chunk),
            entities,
        }
    }
    pub fn entities(&self) -> &[Handle] {
        &self.entities
    }
}

event!(LootGenerateEvent: WorldEvent, async = base, cancel = yes(flag), {
    entity: Option<Handle>,
    inventory_holder: Option<Handle>,
    loot_table: Handle,
    loot_context: Handle,
    loot: Vec<ItemStack>,
    plugin: bool,
    cancelled: bool,
});
impl LootGenerateEvent {
    pub fn new(
        world: Handle,
        entity: Option<Handle>,
        inventory_holder: Option<Handle>,
        loot_table: Handle,
        loot_context: Handle,
        items: Vec<ItemStack>,
        plugin: bool,
    ) -> Self {
        Self {
            base: WorldEvent::new(world),
            entity,
            inventory_holder,
            loot_table,
            loot_context,
            loot: items,
            plugin,
            cancelled: false,
        }
    }
    pub fn entity(&self) -> Option<Handle> {
        self.entity
    }
    pub fn inventory_holder(&self) -> Option<Handle> {
        self.inventory_holder
    }
    pub fn loot_table(&self) -> Handle {
        self.loot_table
    }
    pub fn loot_context(&self) -> Handle {
        self.loot_context
    }
    pub fn loot(&self) -> &[ItemStack] {
        &self.loot
    }
    pub fn loot_mut(&mut self) -> &mut Vec<ItemStack> {
        &mut self.loot
    }
    pub fn is_plugin(&self) -> bool {
        self.plugin
    }
    pub fn set_loot(&mut self, loot: Vec<ItemStack>) {
        self.loot = loot;
    }
}

event!(SpawnChangeEvent: WorldEvent, async = base, cancel = none, {
    previous_location: Location,
});
impl SpawnChangeEvent {
    pub fn new(world: Handle, previous_location: Location) -> Self {
        Self {
            base: WorldEvent::new(world),
            previous_location,
        }
    }
    pub fn previous_location(&self) -> Location {
        self.previous_location
    }
}

event!(WorldEvent, async = field, cancel = none, {
    world: Handle,
    asynchronous: bool,
});
impl WorldEvent {
    pub fn world(&self) -> Handle {
        self.world
    }
    pub(crate) fn new(world: Handle) -> Self {
        Self::with_async(world, false)
    }
    pub(crate) fn with_async(world: Handle, asynchronous: bool) -> Self {
        Self {
            world,
            asynchronous,
        }
    }
}

event!(WorldSaveEvent: WorldEvent, async = base, cancel = none, {
});
impl WorldSaveEvent {
    pub fn new(world: Handle) -> Self {
        Self {
            base: WorldEvent::new(world),
        }
    }
}

event!(WorldUnloadEvent: WorldEvent, async = base, cancel = yes(flag), {
    cancelled: bool,
});
impl WorldUnloadEvent {
    pub fn new(world: Handle) -> Self {
        Self {
            base: WorldEvent::new(world),
            cancelled: false,
        }
    }
}

// Overwriting a key retains its position in Paper's LinkedHashMap.
fn set_transformer(entries: &mut Vec<(Key, Handle)>, key: Key, transformer: Handle) {
    if let Some((_, existing)) = entries.iter_mut().find(|(name, _)| name == &key) {
        *existing = transformer;
    } else {
        entries.push((key, transformer));
    }
}
