mod components;
use super::{Changes, ContainerInput, Inventory, Menu, metadata};
use crate::books::{
    MAX_GENERATION, PageBudget, PageComponent, RichWritten, TITLE_MAX_LENGTH, Text, WRITTEN_CONTENT,
};
use crate::components::ComponentValueCodec;
use crate::item_components_crafting::{
    Identifier,
    component::{
        BlocksAttacks, GlobalPos, ItemAttributeModifiers, LodestoneTracker, TooltipDisplay,
    },
    wire::{Reader as ComponentReader, StreamCodec, Writer as ComponentWriter},
};
use crate::nbt::{self, Compound, Tag};
use crate::player_data::Item;
use crate::protocol::{invalid, put_varint, varint};
use crate::registry::RegistrySnapshot;
pub(super) use components::write_predicate;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Read};

// Direction-specific PLAY packet identifiers from GameProtocols.
pub const CONTAINER_BUTTON_CLICK: u32 = 17;
pub const CONTAINER_CLICK: u32 = 18;
pub const CONTAINER_CLOSE: u32 = 19;
pub const CLOSE_SCREEN: u32 = 17;
pub const SET_CONTENT: u32 = 18;
pub const SET_SLOT: u32 = 20;
pub const OPEN_SCREEN: u32 = 60;
pub const SET_CURSOR_ITEM: u32 = 98;
const COMPONENTS: &str = "minecraft:data_component_type";
const LODESTONE_TRACKER: &str = Item::LODESTONE_TRACKER;

fn lodestone_tracker(tag: &Tag) -> Option<LodestoneTracker> {
    let Tag::Compound(fields) = tag else {
        return None;
    };
    if fields
        .iter()
        .any(|(key, _)| *key != "target" && *key != "tracked")
    {
        return None;
    }
    let target = match fields.get("target") {
        None => None,
        Some(Tag::Compound(target)) if target.len() == 2 => {
            let (Some(Tag::String(dimension)), Some(Tag::IntArray(pos))) =
                (target.get("dimension"), target.get("pos"))
            else {
                return None;
            };
            let pos = pos.as_slice().try_into().ok()?;
            if crate::protocol::unpack_position(crate::protocol::pack_position(pos)) != pos {
                return None;
            }
            Some(GlobalPos {
                dimension: Identifier::parse(&String::from_utf16(dimension.as_utf16()).ok()?)
                    .ok()?,
                pos,
            })
        }
        _ => return None,
    };
    let tracked = match fields.get("tracked") {
        None | Some(Tag::Byte(1)) => true,
        Some(Tag::Byte(0)) => false,
        _ => return None,
    };
    Some(LodestoneTracker { target, tracked })
}

fn read_lodestone_tracker(data: &mut &[u8]) -> io::Result<Compound> {
    let mut input = ComponentReader::new(data);
    let tracker = LodestoneTracker::read(&mut input, &()).map_err(io::Error::other)?;
    *data = input.remaining();
    let mut fields = Compound::new();
    if let Some(target) = tracker.target {
        fields.insert(
            "target",
            Tag::Compound(
                [
                    ("dimension", Tag::String(target.dimension.as_str().into())),
                    ("pos", Tag::IntArray(target.pos.to_vec())),
                ]
                .into_iter()
                .collect(),
            ),
        );
    }
    fields.insert("tracked", Tag::Byte(tracker.tracked.into()));
    Ok(fields)
}

fn write_lodestone_tracker(bytes: &mut Vec<u8>, tag: &Tag) -> io::Result<()> {
    let tracker = lodestone_tracker(tag).ok_or_else(|| invalid("invalid lodestone tracker"))?;
    bytes.extend(tracker.encode(&()).map_err(io::Error::other)?);
    Ok(())
}

fn read_book(data: &mut &[u8]) -> io::Result<Tag> {
    fn filtered<T>(
        data: &mut &[u8],
        read: impl Fn(&mut &[u8]) -> io::Result<T>,
    ) -> io::Result<Text<T>> {
        Ok(Text {
            raw: read(data)?,
            filtered: (read_flag(data)? == 1).then(|| read(data)).transpose()?,
        })
    }

    let title = filtered(data, |data| {
        Ok(crate::protocol::read_string(data, TITLE_MAX_LENGTH)?.to_owned())
    })?;
    let author = crate::protocol::read_string(data, crate::books::PAGE_LENGTH)?.to_owned();
    let generation = bounded(data, u32::from(MAX_GENERATION))? as u8;
    let count = bounded(data, crate::books::signed_page_budget() as u32)? as usize;
    if count > data.len() / 4 {
        return Err(invalid("truncated written book pages"));
    }
    let mut budget =
        PageBudget::new(count, true).ok_or_else(|| invalid("too many signed pages"))?;
    let mut pages = Vec::with_capacity(count);
    for _ in 0..count {
        let page = filtered(data, |data| {
            let (tag, length) = nbt::read_network_prefix(data, nbt::Limits::default())
                .map_err(|_| invalid("invalid written book component"))?;
            *data = &data[length..];
            PageComponent::from_wire(tag).ok_or_else(|| invalid("invalid written book text"))
        })?;
        budget
            .take_book(&page)
            .ok_or_else(|| invalid("invalid written book page"))?;
        pages.push(page);
    }
    RichWritten {
        title,
        author,
        generation,
        pages,
        resolved: read_flag(data)? == 1,
    }
    .to_nbt()
    .ok_or_else(|| invalid("invalid written book"))
}

fn write_book(bytes: &mut Vec<u8>, tag: &Tag) -> io::Result<()> {
    use crate::protocol::put_string;
    let book = RichWritten::parse(tag).ok_or_else(|| invalid("invalid written book"))?;
    put_string(bytes, &book.title.raw);
    bytes.push(u8::from(book.title.filtered.is_some()));
    if let Some(title) = &book.title.filtered {
        put_string(bytes, title);
    }
    put_string(bytes, &book.author);
    put_varint(bytes, book.generation.into());
    put_varint(bytes, book.pages.len());
    for page in &book.pages {
        let write_page = |bytes: &mut Vec<u8>, text: &PageComponent| -> io::Result<()> {
            bytes.extend(nbt::write_network(&text.wire_tag()).map_err(io::Error::other)?);
            Ok(())
        };
        write_page(bytes, &page.raw)?;
        bytes.push(u8::from(page.filtered.is_some()));
        if let Some(text) = &page.filtered {
            write_page(bytes, text)?;
        }
    }
    bytes.push(u8::from(book.resolved));
    Ok(())
}

#[test]
fn lodestone_tracker_wire_round_trip() -> io::Result<()> {
    let bound = Tag::Compound(
        [
            (
                "target",
                Tag::Compound(
                    [
                        ("dimension", Tag::String("example:mine".into())),
                        ("pos", Tag::IntArray(vec![-30_000_000, -63, 29_999_999])),
                    ]
                    .into_iter()
                    .collect(),
                ),
            ),
            ("tracked", Tag::Byte(1)),
        ]
        .into_iter()
        .collect(),
    );
    let invalidated = Tag::Compound([("tracked", Tag::Byte(1))].into_iter().collect());
    let mut bytes = Vec::new();
    write_lodestone_tracker(&mut bytes, &bound)?;
    write_lodestone_tracker(&mut bytes, &invalidated)?;
    assert_eq!(&bytes[bytes.len() - 2..], &[0, 1]);
    let mut data = bytes.as_slice();
    assert_eq!(Tag::Compound(read_lodestone_tracker(&mut data)?), bound);
    assert_eq!(
        Tag::Compound(read_lodestone_tracker(&mut data)?),
        invalidated
    );
    finish(data)?;

    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let id = entry_id(&registry, LODESTONE_TRACKER)?;
    for tag in [bound, invalidated] {
        let compass = Item::new("minecraft:compass", 1)?;
        let item = with_components(&compass, [(LODESTONE_TRACKER, tag)].into_iter().collect())?;
        let mut slot = Vec::new();
        write_stack(&mut slot, &registry, Some(&item))?;
        let mut data = slot.as_slice();
        assert_eq!(varint(&mut data, 5)?, 1);
        assert_eq!(
            registry.name("minecraft:item", varint(&mut data, 5)?),
            Some("minecraft:compass")
        );
        assert_eq!(varint(&mut data, 5)?, 1);
        assert_eq!(varint(&mut data, 5)?, 0);
        assert_eq!(varint(&mut data, 5)?, id);
        let mut patch = vec![1, 0];
        put_varint(&mut patch, id as usize);
        put_varint(&mut patch, data.len());
        patch.extend(data);
        let mut read = compass;
        assert!(read_patch(&patch, &registry, &mut read)?);
        assert_eq!(read, item);
    }
    Ok(())
}

