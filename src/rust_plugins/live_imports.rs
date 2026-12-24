// SPDX-License-Identifier: GPL-3.0-only
use super::{text as rich_text, *};
use crate::{
    auxiliary::EntityPose,
    brewing::CONTENTS,
    consumption::drink::Bottle,
    crafting::dye,
    effects::Instance,
    play::{
        ClientFeedback, ExperienceEdit, PlayerDetails, PlayerLocation, PluginVital, TeleportCause,
        ViewerChange,
    },
    player_data::Item,
    properties::GameMode,
    registry::RegistrySnapshot,
};
use abi::{
    block::BlockState,
    item::ItemStack,
    services::BossFlags,
    text::TextComponent,
    types::{BlockPos, PotionEffect},
};
use rustolia_plugin_api::services::{PluginError, ServiceResult};

const CUSTOM_DATA: &str = "minecraft:custom_data";
const MODEL_DATA: &str = "minecraft:custom_model_data";
const ITEM_PDC: &str = "PublicBukkitValues";

pub(super) fn block_state([x, y, z]: [i32; 3], block: &crate::chunk::BlockState) -> BlockState {
    BlockState {
        pos: BlockPos { x, y, z },
        material: namespaced(&block.name().to_string_lossy()),
        properties: block
            .properties()
            .into_iter()
            .flat_map(Compound::iter)
            .filter_map(|(key, value)| match value {
                Tag::String(value) => Some((key.to_string_lossy(), value.to_string_lossy())),
                _ => None,
            })
            .collect(),
    }
}

pub(super) fn namespaced(name: &str) -> NamespacedKey {
    let (namespace, key) = name.split_once(':').unwrap_or(("minecraft", name));
    NamespacedKey {
        namespace: namespace.into(),
        key: key.into(),
    }
}

pub(super) fn identifier(key: NamespacedKey) -> Result<String, Error> {
    key_string(key).map_err(|_| invalid("invalid resource identifier"))
}

pub(super) fn vector([x, y, z]: [f64; 3]) -> Vector3 {
    Vector3 { x, y, z }
}

fn coordinates(value: Vector3) -> [f64; 3] {
    [value.x, value.y, value.z]
}

pub(super) fn location(world: Uuid, pose: PlayerLocation) -> Location {
    let [yaw, pitch] = pose.rotation;
    Location {
        world,
        position: vector(pose.pos),
        yaw,
        pitch,
    }
}

fn valid_position([x, y, z]: [f64; 3]) -> bool {
    x.abs() < 29_999_984. && z.abs() < 29_999_984. && (-2048. ..=512.).contains(&y)
}

pub(super) fn owned_position(world: &WorldAccess, pos: Vector3) -> Result<[f64; 3], Error> {
    let pos = coordinates(pos);
    if !valid_position(pos) {
        return Err(invalid("position out of bounds"));
    }
    let chunk = EntityPose {
        pos,
        ..Default::default()
    }
    .chunk();
    if !world.scheduler().owns(chunk) {
        return Err(Error::WrongRegion);
    }
    Ok(pos)
}

pub(super) fn spawned_uuid(world: &WorldAccess, id: i32) -> Result<Uuid, Error> {
    world
        .plugin_entities(id)
        .into_iter()
        .next()
        .map(|view| uuid(view.uuid))
        .ok_or(Error::Retired)
}

impl LiveServer {
    pub(super) fn set_block(
        &self,
        id: Uuid,
        state: BlockState,
        physics: bool,
    ) -> Result<(), Error> {
        let world = &self.world(id)?.access;
        let BlockPos { x, y, z } = state.pos;
        if !world.scheduler().owns(ChunkPos::new(x >> 4, z >> 4)) {
            return Err(Error::WrongRegion);
        }
        if physics {
            return Err(Error::Unavailable(
                "block physics updates are unavailable".into(),
            ));
        }
        let state_id = self.resolve_state(state)?;
        world
            .plugin_set_block([x, y, z], state_id)
            .map_err(block_error)?;
        Ok(())
    }

    fn resolve_state(&self, state: BlockState) -> Result<u32, Error> {
        let name = identifier(state.material)?;
        let properties: Vec<_> = state
            .properties
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();
        if properties.is_empty() {
            self.registry.default_block_state(&name)
        } else {
            self.registry.block_state_id(&name, &properties)
        }
        .ok_or_else(|| invalid("unknown block state or invalid properties"))
    }
}

fn accepted(queued: bool) -> Result<(), Error> {
    queued.then_some(()).ok_or_else(unavailable)
}

pub(super) fn player_reply(queued: Option<bool>) -> Result<(), Error> {
    match queued {
        Some(true) => Ok(()),
        Some(false) => Err(Error::Retired),
        None => Err(unavailable()),
    }
}

pub(super) fn component_tag(message: &TextComponent) -> Result<Tag, Error> {
    if rich_text::to_plain(message).len() > 8192 {
        return Err(invalid("component exceeds text limit"));
    }
    Ok(rich_text::to_nbt(message))
}

pub(super) fn encode_component(component: &Tag) -> Result<Vec<u8>, Error> {
    let encoded = nbt::write_network(component).map_err(|_| invalid("invalid text component"))?;
    if encoded.len() > 1024 * 1024 - 1 {
        return Err(invalid("component exceeds packet limit"));
    }
    crate::chat::ComponentSerialization::from_nbt(component)
        .map_err(|_| invalid("invalid text component"))?;
    Ok(encoded)
}

fn component_bytes(message: &TextComponent) -> Result<Vec<u8>, Error> {
    encode_component(&component_tag(message)?)
}

pub(super) fn send_component(live: &LiveServer, id: i32, component: &Tag) -> Result<(), Error> {
    // An empty reply checks the same login and chat visibility as a plain reply.
    player_reply(live.players.plugin_messages(id, Vec::new()))?;
    let mut packet = Vec::new();
    crate::protocol::put_varint(&mut packet, 124);
    packet.extend(encode_component(component)?);
    packet.push(0); // System chat overlay flag.
    accepted(live.players.send_virtual_packet(id, &packet))
}

fn item_enchantment_component(item: &Item) -> &str {
    if item.id == "minecraft:enchanted_book" {
        crate::enchantments::STORED
    } else {
        crate::enchantments::ACTIVE
    }
}

const DAMAGE: &str = "minecraft:damage";
const TOOLTIP: &str = "minecraft:tooltip_display";
// The legacy additional-tooltip flag covers a group of component tooltips.
const ADDITIONAL: &[&str] = &[
    "minecraft:banner_patterns",
    "minecraft:bees",
    "minecraft:block_entity_data",
    "minecraft:block_state",
    "minecraft:bundle_contents",
    "minecraft:charged_projectiles",
    "minecraft:container",
    "minecraft:container_loot",
    "minecraft:firework_explosion",
    "minecraft:fireworks",
    "minecraft:instrument",
    "minecraft:map_id",
    "minecraft:painting/variant",
    "minecraft:pot_decorations",
    CONTENTS,
    "minecraft:tropical_fish/pattern",
    "minecraft:written_book_content",
];

fn tooltip(item: &Item, flags: Vec<String>) -> Result<Tag, Error> {
    let mut hidden = Vec::new();
    let mut seen = BTreeSet::new();
    for flag in &flags {
        if !seen.insert(flag) {
            return Err(invalid("duplicate hide flag"));
        }
        let component = match flag.as_str() {
            "hide_enchants" => item_enchantment_component(item),
            "hide_attributes" => "minecraft:attribute_modifiers",
            "hide_additional_tooltip" => {
                hidden.extend(ADDITIONAL.iter().map(|&id| Tag::String(id.into())));
                continue;
            }
            "hide_unbreakable" => Item::UNBREAKABLE,
            "hide_dye" => dye::COMPONENT,
            _ => return Err(invalid("unknown hide flag")),
        };
        hidden.push(Tag::String(component.into()));
    }
    Ok(Tag::Compound(
        [("hidden_components", Tag::List(hidden))]
            .into_iter()
            .collect(),
    ))
}

fn hide_flags(components: &Compound) -> Vec<String> {
    let Some(Tag::Compound(display)) = components.get(TOOLTIP) else {
        return Vec::new();
    };
    let Some(Tag::List(hidden)) = display.get("hidden_components") else {
        return Vec::new();
    };
    let mut flags = Vec::new();
    for tag in hidden {
        let Tag::String(id) = tag else { continue };
        let flag = match id.to_string_lossy().as_str() {
            crate::enchantments::ACTIVE | crate::enchantments::STORED => "hide_enchants",
            "minecraft:attribute_modifiers" => "hide_attributes",
            Item::UNBREAKABLE => "hide_unbreakable",
            dye::COMPONENT => "hide_dye",
            key if ADDITIONAL.contains(&key) => "hide_additional_tooltip",
            _ => continue,
        };
        if !flags.iter().any(|existing| existing == flag) {
            flags.push(flag.to_owned());
        }
    }
    flags
}

fn potion_instance(effect: PotionEffect) -> Result<Instance, Error> {
    let kind = effect_kind(effect.kind)?;
    // A persisted infinite effect uses the signed duration -1.
    let duration = match effect.duration_ticks {
        u32::MAX => -1,
        ticks => signed(ticks)?,
    };
    let fields = [
        ("id", Tag::String(kind.name().into())),
        ("duration", Tag::Int(duration)),
        ("amplifier", Tag::Byte(effect.amplifier as i8)),
        ("ambient", Tag::Byte(i8::from(effect.ambient))),
        ("show_particles", Tag::Byte(i8::from(effect.particles))),
        ("show_icon", Tag::Byte(i8::from(effect.icon))),
    ]
    .into_iter()
    .collect();
    Instance::from_nbt(&fields).map_err(|_| invalid("invalid potion effect"))
}

pub(super) fn item_from_abi(registry: &RegistrySnapshot, stack: ItemStack) -> Result<Item, Error> {
    let name = identifier(stack.material)?;
    let capacity = registry
        .id("minecraft:item", &name)
        .and_then(|id| registry.item_metadata(id))
        .ok_or_else(|| invalid("unknown item"))?
        .max_stack_size;
    if !(1..=u32::from(capacity)).contains(&stack.count) {
        return Err(invalid("item count out of bounds"));
    }
    if stack.lore.len() > 256
        || stack.enchantments.len() > MAX_REGISTRATIONS
        || stack.pdc.len() > MAX_REGISTRATIONS
        || stack.potion_effects.len() > crate::consumption::custom::EFFECTS
        || stack.hide_flags.len() > 5
    {
        return Err(invalid("too many item components"));
    }
    let mut item =
        Item::new(&name, stack.count as u8).map_err(|_| invalid("invalid item stack"))?;
    if let Some(name) = stack.display_name {
        item.add_text_name(crate::anvil::CUSTOM_NAME, component_tag(&name)?)
            .map_err(|_| invalid("invalid item name"))?;
    }
    let lore = stack
        .lore
        .iter()
        .map(component_tag)
        .collect::<Result<Vec<_>, _>>()?;
    item.add_lore(lore, false)
        .map_err(|_| invalid("invalid item lore"))?;
    for (key, level) in stack.enchantments {
        let key = identifier(key)?;
        let level = u8::try_from(level)
            .ok()
            .filter(|level| *level > 0)
            .ok_or_else(|| invalid("invalid enchantment level"))?;
        if item.id == "minecraft:enchanted_book" {
            item.set_stored_enchantment(&key, level, registry)
        } else {
            item.set_enchantment(&key, level, registry)
        }
        .map_err(|_| invalid("invalid enchantment"))?;
    }
    if stack.unbreakable {
        item.set_unbreakable();
    }
    if let Some(rgb) = stack.dye_color {
        item.set_dyed_color(rgb as i32);
    }
    if stack.custom_model_data.is_some()
        || !stack.pdc.is_empty()
        || stack.damage.is_some()
        || stack.potion_type.is_some()
        || stack.potion_color.is_some()
        || !stack.potion_effects.is_empty()
    {
        let mut components = item.components().clone();
        if let Some(damage) = stack.damage {
            if damage < 0 {
                return Err(invalid("negative item damage"));
            }
            components.insert(DAMAGE, Tag::Int(damage));
        }
        let bottle = Bottle {
            base: stack.potion_type.map(identifier).transpose()?,
            color: stack.potion_color.map(|color| color as i32),
            effects: stack
                .potion_effects
                .into_iter()
                .map(potion_instance)
                .collect::<Result<_, _>>()?,
            name: None,
        };
        let fields = bottle.fields();
        if !fields.is_empty() {
            components.insert(CONTENTS, Tag::Compound(fields));
        }
        if let Some(model) = stack.custom_model_data {
            let encoded = model as f32;
            if f64::from(encoded) != f64::from(model) {
                return Err(invalid("model data cannot be represented exactly"));
            }
            components.insert(
                MODEL_DATA,
                Tag::Compound(
                    [("floats", Tag::List(vec![Tag::Float(encoded.to_bits())]))]
                        .into_iter()
                        .collect(),
                ),
            );
        }
        if !stack.pdc.is_empty() {
            let mut data = Compound::new();
            for (key, value) in stack.pdc {
                if data
                    .insert(key_string(key)?, write_pdc_value(value)?)
                    .is_some()
                {
                    return Err(invalid("duplicate item persistent data key"));
                }
            }
            components.insert(
                CUSTOM_DATA,
                Tag::Compound([(ITEM_PDC, Tag::Compound(data))].into_iter().collect()),
            );
        }
        item = item_with_components(&item, components)?;
    }
    let mut encoded = Vec::new();
    crate::menu::write_stack(&mut encoded, registry, Some(&item))
        .map_err(|_| invalid("item components cannot be sent to a player"))?;
    if encoded.len() > 256 * 1024 {
        return Err(invalid("item component data is too large"));
    }
    if !stack.hide_flags.is_empty() {
        // The shared wire validator currently only recognizes the patrol banner
        // tooltip. Keep the full component in the stored stack.
        let mut components = item.components().clone();
        components.insert(TOOLTIP, tooltip(&item, stack.hide_flags)?);
        item = item_with_components(&item, components)?;
    }
    Ok(item)
}

