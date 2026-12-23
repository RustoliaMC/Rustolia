//! Barrels, shulker boxes and ordinary chest block entities use ContainerHelper with ItemStackWithSlot.CODEC.
//! Preserve unrelated block entities, custom chest fields and component data.
//! A stack with fields the inventory cannot carry must stay on disk unchanged.
use super::{BlockState, ChunkData};
use crate::command_args::item::{codec_json, prototype};
use crate::components::predicates::{
    CustomDataPredicate, DataComponentPredicate, ItemPredicate, RegistryContext, SinglePredicate,
};
use crate::components::{
    DataComponentExactPredicate, DataComponentGetter, DataComponentMap, SavedComponents,
};
use crate::loot::treasure::ChestRoll;
use crate::menu;
use crate::nbt::{Compound, Tag};
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use std::io;
use std::sync::Arc;

pub const CHEST_SLOTS: usize = 27;
const CHEST: &str = "minecraft:chest";
const BARREL: &str = "minecraft:barrel";
const SHULKER: &str = "minecraft:shulker_box";
const DISPENSER: &str = "minecraft:dispenser";
const DROPPER: &str = "minecraft:dropper";

/// Fixed-size generic storage. Layout is determined by the block and
/// configuration, never by the number of occupied slots in the NBT.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StorageGrid {
    kind: &'static str,
    paired: bool,
    rows: u8,
}

pub(super) fn validate(item: &Item, registry: &RegistrySnapshot) -> io::Result<()> {
    let meta = item
        .metadata(registry)
        .ok_or_else(|| invalid("unknown container item"))?;
    if !meta.enabled
        || item.id == "minecraft:air"
        || !(1..=meta.max_stack_size).contains(&item.count)
        || !menu::supported_with_registry(item, registry)
    {
        return Err(invalid("unsupported container stack or components"));
    }
    if item.components().get("minecraft:damage").is_some()
        && (meta.max_damage == 0 || item.damage() > meta.max_damage)
    {
        return Err(invalid("invalid container item damage"));
    }
    Ok(())
}

pub(super) fn contents(
    entity: &Compound,
    capacity: usize,
    registry: &RegistrySnapshot,
) -> io::Result<Vec<Option<Item>>> {
    // Shelves, campfires and crafters also use this slot decoder, but
    // their writers cannot round-trip container locks.
    if !matches!(entity.get("id"), Some(Tag::String(id)) if *id == super::HOPPER)
        && lock_tag(entity)?.is_some()
    {
        return Err(invalid("unexpected lock on non-storage inventory"));
    }
    read_contents(entity, capacity, registry, false)
}

// Storage and automation retain the original lock NBT. Only a player
// opening a menu needs to supply a key.
fn lock_tag(entity: &Compound) -> io::Result<Option<&Tag>> {
    let component = match entity.get("components") {
        Some(Tag::Compound(values)) => values.get("minecraft:lock"),
        _ => None,
    };
    match (entity.get("Lock"), entity.get("lock"), component) {
        (None, None, None) => Ok(None),
        (Some(lock @ Tag::String(_)), None, None)
        | (Some(lock @ Tag::Compound(_)), None, None)
        | (None, Some(lock @ Tag::Compound(_)), None)
        | (None, None, Some(lock @ Tag::Compound(_))) => Ok(Some(lock)),
        _ => Err(invalid("invalid or conflicting container locks")),
    }
}

pub(super) fn validate_access(entity: &Compound) -> io::Result<()> {
    lock_tag(entity)?;
    if !matches!(entity.get("keepPacked"), None | Some(Tag::Byte(0)))
        || !matches!(entity.get("Paper.LootableData"), None | Some(Tag::Compound(_)))
        || entity.get("components").is_some_and(|tag| {
            !matches!(tag, Tag::Compound(values) if ["minecraft:container", "minecraft:container_loot"]
                .iter().all(|key| values.get(key).is_none()))
        })
    {
        return Err(invalid("packed or conflicting container data"));
    }
    Ok(())
}