fn take<const N: usize>(data: &mut &[u8]) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    data.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn bounded(data: &mut &[u8], max: u32) -> io::Result<u32> {
    let count = varint(data, 5)?;
    if count > max {
        return Err(invalid("too many container entries"));
    }
    Ok(count)
}

fn entry(data: &mut &[u8], registry: &RegistrySnapshot, kind: &str) -> io::Result<u32> {
    let id = varint(data, 5)?;
    registry
        .name(kind, id)
        .ok_or_else(|| invalid("unknown container registry id"))?;
    Ok(id)
}

fn finish(data: &[u8]) -> io::Result<()> {
    if data.is_empty() {
        Ok(())
    } else {
        Err(invalid("trailing container packet bytes"))
    }
}

// Keep the byte-sized decoder for existing callers that require a local menu ID.
pub fn decode_button(data: &[u8]) -> io::Result<(u8, u32)> {
    let (id, button) = Menu::decode_button_packet(data)?;
    Ok((
        u8::try_from(id).map_err(|_| invalid("invalid container id"))?,
        button,
    ))
}

impl Menu {
    pub(crate) fn decode_button_packet(mut data: &[u8]) -> io::Result<(i32, u32)> {
        let id = varint(&mut data, 5)? as i32;
        let button = varint(&mut data, 5)?;
        finish(data)?;
        Ok((id, button))
    }
}

pub fn decode_close(mut data: &[u8]) -> io::Result<i32> {
    let id = varint(&mut data, 5)? as i32;
    finish(data)?;
    Ok(id)
}

/// A signed wire ID compared against the server's byte-sized menu IDs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContainerId(i32);

impl ContainerId {
    pub fn wire_id(self) -> i32 {
        self.0
    }
}

impl PartialEq<u8> for ContainerId {
    fn eq(&self, other: &u8) -> bool {
        self.wire_id() == i32::from(*other)
    }
}