fn item_with_components(item: &Item, components: Compound) -> Result<Item, Error> {
    Item::parse_template(
        &[
            ("id", Tag::String(item.id.as_str().into())),
            ("count", Tag::Int(i32::from(item.count))),
            ("components", Tag::Compound(components)),
        ]
        .into_iter()
        .collect(),
    )
    .map_err(|_| invalid("invalid item component data"))
}

pub(super) fn item_snapshot(item: &Item) -> ItemStack {
    let components = item.components();
    let lore = match components.get(Item::LORE) {
        Some(Tag::List(lines)) => lines.iter().filter_map(rich_text::from_nbt).collect(),
        _ => Vec::new(),
    };
    let enchantments = match components.get(item_enchantment_component(item)) {
        Some(Tag::Compound(levels)) => levels
            .iter()
            .filter_map(|(key, level)| match level {
                Tag::Int(level) if *level > 0 => {
                    Some((namespaced(&key.to_string_lossy()), *level as u32))
                }
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    let custom_model_data = match components.get(MODEL_DATA) {
        Some(Tag::Compound(fields)) => match fields.get("floats") {
            Some(Tag::List(floats)) => match floats.first() {
                Some(Tag::Float(bits)) if f32::from_bits(*bits).is_finite() => {
                    Some(f32::from_bits(*bits) as i32)
                }
                _ => None,
            },
            _ => None,
        },
        _ => None,
    };
    let pdc = match components.get(CUSTOM_DATA) {
        Some(Tag::Compound(data)) => data.get(ITEM_PDC),
        _ => None,
    };
    let pdc = match pdc {
        Some(Tag::Compound(data)) => data
            .iter()
            .filter_map(|(key, value)| {
                Some((
                    namespaced(&key.to_string_lossy()),
                    read_pdc_value(value).ok()?,
                ))
            })
            .collect(),
        _ => Vec::new(),
    };
    let bottle = Bottle::from_item(item).unwrap_or_default();
    ItemStack {
        damage: match components.get(DAMAGE) {
            Some(Tag::Int(n)) => Some(*n),
            _ => None,
        },
        unbreakable: item.unbreakable(),
        dye_color: match components.get(dye::COMPONENT) {
            Some(Tag::Int(rgb)) => Some(*rgb as u32),
            _ => None,
        },
        potion_type: bottle.base.as_deref().map(namespaced),
        potion_color: bottle.color.map(|color| color as u32),
        potion_effects: bottle
            .effects
            .iter()
            .map(|effect| {
                let details = effect.current();
                PotionEffect {
                    kind: namespaced(effect.kind.name()),
                    duration_ticks: details.duration as u32,
                    amplifier: details.amplifier,
                    ambient: details.ambient,
                    particles: details.visible,
                    icon: details.icon,
                }
            })
            .collect(),
        hide_flags: hide_flags(components),
        material: namespaced(&item.id),
        count: u32::from(item.count),
        display_name: components
            .get(crate::anvil::CUSTOM_NAME)
            .and_then(rich_text::from_nbt),
        lore,
        custom_model_data,
        enchantments,
        pdc,
    }
}

fn same_item_metadata(mut current: ItemStack, mut requested: ItemStack) -> bool {
    use abi::pdc::Value;

    current.count = requested.count;
    let mut current_pdc = std::mem::take(&mut current.pdc);
    let mut requested_pdc = std::mem::take(&mut requested.pdc);
    let sort = |data: &mut Vec<(NamespacedKey, Value)>| {
        data.sort_by(|(a, _), (b, _)| (&a.namespace, &a.key).cmp(&(&b.namespace, &b.key)));
    };
    sort(&mut current_pdc);
    sort(&mut requested_pdc);
    current == requested
        && current_pdc.len() == requested_pdc.len()
        && current_pdc.iter().zip(&requested_pdc).all(
            |((current_key, current), (requested_key, requested))| {
                current_key == requested_key
                    && match (current, requested) {
                        (Value::Float(a), Value::Float(b)) => {
                            a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
                        }
                        (Value::Double(a), Value::Double(b)) => {
                            a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
                        }
                        _ => current == requested,
                    }
            },
        )
}

pub(super) fn slot_item_update(
    registry: &RegistrySnapshot,
    previous: Option<&Item>,
    stack: Option<ItemStack>,
) -> Result<Option<Item>, Error> {
    let Some(stack) = stack else { return Ok(None) };
    if let Some(previous) = previous.filter(|item| namespaced(&item.id) == stack.material) {
        let snapshot = item_snapshot(previous);
        if same_item_metadata(snapshot.clone(), stack.clone()) {
            let mut item = previous.clone();
            if stack.count != u32::from(item.count) {
                item.count = u8::try_from(stack.count)
                    .ok()
                    .filter(|&count| {
                        item.metadata(registry)
                            .is_some_and(|meta| (1..=meta.max_stack_size).contains(&count))
                    })
                    .ok_or_else(|| invalid("item count out of bounds"))?;
            }
            return Ok(Some(item));
        }
        // A value-only ABI cannot tell which parts of a lossy projection a
        // guest meant to replace. Keep the authoritative item on failure.
        if item_from_abi(registry, snapshot).as_ref().ok() != Some(previous) {
            return Err(invalid(
                "item metadata cannot be safely edited through this ABI",
            ));
        }
    }
    item_from_abi(registry, stack).map(Some)
}

pub(super) enum PdcTarget<'a> {
    Player(&'a PlayerEntities, i32),
    Entity(&'a WorldAccess, i32),
    Chunk(&'a WorldAccess, ChunkPos),
}

impl PdcTarget<'_> {
    pub(super) fn access(&self, update: Option<Compound>) -> Result<Compound, Error> {
        match *self {
            Self::Player(players, id) => players.plugin_persistent_data(id, update),
            Self::Entity(world, id) => world.plugin_entity_persistent_data(id, update),
            Self::Chunk(world, pos) => world.plugin_chunk_persistent_data(pos, update),
        }
        .map_err(block_error)
    }

    pub(super) fn write(&self, data: Compound) -> Result<(), Error> {
        self.access(Some(data)).map(|_| ())
    }
}

// Loaded Minecraft chunks fit in signed 22-bit coordinates on each axis.
const CHUNK_PDC: u64 = 1 << 63;
const CHUNK_BITS: u32 = 22;

pub(super) fn chunk_pdc_handle(index: usize, pos: ChunkPos) -> Result<u64, Error> {
    const HALF: i32 = 1 << (CHUNK_BITS - 1);
    let index = u64::try_from(index).map_err(|_| Error::Retired)?;
    if index >= CHUNK_PDC >> (2 * CHUNK_BITS)
        || !(-HALF..HALF).contains(&pos.x)
        || !(-HALF..HALF).contains(&pos.z)
    {
        return Err(invalid("chunk outside persistent data handle range"));
    }
    let x = (pos.x + HALF) as u64;
    let z = (pos.z + HALF) as u64;
    Ok(CHUNK_PDC | (index << (2 * CHUNK_BITS)) | (x << CHUNK_BITS) | z)
}

impl Backend {
    pub(super) fn pdc(&self, handle: u64) -> Result<(PdcTarget<'_>, Compound), Error> {
        if handle & CHUNK_PDC != 0 {
            let index = ((handle & !CHUNK_PDC) >> (2 * CHUNK_BITS)) as usize;
            let world = self
                .live
                .worlds
                .get(index)
                .map(|world| &world.access)
                .filter(|world| world.is_mounted())
                .ok_or(Error::Retired)?;
            let axis =
                |bits: u64| (bits & ((1 << CHUNK_BITS) - 1)) as i32 - (1 << (CHUNK_BITS - 1));
            let pos = ChunkPos::new(axis(handle >> CHUNK_BITS), axis(handle));
            if !world.scheduler().owns(pos) {
                return Err(Error::WrongRegion);
            }
            let target = PdcTarget::Chunk(world, pos);
            let data = target.access(None)?;
            return Ok((target, data));
        }
        let id = i32::try_from(handle as u32)
            .ok()
            .filter(|id| *id > 0)
            .ok_or(Error::Retired)?;
        let target = match handle >> 32 {
            0 => {
                let players = &self.live.players;
                if !players.owns_entity(id) {
                    return Err(Error::WrongRegion);
                }
                PdcTarget::Player(players, id)
            }
            index => {
                if !crate::scheduler::TickWorld::is_worker() {
                    return Err(Error::WrongRegion);
                }
                if self.terrain_event {
                    return Err(Error::Unavailable(
                        "entity simulation is inside a terrain callback".into(),
                    ));
                }
                let world = self
                    .live
                    .worlds
                    .get((index - 1) as usize)
                    .map(|world| &world.access)
                    .filter(|world| world.is_mounted())
                    .ok_or(Error::Retired)?;
                if !world.plugin_check_entity_owner(id).map_err(block_error)? {
                    return Err(Error::Retired);
                }
                PdcTarget::Entity(world, id)
            }
        };
        let data = target.access(None)?;
        Ok((target, data))
    }

    fn player_inventory(&self, handle: u64) -> Result<(i32, Uuid, PlayerDetails), Error> {
        let id = i32::try_from(handle).map_err(|_| Error::Retired)?;
        let player = self
            .live
            .players
            .plugin_player_uuid(id)
            .ok_or(Error::Retired)?;
        self.live
            .players
            .check_plugin_owner(id)
            .map_err(block_error)?;
        let details = self.live.players.details(id).ok_or_else(unavailable)?;
        Ok((id, uuid(player), details))
    }

    fn player_feedback(&self, id: Uuid, update: ClientFeedback) -> Result<(), Error> {
        let login = self.live.player(id)?;
        accepted(self.live.players.client_feedback(login, update)).map_err(|error| {
            if self.live.players.plugin_player_uuid(login).is_none() {
                Error::Retired
            } else {
                error
            }
        })
    }

    fn mob(
        &self,
        wanted: Uuid,
        write: bool,
    ) -> Result<(&WorldAccess, abi::entity::Snapshot), Error> {
        // A terrain hook may already hold a simulation lock. Mob access
        // uses the simulation's blocking snapshots outside those hooks.
        if self.terrain_event {
            return Err(Error::Unavailable(
                "entity simulation is inside a gameplay callback".into(),
            ));
        }
        if write && !crate::scheduler::TickWorld::is_worker() {
            return Err(Error::WrongRegion);
        }
        for (index, world) in self.live.worlds.iter().enumerate() {
            let world = &world.access;
            if !world.is_mounted() {
                continue;
            }
            if let Some(view) = world
                .plugin_entities(0)
                .into_iter()
                .find(|view| uuid(view.uuid) == wanted)
            {
                if write && !world.scheduler().owns(view.pose.chunk()) {
                    return Err(Error::WrongRegion);
                }
                return Ok((
                    world,
                    abi::entity::Snapshot {
                        id: view.id,
                        unique_id: wanted,
                        kind: namespaced(view.kind),
                        position: location(
                            LiveServer::world_id(world),
                            PlayerLocation {
                                pos: view.pose.pos,
                                rotation: view.pose.rotation,
                            },
                        ),
                        velocity: vector(view.pose.motion),
                        custom_name: view.name.map(plain),
                        // Simulation entity IDs are allocated per dimension.
                        pdc: (((index as u64) + 1) << 32) | u64::from(view.id as u32),
                    },
                ));
            }
        }
        Err(Error::Retired)
    }

    fn unload_world(&mut self, world: Uuid, save: bool, handler: u64) -> Result<(), Error> {
        let id = self.allocate_task()?;
        if self.live.unload.is_none() {
            return Err(unavailable());
        }
        if self.enabled.load(Ordering::Acquire) {
            self.schedule_world_unload(id, world, save, handler)
        } else {
            self.tasks.insert(id, Task::PendingUnload { world, save, handler });
            Ok(())
        }
    }

    pub(super) fn schedule_world_unload(
        &mut self,
        id: u64,
        world: Uuid,
        save: bool,
        handler: u64,
    ) -> Result<(), Error> {
        let weak = self.store.get().ok_or(Error::Retired)?.clone();
        let enabled = self.enabled.clone();
        let live = self.live.clone();
        let handle = self.live.worlds.first().ok_or_else(unavailable)?.access.scheduler()
            .schedule_global(1, None, move |_, _| {
                if !enabled.load(Ordering::Acquire) {
                    return;
                }
                let weak = weak.clone();
                live.unload_world(world, save, move |result| {
                    let Some(store) = weak.upgrade() else { return };
                    let mut store = store.lock();
                    let backend = store.backend_mut();
                    if !backend.enabled.load(Ordering::Acquire) || backend.tasks.remove(&id).is_none() {
                        return;
                    }
                    let output = rustolia_plugin_api::wire::encode(&result)
                        .and_then(|bytes| store.extended_callback(handler, bytes).map_err(|error| error.to_string()));
                    if let Err(error) = output {
                        eprintln!("[{}] world unload callback failed: {error:#}", store.backend_mut().name);
                    }
                });
            })
            .map_err(|error| Error::Unavailable(format!("scheduler: {error:?}")))?;
        self.tasks.insert(id, Task::Tick(handle));
        Ok(())
    }

    fn teleport_entity(
        &mut self,
        id: Uuid,
        target: Location,
        completion: u64,
    ) -> Result<(), Error> {
        let world = &self.live.world(target.world)?.access;
        let dimension = world.dimension_key().ok_or(Error::Retired)?;
        let pos = coordinates(target.position);
        if !valid_position(pos) || !target.yaw.is_finite() || !target.pitch.is_finite() {
            return Err(invalid("invalid teleport destination"));
        }
        if !self.enabled.load(Ordering::Acquire) {
            return Err(Error::Retired);
        }
        if let Ok(player) = self.live.player(id) {
            let task = self.allocate_task()?;
            let store = self.store.get().ok_or(Error::Retired)?.clone();
            let serial = self.pool.reserve_completion()?;
            let pool = Arc::downgrade(&self.pool);
            // Bukkit's explicit plugin teleport cause, using the same
            // owner handoff and completion as other API teleports.
            let queued = self.live.players.teleport_to_key(
                player,
                &dimension,
                PlayerLocation {
                    pos,
                    rotation: [target.yaw, target.pitch],
                },
                TeleportCause::Api(2),
                Box::new(move |_| {
                    if let Some(pool) = pool.upgrade() {
                        pool.complete(
                            serial,
                            Box::new(move || {
                                Self::run(&store, task, completion, true, None);
                            }),
                        );
                    }
                }),
            );
            if !queued {
                self.pool.cancel_completion(serial);
                return Err(unavailable());
            }
            self.tasks.insert(task, Task::Completion(serial));
            return Ok(());
        }
        let (source, entity) = self.mob(id, true)?;
        if LiveServer::world_id(source) != target.world {
            return Err(Error::Unavailable(
                "cross-world simulation entity teleport is unavailable".into(),
            ));
        }
        let source = source.clone();
        let task = self.enqueue(Job {
            schedule: rustolia_plugin_api::scheduler::Schedule::new(Owner::Async, 0, None)
                .map_err(Error::Invalid)?,
            handler: completion,
            retired: None,
        })?;
        let result = source
            .plugin_teleport_entity(entity.id, pos, target.yaw, target.pitch)
            .map_err(block_error)
            .and_then(accepted);
        if result.is_err() {
            self.cancel(task);
        }
        result
    }

    fn queue_player_command(&mut self, id: Uuid, command: String) -> Result<bool, Error> {
        let body = command.strip_prefix('/').unwrap_or(&command);
        if !gameplay::valid_command(body) {
            return Err(invalid("invalid player command"));
        }
        let player = self.live.player(id)?;
        let entity = self
            .live
            .players
            .get(uuid_bytes(id))
            .ok_or(Error::Retired)?;
        let manager = self
            .live
            .manager
            .get()
            .and_then(Weak::upgrade)
            .ok_or(Error::Retired)?;
        let sender = CommandSender::Player(id);
        let label = body
            .split_whitespace()
            .next()
            .ok_or_else(|| invalid("empty player command"))?;
        if !manager
            .labels(&sender)
            .iter()
            .any(|registered| registered.eq_ignore_ascii_case(label))
        {
            return Ok(false);
        }
        let task = self.allocate_task()?;
        let store = self.store.get().ok_or(Error::Retired)?.clone();
        let retired = store.clone();
        let manager = Arc::downgrade(&manager);
        let mut body = Some(body.to_string());
        let handle = entity
            .add(
                1,
                None,
                move |_, _| {
                    if !Self::claim_task(&store, task) {
                        return;
                    }
                    if let Some(manager) = manager.upgrade()
                        && let Some(body) = body.take()
                        && let Some(lines) = manager.invoke(CommandSender::Player(id), &body, false)
                    {
                        for line in lines {
                            let _ = manager.live.send(player, line);
                        }
                    }
                },
                Some(Box::new(move || {
                    Self::claim_task(&retired, task);
                })),
            )
            .map_err(|error| Error::Unavailable(format!("player command scheduler: {error:?}")))?;
        self.tasks.insert(task, Task::Tick(handle));
        Ok(true)
    }
}

impl abi::entity::Host for Backend {
    fn inspect(&mut self, wanted: Uuid) -> Result<abi::entity::Snapshot, Error> {
        let (id, position) = if let Some((player, id, position)) = self.visible_player
            && player == wanted
        {
            (id, position)
        } else if let Ok(id) = self.live.player(wanted) {
            let state = self.live.players.state(id).ok_or(Error::Retired)?;
            let world = self.live.player_world(id).ok_or(Error::Retired)?;
            (
                id,
                location(LiveServer::world_id(&world.access), state.location),
            )
        } else {
            return self.mob(wanted, false).map(|(_, snapshot)| snapshot);
        };
        Ok(abi::entity::Snapshot {
            id,
            unique_id: wanted,
            kind: namespaced("minecraft:player"),
            position,
            velocity: vector(
                self.live
                    .players
                    .plugin_player_velocity(id)
                    .unwrap_or([0.; 3]),
            ),
            custom_name: None,
            pdc: id as u64,
        })
    }

    fn set_velocity(&mut self, id: Uuid, velocity: Vector3) -> Result<(), Error> {
        let velocity = coordinates(velocity);
        if !velocity.into_iter().all(f64::is_finite) {
            return Err(invalid("invalid velocity"));
        }
        let player = match self.live.player(id) {
            Ok(player) => player,
            Err(_) => {
                self.mob(id, true)?;
                return Err(Error::Unavailable(
                    "simulation entity velocity edits are unavailable".into(),
                ));
            }
        };
        self.live
            .players
            .plugin_set_player_velocity(player, velocity)
            .map_err(block_error)
    }

    fn set_custom_name(&mut self, id: Uuid, name: Option<TextComponent>) -> Result<(), Error> {
        if self.live.player(id).is_ok() {
            return Err(Error::Unavailable(
                "player custom names are unavailable".into(),
            ));
        }
        // Mob::custom_name and its metadata store literal strings. JSON here
        // would display the markup itself. Keep the visible text of each span.
        let name = name.as_deref().map(rich_text::to_plain);
        if name.as_ref().is_some_and(|name| name.len() > 256) {
            return Err(invalid("entity name too long"));
        }
        let (world, entity) = self.mob(id, true)?;
        accepted(
            world
                .plugin_edit_entity(entity.id, 0, name, false)
                .map_err(block_error)?,
        )
    }

    fn teleport_async(&mut self, id: Uuid, target: Location, completion: u64) -> Result<(), Error> {
        self.teleport_entity(id, target, completion)
    }

    fn remove(&mut self, id: Uuid) -> Result<(), Error> {
        if self.live.player(id).is_ok() {
            return Err(Error::Denied);
        }
        let (world, entity) = self.mob(id, true)?;
        accepted(world.plugin_remove_entity(entity.id).map_err(block_error)?)
    }
}

pub(super) fn sound_category(category: &str) -> Result<u8, Error> {
    [
        "master", "music", "record", "weather", "block", "hostile", "neutral", "player", "ambient",
        "voice", "ui",
    ]
    .iter()
    .position(|&name| name == category)
    .map(|n| n as u8)
    .ok_or_else(|| invalid("unknown sound category"))
}

pub(super) fn check_batch(size: usize) -> Result<(), Error> {
    if size > 4096 {
        return Err(invalid("too many block changes"));
    }
    Ok(())
}

fn signed(value: u32) -> Result<i32, Error> {
    i32::try_from(value).map_err(|_| invalid("value exceeds protocol range"))
}

pub(super) fn damage_source(
    source: &str,
    is_player: impl FnOnce(i32) -> bool,
) -> Result<(i32, &'static str), Error> {
    if source.is_empty() {
        return Ok((0, "generic"));
    }
    if let Ok(id) = source.parse::<i32>()
        && id >= 0
    {
        let cause = if id == 0 {
            "generic"
        } else if is_player(id) {
            "player_attack"
        } else {
            "mob_attack"
        };
        return Ok((id, cause));
    }
    const CAUSES: &[&str] = &[
        "in_fire",
        "campfire",
        "lightning_bolt",
        "on_fire",
        "lava",
        "hot_floor",
        "sulfur_cube_hot",
        "in_wall",
        "cramming",
        "drown",
        "starve",
        "cactus",
        "fall",
        "ender_pearl",
        "fly_into_wall",
        "out_of_world",
        "generic",
        "magic",
        "wither",
        "dragon_breath",
        "dry_out",
        "sweet_berry_bush",
        "freeze",
        "stalagmite",
        "falling_block",
        "falling_anvil",
        "falling_stalactite",
        "sting",
        "mob_attack",
        "mob_attack_no_aggro",
        "player_attack",
        "spear",
        "arrow",
        "trident",
        "mob_projectile",
        "spit",
        "wind_charge",
        "fireworks",
        "fireball",
        "unattributed_fireball",
        "wither_skull",
        "thrown",
        "indirect_magic",
        "thorns",
        "explosion",
        "player_explosion",
        "sonic_boom",
        "bad_respawn_point",
        "outside_border",
        "generic_kill",
        "mace_smash",
    ];
    let key = source.strip_prefix("minecraft:").unwrap_or(source);
    CAUSES
        .iter()
        .copied()
        .find(|&cause| cause == key)
        .map(|cause| (0, cause))
        .ok_or_else(|| invalid("unknown damage cause or entity ID"))
}

fn effect_kind(key: NamespacedKey) -> Result<crate::effects::Kind, Error> {
    crate::effects::Kind::lookup(&identifier(key)?).ok_or_else(|| invalid("unknown potion effect"))
}

impl Backend {
    pub(super) fn owned_player(&self, id: Uuid) -> Result<i32, Error> {
        let login = self.live.player(id)?;
        self.live
            .players
            .check_plugin_owner(login)
            .map_err(block_error)?;
        Ok(login)
    }

    fn visibility(&self, viewer: Uuid, target: Uuid, visible: bool) -> Result<(), Error> {
        let viewer = self.owned_player(viewer)?;
        let target = self.live.player(target)?;
        if viewer == target {
            return Err(invalid("cannot change self visibility"));
        }
        let players = &self.live.players;
        let inverted = players.visible_by_default(target) != visible;
        accepted(
            players.set_visibility_inverted(viewer, target, inverted)
                || players.can_see(viewer, target) == visible,
        )
    }

    fn cooldown_group(&self, item: NamespacedKey) -> Result<String, Error> {
        let key = identifier(item)?;
        self.live
            .registry
            .id("minecraft:item", &key)
            .ok_or_else(|| invalid("unknown item"))?;
        Ok(key)
    }
}

impl abi::player::Host for Backend {
    fn inspect(&mut self, id: Uuid) -> Result<abi::player::Snapshot, Error> {
        let login = self.live.player(id)?;
        let name = (self.live.snapshots)()
            .into_iter()
            .find(|player| player.id == login)
            .map(|player| player.name)
            .ok_or(Error::Retired)?;
        let state = self.live.players.state(login).ok_or(Error::Retired)?;
        let details = self.live.players.details(login).ok_or_else(unavailable)?;
        Ok(abi::player::Snapshot {
            name,
            id,
            mode: match state.mode {
                GameMode::Survival => abi::types::GameMode::Survival,
                GameMode::Creative => abi::types::GameMode::Creative,
                GameMode::Adventure => abi::types::GameMode::Adventure,
                GameMode::Spectator => abi::types::GameMode::Spectator,
            },
            health: details.vitals.health,
            food: details.vitals.food.max(0) as u32,
            saturation: details.vitals.saturation,
            exp: details.experience.progress,
            exp_level: details.experience.level.max(0) as u32,
            total_exp: details.experience.total.max(0) as u32,
            inventory: login as u64,
            ping: self.live.players.ping(login).unwrap_or_default().max(0) as u32,
            permissions: Vec::new(),
        })
    }

    fn send_message(&mut self, id: Uuid, message: TextComponent) -> Result<(), Error> {
        send_component(&self.live, self.live.player(id)?, &component_tag(&message)?)
    }

    fn send_action_bar(&mut self, id: Uuid, message: TextComponent) -> Result<(), Error> {
        self.player_feedback(id, ClientFeedback::ActionBar(component_bytes(&message)?))
    }

    fn send_title(
        &mut self,
        id: Uuid,
        title: TextComponent,
        subtitle: TextComponent,
    ) -> Result<(), Error> {
        let title = component_bytes(&title)?;
        let subtitle = component_bytes(&subtitle)?;
        self.player_feedback(id, ClientFeedback::Subtitle(subtitle))?;
        self.player_feedback(id, ClientFeedback::Title(title))
    }

    fn kick(&mut self, id: Uuid, reason: TextComponent) -> Result<(), Error> {
        accepted(self.live.players.request_kick(
            self.live.player(id)?,
            component_bytes(&reason)?,
            "PLUGIN".into(),
        ))
    }

    fn perform_command(&mut self, id: Uuid, command: String) -> Result<bool, Error> {
        self.queue_player_command(id, command)
    }

    fn teleport_async(&mut self, id: Uuid, target: Location, completion: u64) -> Result<(), Error> {
        self.live.player(id)?;
        self.teleport_entity(id, target, completion)
    }

    fn play_sound(
        &mut self,
        id: Uuid,
        sound: NamespacedKey,
        volume: f32,
        pitch: f32,
    ) -> Result<(), Error> {
        self.play_sound_in(id, sound, "master".into(), volume, pitch)
    }

    fn play_sound_in(
        &mut self,
        id: Uuid,
        sound: NamespacedKey,
        category: String,
        volume: f32,
        pitch: f32,
    ) -> Result<(), Error> {
        let category = sound_category(&category)?;
        if !volume.is_finite() || volume < 0. || !pitch.is_finite() || pitch < 0. {
            return Err(invalid("invalid sound volume or pitch"));
        }
        let player = self.live.player(id)?;
        let pos = self
            .live
            .players
            .state(player)
            .ok_or(Error::Retired)?
            .location
            .pos;
        let key = identifier(sound)?;
        let registered = self.live.registry.id("minecraft:sound_event", &key);
        self.player_feedback(
            id,
            ClientFeedback::Sound {
                key,
                registered,
                category,
                pos,
                entity: None,
                volume,
                pitch,
                seed: 0,
            },
        )
    }

    fn stop_sound(
        &mut self,
        id: Uuid,
        sound: Option<NamespacedKey>,
        category: Option<String>,
    ) -> Result<(), Error> {
        self.player_feedback(
            id,
            ClientFeedback::StopSound {
                key: sound.map(identifier).transpose()?,
                category: category.as_deref().map(sound_category).transpose()?,
            },
        )
    }

    fn send_title_times(
        &mut self,
        id: Uuid,
        fade_in: u32,
        stay: u32,
        fade_out: u32,
    ) -> Result<(), Error> {
        self.player_feedback(
            id,
            ClientFeedback::TitleTimes([signed(fade_in)?, signed(stay)?, signed(fade_out)?]),
        )
    }

    fn clear_title(&mut self, id: Uuid) -> Result<(), Error> {
        self.player_feedback(id, ClientFeedback::ClearTitle { reset: false })
    }

    fn set_game_mode(&mut self, id: Uuid, mode: abi::types::GameMode) -> Result<(), Error> {
        use abi::types::GameMode as Mode;
        let mode = match mode {
            Mode::Survival => GameMode::Survival,
            Mode::Creative => GameMode::Creative,
            Mode::Adventure => GameMode::Adventure,
            Mode::Spectator => GameMode::Spectator,
        };
        player_reply(
            self.live
                .players
                .plugin_game_mode(self.owned_player(id)?, mode),
        )
    }

    fn set_health(&mut self, id: Uuid, health: f32) -> Result<(), Error> {
        if !health.is_finite() || health < 0. {
            return Err(invalid("invalid health"));
        }
        let player = self.owned_player(id)?;
        if health == 0.0 {
            return player_reply(self.live.players.plugin_kill_player(player, "generic"));
        }
        player_reply(
            self.live
                .players
                .plugin_set_vital(player, PluginVital::Health(health)),
        )
    }

    fn set_food(&mut self, id: Uuid, food: u32, saturation: f32) -> Result<(), Error> {
        if !saturation.is_finite() || saturation < 0. {
            return Err(invalid("invalid saturation"));
        }
        let login = self.owned_player(id)?;
        for vital in [
            PluginVital::Food(food.min(20) as i32),
            PluginVital::Saturation(saturation),
        ] {
            player_reply(self.live.players.plugin_set_vital(login, vital))?;
        }
        Ok(())
    }

    fn set_exp(&mut self, id: Uuid, level: u32, progress: f32, total: u32) -> Result<(), Error> {
        if !(0.0..=1.0).contains(&progress) {
            return Err(invalid("invalid experience progress"));
        }
        let login = self.owned_player(id)?;
        for edit in [
            ExperienceEdit::Level(signed(level)?),
            ExperienceEdit::Progress(progress),
            ExperienceEdit::Total(signed(total)?),
        ] {
            accepted(self.live.players.edit_experience(login, edit))?;
        }
        Ok(())
    }

    fn add_potion_effect(
        &mut self,
        id: Uuid,
        effect: abi::types::PotionEffect,
    ) -> Result<(), Error> {
        let kind = effect_kind(effect.kind)?;
        if effect.duration_ticks == 0 {
            return Err(invalid("empty effect duration"));
        }
        let details = crate::effects::Details {
            duration: signed(effect.duration_ticks)?,
            amplifier: effect.amplifier,
            ambient: effect.ambient,
            visible: effect.particles,
            icon: effect.icon,
        };
        self.live
            .players
            .plugin_change_effect(self.live.player(id)?, kind, Some(details), |_, _| {
                Some(true)
            })
            .map_err(block_error)?;
        Ok(())
    }

    fn remove_potion_effect(&mut self, id: Uuid, kind: NamespacedKey) -> Result<(), Error> {
        self.live
            .players
            .plugin_change_effect(self.live.player(id)?, effect_kind(kind)?, None, |_, _| {
                Some(true)
            })
            .map_err(block_error)?;
        Ok(())
    }

    fn clear_potion_effects(&mut self, id: Uuid) -> Result<(), Error> {
        let login = self.owned_player(id)?;
        let effects = self
            .live
            .players
            .plugin_effects(login)
            .ok_or_else(unavailable)?;
        for effect in effects.iter() {
            self.live
                .players
                .plugin_change_effect(login, effect.kind, None, |_, _| Some(true))
                .map_err(block_error)?;
        }
        Ok(())
    }

    fn set_allow_flight(&mut self, id: Uuid, allow: bool) -> Result<(), Error> {
        accepted(
            self.live
                .players
                .plugin_edit_player_state(self.live.player(id)?, 0, i32::from(allow))
                .map_err(block_error)?,
        )
    }

    fn set_flying(&mut self, id: Uuid, flying: bool) -> Result<(), Error> {
        accepted(
            self.live
                .players
                .plugin_edit_player_state(self.live.player(id)?, 1, i32::from(flying))
                .map_err(block_error)?,
        )
    }

    fn hide_player(&mut self, viewer: Uuid, target: Uuid) -> Result<(), Error> {
        self.visibility(viewer, target, false)
    }

    fn show_player(&mut self, viewer: Uuid, target: Uuid) -> Result<(), Error> {
        self.visibility(viewer, target, true)
    }

    fn get_item_cooldown(&mut self, id: Uuid, item: NamespacedKey) -> Result<u32, Error> {
        Ok(self
            .live
            .players
            .plugin_item_cooldown(self.live.player(id)?, &self.cooldown_group(item)?)
            .map_err(block_error)? as u32)
    }

    fn set_item_cooldown(
        &mut self,
        id: Uuid,
        item: NamespacedKey,
        ticks: u32,
    ) -> Result<(), Error> {
        self.live
            .players
            .plugin_set_item_cooldown(
                self.live.player(id)?,
                self.cooldown_group(item)?,
                Some(signed(ticks)?),
            )
            .map_err(block_error)
    }

    fn set_compass_target(&mut self, id: Uuid, world: Uuid, pos: BlockPos) -> Result<(), Error> {
        let dimension = self.live.world(world)?.access.dimension();
        self.player_feedback(
            id,
            ClientFeedback::Compass {
                dimension,
                pos: [pos.x, pos.y, pos.z],
                rotation: [0.; 2],
            },
        )
    }

    fn damage(&mut self, id: Uuid, amount: f32, source: String) -> Result<(), Error> {
        if !amount.is_finite() || amount <= 0. {
            return Err(invalid("invalid damage amount"));
        }
        let (source_id, cause) = damage_source(&source, |id| {
            self.live.players.plugin_player_uuid(id).is_some()
        })?;
        let login = self.owned_player(id)?;
        player_reply(
            self.live
                .players
                .plugin_damage_player_lethal(login, amount, source_id, cause, true),
        )
    }

    fn kill(&mut self, id: Uuid, source: String) -> Result<(), Error> {
        let (_, cause) = damage_source(&source, |id| {
            self.live.players.plugin_player_uuid(id).is_some()
        })?;
        let login = self.owned_player(id)?;
        player_reply(self.live.players.plugin_kill_player(login, cause))
    }

    fn set_listed(&mut self, viewer: Uuid, target: Uuid, listed: bool) -> Result<(), Error> {
        let viewer = self.owned_player(viewer)?;
        let target = self.live.player(target)?;
        player_reply(self.live.players.plugin_set_listed(viewer, target, listed))
    }

    fn send_block_change(&mut self, id: Uuid, state: BlockState) -> Result<(), Error> {
        self.send_multi_block_change(id, vec![state])
    }

    fn send_multi_block_change(&mut self, id: Uuid, states: Vec<BlockState>) -> Result<(), Error> {
        check_batch(states.len())?;
        let login = self.live.player(id)?;
        if states.is_empty() {
            return Ok(());
        }
        let dimension = self.live.players.dimension(login).ok_or(Error::Retired)?;
        let changes = states
            .into_iter()
            .map(|state| {
                let BlockPos { x, y, z } = state.pos;
                let pos = [x, y, z];
                if crate::protocol::unpack_position(crate::protocol::pack_position(pos)) != pos {
                    return Err(invalid("block position out of range"));
                }
                Ok((pos, self.live.resolve_state(state)?))
            })
            .collect::<Result<Vec<_>, Error>>()?;
        accepted(self.live.players.send_view_change(
            login,
            &self.live.registry,
            ViewerChange::Blocks { dimension, changes },
        ))
    }
}

struct StationInventory {
    login: i32,
    player: Uuid,
    title: String,
    kind: &'static str,
    items: Arc<[Option<Item>]>,
}

impl Backend {
    fn station_inventory(&self, handle: u64) -> Result<StationInventory, Error> {
        let login = (handle >> 32) as i32;
        let player = uuid(
            self.live
                .players
                .plugin_player_uuid(login)
                .ok_or(Error::Retired)?,
        );
        self.owned_player(player)?;
        let menu = self
            .live
            .players
            .plugin_menu_snapshot(login, false)
            .filter(|menu| menu.token == handle as i32 && menu.token < 0 && !menu.plugin_closed)
            .ok_or(Error::Retired)?;
        Ok(StationInventory {
            login,
            player,
            title: menu.title,
            kind: menu.kind,
            items: menu.top,
        })
    }
}

impl abi::inventory::Host for Backend {
    fn open_menu(
        &mut self,
        player: Uuid,
        title: TextComponent,
        rows: u8,
        items: Vec<(u32, ItemStack)>,
    ) -> Result<u64, Error> {
        self.menus.open(self, player, title, rows, items)
    }

    fn close_menu(&mut self, player: Uuid) -> Result<(), Error> {
        self.menus.close(self, player)
    }

    fn inspect(&mut self, handle: u64) -> Result<abi::inventory::View, Error> {
        if menus::custom(handle) {
            return self
                .menus
                .access(self, handle, |menu| Ok(menu.view(handle)));
        }
        if handle >> 32 != 0 {
            let station = self.station_inventory(handle)?;
            return Ok(abi::inventory::View {
                id: handle,
                title: plain(station.title),
                size: station.items.len() as u32,
                viewers: vec![station.player],
            });
        }
        let (_, player, details) = self.player_inventory(handle)?;
        Ok(abi::inventory::View {
            id: handle,
            title: plain("Inventory".into()),
            size: details.inventory.len() as u32,
            viewers: vec![player],
        })
    }

    fn get_slot(&mut self, handle: u64, slot: u32) -> Result<Option<ItemStack>, Error> {
        if menus::custom(handle) {
            return self.menus.access(self, handle, |menu| menu.get(slot));
        }
        if handle >> 32 != 0 {
            let station = self.station_inventory(handle)?;
            let item = station
                .items
                .get(slot as usize)
                .ok_or_else(|| invalid("inventory slot out of bounds"))?;
            return Ok(item.as_ref().map(item_snapshot));
        }
        let (_, _, details) = self.player_inventory(handle)?;
        let stack = details
            .inventory
            .get(slot as usize)
            .ok_or_else(|| invalid("inventory slot out of bounds"))?;
        Ok(stack.as_ref().map(item_snapshot))
    }

    fn set_slot(&mut self, handle: u64, slot: u32, stack: Option<ItemStack>) -> Result<(), Error> {
        if menus::custom(handle) {
            return self.menus.access(self, handle, |menu| {
                let registry = &self.live.registry;
                // Menu access holds the menu lock. Restore the slot before
                // validating or publishing any replacement.
                let previous = menu.replace(slot, None)?;
                menu.replace(slot, previous.clone())?;
                let item = slot_item_update(registry, previous.as_ref(), stack.clone())?;
                if item == previous {
                    return Ok(());
                }
                if stack
                    .clone()
                    .map(|stack| item_from_abi(registry, stack))
                    .transpose()?
                    != item
                {
                    return Err(invalid(
                        "menu item cannot be safely edited through this ABI",
                    ));
                }
                menu.set(registry, slot, stack)
            });
        }
        if handle >> 32 != 0 {
            let station = self.station_inventory(handle)?;
            let index = slot as usize;
            let previous = station
                .items
                .get(index)
                .ok_or_else(|| invalid("inventory slot out of bounds"))?;
            let input = match station.kind {
                "WORKBENCH" => index != 0,
                "ENCHANTING" => true,
                "ANVIL" | "GRINDSTONE" | "SMITHING" | "LOOM" | "STONECUTTER" | "CARTOGRAPHY"
                | "MERCHANT" => index + 1 < station.items.len(),
                _ => false,
            };
            if !input {
                return Err(invalid("expected a workstation input slot"));
            }
            let stack = slot_item_update(&self.live.registry, previous.as_ref(), stack)?;
            return self
                .live
                .players
                .plugin_station_input(station.login, handle as i32, index, stack)
                .map_err(block_error);
        }
        let (id, _, details) = self.player_inventory(handle)?;
        let previous = details
            .inventory
            .get(slot as usize)
            .ok_or_else(|| invalid("inventory slot out of bounds"))?;
        let item = slot_item_update(&self.live.registry, previous.as_ref(), stack)?;
        if &item == previous {
            return Ok(());
        }
        if item
            .as_ref()
            .is_some_and(|item| !crate::menu::supported_with_registry(item, &self.live.registry))
        {
            return Err(invalid("item components cannot be sent to a player"));
        }
        player_reply(self.live.players.plugin_set_item(id, slot as usize, item))
    }
}

#[cfg(test)]
mod slot_tests {
    use super::*;

    #[test]
    fn slot_round_trip_keeps_rich_components_and_nested_items() {
        let registry = crate::registry::terrain_registry(&[]);
        let mut armor = Item::new("minecraft:diamond_chestplate", 1).unwrap();
        armor = item_with_components(
            &armor,
            [
                (
                    crate::enchantments::ACTIVE,
                    Tag::Compound(
                        [("minecraft:protection", Tag::Int(4))]
                            .into_iter()
                            .collect(),
                    ),
                ),
                (
                    "minecraft:trim",
                    Tag::Compound(
                        [
                            ("material", Tag::String("minecraft:gold".into())),
                            ("pattern", Tag::String("minecraft:sentry".into())),
                        ]
                        .into_iter()
                        .collect(),
                    ),
                ),
            ]
            .into_iter()
            .collect(),
        )
        .unwrap();
        let mut bundle = Item::new("minecraft:bundle", 1).unwrap();
        bundle.set_bundle_contents(&[armor.clone()], false).unwrap();

        let mut shulker = Item::new("minecraft:shulker_box", 1).unwrap();
        shulker = item_with_components(
            &shulker,
            [
                (Item::LORE, Tag::List(vec![Tag::String("Keepsakes".into())])),
                (
                    MODEL_DATA,
                    Tag::Compound(
                        [
                            (
                                "floats",
                                Tag::List(vec![
                                    Tag::Float(2.5_f32.to_bits()),
                                    Tag::Float(7_f32.to_bits()),
                                ]),
                            ),
                            ("strings", Tag::List(vec![Tag::String("alternate".into())])),
                        ]
                        .into_iter()
                        .collect(),
                    ),
                ),
                (
                    CUSTOM_DATA,
                    Tag::Compound(
                        [
                            ("other_data", Tag::Int(12)),
                            (
                                ITEM_PDC,
                                Tag::Compound(
                                    [
                                        ("example:visible", Tag::Int(3)),
                                        ("example:list", Tag::List(vec![Tag::Int(9)])),
                                    ]
                                    .into_iter()
                                    .collect(),
                                ),
                            ),
                        ]
                        .into_iter()
                        .collect(),
                    ),
                ),
            ]
            .into_iter()
            .collect(),
        )
        .unwrap();
        shulker.set_container_items(&[None, Some(bundle)]).unwrap();

        let snapshot = item_snapshot(&shulker);
        assert_eq!(snapshot.custom_model_data, Some(2));
        assert_eq!(snapshot.pdc.len(), 1);
        assert_eq!(snapshot.pdc[0].0, namespaced("example:visible"));
        let mut edit = snapshot.clone();
        edit.lore.clear();
        let restored = slot_item_update(&registry, Some(&shulker), Some(snapshot))
            .unwrap()
            .unwrap();
        assert_eq!(restored.compound(None), shulker.compound(None));
        let items = restored.container_items().unwrap();
        let nested = items[1].as_ref().unwrap().bundle_contents().unwrap();
        assert_eq!(nested, vec![armor]);
        assert!(slot_item_update(&registry, Some(&shulker), Some(edit)).is_err());
    }
}

#[test]
fn styled_item_spans_round_trip_through_inventory_and_drop_codecs() {
    let registry = RegistrySnapshot::load(crate::assets_path::resolve(
        crate::registry::VANILLA_SNAPSHOT,
    ))
    .unwrap();
    let name = rich_text::from_mini_message("<gold><bold>Gold<reset><italic> stone").unwrap();
    let line = rich_text::from_mini_message("<color:#123456>Blue<reset> plain").unwrap();
    let expected_name = rich_text::to_json(&name);
    let expected_line = rich_text::to_json(&line);
    let item = item_from_abi(
        &registry,
        ItemStack {
            material: namespaced("minecraft:stone"),
            count: 1,
            display_name: Some(name),
            lore: vec![plain("First".into()), line],
            custom_model_data: None,
            enchantments: Vec::new(),
            pdc: Vec::new(),
            damage: None,
            unbreakable: false,
            dye_color: None,
            potion_type: None,
            potion_color: None,
            potion_effects: vec![],
            hide_flags: vec![],
        },
    )
    .unwrap();
    assert!(crate::drops::stack_limit(&item, &registry).is_ok());

    // Server values are bare. Creative edits delimit each value separately.
    use crate::protocol::{put_varint, varint};
    let mut bytes = Vec::new();
    crate::menu::write_stack(&mut bytes, &registry, Some(&item)).unwrap();
    let mut body = bytes.as_slice();
    assert_eq!(varint(&mut body, 5).unwrap(), 1);
    assert_eq!(
        varint(&mut body, 5).unwrap(),
        registry.id("minecraft:item", &item.id).unwrap()
    );
    assert_eq!(varint(&mut body, 5).unwrap(), 2);
    assert_eq!(varint(&mut body, 5).unwrap(), 0);
    let mut patch = vec![2, 0];
    for _ in 0..2 {
        let id = varint(&mut body, 5).unwrap();
        let start = body;
        let count = match registry.name("minecraft:data_component_type", id) {
            Some(crate::anvil::CUSTOM_NAME) => 1,
            Some(Item::LORE) => varint(&mut body, 5).unwrap(),
            _ => panic!("unexpected item component"),
        };
        for _ in 0..count {
            let (_, size) = nbt::read_network_prefix(body, nbt::Limits::default()).unwrap();
            body = &body[size..];
        }
        let size = start.len() - body.len();
        put_varint(&mut patch, id as usize);
        put_varint(&mut patch, size);
        patch.extend_from_slice(&start[..size]);
    }
    assert!(body.is_empty());
    let mut decoded = Item::new("stone", 1).unwrap();
    assert!(crate::menu::read_patch(&patch, &registry, &mut decoded).unwrap());
    assert_eq!(decoded, item);
    let snapshot = item_snapshot(&decoded);
    assert_eq!(
        rich_text::to_json(&snapshot.display_name.unwrap()),
        expected_name
    );
    assert_eq!(snapshot.lore.len(), 2);
    assert_eq!(rich_text::to_plain(&snapshot.lore[0]), "First");
    assert_eq!(rich_text::to_json(&snapshot.lore[1]), expected_line);
}

#[path = "native.rs"]
mod native;
pub(super) use native::{NativeRuntime, location as native_location, mode as native_mode};

#[cfg(test)]
pub(super) use native::region_snapshot;

type RecipeTable =
    BTreeMap<rustolia_plugin_api::pdc::NamespacedKey, rustolia_plugin_api::server::Recipe>;
#[derive(Default)]
pub(super) struct ComponentSettings {
    tickets: Mutex<BTreeMap<String, (u32, BTreeMap<Uuid, crate::region::ChunkPos>)>>,
    properties: OnceLock<Result<crate::properties::ServerProperties, String>>,
    root: OnceLock<PathBuf>,
    pub(super) motd: Mutex<Option<rustolia_plugin_api::text::Component>>,
    pub(super) maps: Mutex<BTreeMap<i32, Uuid>>,
    recipes: Mutex<RecipeTable>,
    initial: OnceLock<RecipeTable>,
}
impl ComponentSettings {
    pub(super) fn retire(&self, name: &str, live: &LiveServer) {
        let tickets = self.tickets.lock().unwrap().remove(name);
        if let Some((id, _)) = tickets {
            for world in &live.worlds {
                world.access.remove_plugin_chunk_tickets(id);
            }
        }
    }
}
fn primary_world(live: &LiveServer) -> Result<&LiveWorld, String> {
    live.worlds
        .iter()
        .find(|world| {
            world.access.dimension() == BuiltinDimension::Overworld && world.access.is_mounted()
        })
        .ok_or_else(|| "primary world unavailable".into())
}

fn operation_error(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

fn convert_mode(mode: rustolia_plugin_api::player::GameMode) -> GameMode {
    use rustolia_plugin_api::player::GameMode as Api;
    match mode {
        Api::Survival => GameMode::Survival,
        Api::Creative => GameMode::Creative,
        Api::Adventure => GameMode::Adventure,
        Api::Spectator => GameMode::Spectator,
    }
}

impl Backend {
    fn edit_player_living(&self, player: i32, field: i32, value: i32) -> Result<(), String> {
        self.live
            .players
            .plugin_edit_living(player, field, value)
            .map(drop)
            .map_err(operation_error)
    }

    fn living_target_in_dimension(
        &self,
        target: Uuid,
        dimension: Option<BuiltinDimension>,
    ) -> Result<bool, String> {
        let players = &self.live.players;
        if let Ok(target) = self.live.player(target) {
            return Ok(dimension == players.dimension(target)
                && players
                    .plugin_player_health(target)
                    .is_some_and(|hp| hp > 0.));
        }
        match self.mob(target, false) {
            Ok((access, mob)) => Ok(dimension == Some(access.dimension())
                && access
                    .plugin_entities(0)
                    .into_iter()
                    .any(|entity| entity.id == mob.id && entity.health.is_some_and(|hp| hp > 0.))),
            Err(Error::Retired) => Ok(false),
            Err(error) => Err(operation_error(error)),
        }
    }

    fn open_workstation(
        &self,
        player: i32,
        kind: rustolia_plugin_api::player::Workstation,
        at: Option<rustolia_plugin_api::world::Location>,
        force: bool,
    ) -> Result<Option<u64>, String> {
        use rustolia_plugin_api::player::Workstation::*;
        let players = &self.live.players;
        let state = players.state(player).ok_or("player retired")?;
        let current = self
            .live
            .location(player, state.location.pos)
            .ok_or("world unavailable")?;
        let at = at.map(Into::into).unwrap_or(current);
        if at.world != current.world {
            return Ok(None);
        }
        let access = &self.live.world(at.world).map_err(operation_error)?.access;
        let pos = owned_position(access, at.position)
            .map_err(operation_error)?
            .map(|axis| axis.floor() as i32);
        let block = match kind {
            Workbench => "minecraft:crafting_table",
            Anvil => "minecraft:anvil",
            Enchanting => "minecraft:enchanting_table",
            Grindstone => "minecraft:grindstone",
            Loom => "minecraft:loom",
            CartographyTable => "minecraft:cartography_table",
            SmithingTable => "minecraft:smithing_table",
            Stonecutter => "minecraft:stonecutter",
        };
        if !force {
            let [x, y, z] = pos;
            let Some(chunk) = access.owned_chunk(ChunkPos::new(x >> 4, z >> 4)) else {
                return Ok(None);
            };
            let Some(state) = chunk.block(x, y, z) else {
                return Ok(None);
            };
            if *state.name() != block
                && !(kind == Anvil && crate::anvil::is_anvil(&state.name().to_string_lossy()))
            {
                return Ok(None);
            }
        }
        players
            .plugin_request_menu(player, Some((pos, block)), None, force)
            .map(Some)
            .map_err(operation_error)
    }

    fn allow_terrain_edit(&self) -> Result<(), String> {
        if self.terrain_event {
            Err("cannot modify the world during a terrain callback".into())
        } else {
            Ok(())
        }
    }

    fn save_regions(
        &self,
        world: &WorldAccess,
        regions: Vec<crate::region::RegionId>,
        flush: bool,
    ) -> Result<(), String> {
        let save = world
            .plugin_region_save(&self.live.players, regions, flush)
            .ok_or("no region save ticket available")?;
        let name = self.name.clone();
        self.pool
            .submit(
                Duration::ZERO,
                Box::new(move || {
                    if let Err(error) = save() {
                        eprintln!("[{name}] world save failed: {error}");
                    }
                }),
            )
            .map(drop)
            .map_err(operation_error)
    }
}

impl LiveServer {
    pub(super) fn unload_world(
        &self,
        world: Uuid,
        save: bool,
        complete: impl FnOnce(rustolia_plugin_api::region::WorldUnloadResult) + Send + 'static,
    ) {
        use super::gameplay::Gameplay;
        use crate::play::WorldUnloadResult as Live;
        use rustolia_plugin_api::{
            events::{Cancellable, Event, WorldUnloadAsyncEvent, WorldUnloadEvent},
            region::WorldUnloadResult as Result,
        };
        let unload = self.unload.as_ref().expect("live unload access");
        let Some(key) = self.world(world).ok().and_then(|level| level.access.dimension_key()) else {
            complete(Result::FailedNotFound);
            return;
        };
        let result = |status| match status {
            Some(Live::Success) => Result::Success,
            Some(Live::PlayersJoining | Live::PlayersPresent) => Result::FailedHasPlayers,
            _ => Result::FailedUnsupported,
        };
        let before = unload.preflight_key(&key);
        if before != Some(Live::Success) {
            complete(result(before));
            return;
        }
        if let Some(manager) = self.manager.get().and_then(Weak::upgrade)
            && (manager.extended(Event::WorldUnloadAsync(WorldUnloadAsyncEvent {
                world, save, cancelled: false,
            }), false).cancelled()
                || manager.extended(Event::WorldUnload(WorldUnloadEvent {
                    world, save, cancelled: false,
                }), false).cancelled())
        {
            complete(Result::FailedUnsupported);
            return;
        }
        let complete = Arc::new(Mutex::new(Some(complete)));
        let worker = complete.clone();
        let started = unload.start_key(&key, save, move |status| {
            let callback = worker.lock().unwrap().take();
            if let Some(callback) = callback {
                callback(result(Some(status)));
            }
        });
        if started != Some(Live::Success) {
            let callback = complete.lock().unwrap().take();
            if let Some(callback) = callback {
                callback(result(started));
            }
        }
    }
}

impl rustolia_wasm_host::extension::ExtendedBackend for Backend {
    fn biome_at(&mut self, id: Uuid, pos: BlockPos) -> ServiceResult<NamespacedKey> {
        let access = &self.live.world(id)?.access;
        if !access.dimension().build_range().contains(&pos.y) {
            return Err(PluginError::OutOfBounds);
        }
        let biome = access
            .plugin_biome([pos.x, pos.y, pos.z], None)
            .map_err(block_error)?;
        self.live
            .registry
            .name("minecraft:worldgen/biome", biome)
            .map(namespaced)
            .ok_or(PluginError::Internal)
    }

    fn chunk_loaded(&mut self, id: Uuid, pos: abi::types::ChunkPos) -> ServiceResult<bool> {
        Ok(self.live.world(id)?.access.is_chunk_loaded(pos.x, pos.z))
    }

    fn update_boss_bar_style(
        &mut self,
        id: String,
        title: TextComponent,
        progress: f32,
        color: &str,
        overlay: &str,
        effects: BossFlags,
    ) -> ServiceResult {
        Ok(self.hud.update(
            self.live.as_ref(),
            (self.name.clone(), id),
            title,
            progress,
            (color, overlay),
            Some(effects),
        )?)
    }

    fn configure(&mut self, root: &std::path::Path) {
        let settings = &self.hud.component;
        settings.root.get_or_init(|| root.to_owned());
        settings.properties.get_or_init(|| {
            crate::properties::ServerProperties::load(root.join("server.properties"))
                .map_err(|e| e.to_string())
        });
        settings.initial.get_or_init(|| {
            let mut recipes = RecipeTable::new();
            if let Some(primary) = self.live.worlds.first() {
                let packs = primary.access.datapacks();
                for (key, recipe) in packs.custom_recipes() {
                    if let Some(recipe) = native::recipe_from_json(&key.to_string(), recipe) {
                        recipes.insert(recipe.key.clone(), recipe);
                    }
                }
            }
            *settings.recipes.lock().unwrap() = recipes.clone();
            recipes
        });
    }
    fn subscribed(&mut self, kind: rustolia_plugin_api::events::EventKind) {
        self.hud
            .listeners
            .lock()
            .unwrap()
            .entry(kind)
            .or_default()
            .insert(self.name.clone());
    }
    fn extension(
        &mut self,
        request: rustolia_plugin_api::wire::Request,
    ) -> rustolia_plugin_api::Result<Vec<u8>> {
        if let rustolia_plugin_api::wire::Request::UnloadWorldAsync(world, save, handler) = request {
            self.unload_world(world, save, handler).map_err(|error| format!("{error:?}"))?;
            return rustolia_plugin_api::wire::encode(&());
        }
        use crate::{region::RegionState, tick::Action};
        use rustolia_plugin_api::{
            entity::{self, LivingEntityState},
            inventory::EquipmentSlot,
            region::{self, ChunkRegionState},
            wire::{Request::*, encode},
        };
        let error = |e: Error| format!("{e:?}");
        let login = |p| self.owned_player(p).map_err(error);
        let world = |w| self.live.world(w).map_err(error);
        let players = &self.live.players;
        let key = |board| (self.name.clone(), board);
        let settings = &self.hud.component;
        let properties = || {
            settings
                .properties
                .get()
                .ok_or("server settings unavailable")?
                .as_ref()
                .map_err(Clone::clone)
        };
        let primary = || {
            self.live
                .worlds
                .iter()
                .find(|world| {
                    world.access.dimension() == BuiltinDimension::Overworld
                        && world.access.is_mounted()
                })
                .map(|world| world.access.scheduler())
                .ok_or_else(|| "primary world unavailable".to_owned())
        };
        let global_control = || {
            primary()?
                .global_control()
                .ok_or_else(|| "global tick stopped".to_owned())
        };
        let tick_controls = || {
            let mut controls = vec![global_control()?];
            for world in self
                .live
                .worlds
                .iter()
                .filter(|world| world.access.is_mounted())
            {
                let live = world.access.scheduler();
                controls.extend(
                    live.region_ids()
                        .into_iter()
                        .filter_map(|id| live.region_control(id)),
                );
            }
            Ok::<_, String>(controls)
        };
        match request {
            ReloadData => primary_world(&self.live)?
                .access
                .plugin_reload_data()
                .map_err(operation_error)?,
            UpdateResources => {
                players.plugin_update_resources().map_err(operation_error)?;
            }
            SavePlayers => players
                .plugin_save_players(|| {
                    let mut result = Ok(());
                    for world in self.live.worlds.iter().filter(|world| world.access.is_mounted()) {
                        result = result.and(world.access.plugin_save_ground_and_chunks());
                    }
                    result
                })
                .map_err(operation_error)?,
            DatapackManager => {
                let (enabled, disabled) = primary_world(&self.live)?
                    .access
                    .plugin_datapacks()
                    .ok_or("data packs unavailable")?;
                return encode(&rustolia_plugin_api::server::DatapackManager { enabled, disabled });
            }
            SetDefaultGameMode(mode) => primary_world(&self.live)?
                .access
                .plugin_set_default_mode(players, convert_mode(mode))
                .map_err(operation_error)?,
            SetIdleTimeout(minutes) => players
                .plugin_set_idle_timeout(minutes)
                .map_err(operation_error)?,
            SpigotConfig | PaperConfig | BukkitConfig => {
                let file = match request {
                    SpigotConfig => "spigot.yml",
                    PaperConfig => "config/paper-global.yml",
                    _ => "bukkit.yml",
                };
                let root = settings
                    .root
                    .get()
                    .ok_or("server configuration directory unavailable")?;
                // Opaque I/O errors keep the server's directory out of guest diagnostics.
                let config = fs::read_to_string(root.join(file))
                    .map_err(|error| format!("could not read {file}: {}", error.kind()))?;
                return encode(&config);
            }
            GlobalTps => {
                use crate::canvas_runtime::spark::plugin::TpsWindow;
                let live = primary()?;
                let rate = f64::from(live.tick_rate().tps());
                return encode(
                    &TpsWindow::ALL
                        .map(|window| live.global_report(window).map_or(rate, |report| report.tps)),
                );
            }
            StepTicks(ticks) => {
                let worlds = self
                    .live
                    .worlds
                    .iter()
                    .filter(|world| world.access.is_mounted())
                    .map(|world| Ok(world.access.scheduler()));
                let primary = primary()?;
                return encode(&native::step_live_ticks(&primary, worlds, ticks)?);
            }
            EnterShutdownRegion(w, x, z) => {
                let live = world(w)?.access.scheduler();
                let region = live
                    .owner(ChunkPos::new(x, z))
                    .ok_or("no shutdown region at chunk")?;
                self.shutdown_region = Some(
                    live.component_shutdown_region(region)
                        .ok_or("shutdown region is unavailable")?,
                );
            }
            LeaveShutdownRegion => {
                drop(self.shutdown_region.take().ok_or("no active shutdown region")?);
            }
            OpenMerchant(player, merchant, force) => {
                let id = login(player)?;
                let merchant = match self.mob(merchant, true) {
                    Ok((access, mob))
                        if players.dimension(id) == Some(access.dimension())
                            && mob.kind.namespace == "minecraft"
                            && matches!(mob.kind.key.as_str(), "villager" | "wandering_trader") =>
                    {
                        players
                            .plugin_request_menu(
                                id,
                                None,
                                Some((mob.id, uuid_bytes(merchant))),
                                force,
                            )
                            .map(Some)
                            .map_err(operation_error)?
                    }
                    Ok(_) | Err(Error::Retired | Error::WrongRegion) => None,
                    Err(error) => return Err(operation_error(error)),
                };
                return encode(&merchant);
            }
            OpenWorkstation(player, kind, at, force) => {
                return encode(&self.open_workstation(login(player)?, kind, at, force)?);
            }
            SetSneaking(player, value) => {
                self.edit_player_living(login(player)?, 22, i32::from(value))?
            }
            SetSprinting(player, value) => {
                self.edit_player_living(login(player)?, 23, i32::from(value))?
            }
            ResetCooldown(player) => self.edit_player_living(login(player)?, 24, 0)?,
            ResetFlyingTicks(player) => self.edit_player_living(login(player)?, 25, 0)?,
            SavePlayer(player) => self.edit_player_living(login(player)?, 19, 0)?,
            SetArrowsStuck(player, count) => self.edit_player_living(login(player)?, 26, count)?,
            SetPlayerProfile(player, profile) => {
                use crate::protocol::online::{AuthenticatedProfile, ProfileProperty};
                let id = login(player)?;
                let profile = AuthenticatedProfile {
                    id: uuid_bytes(player),
                    name: profile.name,
                    properties: profile
                        .properties
                        .into_iter()
                        .map(|(name, value, signature)| ProfileProperty {
                            name,
                            value,
                            signature,
                        })
                        .collect(),
                };
                if !players.set_display_profile(id, profile) {
                    return Err("invalid or retired display profile".into());
                }
            }
            AttackCooldown(player) => {
                let (cooldown, _) = players
                    .plugin_attack_status(login(player)?)
                    .ok_or("player retired")?;
                return encode(&cooldown);
            }
            CanCriticalAttack(player, target) => {
                let id = login(player)?;
                let ready = player != target
                    && players
                        .plugin_attack_status(id)
                        .is_some_and(|(_, critical)| critical);
                return encode(
                    &(ready && self.living_target_in_dimension(target, players.dimension(id))?),
                );
            }
            ItemOnCursor(player) => {
                let menu = players
                    .plugin_menu_snapshot(login(player)?, false)
                    .ok_or("menu retired")?;
                let stack = menu
                    .cursor
                    .as_ref()
                    .map(item_snapshot)
                    .map(rustolia_plugin_api::inventory::ItemStack::from);
                return encode(&stack);
            }
            SetItemOnCursor(player, stack) => {
                let id = login(player)?;
                let menu = players
                    .plugin_menu_snapshot(id, false)
                    .ok_or("menu retired")?;
                let stack = slot_item_update(
                    &self.live.registry,
                    menu.cursor.as_ref(),
                    stack.map(Into::into),
                )
                .map_err(error)?;
                player_reply(players.plugin_menu_cursor(id, menu.token, stack)).map_err(error)?;
            }
            SetHardcore(w, hardcore) => world(w)?
                .rules
                .set_hardcore(hardcore)
                .map_err(operation_error)?,
            RefreshChunk(w, x, z) => {
                let access = &world(w)?.access;
                let pos = ChunkPos::new(x, z);
                if !access.is_chunk_loaded(x, z) {
                    return encode(&false);
                }
                if !access.scheduler().owns(pos) {
                    return Err(error(Error::WrongRegion));
                }
                let viewers: Vec<_> = self
                    .hud
                    .states
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|(_, state)| state.chunks.contains(&(w, x, z)))
                    .map(|(&player, _)| player)
                    .collect();
                let mut queued = true;
                for player in viewers
                    .into_iter()
                    .filter_map(|player| self.live.player(player).ok())
                {
                    queued &= players.plugin_refresh_chunk(player, access.dimension(), pos);
                }
                return encode(&queued);
            }
            SpawnArrow(w, pos, direction, speed, spread) => {
                use crate::random::{LegacyRandomSource, RandomSource};
                let access = &world(w)?.access;
                self.allow_terrain_edit()?;
                let pos = owned_position(access, pos.into()).map_err(error)?;
                let mut rng =
                    LegacyRandomSource::new(getrandom::u64().map_err(operation_error)? as i64);
                let motion =
                    native::arrow_motion(direction, speed, spread, |dev| rng.triangle(0., dev))?;
                let pose = EntityPose {
                    pos,
                    ..Default::default()
                };
                let id = access
                    .plugin_spawn_initialized("minecraft:arrow", pose, false, |_, _| {
                        let vector = Tag::List(motion.map(|v| Tag::Double(v.to_bits())).to_vec());
                        Ok(Some([("Motion", vector)].into_iter().collect()))
                    })
                    .map_err(operation_error)?;
                return encode(&spawned_uuid(access, id).map_err(error)?);
            }
            SpawnFallingBlock(w, pos, block) => {
                let access = &world(w)?.access;
                self.allow_terrain_edit()?;
                let pos = owned_position(access, pos.into()).map_err(error)?;
                let id = resolve_block_state(&self.live.registry, block.into()).map_err(error)?;
                let state = self
                    .live
                    .registry
                    .block_state(id)
                    .ok_or("unknown block state")?;
                let block = state.pairs().fold(
                    crate::chunk::BlockState::new(state.name.as_str()),
                    |block, (key, value)| block.with_property(key, value),
                );
                return encode(&uuid(
                    access
                        .plugin_falling_block(pos, block)
                        .map_err(operation_error)?,
                ));
            }
            GenerateTree(w, pos, kind) => {
                self.allow_terrain_edit()?;
                let feature = identifier(kind.into()).map_err(error)?;
                return encode(
                    &world(w)?
                        .access
                        .plugin_generate_tree([pos.x, pos.y, pos.z], &feature)
                        .map_err(operation_error)?,
                );
            }
            PropagateSaveAll(w, x, z, flush) => {
                let access = &world(w)?.access;
                let region = access
                    .scheduler()
                    .owner(ChunkPos::new(x, z))
                    .ok_or("no region at chunk")?;
                self.save_regions(access, vec![region], flush)?;
            }
            SaveWorld(w) => {
                let access = &world(w)?.access;
                self.save_regions(access, access.scheduler().region_ids(), false)?;
            }
            ChunkGenerated(w, x, z) => {
                return encode(&world(w)?.access.is_chunk_generated(ChunkPos::new(x, z)));
            }
            OwnsRegion(w, x, z, radius) => {
                let radius = i32::try_from(radius).map_err(|e| e.to_string())?;
                let bounds = x
                    .checked_sub(radius)
                    .zip(z.checked_sub(radius))
                    .zip(x.checked_add(radius).zip(z.checked_add(radius)));
                return encode(&bounds.is_some_and(|((min_x, min_z), (max_x, max_z))| {
                    world(w).is_ok_and(|world| {
                        world
                            .access
                            .scheduler()
                            .owns_area(ChunkPos::new(min_x, min_z), ChunkPos::new(max_x, max_z))
                    })
                }));
            }
            OwnsEntity(entity) => {
                let owned = if let Ok(player) = self.live.player(entity) {
                    players.owns_entity(player)
                } else {
                    match self.mob(entity, true) {
                        Ok(_) => true,
                        Err(Error::Retired | Error::WrongRegion) => false,
                        Err(e) => return Err(error(e)),
                    }
                };
                return encode(&owned);
            }
            OwnsGlobal => return encode(&primary()?.owns_global()),
            CurrentTick => {
                let live = primary()?;
                return encode(
                    &live
                        .stats()
                        .global_ticks
                        .saturating_add(u64::from(live.owns_global())),
                );
            }
            TickRate(None) => return encode(&primary()?.tick_rate().tps()),
            TickRate(Some(rate)) => {
                let rate = crate::tick::TickRate::new(rate).map_err(|e| e.to_string())?;
                for world in self
                    .live
                    .worlds
                    .iter()
                    .filter(|world| world.access.is_mounted())
                {
                    let live = world.access.scheduler();
                    live.set_rate(rate).map_err(|e| format!("{e:?}"))?;
                    live.request_tick_update();
                }
            }
            TickFrozen(None) => return encode(&global_control()?.is_frozen()),
            TickFrozen(Some(frozen)) => {
                let action = if frozen { Action::Pause } else { Action::Play };
                for control in tick_controls()? {
                    control.post(action).map_err(|e| format!("{e:?}"))?;
                }
            }
            TickSprint(ticks) => {
                if ticks == 0 {
                    return encode(&false);
                }
                for control in tick_controls()? {
                    control
                        .post(Action::Sprint(i64::from(ticks)))
                        .map_err(|e| format!("{e:?}"))?;
                }
                return encode(&true);
            }
            RegionizerConfig(w) => {
                let (section_shift, create_radius) =
                    world(w)?.access.scheduler().section_dimensions();
                return encode(&region::RegionizerConfig {
                    section_shift,
                    region_section_merge_radius: 1,
                    empty_section_create_radius: create_radius as u32,
                    max_dead_region_percent: 1. / 6.,
                });
            }
            RegionAt(w, x, z) => {
                let live = world(w)?.access.scheduler();
                return encode(&live.owner(ChunkPos::new(x, z)).and_then(|id| {
                    native::region_snapshot(w, &live, id, &mut live.region_chunks(id))
                }));
            }
            AllRegions(w) => {
                let live = world(w)?.access.scheduler();
                let regions: Vec<_> = live
                    .region_ids()
                    .into_iter()
                    .filter_map(|id| {
                        native::region_snapshot(w, &live, id, &mut live.region_chunks(id))
                    })
                    .collect();
                return encode(&regions);
            }
            ChunkRegion(w, id) => {
                let live = world(w)?.access.scheduler();
                let state = match live.state(id) {
                    RegionState::Transient => ChunkRegionState::Transient,
                    RegionState::Ready => ChunkRegionState::Ready,
                    RegionState::Ticking => ChunkRegionState::Ticking,
                    RegionState::Dead => return encode(&None::<region::ChunkRegion>),
                };
                let mut chunks = live.region_chunks(id);
                let Some(tick_data) = native::region_snapshot(w, &live, id, &mut chunks) else {
                    return encode(&None::<region::ChunkRegion>);
                };
                let mut owned_chunks: Vec<_> =
                    chunks.into_iter().map(|chunk| (chunk.x, chunk.z)).collect();
                owned_chunks.sort_unstable();
                return encode(&Some(region::ChunkRegion {
                    tick_data,
                    state,
                    owned_chunks,
                    dead_section_fraction: live.dead_section_fraction(id).unwrap_or_default(),
                }));
            }
            ChunkCount(w) => {
                let access = &world(w)?.access;
                let live = access.scheduler();
                return encode(
                    &live
                        .region_ids()
                        .into_iter()
                        .flat_map(|id| live.region_chunks(id))
                        .filter(|chunk| access.is_chunk_loaded(chunk.x, chunk.z))
                        .count(),
                );
            }
            EntityCount(w) => {
                if self.terrain_event {
                    return Err("entity simulation is inside a gameplay callback".into());
                }
                let access = &world(w)?.access;
                let dimension = access.dimension();
                let online = (self.live.snapshots)()
                    .into_iter()
                    .filter(|player| players.dimension(player.id) == Some(dimension))
                    .count();
                return encode(&(access.plugin_entities(0).len() + online));
            }
            EntityState(entity) => {
                if let Ok(id) = self.live.player(entity) {
                    let details = players.details(id);
                    return encode(&entity::EntityState {
                        flags: players.state(id).map(|state| state.flags),
                        living: Some(LivingEntityState {
                            health: details.as_ref().map(|details| details.vitals.health),
                            max_health: details.map(|details| f64::from(details.max_health)),
                        }),
                    });
                }
                let (access, snapshot) = self.mob(entity, false).map_err(error)?;
                let view = access
                    .plugin_entities(0)
                    .into_iter()
                    .find(|view| view.id == snapshot.id)
                    .ok_or_else(|| "entity unavailable".to_owned())?;
                return encode(&entity::EntityState {
                    flags: Some(view.flags),
                    living: view.health.map(|health| LivingEntityState {
                        health: Some(health),
                        max_health: view.max_health.map(|(_, max)| max),
                    }),
                });
            }
            LivingHealth(entity, health) => {
                if !health.is_finite() || health < 0. {
                    return Err("invalid health".into());
                }
                if self.live.player(entity).is_ok() {
                    abi::player::Host::set_health(self, entity, health).map_err(error)?;
                } else {
                    let (access, view) = self.mob(entity, true).map_err(error)?;
                    access
                        .plugin_set_mob_health(view.id, f64::from(health))
                        .map_err(|error| format!("{error:?}"))?;
                }
            }
            Map(id) => {
                return encode(
                    &settings
                        .maps
                        .lock()
                        .unwrap()
                        .get(&id)
                        .map(|&world| rustolia_plugin_api::server::MapView { id, world }),
                );
            }
            CreateMap(w) => {
                world(w)?;
                let mut maps = settings.maps.lock().unwrap();
                if maps.len() >= 65536 {
                    return Err("map capacity exhausted".into());
                }
                let id = i32::MAX - maps.len() as i32;
                maps.insert(id, w);
                return encode(&rustolia_plugin_api::server::MapView { id, world: w });
            }
            SendMap(p, id) => {
                if !settings.maps.lock().unwrap().contains_key(&id) {
                    return Err("unknown map".into());
                }
                let mut packet = vec![52];
                crate::protocol::put_varint(&mut packet, id as usize);
                packet.extend([0, 0, 0, 0]);
                native::send_packet(players, login(p)?, packet)?;
            }
            KeepSpawn(w, keep) => {
                let access = &world(w)?.access;
                let mut owners = settings.tickets.lock().unwrap();
                let (ticket_id, tickets) = owners
                    .entry(self.name.clone())
                    .or_insert_with(|| (native::allocate_ticket(), BTreeMap::new()));
                native::keep_spawn(access, w, keep, *ticket_id, tickets)?;
            }
            Unload(w, x, z) => {
                if self
                    .hud
                    .states
                    .lock()
                    .unwrap()
                    .values()
                    .any(|s| s.chunks.contains(&(w, x, z)))
                {
                    return encode(&false);
                }
                return encode(&native::request_unload(
                    &world(w)?.access,
                    crate::region::ChunkPos::new(x, z),
                )?);
            }
            DefaultGameMode => {
                return encode(&native::mode(
                    primary_world(&self.live)?
                        .access
                        .plugin_default_mode()
                        .ok_or("primary world unavailable")?,
                ));
            }
            IdleTimeout => return encode(&players.plugin_idle_timeout()),
            Motd(None) => {
                let value = settings.motd.lock().unwrap().clone();
                return encode(&match value {
                    Some(c) => c,
                    None => rustolia_plugin_api::text::Component::text(properties()?.motd.clone()),
                });
            }
            Motd(Some(v)) => *settings.motd.lock().unwrap() = Some(v),
            Pack => return encode(&native::resource_pack(properties()?)?),
            Recipes(k) => {
                let rows = settings.recipes.lock().unwrap();
                let results = rows
                    .values()
                    .filter(|r| k.as_ref().is_none_or(|key| &r.result.material == key))
                    .cloned()
                    .collect::<Vec<_>>();
                return encode(&results);
            }
            HasRecipe(k) => return encode(&settings.recipes.lock().unwrap().contains_key(&k)),
            AddRecipe(r) => {
                rustolia_plugin_api::pdc::NamespacedKey::new(&r.key.namespace, &r.key.key)?;
                if r.result.count == 0 || r.ingredients.is_empty() || r.ingredients.len() > 9 {
                    return Err("invalid recipe".into());
                }
                if encode(&r)?.len() > 16384 {
                    return Err("oversized recipe".into());
                }
                let mut rows = settings.recipes.lock().unwrap();
                if rows.contains_key(&r.key) {
                    return encode(&false);
                }
                if rows.len() >= 4096 {
                    return Err("too many recipes".into());
                }
                rows.insert(r.key.clone(), r);
                return encode(&true);
            }
            RemoveRecipe(k) => {
                return encode(&settings.recipes.lock().unwrap().remove(&k).is_some());
            }
            ClearRecipes(reset) => {
                let mut rows = settings.recipes.lock().unwrap();
                rows.clear();
                if reset && let Some(initial) = settings.initial.get() {
                    rows.clone_from(initial);
                }
            }
            Commands(p) => {
                let id = login(p)?;
                let manager = self
                    .live
                    .manager
                    .get()
                    .and_then(Weak::upgrade)
                    .ok_or("plugin manager unavailable")?;
                let labels = manager
                    .player_command(id, &crate::play::PluginCommand::Roots)
                    .unwrap_or_default();
                native::send_commands(
                    players,
                    id,
                    &labels,
                    self.live.operators.is_none() || self.live.is_op(p),
                )?;
            }
            Poi(w, origin, key, r) => {
                return encode(&native::nearest_poi(
                    &world(w)?.access,
                    origin,
                    r,
                    &key,
                    false,
                )?);
            }
            Structure(w, origin, key, r, u) => {
                return encode(&native::nearest_structure(
                    &world(w)?.access,
                    origin,
                    &key,
                    r,
                    u,
                )?);
            }
            Raid(w, origin, r) => {
                world(w)?;
                return encode(&native::nearest_raid(&self.hud, w, origin, r));
            }
            Blocking(p) => return encode(&native::blocking(players, login(p)?)?),
            Book(p, book) => native::open_book(players, &self.live.registry, login(p)?, &book)?,
            NearestBiome(w, pos, kind, r) => {
                return encode(&native::nearest(&world(w)?.access, pos, r, Some(&kind))?);
            }
            LightningRod(w, pos) => {
                return encode(&native::nearest(&world(w)?.access, pos, 128, None)?);
            }
            LightningTarget(w, pos) => {
                return encode(&native::lightning_target(&world(w)?.access, pos)?);
            }
            ChunkInUse(w, x, z) => {
                let a = &world(w)?.access;
                let pos = crate::region::ChunkPos::new(x, z);
                return encode(
                    &(a.scheduler().ticket_level(pos) <= crate::ticket::FULL_CHUNK_LEVEL
                        || a.is_chunk_force_loaded(pos).unwrap_or(false)
                        || a.plugin_chunk_tickets(Some(pos))
                            .is_some_and(|t| !t.is_empty())),
                );
            }
            WorldByName(name) => {
                let level = self
                    .live
                    .worlds
                    .iter()
                    .find(|w| {
                        let dim = w.access.dimension().id();
                        name == dim || name == dim.trim_start_matches("minecraft:")
                    })
                    .ok_or("the play server cannot mount a new dimension at runtime")?;
                return encode(&LiveServer::world_id(&level.access));
            }
            SpawnFlags(w, m, a) => {
                let primary = &self.live.worlds.first().ok_or("no primary world")?.access;
                world(w)?.access.set_plugin_spawn_flags(primary, m, Some(a))
                    .map_err(|error| format!("{error:?}"))?;
            }
            SpawnLimit(w, c, None) => {
                return encode(
                    &world(w)?
                        .access
                        .spawn_limit(c.name())
                        .ok_or("spawn limits unavailable")?,
                );
            }
            SpawnInterval(w, c, None) => {
                return encode(
                    &world(w)?
                        .access
                        .spawn_interval(c.name())
                        .ok_or("spawn intervals unavailable")?,
                );
            }
            SpawnLimit(w, c, Some(v)) => world(w)?
                .access
                .set_spawn_limit(c.name(), v)
                .then_some(())
                .ok_or("spawn limit rejected")?,
            SpawnInterval(w, c, Some(v)) => world(w)?
                .access
                .set_spawn_interval(c.name(), v)
                .then_some(())
                .ok_or("spawn interval rejected")?,
            BorderWarning(w, v) => {
                if v < 0
                    || !world(w)?
                        .access
                        .apply_border(crate::play::BorderEdit::WarningTime(v))
                {
                    return Err("border change rejected".into());
                }
            }
            SpawnMonsters(w, v) => {
                let primary = &self.live.worlds.first().ok_or("no primary world")?.access;
                world(w)?.access.set_plugin_spawn_flags(primary, v, None)
                    .map_err(|error| format!("{error:?}"))?;
            }
            SpawnRadius(v) => {
                let rules = &self.live.worlds.first().ok_or("no primary world")?.rules;
                if let Some(v) = v {
                    rules
                        .set(
                            crate::gamerules::Rule::RespawnRadius,
                            crate::gamerules::Value::Int(
                                v.try_into().map_err(|_| "invalid radius")?,
                            ),
                        )
                        .map_err(|e| e.to_string())?
                        .then_some(())
                        .ok_or("spawn radius rejected")?;
                } else {
                    return encode(
                        &(rules.read().ok_or("game rules unavailable")?.respawn_radius as u32),
                    );
                }
            }
            Swing(p, h) => {
                if !matches!(h, EquipmentSlot::MainHand | EquipmentSlot::OffHand) {
                    return Err("expected hand slot".into());
                }
                players
                    .plugin_swing_player(login(p)?, h == EquipmentSlot::OffHand)
                    .map_err(|e| error(block_error(e)))?;
            }
            Health(p) | Scale(p, _) | Scaled(p, _) => {
                let id = login(p)?;
                let scale = {
                    let mut states = self.hud.states.lock().unwrap();
                    let s = states.entry(p).or_default();
                    match request {
                        Scale(_, None) => return encode(&s.scale.unwrap_or(20.)),
                        Scale(_, Some(v)) => {
                            if !v.is_finite() || v <= 0. || v > f32::MAX as f64 {
                                return Err("invalid health scale".into());
                            }
                            s.scale = Some(v);
                            s.scaled = true;
                        }
                        Scaled(_, None) => return encode(&s.scaled),
                        Scaled(_, Some(v)) => s.scaled = v,
                        _ => {}
                    }
                    s.scaled.then_some(s.scale.unwrap_or(20.) as f32)
                };
                native::send_health(players, id, scale)?;
            }
            IgnoreSleep(p, _)
            | FlyingDamage(p, _)
            | SeenWin(p, _)
            | Starvation(p, _)
            | DeathLocation(p, _)
            | Bed(p)
            | Idle(p, _)
            | SentChunks(p) => {
                let id = login(p)?;
                let current = self.live.player_world(id).ok_or("world unavailable")?;
                let mut states = self.hud.states.lock().unwrap();
                let s = states.entry(p).or_default();
                match request {
                    IgnoreSleep(_, None) => return encode(&s.ignore_sleep),
                    IgnoreSleep(_, Some(v)) => s.ignore_sleep = v,
                    FlyingDamage(_, None) => return encode(&s.flying_damage),
                    FlyingDamage(_, Some(v)) => s.flying_damage = v,
                    SeenWin(_, None) => return encode(&s.seen_win),
                    SeenWin(_, Some(v)) => s.seen_win = v,
                    Starvation(_, None) => return encode(&s.starvation.unwrap_or(80)),
                    Starvation(_, Some(v)) if v > 0 => s.starvation = Some(v),
                    DeathLocation(_, None) => return encode(&s.death),
                    DeathLocation(_, Some(v)) => {
                        if let Some(at) = v {
                            world(at.world)?;
                            if !gameplay::native_position(at).valid() {
                                return Err("invalid death location".into());
                            }
                        }
                        s.death = v;
                    }
                    Bed(_) => return encode(&s.bed),
                    Idle(_, true) => s.last_active = Some(std::time::Instant::now()),
                    Idle(_, false) => {
                        return encode(
                            &(s.last_active
                                .get_or_insert_with(std::time::Instant::now)
                                .elapsed()
                                .as_millis() as u64),
                        );
                    }
                    SentChunks(_) => {
                        let world = LiveServer::world_id(&current.access);
                        return encode(
                            &s.chunks
                                .iter()
                                .filter(|(w, _, _)| *w == world)
                                .map(|(_, x, z)| (*x, *z))
                                .collect::<Vec<_>>(),
                        );
                    }
                    _ => return Err("invalid player request".into()),
                }
            }
            OpenSign(p, pos, front) => {
                let id = login(p)?;
                let access = &self.live.player_world(id).ok_or("world unavailable")?.access;
                let data = access
                    .owned_chunk(crate::region::ChunkPos::new(pos.x >> 4, pos.z >> 4))
                    .ok_or("sign outside owned column")?;
                if !data
                    .block(pos.x, pos.y, pos.z)
                    .is_some_and(|b| b.name().to_string_lossy().ends_with("_sign"))
                {
                    return Err("expected a sign".into());
                }
                native::sign(players, id, pos, front)?;
            }
            OpLevel(p, v) => native::send_op(players, login(p)?, v)?,
            Hurt(p, v) => native::hurt(players, login(p)?, v)?,
            Look(p, v) => native::look(players, login(p)?, v)?,
            Sign(p, pos, f) => native::sign(players, login(p)?, pos, f)?,
            WinScreen(p) => {
                native::send_packet(players, login(p)?, vec![39, 4, 0, 0, 0, 0])?;
                self.hud
                    .states
                    .lock()
                    .unwrap()
                    .entry(p)
                    .or_default()
                    .seen_win = true;
            }
            Arrows(p) => {
                return encode(
                    &players
                        .living_state(login(p)?)
                        .ok_or("living state unavailable")?
                        .arrows,
                );
            }
            DeepSleep(p) => {
                return encode(
                    &(players
                        .details(login(p)?)
                        .ok_or("details unavailable")?
                        .sleep_ticks
                        >= 100),
                );
            }
            Board(b) => return encode(&self.hud.snapshot(key(b)).map_err(error)?),
            Objective(b, o) => self
                .hud
                .edit(self.live.as_ref(), key(b), true, |board| {
                    board.register_objective(&o)
                })
                .map_err(error)?,
            Team(b, t) => self
                .hud
                .edit(self.live.as_ref(), key(b), true, |board| {
                    board.register_team(&t)
                })
                .map_err(error)?,
            ClearSlot(b, s) => self
                .hud
                .edit(self.live.as_ref(), key(b), false, |board| {
                    board.clear_slot(&s)
                })
                .map_err(error)?,
            ResetScores(b, e) => self
                .hud
                .edit(self.live.as_ref(), key(b), false, |board| {
                    board.reset_scores(&e)
                })
                .map_err(error)?,
            Metrics => {
                return encode(&rustolia_plugin_api::server::SchedulerMetrics {
                    active_tasks: 0,
                    pending_tasks: self.tasks.len() as u64,
                });
            }
            UnloadWorldAsync(..) => unreachable!("handled before borrowing the backend"),
            Channel(..) => return Err("channel registrations require a store".into()),
            Message(p, c, d) => players
                .send_payload(login(p)?, &c, &d)
                .then_some(())
                .ok_or("plugin payload rejected")?,
        }
        encode(&())
    }
}