fn lock_predicate(lock: &Tag, registry: &RegistrySnapshot) -> io::Result<ItemPredicate> {
    if let Tag::String(name) = lock {
        let mut predicate = ItemPredicate::default();
        if !name.as_utf16().is_empty() {
            predicate.components.exact =
                DataComponentExactPredicate::expect(crate::anvil::CUSTOM_NAME, lock.clone());
        }
        return Ok(predicate);
    }
    let Tag::Compound(fields) = lock else {
        return Err(invalid("invalid lock predicate"));
    };
    if fields.iter().any(|(key, _)| {
        !matches!(key.to_string_lossy().as_str(), "items" | "count" | "components" | "predicates")
    }) {
        return Err(invalid("unknown lock predicate field"));
    }

    // Keep exact component values and partial custom data in NBT so
    // comparisons distinguish numeric widths and typed arrays.
    let mut fields = fields.clone();
    let exact = fields.remove("components");
    let custom = if let Some(Tag::Compound(partial)) = fields.get_mut("predicates") {
        if partial.get("minecraft:custom_data").is_some() && partial.get("custom_data").is_some() {
            return Err(invalid("duplicate custom data predicate"));
        }
        match partial.remove("minecraft:custom_data").or_else(|| partial.remove("custom_data")) {
            Some(Tag::Compound(value)) => Some(CustomDataPredicate(value)),
            Some(value) => {
                partial.insert("minecraft:custom_data", value);
                None
            }
            None => None,
        }
    } else {
        None
    };
    let mut predicate = ItemPredicate::from_json(&codec_json(&Tag::Compound(fields), false), registry)?;
    if let Some(value) = exact {
        let Tag::Compound(values) = value else {
            return Err(invalid("invalid lock components"));
        };
        predicate.components.exact = DataComponentExactPredicate::from_nbt(&values, registry)?;
    }
    if let Some(data) = custom {
        predicate.components.partial.push(SinglePredicate {
            id: "minecraft:custom_data".into(),
            predicate: DataComponentPredicate::CustomData(data),
        });
    }
    Ok(predicate)
}

fn store_loot_table(fields: &mut Compound, roll: &ChestRoll<String>) {
    fields.insert("LootTable", Tag::String(roll.table.as_str().into()));
    if roll.seed != 0 {
        fields.insert("LootTableSeed", Tag::Long(roll.seed));
    } else {
        fields.remove("LootTableSeed");
    }
}

pub(super) fn loot_was_filled(entity: &Compound) -> bool {
    matches!(entity.get("Paper.LootableData"), Some(Tag::Compound(data))
        if matches!(data.get("lastFill"), Some(Tag::Long(time)) if *time >= 0))
}

fn read_contents(
    entity: &Compound,
    capacity: usize,
    registry: &RegistrySnapshot,
    shulker: bool,
) -> io::Result<Vec<Option<Item>>> {
    validate_access(entity)?;
    if !loot_was_filled(entity)
        && (entity.get("LootTable").is_some() || entity.get("LootTableSeed").is_some())
    {
        return Err(invalid("unresolved container loot"));
    }
    let items = match entity.get("Items") {
        Some(Tag::List(items)) => items,
        // ShulkerBoxBlockEntity passes false for alsoWhenEmpty.
        None if shulker => return Ok(vec![None; capacity]),
        _ => return Err(invalid("missing or invalid container Items list")),
    };
    if items.len() > capacity {
        return Err(invalid("too many container items"));
    }
    let mut slots = vec![None; capacity];
    for tag in items {
        let Tag::Compound(fields) = tag else {
            return Err(invalid("invalid container item compound"));
        };
        if fields.iter().any(|(key, _)| {
            !matches!(
                key.to_string_lossy().as_str(),
                "Slot" | "id" | "count" | "components"
            )
        }) {
            return Err(invalid("unrecognized container item fields"));
        }
        let index = match fields.get("Slot") {
            None => 0,
            Some(&Tag::Byte(n)) => n as u8 as usize,
            _ => return Err(invalid("invalid container item slot")),
        };
        if index >= capacity || slots[index].is_some() {
            return Err(invalid("invalid or duplicate container item slot"));
        }
        let item = Item::parse(fields)?;
        if shulker && item.is_shulker_box() {
            return Err(invalid("nested shulker box"));
        }
        validate(&item, registry)?;
        slots[index] = Some(item);
    }
    Ok(slots)
}

fn missing() -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, "missing container block entity")
}

impl StorageGrid {
    pub const SINGLE_CHEST: Self = Self {
        kind: CHEST,
        paired: false,
        rows: 3,
    };

    // Trapped chests have a distinct block entity id, even though the
    // inventory layout and double-container order match a normal chest.
    pub(super) fn chest_grid(material: &str, paired: bool) -> Self {
        let mut grid = if paired {
            Self::CHEST_HALF
        } else {
            Self::SINGLE_CHEST
        };
        if material == super::chest_pair::TRAPPED {
            grid.kind = super::chest_pair::TRAPPED;
        }
        grid
    }

    pub(crate) fn is_trapped(self) -> bool {
        self.kind == super::chest_pair::TRAPPED
    }

    pub const SHULKER_BOX: Self = Self {
        kind: SHULKER,
        ..Self::SINGLE_CHEST
    };