impl PartialEq<ContainerId> for u8 {
    fn eq(&self, other: &ContainerId) -> bool {
        other == self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Hashed {
    id: u32,
    count: u32,
    added: BTreeMap<u32, u32>,
    removed: BTreeSet<u32>,
}

impl Hashed {
    fn read(
        data: &mut &[u8],
        registry: &RegistrySnapshot,
        valid: &mut bool,
    ) -> io::Result<Option<Self>> {
        if take::<1>(data)? == [0] {
            return Ok(None);
        }
        let id = varint(data, 5)?;
        *valid &= registry.name("minecraft:item", id).is_some();
        let count = varint(data, 5)?;
        let mut added = BTreeMap::new();
        for _ in 0..bounded(data, 256)? {
            let component = varint(data, 5)?;
            *valid &= registry.name(COMPONENTS, component).is_some();
            added.insert(component, u32::from_be_bytes(take(data)?));
        }
        let mut removed = BTreeSet::new();
        for _ in 0..bounded(data, 256)? {
            let component = varint(data, 5)?;
            *valid &= registry.name(COMPONENTS, component).is_some();
            removed.insert(component);
        }
        Ok(Some(Self {
            id,
            count,
            added,
            removed,
        }))
    }

    fn matches(hash: Option<&Self>, item: Option<&Item>, registry: &RegistrySnapshot) -> bool {
        let (Some(hash), Some(item)) = (hash, item) else {
            return hash.is_none() && item.is_none();
        };
        registry.id("minecraft:item", &item.id) == Some(hash.id)
            && hash.count == u32::from(item.count)
            && hash.added.len() + hash.removed.len() == item.components().len()
            && item.components().iter().all(|(name, value)| {
                let name = name.to_string_lossy();
                if let Some(key) = name.strip_prefix('!') {
                    return registry
                        .id(COMPONENTS, key)
                        .is_some_and(|id| hash.removed.contains(&id));
                }
                let Some(hash_value) = components::component_hash(&name, value) else {
                    return false;
                };
                registry
                    .id(COMPONENTS, &name)
                    .is_some_and(|id| hash.added.get(&id) == Some(&hash_value))
            })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Click {
    pub container_id: ContainerId,
    pub state_id: i32,
    pub slot: i16,
    pub button: i8,
    pub input: ContainerInput,
    changes: BTreeMap<i16, Option<Hashed>>,
    carried: Option<Hashed>,
    prediction_valid: bool,
}

impl Click {
    pub fn new(
        container_id: u8,
        state_id: i32,
        slot: i16,
        button: i8,
        input: ContainerInput,
    ) -> Self {
        Self {
            container_id: ContainerId(i32::from(container_id)),
            state_id,
            slot,
            button,
            input,
            changes: BTreeMap::new(),
            carried: None,
            prediction_valid: true,
        }
    }

    /// ServerboundContainerClickPacket without the packet ID. Hashed stacks
    /// describe client predictions only. Counts never authorize an edit.
    pub fn decode(mut data: &[u8], registry: &RegistrySnapshot) -> io::Result<Self> {
        let container_id = ContainerId(varint(&mut data, 5)? as i32);
        let state_id = varint(&mut data, 5)? as i32;
        let slot = i16::from_be_bytes(take(&mut data)?);
        let button = i8::from_be_bytes(take(&mut data)?);
        let input = match varint(&mut data, 5)? {
            1 => ContainerInput::QuickMove,
            2 => ContainerInput::Swap,
            3 => ContainerInput::Clone,
            4 => ContainerInput::Throw,
            5 => ContainerInput::QuickCraft,
            6 => ContainerInput::PickupAll,
            // ContainerInput uses ByIdMap.OutOfBoundsStrategy.ZERO.
            _ => ContainerInput::Pickup,
        };
        let mut changes = BTreeMap::new();
        let count = bounded(&mut data, 256)?;
        let mut prediction_valid = count <= 128;
        for _ in 0..count {
            let index = i16::from_be_bytes(take(&mut data)?);
            let stack = Hashed::read(&mut data, registry, &mut prediction_valid)?;
            prediction_valid &= changes.insert(index, stack).is_none();
        }
        let carried = Hashed::read(&mut data, registry, &mut prediction_valid)?;
        finish(data)?;
        Ok(Self {
            container_id,
            state_id,
            slot,
            button,
            input,
            changes,
            carried,
            prediction_valid,
        })
    }

    pub(crate) fn prediction_valid(&self) -> bool {
        self.prediction_valid
    }

    pub(super) fn compare(
        &self,
        menu: &mut Menu,
        inventory: &Inventory,
        registry: &RegistrySnapshot,
        result: &mut Changes,
    ) {
        if !self.prediction_valid {
            menu.reset_drag();
            result.resync = true;
            return;
        }
        result.correct_cursor = !Hashed::matches(self.carried.as_ref(), menu.cursor(), registry);
        for slot in 0..menu.slot_count() {
            let changed = match self.changes.get(&(slot as i16)) {
                Some(hash) => !Hashed::matches(
                    hash.as_ref(),
                    menu.slot(slot, inventory).unwrap().as_ref(),
                    registry,
                ),
                // slotChangedCraftingGrid sets the remote result and
                // CraftItemEvent sets all remote slots before predictions.
                None if result.craft_event
                    || (slot == 0 && !result.crafting_previews.is_empty()) =>
                {
                    false
                }
                None => result.slots.binary_search(&slot).is_ok(),
            };
            if changed {
                result.corrections.push(slot);
            }
        }
    }
}

/// Read length-prefixed stacks using the delimited component codec.
pub fn read_plugin_stacks(
    mut data: &[u8],
    size: usize,
    registry: &RegistrySnapshot,
) -> io::Result<Vec<Option<Item>>> {
    let mut items = Vec::with_capacity(size);
    for _ in 0..size {
        let length = bounded(&mut data, PLUGIN_STACK_LIMIT as u32)? as usize;
        let (stack, rest) = data
            .split_at_checked(length)
            .ok_or_else(|| invalid("truncated plugin stack"))?;
        data = rest;
        items.push(read_plugin_stack(stack, registry)?);
    }
    finish(data)?;
    Ok(items)
}

/// Decode a single plugin stack without the menu's outer size prefix.
fn read_plugin_stack(mut stack: &[u8], registry: &RegistrySnapshot) -> io::Result<Option<Item>> {
    if stack.len() > PLUGIN_STACK_LIMIT {
        return Err(invalid("oversized plugin stack"));
    }
    let count = bounded(&mut stack, 99)? as u8;
    if count == 0 {
        finish(stack)?;
        return Ok(None);
    }
    let id = varint(&mut stack, 5)?;
    let name = registry
        .name("minecraft:item", id)
        .ok_or_else(|| invalid("unknown plugin item"))?;
    let mut item = Item::new(name, count)?;
    if !read_plugin_patch(stack, registry, &mut item)? {
        return Err(invalid("unsupported plugin item stack"));
    }
    metadata(registry, &item)?;
    Ok(Some(item))
}

const CUSTOM_DATA: &str = "minecraft:custom_data";
const MODEL_DATA: &str = "minecraft:custom_model_data";
const GLINT: &str = "minecraft:enchantment_glint_override";
const PLUGIN_STACK_LIMIT: usize = 256 * 1024;

const ITEM_MODEL: &str = "minecraft:item_model";
const ATTRIBUTE_MODIFIERS: &str = "minecraft:attribute_modifiers";
const TOOLTIP_STYLE: &str = "minecraft:tooltip_style";
const UNIT_COMPONENTS: &[&str] = &[
    "minecraft:glider",
    "minecraft:waxed",
    "minecraft:creative_slot_lock",
];

// Structured equipment patches need the registry-aware writer. Keep their
// delimited payloads on the normal path for holder and boundary checks.
fn plugin_field(key: &str) -> bool {
    key == Item::EQUIPPABLE || plugin_value(key)
}

fn plugin_value(key: &str) -> bool {
    matches!(key, CUSTOM_DATA | MODEL_DATA | GLINT | Item::PATROL_NAME) || extended_field(key)
}

fn extended_field(key: &str) -> bool {
    matches!(
        key,
        LODESTONE_TRACKER | WRITTEN_CONTENT | crate::furnace::COOKING_FUEL | crate::furnace::BREWING_FUEL
    )
}

/// Decode the shared, delimited patch used by imported item stacks.
pub fn read_patch(data: &[u8], registry: &RegistrySnapshot, item: &mut Item) -> io::Result<bool> {
    read_delimited_patch(data, registry, item, extended_field)
}

#[cfg(test)]
fn with_components(item: &Item, components: Compound) -> io::Result<Item> {
    let fields = [
        ("id", Tag::String(item.id.as_str().into())),
        ("count", Tag::Int(i32::from(item.count))),
        ("components", Tag::Compound(components)),
    ]
    .into_iter()
    .collect();
    let mut result = Item::parse_template(&fields)?;
    if let Some(preview) = item.map_post_processing() {
        result.set_map_post_processing(Some(preview))?;
    }
    Ok(result)
}

fn read_plugin_patch(
    data: &[u8],
    registry: &RegistrySnapshot,
    item: &mut Item,
) -> io::Result<bool> {
    read_delimited_patch(data, registry, item, plugin_value)
}

fn read_delimited_patch(
    mut data: &[u8],
    registry: &RegistrySnapshot,
    item: &mut Item,
    extra: fn(&str) -> bool,
) -> io::Result<bool> {
    let types = registry.entries(COMPONENTS).map_or(0, <[String]>::len) as u32;
    let added = bounded(&mut data, types)?;
    let removed = bounded(&mut data, types - added)?;
    let mut seen = BTreeSet::new();
    let mut base_added = Vec::new();
    let mut base_removed = Vec::new();
    let mut base_count = 0;
    let mut base_removals = 0;
    let mut fields = Compound::new();
    for index in 0..added + removed {
        let tail = data;
        let id = entry(&mut data, registry, COMPONENTS)?;
        if !seen.insert(id) {
            return Err(invalid("duplicate plugin stack component"));
        }
        let name = registry.name(COMPONENTS, id).unwrap();
        if index < added {
            let size = varint(&mut data, 5)? as usize;
            let (body, rest) = data
                .split_at_checked(size)
                .ok_or_else(|| invalid("truncated plugin stack component"))?;
            data = rest;
            if extra(name) {
                fields.insert(name, read_plugin_field(name, body)?);
            } else {
                base_count += 1;
                base_added.extend_from_slice(&tail[..tail.len() - data.len()]);
            }
        } else {
            base_removals += 1;
            base_removed.extend_from_slice(&tail[..tail.len() - data.len()]);
        }
    }
    finish(data)?;
    let mut base = Vec::new();
    put_varint(&mut base, base_count);
    put_varint(&mut base, base_removals);
    base.extend(base_added);
    base.extend(base_removed);
    let mut proposal = item.clone();
    if !components::read_patch(&base, registry, &mut proposal)? {
        return Ok(false);
    }
    if !fields.is_empty() {
        for (key, value) in fields.iter() {
            proposal.insert_patch_component(&key.to_string_lossy(), value.clone());
        }
        if !supported_with_registry(&proposal, registry) {
            return Ok(false);
        }
    }
    *item = proposal;
    Ok(true)
}

fn read_plugin_field(key: &str, mut data: &[u8]) -> io::Result<Tag> {
    let limits = nbt::Limits {
        max_bytes: PLUGIN_STACK_LIMIT as u64,
        max_tags: 32_768,
        max_depth: 32,
    };
    let tag = match key {
        CUSTOM_DATA | Item::PATROL_NAME => {
            return nbt::read_network(data, limits)
                .map_err(|_| invalid("invalid plugin component NBT"));
        }
        GLINT => Tag::Byte(read_flag(&mut data)?),
        LODESTONE_TRACKER => {
            let mut fields = read_lodestone_tracker(&mut data)?;
            if fields.get("tracked").is_none() {
                fields.insert("tracked", Tag::Byte(1));
            }
            Tag::Compound(fields)
        }
        WRITTEN_CONTENT => read_book(&mut data)?,
        crate::furnace::COOKING_FUEL | crate::furnace::BREWING_FUEL => {
            return crate::furnace::FuelComponent::read_tag(key, data);
        }
        MODEL_DATA => {
            let mut fields = Compound::new();
            for key in ["floats", "flags", "strings", "colors"] {
                let count = bounded(&mut data, PLUGIN_STACK_LIMIT as u32)?;
                let mut values = Vec::new();
                for _ in 0..count {
                    values.push(match key {
                        "floats" => Tag::Float(u32::from_be_bytes(take(&mut data)?)),
                        "flags" => Tag::Byte(read_flag(&mut data)?),
                        "strings" => {
                            Tag::String(crate::protocol::read_string(&mut data, 32_767)?.into())
                        }
                        _ => Tag::Int(i32::from_be_bytes(take(&mut data)?)),
                    });
                }
                if !values.is_empty() {
                    fields.insert(key, Tag::List(values));
                }
            }
            Tag::Compound(fields)
        }
        _ => return Err(invalid("unknown plugin patch field")),
    };
    finish(data)?;
    Ok(tag)
}

// Preserve the stream value of registered components that have no native Item
// representation. Bare payloads are framed by their codec, even inside templates.
fn read_other_component(
    data: &mut &[u8],
    registry: &RegistrySnapshot,
    name: &str,
    depth: u8,
) -> io::Result<Tag> {
    if name == BlocksAttacks::ID {
        let mut input = ComponentReader::new(data);
        let blocking = BlocksAttacks::read(&mut input, registry).map_err(io::Error::other)?;
        let json = serde_json::to_value(blocking).map_err(io::Error::other)?;
        let value = registry.decode_json(name, &json)?;
        BlocksAttacks::from_tag(&value).ok_or_else(|| invalid("invalid blocks_attacks"))?;
        *data = input.remaining();
        return Ok(value);
    }
    let bytes = crate::protocol_game::read_component_payload(
        data,
        name,
        usize::from(depth),
        Some(registry),
    )?;
    match name {
        ITEM_MODEL | TOOLTIP_STYLE => Ok(Tag::String(
            Identifier::decode(bytes, registry)
                .map_err(io::Error::other)?
                .as_str()
                .into(),
        )),
        Item::HIDE_PATTERNS => {
            let tooltip = TooltipDisplay::decode(bytes, registry).map_err(io::Error::other)?;
            let json = serde_json::to_value(tooltip).map_err(io::Error::other)?;
            registry.decode_json(name, &json)
        }
        ATTRIBUTE_MODIFIERS => {
            let modifiers =
                ItemAttributeModifiers::decode(bytes, registry).map_err(io::Error::other)?;
            let json = serde_json::to_value(modifiers).map_err(io::Error::other)?;
            registry.decode_json(name, &json)
        }
        _ if UNIT_COMPONENTS.contains(&name) => Ok(Tag::Compound(Compound::new())),
        _ if plugin_value(name) => read_plugin_field(name, bytes),
        _ => Ok(Tag::ByteArray(bytes.to_vec())),
    }
}

fn write_other_component(
    bytes: &mut Vec<u8>,
    registry: Option<&RegistrySnapshot>,
    name: &str,
    tag: &Tag,
) -> io::Result<()> {
    match (name, tag) {
        (crate::furnace::COOKING_FUEL | crate::furnace::BREWING_FUEL, _) => {
            crate::furnace::FuelComponent::decode(name, tag)?.write(bytes);
        }
        (ITEM_MODEL | TOOLTIP_STYLE, Tag::String(model)) => {
            let mut writer = ComponentWriter::default();
            Identifier::parse(&model.to_string_lossy())
                .and_then(|id| id.write(&mut writer, &()))
                .map_err(io::Error::other)?;
            bytes.extend(writer.into_bytes());
        }
        (Item::HIDE_PATTERNS, Tag::Compound(fields)) => {
            let mut json = crate::paper_components_moonrise::adventure::tag_as_json(tag);
            if let Some(Tag::Byte(hide @ (0 | 1))) = fields.get("hide_tooltip") {
                json["hide_tooltip"] = (*hide != 0).into();
            }
            let tooltip: TooltipDisplay = serde_json::from_value(json).map_err(io::Error::other)?;
            if let Some(registry) = registry {
                let mut writer = ComponentWriter::default();
                tooltip
                    .write(&mut writer, registry)
                    .map_err(io::Error::other)?;
                bytes.extend(writer.into_bytes());
            }
        }
        (ATTRIBUTE_MODIFIERS, Tag::List(_)) => {
            let modifiers: ItemAttributeModifiers = serde_json::from_value(
                crate::paper_components_moonrise::adventure::tag_as_json(tag),
            )
            .map_err(io::Error::other)?;
            if let Some(registry) = registry {
                let mut writer = ComponentWriter::default();
                modifiers
                    .write(&mut writer, registry)
                    .map_err(io::Error::other)?;
                bytes.extend(writer.into_bytes());
            }
        }
        (BlocksAttacks::ID, Tag::Compound(_)) => {
            let blocking =
                BlocksAttacks::from_tag(tag).ok_or_else(|| invalid("invalid blocks_attacks"))?;
            if let Some(registry) = registry {
                bytes.extend(blocking.encode(registry).map_err(io::Error::other)?);
            }
        }
        (Item::EQUIPPABLE, Tag::Compound(_)) => {
            let gear = Item::equipment_fields(tag).ok_or_else(|| invalid("invalid equippable"))?;
            if let Some(registry) = registry {
                bytes.extend(gear.encode(registry).map_err(io::Error::other)?);
            }
        }
        (name, Tag::Compound(fields)) if UNIT_COMPONENTS.contains(&name) && fields.is_empty() => {}
        (name, Tag::ByteArray(payload))
            if crate::components::builtin_type(name).is_some()
                && !matches!(
                    name,
                    ITEM_MODEL | ATTRIBUTE_MODIFIERS | TOOLTIP_STYLE | Item::HIDE_PATTERNS
                )
                && !UNIT_COMPONENTS.contains(&name)
                && !plugin_value(name) =>
        {
            let mut body = payload.as_slice();
            crate::protocol_game::read_component_payload(&mut body, name, 0, registry)?;
            finish(body)?;
            bytes.extend(payload);
        }
        (name, _) if plugin_value(name) => write_plugin_field(bytes, name, tag)?,
        _ => return Err(invalid("unsupported item component value")),
    }
    Ok(())
}

fn read_flag(data: &mut &[u8]) -> io::Result<i8> {
    match take::<1>(data)? {
        [0] => Ok(0),
        [1] => Ok(1),
        _ => Err(invalid("invalid item component flag")),
    }
}

fn write_plugin_field(bytes: &mut Vec<u8>, key: &str, tag: &Tag) -> io::Result<()> {
    match (key, tag) {
        (CUSTOM_DATA, Tag::Compound(_))
        | (Item::PATROL_NAME, Tag::String(_) | Tag::Compound(_)) => {
            bytes.extend(
                nbt::write_network(tag).map_err(|_| invalid("invalid plugin component NBT"))?,
            );
        }
        (GLINT, Tag::Byte(value @ (0 | 1))) => bytes.push(*value as u8),
        (LODESTONE_TRACKER, _) => write_lodestone_tracker(bytes, tag)?,
        (WRITTEN_CONTENT, _) => write_book(bytes, tag)?,
        (MODEL_DATA, Tag::Compound(fields)) => {
            let keys = ["floats", "flags", "strings", "colors"];
            if fields
                .iter()
                .any(|(key, _)| !keys.contains(&key.to_string_lossy().as_str()))
            {
                return Err(invalid("unknown custom model data field"));
            }
            for key in keys {
                let values = match fields.get(key) {
                    None => &[][..],
                    Some(Tag::List(values)) => values.as_slice(),
                    _ => return Err(invalid("invalid custom model data list")),
                };
                put_varint(bytes, values.len());
                for value in values {
                    match (key, value) {
                        ("floats", Tag::Float(bits)) if f32::from_bits(*bits).is_finite() => {
                            bytes.extend(bits.to_be_bytes());
                        }
                        ("flags", Tag::Byte(flag @ (0 | 1))) => bytes.push(*flag as u8),
                        ("strings", Tag::String(value)) => {
                            let value = String::from_utf16(value.as_utf16())
                                .map_err(|_| invalid("invalid custom model data string"))?;
                            if value.len() > 32_767 * 3 || value.encode_utf16().count() > 32_767 {
                                return Err(invalid("oversized custom model data string"));
                            }
                            crate::protocol::put_string(bytes, &value);
                        }
                        ("colors", Tag::Int(value)) if (0..=0xff_ffff).contains(value) => {
                            bytes.extend(value.to_be_bytes());
                        }
                        _ => return Err(invalid("invalid custom model data value")),
                    }
                }
            }
        }
        _ => return Err(invalid("invalid plugin component")),
    }
    Ok(())
}

pub fn supported(item: &Item) -> bool {
    components::supported(item)
}

pub fn supported_with_registry(item: &Item, registry: &RegistrySnapshot) -> bool {
    components::supported_with_registry(item, registry)
}

// Stack presentation is a property of a particular packet, never part
// of the inventory, cursor, dropped item or persisted component patch.
#[derive(Clone, Copy, PartialEq, Eq)]
enum StackView {
    Normal,
    HideLore,
    SwordBlock,
}

/// ItemStack.OPTIONAL_STREAM_CODEC for the component patches supported by
/// this port. Creative slot edits use a different, length-delimited codec.
pub fn write_stack(
    bytes: &mut Vec<u8>,
    registry: &RegistrySnapshot,
    stack: Option<&Item>,
) -> io::Result<()> {
    write_stack_view(bytes, registry, stack, StackView::Normal)
}

pub(crate) fn write_stack_filtered(
    bytes: &mut Vec<u8>,
    registry: &RegistrySnapshot,
    stack: Option<&Item>,
    strip_lore: bool,
) -> io::Result<()> {
    let view = if strip_lore {
        StackView::HideLore
    } else {
        StackView::Normal
    };
    write_stack_view(bytes, registry, stack, view)
}

pub(crate) fn write_hand_stack(
    bytes: &mut Vec<u8>,
    registry: &RegistrySnapshot,
    stack: Option<&Item>,
    blocking: bool,
) -> io::Result<()> {
    let view = if blocking && stack.is_some_and(|item| item.id.ends_with("_sword")) {
        StackView::SwordBlock
    } else {
        StackView::Normal
    };
    write_stack_view(bytes, registry, stack, view)
}

fn write_stack_view(
    bytes: &mut Vec<u8>,
    registry: &RegistrySnapshot,
    stack: Option<&Item>,
    view: StackView,
) -> io::Result<()> {
    let Some(item) = stack else {
        bytes.push(0);
        return Ok(());
    };
    metadata(registry, item)?;
    put_varint(bytes, item.count as usize);
    put_varint(
        bytes,
        registry.id("minecraft:item", &item.id).unwrap() as usize,
    );
    write_patch_view(bytes, registry, item, view)
}

pub(crate) fn write_patch(
    bytes: &mut Vec<u8>,
    registry: &RegistrySnapshot,
    item: &Item,
) -> io::Result<()> {
    write_patch_view(bytes, registry, item, StackView::Normal)
}

fn write_patch_view(
    bytes: &mut Vec<u8>,
    registry: &RegistrySnapshot,
    item: &Item,
    view: StackView,
) -> io::Result<()> {
    components::write_patch_view(bytes, registry, item, view)
}

#[cfg(test)]
fn entry_id(registry: &RegistrySnapshot, key: &str) -> io::Result<u32> {
    registry
        .id(COMPONENTS, key)
        .ok_or_else(|| invalid("unknown plugin component"))
}

impl Menu {
    pub fn close_packet(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        put_varint(&mut bytes, self.id as usize);
        bytes
    }

    pub fn open_packet(&self, title: &str, registry: &RegistrySnapshot) -> io::Result<Vec<u8>> {
        self.open_with_title(Tag::String(title.into()), registry)
    }

    /// DispenserMenu shares the slot order, shift-click ranges, and
    /// contents of a nine-slot chest, but has its own 3x3 client layout.
    pub(crate) fn open_dispenser_packet(
        &self,
        dropper: bool,
        label: Option<&str>,
        registry: &RegistrySnapshot,
    ) -> io::Result<Vec<u8>> {
        if self.rows != 1 || self.top.len() != 9 {
            return Err(invalid("expected nine dispenser slots"));
        }
        let title = match label {
            Some(name) => Tag::String(name.into()),
            None => {
                let key = if dropper {
                    "container.dropper"
                } else {
                    "container.dispenser"
                };
                let mut title = nbt::Compound::new();
                title.insert("translate", Tag::String(key.into()));
                Tag::Compound(title)
            }
        };
        self.open_type("minecraft:generic_3x3", title, registry)
    }

    pub fn open_shulker_packet(&self, registry: &RegistrySnapshot) -> io::Result<Vec<u8>> {
        if !self.is_shulker_box() {
            return Err(invalid("expected shulker box menu"));
        }
        let mut title = nbt::Compound::new();
        title.insert("translate", Tag::String("container.shulkerBox".into()));
        self.open_with_title(Tag::Compound(title), registry)
    }

    pub fn open_ender_packet(&self, registry: &RegistrySnapshot) -> io::Result<Vec<u8>> {
        let mut title = nbt::Compound::new();
        title.insert("translate", Tag::String("container.enderchest".into()));
        self.open_with_title(Tag::Compound(title), registry)
    }

    pub fn open_enchanting_packet(&self, registry: &RegistrySnapshot) -> io::Result<Vec<u8>> {
        if !self.is_enchanting() {
            return Err(invalid("expected enchanting table menu"));
        }
        // EnchantingTableBlockEntity.DEFAULT_NAME is translated by the client.
        let mut title = nbt::Compound::new();
        title.insert("translate", Tag::String("container.enchant".into()));
        self.open_with_title(Tag::Compound(title), registry)
    }

    pub fn open_anvil_packet(&self, registry: &RegistrySnapshot) -> io::Result<Vec<u8>> {
        if !self.is_anvil() {
            return Err(invalid("expected anvil menu"));
        }
        let mut title = nbt::Compound::new();
        title.insert("translate", Tag::String("container.repair".into()));
        self.open_with_title(Tag::Compound(title), registry)
    }

    pub fn open_brewing_packet(&self, registry: &RegistrySnapshot) -> io::Result<Vec<u8>> {
        if !self.is_brewing() {
            return Err(invalid("expected brewing menu"));
        }
        let mut title = nbt::Compound::new();
        title.insert("translate", Tag::String("container.brewing".into()));
        self.open_with_title(Tag::Compound(title), registry)
    }

    pub fn open_hopper_packet(&self, registry: &RegistrySnapshot) -> io::Result<Vec<u8>> {
        if !self.is_hopper() {
            return Err(invalid("expected hopper menu"));
        }
        let mut title = nbt::Compound::new();
        title.insert("translate", Tag::String("container.hopper".into()));
        self.open_with_title(Tag::Compound(title), registry)
    }

    pub fn open_lectern_packet(&self, registry: &RegistrySnapshot) -> io::Result<Vec<u8>> {
        if !self.is_lectern() {
            return Err(invalid("expected lectern menu"));
        }
        let mut title = nbt::Compound::new();
        title.insert("translate", Tag::String("container.lectern".into()));
        self.open_with_title(Tag::Compound(title), registry)
    }

    pub fn lectern_data_packet(&self, page: i32) -> io::Result<Vec<u8>> {
        if !self.is_lectern() {
            return Err(invalid("expected lectern menu"));
        }
        let mut bytes = self.close_packet();
        bytes.extend(0_i16.to_be_bytes());
        bytes.extend((page as i16).to_be_bytes());
        Ok(bytes)
    }

    pub fn open_loom_packet(&self, registry: &RegistrySnapshot) -> io::Result<Vec<u8>> {
        if !self.is_loom() {
            return Err(invalid("expected loom menu"));
        }
        let mut title = nbt::Compound::new();
        title.insert("translate", Tag::String("container.loom".into()));
        self.open_with_title(Tag::Compound(title), registry)
    }

    pub fn open_cartography_packet(&self, registry: &RegistrySnapshot) -> io::Result<Vec<u8>> {
        if !self.is_cartography() {
            return Err(invalid("expected cartography table menu"));
        }
        let mut title = nbt::Compound::new();
        title.insert(
            "translate",
            Tag::String("container.cartography_table".into()),
        );
        self.open_with_title(Tag::Compound(title), registry)
    }

    pub fn open_stonecutter_packet(&self, registry: &RegistrySnapshot) -> io::Result<Vec<u8>> {
        if !self.is_stonecutter() {
            return Err(invalid("expected stonecutter menu"));
        }
        let mut title = nbt::Compound::new();
        title.insert("translate", Tag::String("container.stonecutter".into()));
        self.open_with_title(Tag::Compound(title), registry)
    }

    pub fn open_smithing_packet(&self, registry: &RegistrySnapshot) -> io::Result<Vec<u8>> {
        if !self.is_smithing() {
            return Err(invalid("expected smithing menu"));
        }
        let mut title = nbt::Compound::new();
        title.insert("translate", Tag::String("container.upgrade".into()));
        self.open_with_title(Tag::Compound(title), registry)
    }

    pub fn open_grindstone_packet(&self, registry: &RegistrySnapshot) -> io::Result<Vec<u8>> {
        if !self.is_grindstone() {
            return Err(invalid("expected grindstone menu"));
        }
        let mut title = nbt::Compound::new();
        title.insert(
            "translate",
            Tag::String("container.grindstone_title".into()),
        );
        self.open_with_title(Tag::Compound(title), registry)
    }

    pub(crate) fn open_type_for_plugin(
        &self,
        kind: super::PluginMenuKind,
        title: Tag,
        registry: &RegistrySnapshot,
    ) -> io::Result<Vec<u8>> {
        use super::PluginMenuKind::*;
        let name = match kind {
            Chest(_) | Hopper => return self.open_with_title(title, registry),
            Grid => "minecraft:generic_3x3",
            Furnace => "minecraft:furnace",
            BlastFurnace => "minecraft:blast_furnace",
            Smoker => "minecraft:smoker",
            Workbench => "minecraft:crafting",
            Brewing => "minecraft:brewing_stand",
            Enchanting => "minecraft:enchantment",
            Anvil => "minecraft:anvil",
            Grindstone => "minecraft:grindstone",
            Loom => "minecraft:loom",
            Stonecutter => "minecraft:stonecutter",
            Cartography => "minecraft:cartography_table",
            Smithing => "minecraft:smithing",
            Beacon => "minecraft:beacon",
            Merchant => "minecraft:merchant",
            Lectern => "minecraft:lectern",
            Shulker => "minecraft:shulker_box",
            Crafter => "minecraft:crafter_3x3",
            Player => "minecraft:generic_9x4",
        };
        self.open_type(name, title, registry)
    }

    pub(crate) fn open_with_title(
        &self,
        title: Tag,
        registry: &RegistrySnapshot,
    ) -> io::Result<Vec<u8>> {
        if self.id == 0 {
            return Err(invalid("player inventory has no open screen packet"));
        }
        let name = if self.is_brewing() {
            "minecraft:brewing_stand".to_owned()
        } else if self.is_beacon() {
            "minecraft:beacon".to_owned()
        } else if self.is_crafter() {
            "minecraft:crafter_3x3".to_owned()
        } else if self.is_shulker_box() {
            "minecraft:shulker_box".to_owned()
        } else if self.is_hopper() {
            "minecraft:hopper".to_owned()
        } else if self.is_lectern() {
            "minecraft:lectern".to_owned()
        } else if self.merchant.is_some() {
            "minecraft:merchant".to_owned()
        } else if self.is_cartography() {
            "minecraft:cartography_table".to_owned()
        } else if self.is_loom() {
            "minecraft:loom".to_owned()
        } else if self.is_stonecutter() {
            "minecraft:stonecutter".to_owned()
        } else if self.is_smithing() {
            "minecraft:smithing".to_owned()
        } else if self.is_grindstone() {
            "minecraft:grindstone".to_owned()
        } else if self.is_anvil() {
            "minecraft:anvil".to_owned()
        } else if self.is_enchanting() {
            "minecraft:enchantment".to_owned()
        } else if let Some((kind, _)) = &self.furnace {
            kind.name().to_owned()
        } else if self.is_workbench() {
            "minecraft:crafting".to_owned()
        } else {
            format!("minecraft:generic_9x{}", self.rows)
        };
        self.open_type(&name, title, registry)
    }

    fn open_type(
        &self,
        name: &str,
        title: Tag,
        registry: &RegistrySnapshot,
    ) -> io::Result<Vec<u8>> {
        let mut bytes = self.close_packet();
        let kind = registry
            .id("minecraft:menu", name)
            .ok_or_else(|| invalid("missing menu type"))?;
        put_varint(&mut bytes, kind as usize);
        let text = nbt::write_network(&title).map_err(|_| invalid("invalid screen title"))?;
        bytes.extend(text);
        Ok(bytes)
    }

    fn next_state(&self) -> u16 {
        (self.state + 1) & 32767
    }

    pub fn full_sync(
        &mut self,
        inventory: &Inventory,
        registry: &RegistrySnapshot,
    ) -> io::Result<Vec<u8>> {
        self.full_sync_blocking(inventory, registry, None)
    }

    pub(crate) fn full_sync_blocking(
        &mut self,
        inventory: &Inventory,
        registry: &RegistrySnapshot,
        blocking: Option<usize>,
    ) -> io::Result<Vec<u8>> {
        let mut bytes = self.close_packet();
        let state = self.next_state();
        put_varint(&mut bytes, state as usize);
        put_varint(&mut bytes, self.slot_count());
        for slot in 0..self.slot_count() {
            write_hand_stack(
                &mut bytes,
                registry,
                self.slot(slot, inventory).unwrap().as_ref(),
                blocking.is_some() && self.player_index(slot) == blocking,
            )?;
        }
        write_stack(&mut bytes, registry, self.cursor())?;
        self.state = state;
        Ok(bytes)
    }

    pub fn slot_sync(
        &mut self,
        slot: usize,
        inventory: &Inventory,
        registry: &RegistrySnapshot,
    ) -> io::Result<Vec<u8>> {
        self.slot_sync_blocking(slot, inventory, registry, None)
    }

    pub(crate) fn crafting_slot_sync(
        &mut self,
        item: Option<&Item>,
        registry: &RegistrySnapshot,
    ) -> io::Result<Vec<u8>> {
        let mut bytes = self.close_packet();
        let state = self.next_state();
        put_varint(&mut bytes, state as usize);
        bytes.extend(0i16.to_be_bytes());
        write_stack(&mut bytes, registry, item)?;
        self.state = state;
        Ok(bytes)
    }

    pub(crate) fn slot_sync_blocking(
        &mut self,
        slot: usize,
        inventory: &Inventory,
        registry: &RegistrySnapshot,
        blocking: Option<usize>,
    ) -> io::Result<Vec<u8>> {
        let item = self
            .slot(slot, inventory)
            .ok_or_else(|| invalid("invalid menu slot"))?;
        let mut bytes = self.close_packet();
        let state = self.next_state();
        put_varint(&mut bytes, state as usize);
        bytes.extend((slot as i16).to_be_bytes());
        write_hand_stack(
            &mut bytes,
            registry,
            item.as_ref(),
            blocking.is_some() && self.player_index(slot) == blocking,
        )?;
        self.state = state;
        Ok(bytes)
    }

    pub fn cursor_sync(&self, registry: &RegistrySnapshot) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        write_stack(&mut bytes, registry, self.cursor())?;
        Ok(bytes)
    }
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn transient_sword_block_matches_canvas_slots_without_changing_the_stack() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let mut item = Item::new("copper_sword", 1)?;
    item.set_damage(7)?;
    let mut inventory: Inventory = std::array::from_fn(|_| None);
    inventory[0] = Some(item.clone());
    inventory[40] = Some(item.clone());

    // Pinned ClientboundContainerSetSlotPacket.STREAM_CODEC with
    // SwordItem.BLOCKS_ATTACKS set and subsequently removed. The two
    // packets retain the original damage component in front.
    let raised = [
        0, 1, 0, 45, 1, 134, 8, 2, 0, 3, 7, 37, 0, 0, 0, 0, 0, 0, 0, 0, 1, 66, 180, 0, 0, 0, 0, 0,
        0, 0, 63, 0, 0, 0, 79, 0, 0, 0, 0, 0, 0, 0, 63, 128, 0, 0, 0, 0, 0,
    ];
    let released = [0, 2, 0, 45, 1, 134, 8, 1, 0, 3, 7];
    let mut menu = Menu::inventory();
    assert_eq!(
        menu.slot_sync_blocking(45, &inventory, &registry, Some(40))?,
        raised
    );
    assert_eq!(menu.slot_sync(45, &inventory, &registry)?, released);

    // Identical main and offhand swords. Only the active hand should
    // gain the component, including a correction after a stale click.
    let mut full = vec![0u8, 3, 46];
    full.extend([0; 36]);
    full.extend_from_slice(&released[4..]);
    full.extend([0; 8]);
    full.extend_from_slice(&raised[4..]);
    full.push(0);
    assert_eq!(
        menu.full_sync_blocking(&inventory, &registry, Some(40))?,
        full
    );
    assert_eq!(inventory[40].as_ref(), Some(&item));
    Ok(())
}

#[test]
fn container_predictions_recover_from_unknown_ids_and_large_change_lists() -> io::Result<()> {
    let registry = crate::registry::heightmap_registry();
    let mut menu = Menu::inventory();
    let mut inventory = std::array::from_fn(|_| None);
    let click_header = [0, 0, 0, 9, 0, 0];

    for count in [128, 129, 256] {
        let mut body = click_header.to_vec();
        put_varint(&mut body, count);
        for index in 0..count as i16 {
            body.extend(index.to_be_bytes());
            body.push(0);
        }
        body.push(0);
        let click = Click::decode(&body, &registry)?;
        assert_eq!(
            menu.click(&mut inventory, &click, false, &registry)?.resync,
            count > 128
        );
    }

    let unknown = [255, 255, 255, 255, 15];
    let stone = registry.id("minecraft:item", "minecraft:stone").unwrap();
    let mut unknown_item = vec![0, 1];
    unknown_item.extend(unknown);
    unknown_item.extend([1, 0, 0]);
    let mut unknown_component = vec![0, 1];
    put_varint(&mut unknown_component, stone as usize);
    unknown_component.extend([1, 1]);
    unknown_component.extend(unknown);
    unknown_component.extend([0; 5]);
    let mut unknown_removal = vec![0, 1];
    put_varint(&mut unknown_removal, stone as usize);
    unknown_removal.extend([1, 0, 1]);
    unknown_removal.extend(unknown);

    for hint in [unknown_item, unknown_component, unknown_removal] {
        let mut body = click_header.to_vec();
        body.extend(hint);
        let click = Click::decode(&body, &registry)?;
        assert!(menu.click(&mut inventory, &click, false, &registry)?.resync);
        body.push(0);
        assert!(Click::decode(&body, &registry).is_err());
    }

    let mut button = unknown.to_vec();
    button.push(0);
    assert_eq!(Menu::decode_button_packet(&button)?, (-1, 0));

    let mut body = unknown.to_vec();
    body.extend(&click_header[1..]);
    body.extend([0, 0]);
    let click = Click::decode(&body, &registry)?;
    assert_eq!(click.container_id.wire_id(), -1);
    assert!(
        menu.click(&mut inventory, &click, false, &registry)?
            .ignored
    );
    assert!(inventory.iter().all(Option::is_none));
    assert!(menu.cursor().is_none());
    Ok(())
}

#[test]
fn rich_written_book_wire_patch_round_trips_components() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let content = Tag::Compound(
        nbt::snbt::compound(
            r#"{title:{raw:"Guide",filtered:"Book"},author:"Ada",resolved:1b,pages:[
            {raw:{text:"First",color:"dark_red"},filtered:[{text:"Filtered",italic:1b},"."]},
            {raw:{translate:"chat.type.text",with:["Ada",{text:"Next",bold:1b}]}}
        ]}"#,
        )
        .unwrap(),
    );
    let book = Item::new(crate::books::WRITTEN, 1)?;
    let stack = with_components(
        &book,
        [(WRITTEN_CONTENT, content.clone())].into_iter().collect(),
    )?;
    let mut encoded = Vec::new();
    write_patch(&mut encoded, &registry, &stack)?;
    let mut data = encoded.as_slice();
    assert_eq!(varint(&mut data, 5)?, 1);
    assert_eq!(varint(&mut data, 5)?, 0);
    let id = entry_id(&registry, WRITTEN_CONTENT)?;
    assert_eq!(varint(&mut data, 5)?, id);
    assert_eq!(read_book(&mut data)?, content);
    finish(data)?;

    let mut data = encoded.as_slice();
    for _ in 0..3 {
        varint(&mut data, 5)?;
    }
    let mut delimited = vec![1, 0];
    put_varint(&mut delimited, id as usize);
    put_varint(&mut delimited, data.len());
    delimited.extend(data);
    let mut decoded = book;
    assert!(read_patch(&delimited, &registry, &mut decoded)?);
    assert_eq!(decoded, stack);
    let mut draft = Item::new(crate::books::WRITABLE, 1)?;
    assert!(!read_patch(&delimited, &registry, &mut draft)?);
    assert!(!draft.has_components());
    Ok(())
}

#[test]
fn creative_instruments_round_trip_in_slot_and_nested_templates() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let packs = tempfile::tempdir()?;
    crate::datapack::tests::write_pack(
        packs.path(),
        "instruments",
        None,
        &[(
            "fixture/instrument/signal.json",
            r#"{"sound_event":"minecraft:item.goat_horn.sound.3","use_duration":1.25,"range":32.0,"description":"Signal"}"#,
        )],
    )?;
    let packs = crate::datapack::DataPackOverlay::discover(packs.path(), &[], &[])?;
    assert!(packs.diagnostics.is_empty(), "{:?}", packs.diagnostics);
    let registry = registry.with_datapacks(&packs.overlay)?;
    let mut reference = Item::new(Item::HORN, 1)?;
    reference.set_instrument("fixture:signal")?;
    let mut inline = Item::new(Item::HORN, 1)?;
    let fields = nbt::snbt::compound(
        r#"{sound_event:{sound_id:"fixture:tone",range:12.0f},use_duration:1.25f,range:32.0f,description:{text:"Signal",extra:[{text:"!",bold:1b}]},durability_damage:3}"#,
    ).unwrap();
    inline.set_instrument_component(Tag::Compound(fields))?;
    let mut bundle = Item::new("minecraft:bundle", 1)?;
    bundle.set_bundle_contents(std::slice::from_ref(&inline), false)?;
    let mut chest = Item::new("minecraft:chest", 1)?;
    chest.set_container_items(&[None, Some(bundle.clone()), Some(reference.clone())])?;
    let mut removed = Item::new(Item::HORN, 1)?;
    removed.remove_instrument(false);

    for item in [&reference, &inline, &bundle, &chest, &removed] {
        assert!(supported_with_registry(item, &registry), "{}", item.id);
        let mut stack = Vec::new();
        write_stack(&mut stack, &registry, Some(item))?;
        let mut data = stack.as_slice();
        let count = varint(&mut data, 5)?;
        let id = varint(&mut data, 5)?;
        let added = varint(&mut data, 5)?;
        let removed = varint(&mut data, 5)?;
        let component = varint(&mut data, 5)?;
        assert_eq!(added + removed, 1);

        let mut creative = vec![added as u8, removed as u8];
        put_varint(&mut creative, component as usize);
        if added == 1 {
            put_varint(&mut creative, data.len());
            creative.extend(data);
        } else {
            assert!(data.is_empty());
        }
        if added == 1 && item.id == Item::HORN {
            // The independent protocol codec must agree on the holder and
            // all five fields of the direct payload.
            use crate::item_components_crafting::component::{InstrumentComponent, RegistryValue};
            let decoded = InstrumentComponent::decode(data, &registry).unwrap();
            match decoded.0 {
                RegistryValue::Reference(key) => assert_eq!(key.as_str(), "fixture:signal"),
                RegistryValue::Direct(metadata) => {
                    assert_eq!(metadata.use_duration, 1.25);
                    assert_eq!(metadata.range, 32.);
                    assert_eq!(metadata.durability_damage, 3);
                }
            }
            assert!(
                components::component_hash(
                    Item::INSTRUMENT,
                    item.components().get(Item::INSTRUMENT).unwrap(),
                )
                .is_some()
            );
        }
        let decoded = Menu::creative_stack(&registry, id, count, &creative).unwrap();
        assert_eq!(&decoded, item);
    }
    let mut unknown = Item::new(Item::HORN, 1)?;
    unknown.set_instrument("fixture:unknown")?;
    assert!(!supported_with_registry(&unknown, &registry));
    assert!(write_stack(&mut Vec::new(), &registry, Some(&unknown)).is_err());
    Ok(())
}