    // StorageGrid counts units of nine slots. DispenserMenu arranges
    // that same range into a 3x3 square instead of a horizontal row.
    pub const DISPENSER: Self = Self {
        kind: DISPENSER,
        paired: false,
        rows: 1,
    };

    // Hopper simulates its own block entity. Use the same plugin storage
    // transaction as the other inventories while preserving its cooldown.
    pub(crate) const PLUGIN_HOPPER: Self = Self {
        kind: super::HOPPER,
        paired: false,
        rows: 0,
    };

    pub const DROPPER: Self = Self {
        kind: DROPPER,
        ..Self::DISPENSER
    };

    pub(crate) fn dispenser_item(name: &str) -> bool {
        matches!(name, DISPENSER | DROPPER)
    }

    pub(crate) fn is_dispenser_menu(self) -> bool {
        Self::dispenser_item(self.kind)
    }

    pub(crate) fn entity_id(self) -> &'static str {
        self.kind
    }

    pub(crate) const CHEST_HALF: Self = Self {
        paired: true,
        ..Self::SINGLE_CHEST
    };

    pub fn barrel(rows: u8) -> io::Result<Self> {
        if !(1..=6).contains(&rows) {
            return Err(invalid("barrel requires one to six rows"));
        }
        Ok(Self {
            kind: BARREL,
            rows,
            paired: false,
        })
    }

    pub fn for_block(block: &BlockState, barrel_rows: u8) -> Option<Self> {
        if let Some(material) = super::ChestPair::material(block) {
            let paired = match block.property("type") {
                None => false,
                Some(kind) if *kind == "single" => false,
                Some(kind) if *kind == "right" || *kind == "left" => true,
                Some(_) => return None,
            };
            Some(Self::chest_grid(material, paired))
        } else if *block.name() == BARREL {
            Self::barrel(barrel_rows).ok()
        } else if *block.name() == DISPENSER {
            Some(Self::DISPENSER)
        } else if *block.name() == DROPPER {
            Some(Self::DROPPER)
        } else if block.name().as_utf16().last() == Some(&u16::from(b'x'))
            && Item::shulker_box_id(&block.name().to_string_lossy())
        {
            Some(Self::SHULKER_BOX)
        } else {
            None
        }
    }

    pub fn rows(self) -> u8 {
        self.rows
    }
    pub fn capacity(self) -> usize {
        if self == Self::PLUGIN_HOPPER {
            return 5;
        }
        usize::from(self.rows) * 9
    }
    pub fn is_half(self) -> bool {
        self.paired
    }
    pub fn is_barrel(self) -> bool {
        self.kind == BARREL
    }

    pub fn is_shulker(self) -> bool {
        self.kind == SHULKER
    }

    fn locate(
        self,
        chunk: &ChunkData,
        [x, y, z]: [i32; 3],
    ) -> io::Result<Option<(usize, &Compound)>> {
        if self == Self::PLUGIN_HOPPER {
            return chunk.find_block_entity([x, y, z], super::HOPPER);
        }
        if chunk
            .block(x, y, z)
            .and_then(|state| Self::for_block(state, self.rows))
            != Some(self)
        {
            return Err(invalid("incorrect container type"));
        }
        // Every colour uses the same uncoloured block entity ID.
        chunk.find_block_entity_id([x, y, z], self.kind)
    }

    pub(crate) fn loot_metadata(
        self,
        chunk: &ChunkData,
        pos: [i32; 3],
    ) -> io::Result<Option<&Compound>> {
        Ok(self.locate(chunk, pos)?.and_then(|(_, fields)| {
            match fields.get("Paper.LootableData") {
                Some(Tag::Compound(data)) => Some(data),
                _ => None,
            }
        }))
    }

    pub(crate) fn record_loot_fill(
        self,
        chunk: &mut ChunkData,
        pos: [i32; 3],
        roll: &ChestRoll<String>,
        metadata: Compound,
    ) -> io::Result<()> {
        let (_, fields) = self.locate(chunk, pos)?.ok_or_else(missing)?;
        let mut fields = fields.clone();
        store_loot_table(&mut fields, roll);
        fields.insert("Paper.LootableData", Tag::Compound(metadata));
        chunk.replace_tile_record(pos, self.kind, fields)
    }

    pub(crate) fn set_pending_loot(
        self,
        chunk: &mut ChunkData,
        pos: [i32; 3],
        roll: &ChestRoll<String>,
    ) -> io::Result<()> {
        let (_, fields) = self.locate(chunk, pos)?.ok_or_else(missing)?;
        let mut fields = fields.clone();
        store_loot_table(&mut fields, roll);
        chunk.replace_tile_record(pos, self.kind, fields)
    }

    pub(crate) fn lock<'a>(self, chunk: &'a ChunkData, pos: [i32; 3]) -> io::Result<Option<&'a Tag>> {
        let (_, entity) = self.locate(chunk, pos)?.ok_or_else(missing)?;
        lock_tag(entity)
    }

    pub(crate) fn unlocks(
        lock: Option<&Tag>,
        key: Option<&Item>,
        spectator: bool,
        registry: &RegistrySnapshot,
        brewing: Option<&crate::brewing::Brewing>,
    ) -> bool {
        let Some(lock) = lock else { return true };
        if spectator {
            return true;
        }
        let Ok(predicate) = lock_predicate(lock, registry) else {
            return false;
        };
        let context = RegistryContext {
            registry,
            brewing,
            prototypes: &|id| prototype(id).map(|map| map as &dyn DataComponentGetter),
        };
        let empty = DataComponentMap::default();
        match key {
            None => predicate.matches_item("minecraft:air", 0, &empty, &context),
            Some(item) => predicate.matches_item(
                &item.id,
                i32::from(item.count),
                &SavedComponents::new(item.components(), prototype(&item.id).unwrap_or(&empty)),
                &context,
            ),
        }
    }

    /// Validate both the type and the component before exposing a title
    /// to a connected client. Rich text remains untouched and inaccessible.
    pub(crate) fn menu_name(self, chunk: &ChunkData, pos: [i32; 3]) -> io::Result<Option<String>> {
        let (_, fields) = self.locate(chunk, pos)?.ok_or_else(missing)?;
        super::filled::label(fields)
    }

    /// A missing block entity is distinct from an empty container.
    pub fn read(
        self,
        chunk: &ChunkData,
        pos: [i32; 3],
        registry: &RegistrySnapshot,
    ) -> io::Result<Vec<Option<Item>>> {
        if self == Self::PLUGIN_HOPPER {
            let [x, y, z] = pos;
            return Ok(chunk.hopper(x, y, z, registry)?.slots.into());
        }
        let (_, entity) = self.locate(chunk, pos)?.ok_or_else(missing)?;
        read_contents(entity, self.capacity(), registry, self.is_shulker())
    }

    pub(crate) fn loot_grid(state: &BlockState) -> Option<Self> {
        if *state.name() == super::HOPPER {
            Some(Self::PLUGIN_HOPPER)
        } else {
            Self::for_block(state, 3)
        }
    }

    fn deferred(
        self,
        chunk: &ChunkData,
        pos: [i32; 3],
    ) -> io::Result<Option<(usize, ChestRoll<String>)>> {
        let Some((index, fields)) = self.locate(chunk, pos)? else {
            return Ok(None);
        };
        let name = match fields.get("LootTable") {
            None => return Ok(None),
            Some(Tag::String(name)) => name.to_string_lossy(),
            _ => return Err(invalid("invalid container loot table")),
        };
        let table = crate::data_core::Identifier::parse(&name)?.to_string();
        let seed = match fields.get("LootTableSeed") {
            None => 0,
            Some(&Tag::Long(seed)) => seed,
            _ => return Err(invalid("invalid container loot seed")),
        };
        validate_access(fields)?;
        super::filled::label(fields)?;
        if self == Self::PLUGIN_HOPPER {
            super::Hopper::read_cooldown(fields)?;
        }
        if !loot_was_filled(fields)
            && fields
                .get("Items")
                .is_some_and(|items| !matches!(items, Tag::List(list) if list.is_empty()))
        {
            return Err(invalid("deferred container already has items"));
        }
        Ok(Some((index, ChestRoll { table, seed })))
    }

    pub(crate) fn pending_loot(
        self,
        chunk: &ChunkData,
        pos: [i32; 3],
    ) -> io::Result<Option<ChestRoll<String>>> {
        if self
            .locate(chunk, pos)?
            .is_some_and(|(_, fields)| loot_was_filled(fields))
        {
            return Ok(None);
        }
        self.saved_loot(chunk, pos)
    }

    pub(crate) fn saved_loot(
        self,
        chunk: &ChunkData,
        pos: [i32; 3],
    ) -> io::Result<Option<ChestRoll<String>>> {
        Ok(self.deferred(chunk, pos)?.map(|(_, roll)| roll))
    }

    pub(crate) fn chest_roll(
        self,
        chunk: &ChunkData,
        pos: [i32; 3],
    ) -> io::Result<Option<ChestRoll>> {
        Ok(self
            .pending_loot(chunk, pos)?
            .and_then(|roll| roll.builtin()))
    }

    /// Stage removal without sampling any loot. A cancelled break discards
    /// the edited chunk and leaves the world's random sequence untouched.
    pub(crate) fn remove_loot(
        self,
        chunk: &mut ChunkData,
        pos: [i32; 3],
    ) -> io::Result<Option<ChestRoll>> {
        if self.pending_loot(chunk, pos)?.is_none() {
            return Ok(None);
        }
        let Some((index, roll)) = self.deferred(chunk, pos)? else {
            return Ok(None);
        };
        let roll = roll
            .builtin()
            .ok_or_else(|| invalid("unsupported loot removal"))?;
        let (_, fields) = self.locate(chunk, pos)?.ok_or_else(missing)?;
        if fields.iter().any(|(key, _)| {
            !matches!(
                key.to_string_lossy().as_str(),
                "Items"
                    | "id"
                    | "x"
                    | "y"
                    | "z"
                    | "keepPacked"
                    | "components"
                    | "LootTable"
                    | "LootTableSeed"
            )
        }) || matches!(fields.get("components"), Some(Tag::Compound(values)) if !values.is_empty())
        {
            return Err(invalid("removing loot would discard custom block data"));
        }
        let Some(Tag::List(entries)) = Arc::make_mut(&mut chunk.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        entries.remove(index);
        Ok(Some(roll))
    }

    /// Commit only the exact deferred chest whose seed produced these slots.
    /// Even an empty roll consumes the table once.
    pub(crate) fn unpack_loot(
        self,
        chunk: &mut ChunkData,
        pos: [i32; 3],
        roll: &ChestRoll<String>,
        slots: &[Option<Item>],
        registry: &RegistrySnapshot,
    ) -> io::Result<bool> {
        let Some((index, current)) = self.deferred(chunk, pos)? else {
            return Ok(false);
        };
        if &current != roll {
            return Ok(false);
        }
        let items = self.encode_items(slots, registry)?;
        let Some(Tag::List(entries)) = Arc::make_mut(&mut chunk.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Tag::Compound(entity) = &mut entries[index] else {
            unreachable!()
        };
        entity.remove("LootTable");
        entity.remove("LootTableSeed");
        self.store_items(entity, items);
        Ok(true)
    }

    fn encode_items(self, slots: &[Option<Item>], registry: &RegistrySnapshot) -> io::Result<Tag> {
        if slots.len() != self.capacity() {
            return Err(invalid("container does not match its configured capacity"));
        }
        let mut items = Vec::new();
        for (index, slot) in slots.iter().enumerate() {
            if let Some(item) = slot {
                if self.is_shulker() && item.is_shulker_box() {
                    return Err(invalid("nested shulker box"));
                }
                validate(item, registry)?;
                items.push(item.compound(Some(index)));
            }
        }
        Ok(Tag::List(items))
    }

    /// Validate both inventories before changing any NBT. An out-of-range
    /// slot prevents accidental truncation after a row-count change.
    pub fn write(
        self,
        chunk: &mut ChunkData,
        pos: [i32; 3],
        slots: &[Option<Item>],
        registry: &RegistrySnapshot,
    ) -> io::Result<bool> {
        if self == Self::PLUGIN_HOPPER {
            let [x, y, z] = pos;
            let mut hopper = chunk.hopper(x, y, z, registry)?;
            if hopper.slots == slots {
                return Ok(false);
            }
            let slots: &[_; 5] = slots
                .try_into()
                .map_err(|_| invalid("expected five hopper slots"))?;
            hopper.slots.clone_from(slots);
            chunk.update_hopper(pos, &hopper, registry)?;
            return Ok(true);
        }
        if let Some((index, entity)) = self.locate(chunk, pos)? {
            if read_contents(entity, self.capacity(), registry, self.is_shulker())? == slots {
                return Ok(false);
            }
            let items = self.encode_items(slots, registry)?;
            let Some(Tag::List(entries)) =
                Arc::make_mut(&mut chunk.fields).get_mut("block_entities")
            else {
                unreachable!()
            };
            let Tag::Compound(entity) = &mut entries[index] else {
                unreachable!()
            };
            self.store_items(entity, items);
        } else {
            let items = self.encode_items(slots, registry)?;
            self.insert(chunk, pos, items, None);
        }
        Ok(true)
    }

    fn store_items(self, entity: &mut Compound, items: Tag) {
        if self.is_shulker() && matches!(&items, Tag::List(list) if list.is_empty()) {
            entity.remove("Items");
        } else {
            entity.insert("Items", items);
        }
    }

    fn insert(self, chunk: &mut ChunkData, [x, y, z]: [i32; 3], items: Tag, name: Option<Tag>) {
        let mut entity = Compound::new();
        self.store_items(&mut entity, items);
        if let Some(name) = name {
            entity.insert("CustomName", name);
        }
        entity.insert("components", Tag::Compound(Compound::new()));
        entity.insert("id", Tag::String(self.kind.into()));
        entity.insert("x", Tag::Int(x));
        entity.insert("y", Tag::Int(y));
        entity.insert("z", Tag::Int(z));
        entity.insert("keepPacked", Tag::Byte(0));
        if chunk.fields.get("block_entities").is_none() {
            Arc::make_mut(&mut chunk.fields).insert("block_entities", Tag::List(Vec::new()));
        }
        let Some(Tag::List(entries)) = Arc::make_mut(&mut chunk.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        entries.push(Tag::Compound(entity));
    }

    /// The only field rewritten while a copied box is open is Items.
    /// Require exact slot/component roundtrips and an unambiguous position.
    pub(crate) fn accepts_copied_shulker(
        self,
        chunk: &ChunkData,
        pos: [i32; 3],
        registry: &RegistrySnapshot,
    ) -> bool {
        let Some((_, root)) = chunk.copied_record(pos, registry) else {
            return false;
        };
        if !self.is_shulker() || self.menu_name(chunk, pos).is_err() {
            return false;
        }
        let Ok(slots) = self.read(chunk, pos, registry) else {
            return false;
        };
        match root.get("Items") {
            None => slots.iter().all(Option::is_none),
            Some(items) => self
                .encode_items(&slots, registry)
                .is_ok_and(|encoded| &encoded == items),
        }
    }

    /// Install a nameable, empty inventory only where no saved entry exists.
    /// Copper chest halves can change finish on joining an existing chest.
    pub(crate) fn place_named(
        self,
        chunk: &mut ChunkData,
        pos: [i32; 3],
        held: Option<&Item>,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        if self == Self::PLUGIN_HOPPER {
            if held.is_some() || chunk.find_block_entity_id(pos, super::HOPPER)?.is_some() {
                return Err(invalid("unexpected or occupied hopper"));
            }
            let [x, y, z] = pos;
            return chunk.set_hopper(x, y, z, &super::Hopper::default(), registry);
        }
        if (self.kind != CHEST
            && !self.is_trapped()
            && !self.is_dispenser_menu()
            && !self.is_barrel())
            || self.locate(chunk, pos)?.is_some()
        {
            return Err(invalid("unexpected or occupied storage block"));
        }
        let name = if let Some(item) = held {
            let name = item.custom_name();
            let [x, y, z] = pos;
            let matches = chunk.block(x, y, z).is_some_and(|state| {
                *state.name() == item.id.as_str()
                    || self.is_half()
                        && super::ChestPair::copper(&item.id)
                        && super::ChestPair::copper(&state.name().to_string_lossy())
            });
            if !matches
                || item.components().iter().any(|(key, _)| {
                    *key != Item::CONTAINER && (*key != crate::anvil::CUSTOM_NAME || name.is_none())
                })
            {
                return Err(invalid("unsupported storage item"));
            }
            menu::metadata(registry, item)?;
            name.map(|s| Tag::String(s.into()))
        } else {
            None
        };
        self.insert(chunk, pos, Tag::List(Vec::new()), name);
        Ok(())
    }

    pub(crate) fn remove_named(
        self,
        chunk: &mut ChunkData,
        pos: [i32; 3],
        registry: &RegistrySnapshot,
    ) -> io::Result<(Vec<Option<Item>>, Option<String>)> {
        if self == Self::PLUGIN_HOPPER {
            let [x, y, z] = pos;
            return Ok((chunk.remove_hopper(x, y, z, registry)?.slots.into(), None));
        }
        if self.kind != CHEST
            && !self.is_trapped()
            && !self.is_dispenser_menu()
            && !self.is_barrel()
        {
            return Err(invalid("expected a nameable storage block"));
        }
        let name = self.menu_name(chunk, pos)?;
        Ok((self.take(chunk, pos, registry, true)?, name))
    }

    /// Placement never overwrites an existing record, even an empty one.
    pub fn place_shulker(
        self,
        chunk: &mut ChunkData,
        pos: [i32; 3],
        slots: &[Option<Item>],
        name: Option<&str>,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        if !self.is_shulker() || self.locate(chunk, pos)?.is_some() {
            return Err(invalid("unexpected or occupied shulker box"));
        }
        let name = name.map(Into::into);
        if name.as_ref().is_some_and(|n| !crate::anvil::valid_name(n)) {
            return Err(invalid("invalid shulker box name"));
        }
        let items = self.encode_items(slots, registry)?;
        self.insert(chunk, pos, items, name.map(Tag::String));
        Ok(())
    }

    /// Remove the entity before replacing the block and hand the contents
    /// to the caller. Refuse a destructive removal of custom block data.
    pub fn remove(
        self,
        chunk: &mut ChunkData,
        pos: [i32; 3],
        registry: &RegistrySnapshot,
    ) -> io::Result<Vec<Option<Item>>> {
        self.take(chunk, pos, registry, false)
    }

    /// Return the name along with the slots for copying onto the dropped
    /// stack. The ordinary removal API cannot silently discard custom names.
    pub fn remove_shulker(
        self,
        chunk: &mut ChunkData,
        pos: [i32; 3],
        registry: &RegistrySnapshot,
    ) -> io::Result<(Vec<Option<Item>>, Option<String>)> {
        if !self.is_shulker() {
            return Err(invalid("expected a shulker box"));
        }
        let name = self.menu_name(chunk, pos)?;
        Ok((self.take(chunk, pos, registry, true)?, name))
    }

    fn take(
        self,
        chunk: &mut ChunkData,
        pos: [i32; 3],
        registry: &RegistrySnapshot,
        preserve_name: bool,
    ) -> io::Result<Vec<Option<Item>>> {
        let (index, entity) = self.locate(chunk, pos)?.ok_or_else(missing)?;
        let contents = read_contents(entity, self.capacity(), registry, self.is_shulker())?;
        if matches!(entity.get("components"), Some(Tag::Compound(values)) if !values.is_empty())
            || entity.iter().any(|(key, _)| {
                if preserve_name && *key == "CustomName" {
                    return false;
                }
                !matches!(
                    key.to_string_lossy().as_str(),
                    "Items"
                        | "id"
                        | "x"
                        | "y"
                        | "z"
                        | "keepPacked"
                        | "components"
                        | "Paper.LootableData"
                        | "LootTable"
                        | "LootTableSeed"
                )
            })
        {
            return Err(invalid(
                "removing the container would discard custom block data",
            ));
        }
        let Some(Tag::List(entries)) = Arc::make_mut(&mut chunk.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        entries.remove(index);
        Ok(contents)
    }
}

impl ChunkData {
    /// Publish a transient OPEN change without discarding the saved palette,
    /// light data, or heightmaps. Both barrel states have identical geometry.
    pub(crate) fn display_barrel(
        &mut self,
        pos: [i32; 3],
        state: &BlockState,
    ) -> Result<BlockState, super::ChunkError> {
        let [x, y, z] = pos;
        let old = self.at_mut(x, y, z)?.display_barrel(pos, state)?;
        if old != *state {
            self.block_revision = self.block_revision.wrapping_add(1);
        }
        Ok(old)
    }

    pub fn chest(
        &self,
        x: i32,
        y: i32,
        z: i32,
        registry: &RegistrySnapshot,
    ) -> io::Result<Vec<Option<Item>>> {
        StorageGrid::SINGLE_CHEST.read(self, [x, y, z], registry)
    }

    pub fn set_chest(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        slots: &[Option<Item>],
        registry: &RegistrySnapshot,
    ) -> io::Result<bool> {
        StorageGrid::SINGLE_CHEST.write(self, [x, y, z], slots, registry)
    }

    pub fn remove_chest(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        registry: &RegistrySnapshot,
    ) -> io::Result<Vec<Option<Item>>> {
        StorageGrid::SINGLE_CHEST.remove(self, [x, y, z], registry)
    }
}

#[test]
fn deferred_storage_revalidates_seed_locks_and_inventory_before_consuming() -> io::Result<()> {
    let registry = crate::registry::heightmap_registry();
    let pos = [1, 64, 1];
    let grid = StorageGrid::DROPPER;
    let mut data = crate::storage::flat_chunk(crate::region::ChunkPos::new(0, 0));
    data.set_block(1, 64, 1, BlockState::new(DROPPER)).unwrap();
    let lock = Tag::Compound(crate::nbt::snbt::compound(r#"{items:"minecraft:stone"}"#)?);
    let fields: Compound = [
        ("id", Tag::String(DROPPER.into())),
        ("lock", lock.clone()),
        ("LootTable", Tag::String("chests/buried_treasure".into())),
        ("CustomName", Tag::String("Supply".into())),
        ("Items", Tag::List(Vec::new())),
    ]
    .into_iter()
    .collect();
    data.install_template_record(pos, fields)?;
    let roll = grid.pending_loot(&data, pos)?.unwrap();
    assert_eq!(roll.table, "minecraft:chests/buried_treasure");
    assert_eq!(roll.seed, 0);
    let before = data.to_nbt();
    let slots = vec![None; 9];
    let stale = ChestRoll {
        seed: 123,
        ..roll.clone()
    };
    assert!(!grid.unpack_loot(&mut data, pos, &stale, &slots, &registry)?);
    assert!(
        grid.unpack_loot(&mut data, pos, &roll, &slots[..5], &registry)
            .is_err()
    );
    assert_eq!(data.to_nbt(), before);
    for (key, value) in [
        ("lock", Tag::Byte(1)),
        ("keepPacked", Tag::Byte(1)),
        ("LootTableSeed", Tag::Int(42)),
        (
            "Items",
            Tag::List(vec![Item::new("stone", 1)?.compound(Some(0))]),
        ),
    ] {
        let mut blocked = data.clone();
        let Some(Tag::List(entries)) = Arc::make_mut(&mut blocked.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Tag::Compound(entity) = &mut entries[0] else {
            unreachable!()
        };
        entity.insert(key, value);
        let before = blocked.to_nbt();
        assert!(
            grid.unpack_loot(&mut blocked, pos, &roll, &slots, &registry)
                .is_err()
        );
        assert_eq!(blocked.to_nbt(), before);
    }
    assert!(grid.unpack_loot(&mut data, pos, &roll, &slots, &registry)?);
    assert_eq!(grid.lock(&data, pos)?, Some(&lock));
    assert_eq!(grid.read(&data, pos, &registry)?, slots);
    Ok(())
}

#[test]
fn storage_lock_checks_tag_count_components_and_spectator_without_mutating_nbt() -> io::Result<()> {
    use crate::nbt::snbt;
    let mut registry = crate::registry::component_test_registry();
    registry.set_test_item_tags("minecraft:keys", &[0]);
    let pos = [2, 64, 1];
    let grid = StorageGrid::barrel(3)?;
    let mut data = crate::storage::flat_chunk(crate::region::ChunkPos::new(0, 0));
    data.set_block(2, 64, 1, BlockState::new(BARREL)).unwrap();
    let fields = snbt::compound(r##"{
        id:"minecraft:barrel", Items:[], components:{"minecraft:lock":{
            items:"#minecraft:keys", count:{min:2,max:3},
            components:{"minecraft:custom_name":{text:"Vault"},"minecraft:max_stack_size":64},
            predicates:{"minecraft:custom_data":{access:1b}}
        }}
    }"##)?;
    data.install_template_record(pos, fields)?;
    let lock = grid.lock(&data, pos)?.unwrap().clone();
    let allows = |key: Option<&Item>, spectator| {
        StorageGrid::unlocks(Some(&lock), key, spectator, &registry, None)
    };
    assert!(!allows(None, false));
    assert!(allows(None, true));
    let mut key = Item::new("stone", 2)?;
    key.set_custom_name(Some("Vault"))?;
    key.insert_patch_component("minecraft:custom_data", Tag::Compound(snbt::compound("{access:1}")?));
    assert!(!allows(Some(&key), false));
    key.insert_patch_component("minecraft:custom_data", Tag::Compound(snbt::compound("{access:1b,extra:2}")?));
    assert!(allows(Some(&key), false));
    key.count = 1;
    assert!(!allows(Some(&key), false));
    key.count = 2;
    key.set_custom_name(Some("Wrong"))?;
    assert!(!allows(Some(&key), false));

    let mut slots = grid.read(&data, pos, &registry)?;
    slots[0] = Some(Item::new("stone", 4)?);
    assert!(grid.write(&mut data, pos, &slots, &registry)?);
    assert_eq!(grid.read(&data, pos, &registry)?, slots);
    assert_eq!(grid.lock(&data, pos)?, Some(&lock));
    Ok(())
}

#[test]
fn legacy_keys_empty_predicates_and_conflicting_locks_are_distinct() -> io::Result<()> {
    let registry = crate::registry::heightmap_registry();
    let mut fields = Compound::new();
    fields.insert("Lock", Tag::String("Vault".into()));
    let mut key = Item::new("stone", 1)?;
    let lock = lock_tag(&fields)?;
    assert!(!StorageGrid::unlocks(lock, Some(&key), false, &registry, None));
    key.set_custom_name(Some("Vault"))?;
    assert!(StorageGrid::unlocks(lock, Some(&key), false, &registry, None));
    fields.insert("lock", Tag::Compound(Compound::new()));
    assert!(validate_access(&fields).is_err());
    fields.remove("Lock");
    assert!(StorageGrid::unlocks(lock_tag(&fields)?, None, false, &registry, None));
    fields.insert("lock", Tag::Compound(crate::nbt::snbt::compound("{unknown:1}")?));
    assert!(!StorageGrid::unlocks(lock_tag(&fields)?, None, false, &registry, None));
    Ok(())
}