#[test]
fn custom_open_packets_use_specialized_screens_and_slot_counts() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let layouts = [
        ("furnace", 3, 39),
        ("blast_furnace", 3, 39),
        ("smoker", 3, 39),
        ("crafting", 10, 46),
        ("brewing_stand", 5, 41),
        ("enchantment", 2, 38),
        ("anvil", 3, 39),
        ("grindstone", 3, 39),
        ("loom", 4, 40),
        ("stonecutter", 2, 38),
        ("cartography_table", 3, 39),
        ("smithing", 4, 40),
        ("beacon", 1, 37),
        ("merchant", 3, 39),
        ("lectern", 1, 1),
        ("shulker_box", 27, 63),
        ("crafter_3x3", 9, 46),
        ("generic_9x4", 36, 72),
    ];
    for (offset, (name, size, slots)) in layouts.into_iter().enumerate() {
        let kind = super::PluginMenuKind::from_wire(3 + offset as i32, size).unwrap();
        let mut menu = kind.create(1, vec![None; size])?;
        let packet = menu.open_type_for_plugin(kind, Tag::String("Custom".into()), &registry)?;
        let menu_id = registry
            .id("minecraft:menu", &format!("minecraft:{name}"))
            .unwrap();
        assert_eq!(&packet[..2], &[1, menu_id as u8], "{name}");
        assert_eq!(menu.slot_count(), slots, "{name}");
        assert_eq!(menu.container().len(), size, "{name}");
        let inventory = std::array::from_fn(|_| None);
        let content = menu.full_sync(&inventory, &registry)?;
        assert_eq!(content[2] as usize, slots, "{name}");
        if name != "lectern" {
            assert_eq!(menu.player_index(size), Some(9), "{name}");
            assert_eq!(menu.player_index(size + 35), Some(8), "{name}");
        }
        assert!(kind.create(1, vec![None; size + 1]).is_err());
    }
    Ok(())
}

#[test]
fn custom_workbench_keeps_plugin_owned_contents_on_close() -> io::Result<()> {
    let registry = crate::registry::heightmap_registry();
    let stone = Item::new("minecraft:stone", 1)?;
    let mut backing = vec![None; 10];
    backing[1] = Some(stone.clone());
    let mut menu = super::PluginMenuKind::Workbench.create(1, backing.clone())?;
    let mut inventory = std::array::from_fn(|_| None);
    menu.set_plugin_cursor(Some(stone.clone()));
    let click = Click::new(1, 0, 0, 0, super::ContainerInput::Pickup);
    let edit = menu.click(&mut inventory, &click, false, &registry)?;
    assert!(edit.resync);
    assert_eq!(menu.container(), backing);
    assert_eq!(menu.cursor(), Some(&stone));

    assert!(menu.close(&mut inventory, &registry)?.is_empty());
    assert_eq!(menu.container(), backing);
    assert_eq!(inventory.iter().flatten().collect::<Vec<_>>(), vec![&stone]);
    Ok(())
}

#[cfg(test)]
fn append_delimited_component(
    bytes: &mut Vec<u8>,
    registry: &RegistrySnapshot,
    key: &str,
    value: &[u8],
) {
    put_varint(bytes, registry.id(COMPONENTS, key).unwrap() as usize);
    put_varint(bytes, value.len());
    bytes.extend(value);
}

#[test]
fn full_inventory_bridge_preserves_item_model_and_attribute_modifiers() -> io::Result<()> {
    let registry = crate::registry::component_test_registry();
    let mut model = Vec::new();
    crate::protocol::put_string(&mut model, "fixture:custom_model");
    let mut attributes = vec![1, 0]; // one modifier of registry attribute zero
    crate::protocol::put_string(&mut attributes, "fixture:extra_damage");
    attributes.extend(2.5f64.to_be_bytes());
    attributes.extend([0, 1, 1]); // add value, main hand, hidden display
    let item_id = registry.id("minecraft:item", "minecraft:stone").unwrap();
    let mut stack = vec![1];
    put_varint(&mut stack, item_id as usize);
    stack.extend([2, 0]);
    append_delimited_component(&mut stack, &registry, ITEM_MODEL, &model);
    append_delimited_component(&mut stack, &registry, ATTRIBUTE_MODIFIERS, &attributes);

    let mut inventory = vec![1, 0]; // first slot empty
    put_varint(&mut inventory, stack.len());
    inventory.extend(stack);
    let items = read_plugin_stacks(&inventory, 2, &registry)?;
    assert!(items[0].is_none());
    let item = items[1].as_ref().unwrap();
    assert_eq!(
        item.components().get(ITEM_MODEL),
        Some(&Tag::String("fixture:custom_model".into()))
    );
    let Some(Tag::List(modifiers)) = item.components().get(ATTRIBUTE_MODIFIERS) else {
        panic!("missing attribute modifiers");
    };
    let [Tag::Compound(modifier)] = modifiers.as_slice() else {
        panic!("expected one attribute modifier");
    };
    assert_eq!(
        modifier.get("type"),
        Some(&Tag::String("minecraft:attack_damage".into()))
    );
    assert_eq!(modifier.get("slot"), Some(&Tag::String("mainhand".into())));

    let saved = Item::parse_template(match &item.compound(None) {
        Tag::Compound(fields) => fields,
        _ => unreachable!(),
    })?;
    let mut actual = Vec::new();
    write_stack(&mut actual, &registry, Some(&saved))?;
    let mut expected = vec![1, item_id as u8, 2, 0];
    for (key, bytes) in [(ITEM_MODEL, model), (ATTRIBUTE_MODIFIERS, attributes)] {
        put_varint(
            &mut expected,
            registry.id(COMPONENTS, key).unwrap() as usize,
        );
        expected.extend(bytes);
    }
    assert_eq!(actual, expected);
    assert!(read_plugin_stacks(&inventory[..inventory.len() - 1], 2, &registry).is_err());
    Ok(())
}

#[test]
fn creative_stack_applies_registered_values_and_more_than_twenty_two_entries() -> io::Result<()> {
    let registry = crate::registry::component_test_registry();
    let item = registry.id("minecraft:item", "minecraft:stone").unwrap();
    let removed: Vec<_> = crate::components::BUILTIN_TYPES
        .iter()
        .filter(|kind| {
            !matches!(
                kind.id,
                LODESTONE_TRACKER
                    | "minecraft:glider"
                    | CUSTOM_DATA
                    | "minecraft:instrument"
                    | "minecraft:damage_type"
            ) && crate::consumption::custom::removal::key(kind.id).is_none()
        })
        .take(25)
        .collect();
    let mut patch = vec![4, removed.len() as u8];
    append_delimited_component(&mut patch, &registry, LODESTONE_TRACKER, &[0, 0]);
    append_delimited_component(&mut patch, &registry, "minecraft:glider", &[]);
    append_delimited_component(&mut patch, &registry, CUSTOM_DATA, &[10, 0]);
    append_delimited_component(&mut patch, &registry, "minecraft:damage_type", &[0]);
    for kind in &removed {
        put_varint(
            &mut patch,
            registry.id(COMPONENTS, kind.id).unwrap() as usize,
        );
    }

    let stack = Menu::creative_stack(&registry, item, 1, &patch).unwrap();
    assert!(
        matches!(stack.components().get(LODESTONE_TRACKER), Some(Tag::Compound(fields)) if fields.get("tracked") == Some(&Tag::Byte(0)))
    );
    assert_eq!(
        stack.components().get("minecraft:glider"),
        Some(&Tag::Compound(Compound::new()))
    );
    for kind in &removed {
        assert_eq!(
            stack.components().get(format!("!{}", kind.id).as_str()),
            Some(&Tag::Compound(Compound::new()))
        );
    }
    let mut written = Vec::new();
    write_stack(&mut written, &registry, Some(&stack))?;
    assert_eq!(&written[..4], &[1, item as u8, 4, 25]);

    patch[1] += 1;
    put_varint(
        &mut patch,
        registry.id(COMPONENTS, LODESTONE_TRACKER).unwrap() as usize,
    );
    assert!(Menu::creative_stack(&registry, item, 1, &patch).is_none());
    let mut malformed = vec![1, 0];
    append_delimited_component(&mut malformed, &registry, "minecraft:glider", &[1]);
    assert!(Menu::creative_stack(&registry, item, 1, &malformed).is_none());
    let mut unknown_holder = vec![1, 0];
    append_delimited_component(
        &mut unknown_holder,
        &registry,
        "minecraft:damage_type",
        &[1],
    );
    assert!(Menu::creative_stack(&registry, item, 1, &unknown_holder).is_none());
    Ok(())
}

#[test]
fn blocks_attacks_round_trips_creative_saved_and_clientbound_stacks() -> io::Result<()> {
    let registry = crate::registry::component_test_registry();
    let component = serde_json::from_value::<BlocksAttacks>(serde_json::json!({
        "block_delay_seconds": 0.4,
        "bypassed_by": "#example:bypass",
        "damage_reductions": [{"type": "generic", "base": 1.0, "factor": 0.25}],
        "block_sound": {"sound_id": "example:block"}
    }))
    .map_err(io::Error::other)?;
    let payload = component.encode(&registry).map_err(io::Error::other)?;
    let mut patch = vec![1, 0];
    append_delimited_component(&mut patch, &registry, BlocksAttacks::ID, &payload);
    let id = registry.id("minecraft:item", "minecraft:stone").unwrap();
    let item = Menu::creative_stack(&registry, id, 1, &patch).unwrap();
    assert!(matches!(
        item.components().get(BlocksAttacks::ID),
        Some(Tag::Compound(_))
    ));
    assert_eq!(
        item.blocks_attacks(Some(&registry)),
        Some(component.clone())
    );
    let Tag::Compound(saved) = item.compound(None) else {
        unreachable!()
    };
    let mut saved = Item::parse_template(&saved)?;
    let mut bytes = Vec::new();
    write_stack(&mut bytes, &registry, Some(&saved))?;
    assert!(bytes.ends_with(&payload));
    saved.insert_patch_component(BlocksAttacks::ID, Tag::ByteArray(payload));
    assert_eq!(saved.blocks_attacks(Some(&registry)), Some(component));
    Ok(())
}
