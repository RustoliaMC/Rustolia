//! Login handles resolve against the active roster. Adapters expose request-local
//! values captured on the owning region, and never alias a player or its inventory.

use std::any::Any;

use rustolia::{
    auxiliary::EntityPose,
    bukkit_api_entity as bukkit, bukkit_api_inventory as inventory,
    craftbukkit_entity_am::{self as am, EntityHost as _},
    craftbukkit_entity_nz as nz, craftbukkit_inventory as craft_inventory,
    play::{PlayerControlState, PlayerDetails, PluginBlockError, PluginVital},
    player_data::Item,
    registry::RegistrySnapshot,
};

use super::menus::{LIMIT, ReadWord};

pub(crate) fn nearby_players(
    dimension: i32,
    pos: [f64; 3],
    max_distance_sq: f64,
) -> Option<Vec<i32>> {
    if pos.iter().any(|value| !value.is_finite())
        || !max_distance_sq.is_finite()
        || max_distance_sq < 0.
    {
        return None;
    }
    let live = crate::plugins::live_access()?;
    let dimension = live.dimension(dimension)?.dimension();
    Some(
        live.players
            .nearby_player_ids(dimension, pos, max_distance_sq),
    )
}

pub(crate) fn players_in_chunk(dimension: i32, cx: i32, cz: i32) -> Option<Vec<i32>> {
    let live = crate::plugins::live_access()?;
    let dimension = live.dimension(dimension)?.dimension();
    Some(
        live.players
            .player_ids_in_chunk(dimension, rustolia::region::ChunkPos::new(cx, cz)),
    )
}

pub fn spawn_live_entity(
    dimension: i32,
    entity_id: &str,
    pos: [f64; 3],
    yaw: f32,
    pitch: f32,
) -> Result<i32, PluginBlockError> {
    let live = crate::plugins::live_access().ok_or(PluginBlockError::Unavailable)?;
    let world = live
        .dimension(dimension)
        .ok_or(PluginBlockError::Unavailable)?;
    if crate::live::in_event_frame() {
        let pose = EntityPose {
            pos,
            ..EntityPose::default()
        };
        if world.scheduler().owns(pose.chunk()) {
            return Err(PluginBlockError::Unavailable);
        }
    }
    world.plugin_spawn_entity(entity_id, pos, yaw, pitch)
}

pub fn remove_live_entity(dimension: i32, id: i32) -> Result<bool, PluginBlockError> {
    use PluginBlockError::Unavailable;

    let live = crate::plugins::live_access().ok_or(Unavailable)?;
    let world = live.dimension(dimension).ok_or(Unavailable)?;
    if id <= 0 {
        return Err(Unavailable);
    }
    if crate::live::in_event_frame() {
        return Err(Unavailable);
    }
    world.plugin_remove_entity(id)
}

fn max_health(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(1., 1024.)
    } else {
        20.
    }
}

pub(super) fn bounded_health(value: f32, max: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0., max_health(max))
    } else {
        0.
    }
}

fn absorption(value: f32) -> f64 {
    if value.is_finite() {
        f64::from(value.clamp(0., 2048.))
    } else {
        0.
    }
}

fn valid_entity(id: i32, health: Option<f32>) -> bool {
    id > 0 && health.is_none_or(|hp| hp.is_finite() && hp > 0.)
}

fn custom_name(name: &str) -> Option<&str> {
    (!name.is_empty() && name.len() <= 32767 && !name.contains('\0')).then_some(name)
}

enum EntityQuery {
    Id(i32),
    Chunk(i32, i32),
    Box([f64; 3], [f64; 3]),
}

/// The borrowed bytes are valid only for the duration of the callback.
pub(crate) type VisitEntityRow = extern "C" fn(*const u8, i32);

pub(crate) fn entity_views(
    dimension: i32,
    id: i32,
    words: Option<super::containers::VisitWord>,
    row: Option<VisitEntityRow>,
) -> Option<i32> {
    if id < 0 {
        return None;
    }
    if dimension >= 256 && id > 0 {
        return living_view(dimension & 255, id, dimension >> 8, words?);
    }
    visit_entity_views(dimension, EntityQuery::Id(id), words, row)
}

// The low byte selects a dimension or a login. A nonzero selector requests
// one additional row without changing the existing spatial enumeration ABI.
const PLAYER: i32 = 3;

fn living_view(
    target: i32,
    id: i32,
    selector: i32,
    visit: super::containers::VisitWord,
) -> Option<i32> {
    let live = crate::plugins::live_access()?;
    let mut bytes = Vec::new();
    if selector == 0x7ff9 {
        bytes.extend(live.dimension(target)?.plugin_item_pickup_delay(id)?.to_be_bytes());
    } else if selector == 0x7ffb {
        for value in live.dimension(target)?.plugin_fishing_view(id)? {
            bytes.extend(value.to_be_bytes());
        }
    } else if selector == 0x7ffc {
        for value in live.dimension(target)?.plugin_player_riders(id)? {
            bytes.extend(value.to_be_bytes());
        }
    } else if selector == 0x7ffd {
        for value in live.dimension(target)?.plugin_mounts(id)? {
            bytes.extend(value.to_be_bytes());
        }
    } else if selector == 0x7ffe {
        use rustolia::play::LaunchProperties;
        match live.dimension(target)?.plugin_projectile_properties(id)? {
            LaunchProperties::Arrow {
                damage,
                critical,
                pickup,
                pierce,
            } => {
                bytes.extend(damage.to_be_bytes());
                bytes.extend([u8::from(critical), pickup, pierce?]);
            }
            LaunchProperties::Fireball { radius, incendiary } => {
                bytes.extend(radius.to_be_bytes());
                bytes.push(u8::from(incendiary));
            }
            LaunchProperties::Unchanged => return None,
        }
    } else if selector == 0x7fff {
        for value in live.dimension(target)?.plugin_mob_ai(id)? {
            bytes.extend(value.to_be_bytes());
        }
    } else if selector == 1 {
        let fields = if target == PLAYER {
            live.players.plugin_living_properties(id)?
        } else {
            let [flags, ticks, maximum, last, absorption] =
                live.dimension(target)?.plugin_mob_properties(id)?;
            [
                flags,
                ticks,
                maximum,
                last,
                absorption,
                f32::NAN.to_bits() as i32,
            ]
        };
        for value in fields {
            bytes.extend(value.to_be_bytes());
        }
    } else {
        let key = live
            .registry
            .name("minecraft:attribute", u32::try_from(selector - 2).ok()?)?;
        let (base, value, modifiers) = if target == PLAYER {
            live.players.plugin_living_attribute(id, key)?
        } else {
            live.dimension(target)?.plugin_mob_attribute(id, key)?
        };
        bytes.extend(base.to_be_bytes());
        bytes.extend(value.to_be_bytes());
        for (name, amount, operation) in modifiers {
            bytes.extend(i32::try_from(name.len()).ok()?.to_be_bytes());
            bytes.extend(name.as_bytes());
            bytes.extend(amount.to_be_bytes());
            bytes.push(operation);
        }
    }
    super::visit_bytes(&bytes, visit)
}

pub(crate) fn entity_views_in_chunk(
    dimension: i32,
    cx: i32,
    cz: i32,
    words: Option<super::containers::VisitWord>,
    row: Option<VisitEntityRow>,
) -> Option<i32> {
    visit_entity_views(dimension, EntityQuery::Chunk(cx, cz), words, row)
}

pub(crate) fn entity_views_in_box(
    dimension: i32,
    min: [f64; 3],
    max: [f64; 3],
    words: Option<super::containers::VisitWord>,
    row: Option<VisitEntityRow>,
) -> Option<i32> {
    if (0..3).any(|axis| !min[axis].is_finite() || !max[axis].is_finite() || min[axis] > max[axis])
    {
        return None;
    }
    visit_entity_views(dimension, EntityQuery::Box(min, max), words, row)
}

fn visit_entity_views(
    dimension: i32,
    query: EntityQuery,
    words: Option<super::containers::VisitWord>,
    row: Option<VisitEntityRow>,
) -> Option<i32> {
    if words.is_none() && row.is_none() {
        return None;
    }
    let live = crate::plugins::live_access()?;
    let world = live.dimension(dimension)?;
    let mut views = match query {
        EntityQuery::Id(id) => world.plugin_entities(id),
        EntityQuery::Chunk(cx, cz) => world.plugin_entities_in_chunk(cx, cz),
        EntityQuery::Box(min, max) => world.plugin_entities_in_box(min, max),
    };
    views.retain(|v| valid_entity(v.id, v.health));
    let mut bytes = Vec::new();
    for view in &views {
        bytes.clear();
        bytes.extend(view.id.to_be_bytes());
        bytes.extend(view.uuid);
        // Bit 7 marks the optional motion extension, before the variable-length fields.
        bytes.push(view.flags | 0x80);
        let (max, base) = view.max_health.map_or((f32::NAN, f64::NAN), |(max, base)| {
            let max = max_health(max);
            (
                max,
                if base.is_finite() {
                    base.clamp(1., 1024.)
                } else {
                    f64::from(max)
                },
            )
        });
        let health = view.health.map_or(f32::NAN, |hp| hp.min(max));
        bytes.extend(health.to_be_bytes());
        bytes.extend(max.to_be_bytes());
        bytes.extend(base.to_be_bytes());
        for value in view
            .pose
            .pos
            .into_iter()
            .chain(view.bounds.min)
            .chain(view.bounds.max)
        {
            bytes.extend(value.to_be_bytes());
        }
        for value in view.pose.rotation {
            bytes.extend(value.to_be_bytes());
        }
        for value in view.pose.motion {
            bytes.extend(value.to_be_bytes());
        }
        bytes.extend((view.kind.len() as i32).to_be_bytes());
        bytes.extend(view.kind.as_bytes());
        let literal;
        let name = if let Some(name) = &view.name_component {
            Some(name)
        } else {
            literal = view
                .name
                .as_deref()
                .map(|name| rustolia::nbt::Tag::String(name.into()));
            literal.as_ref()
        };
        let name = name.and_then(|name| rustolia::nbt::write_network(name).ok());
        match name {
            Some(name) => {
                bytes.extend((name.len() as i32).to_be_bytes());
                bytes.extend(name);
            }
            None => bytes.extend((-1_i32).to_be_bytes()),
        }
        if let Some(item) = &view.item {
            let start = bytes.len();
            if rustolia::menu::write_stack(&mut bytes, &live.registry, Some(item)).is_err() {
                bytes.truncate(start);
            }
        }
        if let Some(row) = row {
            row(bytes.as_ptr(), i32::try_from(bytes.len()).ok()?);
        } else {
            super::visit_bytes(&bytes, words?)?;
        }
    }
    i32::try_from(views.len()).ok()
}

pub(crate) fn entity_check_owner(dimension: i32, id: i32) -> Option<i32> {
    if id <= 0 || crate::live::in_event_frame() {
        return None;
    }
    let live = crate::plugins::live_access()?;
    entity_status(live.dimension(dimension)?.plugin_check_entity_owner(id))
}

pub(crate) fn teleport_entity(
    dimension: i32,
    id: i32,
    pos: [f64; 3],
    yaw: f32,
    pitch: f32,
) -> Option<i32> {
    if id <= 0 || crate::live::in_event_frame() {
        return None;
    }
    let live = crate::plugins::live_access()?;
    entity_status(
        live.dimension(dimension)?
            .plugin_teleport_entity(id, pos, yaw, pitch),
    )
}

pub(crate) fn mob_equipment_read(
    dimension: i32,
    id: i32,
    slot: i32,
    visit: super::containers::VisitWord,
) -> Option<i32> {
    let slot = equipment_slot(id, slot)?;
    let live = crate::plugins::live_access()?;
    let item = match live
        .dimension(dimension)?
        .plugin_get_mob_equipment(id, slot)
    {
        Ok(item) => item,
        Err(PluginBlockError::WrongOwner) => return Some(-2),
        Err(PluginBlockError::Unavailable) => return None,
    };
    let mut bytes = Vec::new();
    rustolia::menu::write_stack(&mut bytes, &live.registry, item.as_ref()).ok()?;
    (bytes.len() <= LIMIT).then_some(())?;
    super::visit_bytes(&bytes, visit)
}

pub(crate) fn mob_equipment_write(
    dimension: i32,
    id: i32,
    slot: i32,
    length: i32,
    read: Option<ReadWord>,
) -> Option<i32> {
    let slot = equipment_slot(id, slot)?;
    if crate::live::in_event_frame() {
        return None;
    }
    let live = crate::plugins::live_access()?;
    let world = live.dimension(dimension)?;
    let item = read_stack_payload(&live.registry, length, read)?;
    entity_status(world.plugin_set_mob_equipment(id, slot, item))
}

fn equipment_slot(id: i32, slot: i32) -> Option<usize> {
    (id > 0 && (0..6).contains(&slot)).then_some(slot as usize)
}

fn entity_status(result: Result<bool, PluginBlockError>) -> Option<i32> {
    match result {
        Ok(changed) => Some(i32::from(changed)),
        Err(PluginBlockError::WrongOwner) => Some(-2),
        Err(PluginBlockError::Unavailable) => None,
    }
}

pub(crate) fn mob_check_owner(dimension: i32, id: i32) -> Option<i32> {
    mob_action(dimension, id, |_, world| world.plugin_check_mob_owner(id))
}

pub(crate) fn mob_set_health(dimension: i32, id: i32, health: f64) -> Option<i32> {
    if !health.is_finite() || health < 0. {
        return None;
    }
    mob_action(dimension, id, |_, world| {
        world.plugin_set_mob_health(id, health)
    })
}

pub(crate) fn mob_damage(dimension: i32, id: i32, amount: f64, source: i32) -> Option<i32> {
    if !amount.is_finite() || amount <= 0. || source < 0 {
        return None;
    }
    mob_action(dimension, id, |live, world| {
        let player = live.players.plugin_player_uuid(source);
        world.plugin_damage_mob(id, amount, source, player)
    })
}

fn mob_action(
    dimension: i32,
    id: i32,
    run: impl FnOnce(
        &crate::live::LiveAccess,
        &rustolia::play::WorldAccess,
    ) -> Result<(), PluginBlockError>,
) -> Option<i32> {
    // Event previews may borrow the same simulation column.
    if id <= 0 || crate::live::in_event_frame() {
        return None;
    }
    let live = crate::plugins::live_access()?;
    match run(&live, live.dimension(dimension)?) {
        Ok(()) => Some(1),
        Err(PluginBlockError::WrongOwner) => Some(-2),
        Err(PluginBlockError::Unavailable) => None,
    }
}

pub(crate) type ReadName = extern "C" fn(i32) -> i32;

// Combat history outlives the mounted registry. As with DamageCommand, only
// intern keys resolved against the server registry, never arbitrary input.
fn damage_key(registry: &rustolia::registry::RegistrySnapshot, name: &str) -> Option<&'static str> {
    use std::sync::{LazyLock, Mutex};
    static KEYS: LazyLock<Mutex<std::collections::HashSet<&'static str>>> =
        LazyLock::new(Default::default);
    let name = registry.name(
        "minecraft:damage_type",
        registry.id("minecraft:damage_type", name)?,
    )?;
    let mut keys = KEYS.lock().ok()?;
    if let Some(key) = keys.get(name) {
        return Some(*key);
    }
    let key: &'static str = name.to_owned().leak();
    keys.insert(key);
    Some(key)
}

fn living_edit(
    target: i32,
    id: i32,
    field: i32,
    value: i32,
    read: Option<ReadName>,
) -> Option<i32> {
    let live = crate::plugins::live_access()?;
    let player = target == PLAYER;
    if !player && crate::live::in_event_frame() {
        return None;
    }
    if player && (31..=33).contains(&field) {
        let read = read?;
        return entity_status(match field {
            31 => {
                let payload = crate::plugins::bridge_text(value, 96, |offset| read(offset))?;
                let mut parts = payload.split(' ');
                let yaw = parts.next()?.parse::<f32>().ok()?;
                let pitch = parts.next()?.parse::<f32>().ok()?;
                let flags = parts.next()?.parse::<u8>().ok()?;
                if parts.next().is_some() {
                    return None;
                }
                live.players.plugin_rotate(id, [yaw, pitch], flags)
            }
            32 => {
                let scale = crate::plugins::bridge_text(value, 32, |offset| read(offset))?.parse::<f64>().ok()?;
                live.players.plugin_health_scale(id, scale)
            }
            33 => {
                let length = usize::try_from(value).ok()?;
                if !(10..=LIMIT + 8).contains(&length) {
                    return None;
                }
                let bytes = (0..value).map(|offset| u8::try_from(read(offset)).ok())
                    .collect::<Option<Vec<_>>>()?;
                let (header, stack) = bytes.split_first_chunk::<8>()?;
                let duration = i32::from_be_bytes(header[..4].try_into().ok()?);
                let damage = f32::from_be_bytes(header[4..].try_into().ok()?);
                let item = rustolia::menu::read_plugin_stacks(stack, 1, &live.registry).ok()?.pop()?;
                live.players.plugin_start_riptide(id, duration, damage, item)
            }
            _ => unreachable!(),
        });
    }
    if matches!(field, 15..=18) {
        let read = read?;
        let payload = crate::plugins::bridge_text(value, 4096, |offset| read(offset))?;
        if field == 17 {
            let (name, edit) = payload.split_once(' ')?;
            return entity_status(if player {
                live.players.plugin_edit_living_attribute(id, name, edit)
            } else {
                live.dimension(target)?
                    .plugin_edit_mob_attribute(id, name, edit)
            });
        }
        if field == 18 {
            let mut parts = payload.split(' ');
            let key = parts.next()?;
            let mut actor = || parts.next()?.parse::<i32>().ok().filter(|v| *v >= 0);
            let direct = actor()?;
            let source = actor()?;
            let amount = parts
                .next()?
                .parse::<f64>()
                .ok()
                .filter(|v| *v > 0. && (*v as f32).is_finite())?;
            let coord = |part: &str| part.parse::<f64>().ok().filter(|v| v.is_finite());
            let at = match parts.next() {
                Some(x) => Some([coord(x)?, coord(parts.next()?)?, coord(parts.next()?)?]),
                None => None,
            };
            if parts.next().is_some() {
                return None;
            }
            let cause = damage_key(&live.registry, key)?;
            if player {
                return entity_status(live.players.plugin_living_damage(
                    id,
                    amount,
                    [direct, source],
                    at,
                    cause,
                    &live.registry,
                ));
            }
            return entity_status(live.dimension(target)?.plugin_damage_mob_from(
                id,
                amount,
                source,
                live.players.plugin_player_uuid(source),
                cause,
            ));
        }
        let values = payload
            .split(' ')
            .map(str::parse::<f64>)
            .collect::<Result<Vec<_>, _>>()
            .ok()?;
        return entity_status(live.dimension(target)?.plugin_edit_mob_state(
            id,
            field as u8,
            &values,
        ));
    }
    if read.is_some() {
        return None;
    }
    if player {
        return entity_status(live.players.plugin_edit_living(id, field, value));
    }
    let number = match field {
        11 | 12 => f64::from(value),
        13 | 14 => f64::from(f32::from_bits(value as u32)),
        _ => return None,
    };
    entity_status(
        live.dimension(target)?
            .plugin_edit_mob_state(id, field as u8, &[number]),
    )
}

pub(crate) fn edit_entity(
    dimension: i32,
    id: i32,
    field: i32,
    value: i32,
    read: Option<ReadName>,
) -> Option<i32> {
    if id <= 0 {
        return None;
    }
    if field == 30 {
        let read = read?;
        let request = crate::plugins::bridge_text(value, 1024, |offset| read(offset))?;
        let live = crate::plugins::live_access()?;
        return match live.dimension(dimension)?.plugin_fishing_edit(id, &request) {
            Ok(result) => Some(result),
            Err(PluginBlockError::WrongOwner) => Some(-2),
            Err(PluginBlockError::Unavailable) => None,
        };
    }
    if (28..=29).contains(&field) && value > 0 && read.is_none() {
        let live = crate::plugins::live_access()?;
        return entity_status(live.dimension(dimension)?.plugin_ride_player(id, value, field == 28));
    }
    if field == 27 && value >= 0 && read.is_none() {
        let live = crate::plugins::live_access()?;
        return entity_status(live.dimension(dimension)?.plugin_ride_mob(id, value));
    }
    if (24..=26).contains(&field) && read.is_none() {
        let live = crate::plugins::live_access()?;
        return entity_status(
            live.dimension(dimension)?
                .plugin_edit_mob_ai(id, field, value),
        );
    }
    if dimension == PLAYER || (11..=18).contains(&field) {
        return living_edit(dimension, id, field, value, read);
    }
    if field == 19 {
        let name = match (value, read) {
            (-1, None) => None,
            (0..=32767, Some(read)) => {
                let encoded = crate::plugins::bridge_text(value, 32767, |offset| read(offset))?;
                Some(decode_entity_component(&encoded)?)
            }
            _ => return None,
        };
        let live = crate::plugins::live_access()?;
        let world = live.dimension(dimension)?;
        if crate::live::in_event_frame() {
            return None;
        }
        return entity_status(world.plugin_set_entity_name_component(id, name));
    }
    let name = match (field, value, read) {
        (0, -1, None) | (1..=10, 0..=1, None) => None,
        (0, 0..=32767, Some(read)) => {
            let name = crate::plugins::bridge_text(value, 32767, |offset| read(offset))?;
            if name.is_empty() {
                None
            } else {
                custom_name(&name)?;
                Some(name)
            }
        }
        _ => return None,
    };
    let live = crate::plugins::live_access()?;
    let world = live.dimension(dimension)?;
    // Event previews may borrow the same simulation column.
    if crate::live::in_event_frame() {
        return None;
    }
    match world.plugin_edit_entity(id, field as u8, name, value == 1) {
        Ok(changed) => Some(i32::from(changed)),
        Err(PluginBlockError::WrongOwner) => Some(-2),
        Err(PluginBlockError::Unavailable) => None,
    }
}

fn decode_entity_component(encoded: &str) -> Option<rustolia::nbt::Tag> {
    let (pairs, remaining) = encoded.as_bytes().as_chunks::<2>();
    if !remaining.is_empty() || pairs.len() > 16383 {
        return None;
    }
    let bytes = pairs
        .iter()
        .map(|&[hi, lo]| Some(((hi as char).to_digit(16)? * 16 + (lo as char).to_digit(16)?) as u8))
        .collect::<Option<Vec<_>>>()?;
    let tag = rustolia::nbt::read_network(&bytes, Default::default()).ok()?;
    rustolia::chat::ComponentSerialization::from_nbt(&tag).ok()?;
    Some(tag)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlayerHandle {
    pub(crate) id: i32,
    pub(crate) session: u64,
}

pub fn player_handle(uuid: [u8; 16]) -> Option<PlayerHandle> {
    crate::plugins::bridge_player(uuid)
}

pub fn send_message(id: i32, message: String) -> Option<bool> {
    crate::plugins::live_access()?
        .players
        .plugin_messages(id, vec![message])
}

pub fn has_permission(id: i32, node: &str) -> Option<bool> {
    if node.is_empty() || node.contains(['\r', '\n', '\0']) {
        return None;
    }
    let live = crate::plugins::live_access()?;
    let uuid = live.players.plugin_player_uuid(id)?;
    if let Some(check) = &live.permissions {
        if !live.players.owns_entity(id) {
            return None;
        }
        return check(id, node);
    }
    Some(
        live.operators
            .as_ref()
            .is_some_and(|ops| ops.level(uuid).is_some()),
    )
}

pub fn set_gamemode(id: i32, mode: i32) -> Option<bool> {
    let mode = rustolia::commands::GameMode::from_id(mode)?;
    crate::plugins::live_access()?
        .players
        .plugin_game_mode(id, mode)
}

pub(crate) fn change_game_mode(
    id: i32,
    mode: i32,
    decide: Option<extern "C" fn(i32) -> i32>,
) -> Option<i32> {
    let mode = rustolia::commands::GameMode::from_id(mode)?;
    let decide = decide?;
    let live = crate::plugins::live_access()?;
    match live
        .players
        .plugin_change_game_mode(id, mode, |old| decide(i32::from(old.id())) == 1)
    {
        Ok(()) => Some(1),
        Err(PluginBlockError::WrongOwner) => Some(-2),
        Err(PluginBlockError::Unavailable) => Some(0),
    }
}

pub(crate) fn previous_game_mode(id: i32) -> Option<i32> {
    Some(i32::from(
        crate::plugins::live_access()?
            .players
            .previous_game_mode(id)?
            .id(),
    ))
}

pub fn set_vitals(id: i32, field: i32, value: f64) -> Option<bool> {
    if id <= 0 || !value.is_finite() {
        return None;
    }
    let live = crate::plugins::live_access()?;
    let float = value as f32;
    let vital = match field {
        0 if value == 0. => {
            return live.players.plugin_edit_living(id, 21, 0).ok();
        }
        0 if float.is_finite() && float > 0. => {
            // Validate the original double before narrowing to the wire float.
            let Some(view) = live.players.details(id) else {
                return live
                    .players
                    .plugin_player_uuid(id)
                    .is_none()
                    .then_some(false);
            };
            if value > f64::from(max_health(view.max_health)) {
                return None;
            }
            PluginVital::Health(float)
        }
        1 if value.fract() == 0.
            && (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&value) =>
        {
            PluginVital::Food(value as i32)
        }
        2 if float.is_finite() => PluginVital::Saturation(float),
        3 if float.is_finite() => PluginVital::Exhaustion(float),
        _ => return None,
    };
    live.players.plugin_set_vital(id, vital)
}

pub(super) fn plain_item(
    registry: &rustolia::registry::RegistrySnapshot,
    item_id: &str,
    count: i32,
) -> Option<Item> {
    let count = u8::try_from(count).ok()?;
    let item = Item::new(item_id, count).ok()?;
    let id = registry.id("minecraft:item", &item.id)?;
    let metadata = registry.item_metadata(id)?;
    (metadata.enabled && (1..=metadata.max_stack_size).contains(&count)).then_some(item)
}

pub fn set_item(id: i32, slot: i32, item_id: &str, count: i32) -> Option<bool> {
    let slot = usize::try_from(slot).ok().filter(|&slot| slot <= 42)?;
    let live = crate::plugins::live_access()?;
    let item = if item_id.is_empty() && count == 0 {
        None
    } else {
        Some(plain_item(&live.registry, item_id, count)?)
    };
    live.players.plugin_set_item(id, slot, item)
}

pub(super) fn read_stack_payload(
    registry: &RegistrySnapshot,
    length: i32,
    read: Option<ReadWord>,
) -> Option<Option<Item>> {
    read_stacks(registry, 1, length, read)?.pop()
}

fn read_stacks(
    registry: &RegistrySnapshot,
    size: usize,
    length: i32,
    read: Option<ReadWord>,
) -> Option<Vec<Option<Item>>> {
    let length = usize::try_from(length).ok()?;
    if !(1..=43).contains(&size) || !(size * 2..=LIMIT * size).contains(&length) {
        return None;
    }
    let read = read?;
    let mut payload = Vec::with_capacity(length);
    for offset in (0..length).step_by(8) {
        let word = read(offset as i32).to_be_bytes();
        payload.extend_from_slice(&word[..(length - offset).min(8)]);
    }
    rustolia::menu::read_plugin_stacks(&payload, size, registry).ok()
}

pub(crate) fn set_stack(id: i32, slot: i32, length: i32, read: Option<ReadWord>) -> Option<i32> {
    (0..43).contains(&slot).then_some(())?;
    set_stacks(id, 1 << slot, 0, length, read).filter(|status| *status != -3)
}

/// One delimited stack per set bit, in ascending Bukkit inventory order.
/// Reject the whole edit before enqueueing any slot if decoding fails.
pub(crate) fn set_stacks(
    id: i32,
    mask: i64,
    silent: i32,
    length: i32,
    read: Option<ReadWord>,
) -> Option<i32> {
    if !(1..(1_i64 << 43)).contains(&mask) || !matches!(silent, 0 | 1) {
        return Some(-3);
    }
    let live = crate::plugins::live_access()?;
    let Some(items) = read_stacks(&live.registry, mask.count_ones() as usize, length, read) else {
        return Some(-3);
    };
    match live.players.check_plugin_owner(id) {
        Err(PluginBlockError::WrongOwner) => return Some(-2),
        Err(PluginBlockError::Unavailable) => return Some(0),
        Ok(()) => {}
    }
    let writes = (0..43)
        .filter(|slot| mask & (1 << slot) != 0)
        .zip(items)
        .collect();
    Some(i32::from(
        live.players
            .plugin_inventory(id, writes, silent != 0, None)
            .unwrap_or(false),
    ))
}

pub(crate) fn drop_stack(
    dimension: i32,
    pos: [f64; 3],
    natural: bool,
    length: i32,
    read: Option<ReadWord>,
) -> Option<i32> {
    let live = crate::plugins::live_access()?;
    let world = live.dimension(dimension)?;
    let item = read_stack_payload(&live.registry, length, read)??;
    if crate::live::in_event_frame() {
        let pose = EntityPose {
            pos,
            ..EntityPose::default()
        };
        if world.scheduler().owns(pose.chunk()) {
            return None;
        }
    }
    match world.plugin_drop_item(pos, item, natural) {
        Ok(id) => Some(id),
        Err(PluginBlockError::WrongOwner) => Some(-2),
        Err(PluginBlockError::Unavailable) => None,
    }
}

pub fn player(handle: PlayerHandle) -> Option<PlayerProjection> {
    let live = crate::plugins::bridge_access(handle.session)?;
    if !live.players.owns_entity(handle.id) {
        return None;
    }
    let mut state = live.players.state(handle.id)?;
    state.frozen = super::players::exposure(7, live.players.plugin_player_state(handle.id, 7)?);
    let mut details = live.players.details(handle.id)?;
    details.max_health = max_health(details.max_health);
    details.vitals.health = bounded_health(
        live.players.plugin_player_health(handle.id)?,
        details.max_health,
    );
    let dimension = crate::live::dimensions::code(state.dimension);
    let world = live.dimension(i32::from(dimension))?.scheduler();
    let owner = world.local_data_owner()?;
    Some(PlayerProjection {
        handle,
        dimension: u64::from(dimension),
        owner,
        state,
        details,
    })
}

pub struct PlayerProjection {
    pub(super) handle: PlayerHandle,
    pub(super) dimension: u64,
    pub(super) owner: u64,
    pub(super) state: PlayerControlState,
    pub(super) details: PlayerDetails,
}

impl PlayerProjection {
    /// Check the login again before resolving live fields on a detached projection.
    fn current_owner(&self) -> Option<std::sync::Arc<crate::live::LiveAccess>> {
        let live = crate::plugins::bridge_access(self.handle.session)?;
        let world = live.dimension(i32::try_from(self.dimension).ok()?)?;
        live.players.plugin_player_uuid(self.handle.id)?;
        (world.scheduler().local_data_owner()? == self.owner
            && live.players.dimension(self.handle.id)? == world.dimension()
            && live.players.owns_entity(self.handle.id))
        .then_some(live)
    }

    pub fn is_removed(&self) -> bool {
        crate::plugins::bridge_access(self.handle.session)
            .and_then(|live| live.players.plugin_player_uuid(self.handle.id))
            .is_none()
    }

    pub fn is_dead(&self) -> bool {
        let Some(live) = crate::plugins::bridge_access(self.handle.session) else {
            return true;
        };
        live.players.plugin_player_uuid(self.handle.id).is_none()
            || live
                .players
                .plugin_player_health(self.handle.id)
                .is_none_or(|hp| !valid_entity(self.handle.id, Some(hp)))
    }

    pub fn is_valid(&self) -> bool {
        !self.is_dead() && self.current_owner().is_some()
    }

    pub fn absorption_amount(&self) -> Option<f64> {
        Some(absorption(
            self.current_owner()?
                .players
                .living_state(self.handle.id)?
                .absorption,
        ))
    }

    pub fn fire_ticks(&self) -> Option<i32> {
        Some(super::players::exposure(
            2,
            self.current_owner()?
                .players
                .plugin_player_state(self.handle.id, 2)?,
        ))
    }

    pub fn location(&self) -> PlayerControlState {
        self.state
    }

    pub fn inventory_slot(&self, slot: usize) -> Option<Option<ItemProjection>> {
        project_slot(self.details.inventory.as_slice(), slot)
    }

    pub fn main_hand(&self) -> Option<Option<ItemProjection>> {
        self.inventory_slot(self.details.selected)
    }

    pub fn craft_health(&self) -> am::EntityResult<f64> {
        let handle = am::EntityHandle(self.handle.id as u64);
        let mut access = Request(self);
        am::CraftLivingEntity::attach(&mut access, handle)?.get_health(&mut access)
    }

    pub fn paper_health(&self) -> Result<nz::Value, nz::Error> {
        let handle = nz::EntityHandle(self.handle.id as u64);
        let mut access = Request(self);
        nz::EntityView::bind(&mut access, handle, nz::EntityClass::CraftPlayer)?.invoke(
            &mut access,
            "getHealth",
            &[],
            &[],
        )
    }

    pub fn bukkit_id(&self) -> bukkit::Result<i32> {
        use bukkit::Entity;
        let handle = bukkit::EntityHandle::new(self.handle.id as u64, self.handle.session);
        let mut access = Request(self);
        bukkit::ObjectRef::<dyn Entity>::checked(&access, handle)?
            .bind(&mut access)?
            .get_entity_id()
    }
}

/// The native snapshot preserves the complete component patch and its NBT types.
pub struct ItemProjection {
    pub craft: craft_inventory::CraftItemStack,
    pub bukkit: inventory::ItemStack,
    pub snapshot: Item,
}

pub(super) fn project_item(item: &Item) -> Option<ItemProjection> {
    let amount = i32::from(item.count);
    let mut bukkit =
        inventory::ItemStack::new(inventory::Material::new(&item.id).ok()?, amount).ok()?;
    let mut patch = craft_inventory::ComponentPatch::new();
    for (key, tag) in item.components().iter() {
        let key = String::from_utf16(key.as_utf16()).ok()?;
        if let Some(removed) = key.strip_prefix('!') {
            patch.insert(removed.to_owned(), craft_inventory::ComponentChange::Remove);
        } else {
            if let (Ok(key), Ok(snbt)) =
                (inventory::Key::new(&key), rustolia::nbt::snbt::pretty(tag))
            {
                bukkit.set_component_snbt(key, Some(snbt));
            }
            if let Some(value) = craft_component(tag) {
                patch.insert(key, craft_inventory::ComponentChange::Set(value));
            }
        }
    }
    Some(ItemProjection {
        craft: craft_inventory::CraftItemStack::from_patch(
            craft_inventory::Material::new(&item.id).ok()?,
            amount,
            patch,
        ),
        bukkit,
        snapshot: item.clone(),
    })
}

fn craft_component(tag: &rustolia::nbt::Tag) -> Option<craft_inventory::ComponentValue> {
    use craft_inventory::ComponentValue as Value;
    use rustolia::nbt::Tag;
    Some(match tag {
        Tag::End => return None,
        Tag::Byte(value) => Value::Int(i64::from(*value)),
        Tag::Short(value) => Value::Int(i64::from(*value)),
        Tag::Int(value) => Value::Int(i64::from(*value)),
        Tag::Long(value) => Value::Int(*value),
        Tag::Float(bits) => Value::float(f64::from(f32::from_bits(*bits))),
        Tag::Double(bits) => Value::Float(*bits),
        Tag::ByteArray(values) => Value::Bytes(values.clone()),
        Tag::String(value) => Value::Text(String::from_utf16(value.as_utf16()).ok()?),
        Tag::List(values) => {
            Value::List(values.iter().map(craft_component).collect::<Option<_>>()?)
        }
        Tag::Compound(value) => Value::Map(
            value
                .iter()
                .map(|(key, tag)| {
                    Some((
                        String::from_utf16(key.as_utf16()).ok()?,
                        craft_component(tag)?,
                    ))
                })
                .collect::<Option<_>>()?,
        ),
        Tag::IntArray(values) => Value::List(
            values
                .iter()
                .map(|&value| Value::Int(i64::from(value)))
                .collect(),
        ),
        Tag::LongArray(values) => Value::List(values.iter().copied().map(Value::Int).collect()),
    })
}

struct Request<'a>(&'a PlayerProjection);

impl Request<'_> {
    fn slot(&self) -> u64 {
        self.0.handle.id as u64
    }

    fn health(&self) -> f64 {
        f64::from(self.0.details.vitals.health)
    }

    fn token(&self) -> nz::RegionToken {
        nz::RegionToken::current(self.0.owner, self.0.handle.session)
    }
}

impl am::EntityHost for Request<'_> {
    fn with_entity<R>(
        &mut self,
        handle: am::EntityHandle,
        access: impl FnOnce(&mut dyn am::EntityAccess) -> am::EntityResult<R>,
    ) -> am::EntityResult<R> {
        if handle.0 != self.slot() {
            return Err(am::EntityError::InvalidHandle(handle));
        }
        access(self)
    }
}

impl am::EntityAccess for Request<'_> {
    fn identity(&self) -> am::EntityIdentity {
        am::EntityIdentity {
            entity_type: am::EntityType::Player,
            view: am::ViewKind::CraftPlayer,
            world: am::WorldId(self.0.dimension),
            generation: false,
        }
    }

    fn invoke(
        &mut self,
        operation: am::Operation,
        args: &[am::Value],
    ) -> am::EntityResult<am::Value> {
        match (operation.method, args) {
            ("get_health", []) => Ok(am::Value::Double(self.health())),
            ("get_max_health", []) => Ok(am::Value::Double(f64::from(self.0.details.max_health))),
            ("is_valid", []) => Ok(am::Value::Bool(self.0.is_valid())),
            ("is_dead", []) => Ok(am::Value::Bool(self.0.is_dead())),
            ("get_freeze_ticks", []) => Ok(am::Value::Int(self.0.state.frozen)),
            ("get_fire_ticks", []) => {
                self.0
                    .fire_ticks()
                    .map(am::Value::Int)
                    .ok_or(am::EntityError::InvalidHandle(am::EntityHandle(
                        self.slot(),
                    )))
            }
            ("get_absorption_amount", []) => {
                self.0.absorption_amount().map(am::Value::Double).ok_or(
                    am::EntityError::InvalidHandle(am::EntityHandle(self.slot())),
                )
            }
            ("is_on_ground", []) => Ok(am::Value::Bool(self.0.state.grounded)),
            _ => Err(am::EntityError::Unsupported(operation.method)),
        }
    }

    fn related(&mut self, handle: am::EntityHandle) -> am::EntityResult<am::EntityIdentity> {
        self.with_entity(handle, |entity| Ok(entity.identity()))
    }

    fn with_related(
        &mut self,
        handle: am::EntityHandle,
        action: &mut dyn FnMut(&mut dyn am::EntityAccess) -> am::EntityResult<am::Value>,
    ) -> am::EntityResult<am::Value> {
        self.with_entity(handle, action)
    }
}

impl nz::EntityHost for Request<'_> {
    fn transaction<R>(
        &mut self,
        run: impl FnOnce(&mut dyn nz::EntityAccess) -> Result<R, nz::Error>,
    ) -> Result<R, nz::Error> {
        run(self)
    }
}

impl nz::EntityAccess for Request<'_> {
    fn identity(&self, handle: nz::EntityHandle) -> Option<nz::EntityIdentity> {
        (handle.0 == self.slot()).then(|| nz::EntityIdentity {
            class: Some(nz::EntityClass::CraftPlayer),
            owner: self.token(),
        })
    }

    fn owns_region(&self, owner: nz::RegionToken) -> bool {
        owner == self.token()
    }

    fn read(
        &mut self,
        entity: nz::EntityHandle,
        field: &'static str,
    ) -> Result<nz::Value, nz::Error> {
        if entity.0 != self.slot() {
            return Err(nz::Error::InvalidHandle(entity));
        }
        match field {
            "health" => Ok(nz::Value::Double(self.health())),
            "max_health" => Ok(nz::Value::Double(f64::from(self.0.details.max_health))),
            "valid" => Ok(nz::Value::Bool(self.0.is_valid())),
            "dead" => Ok(nz::Value::Bool(self.0.is_dead())),
            "removed" => Ok(nz::Value::Bool(self.0.is_removed())),
            "freeze_ticks" => Ok(nz::Value::Int(self.0.state.frozen)),
            "fire_ticks" => self
                .0
                .fire_ticks()
                .map(nz::Value::Int)
                .ok_or(nz::Error::InvalidHandle(entity)),
            "absorption_amount" => self
                .0
                .absorption_amount()
                .map(nz::Value::Double)
                .ok_or(nz::Error::InvalidHandle(entity)),
            _ => Err(nz::Error::Unsupported(field)),
        }
    }

    fn write(
        &mut self,
        _: nz::EntityHandle,
        field: &'static str,
        _: nz::Value,
    ) -> Result<(), nz::Error> {
        Err(nz::Error::Unsupported(field))
    }

    fn call(
        &mut self,
        _: nz::EntityHandle,
        _: nz::NativeCall,
        _: &[nz::Value],
    ) -> Result<nz::Value, nz::Error> {
        Err(nz::Error::UnknownMethod)
    }

    fn registry_contains(&self, _: &'static str, _: &nz::NamespacedKey) -> bool {
        false
    }
}

impl bukkit::EntityBackend for Request<'_> {
    fn kind(&self, handle: bukkit::EntityHandle) -> bukkit::Result<bukkit::ObjectKind> {
        if handle.slot != self.slot() || handle.generation != self.0.handle.session {
            return Err(bukkit::EntityError::Missing(handle));
        }
        Ok(bukkit::ObjectKind::Entity(bukkit::EntityType::Player))
    }

    fn invoke(
        &mut self,
        receiver: Option<bukkit::EntityHandle>,
        operation: bukkit::Operation,
        arguments: &[&dyn Any],
    ) -> bukkit::Result<Box<dyn Any>> {
        let handle = receiver.ok_or(bukkit::EntityError::UnsupportedOperation(operation))?;
        self.kind(handle)?;
        match (operation.owner, operation.name, arguments) {
            ("org.bukkit.entity.Entity", "isValid", []) => Ok(Box::new(self.0.is_valid())),
            ("org.bukkit.entity.Entity", "isDead", []) => Ok(Box::new(self.0.is_dead())),
            ("org.bukkit.entity.Entity", "getEntityId", []) => Ok(Box::new(self.0.handle.id)),
            _ => Err(bukkit::EntityError::UnsupportedOperation(operation)),
        }
    }
}

/// A detached visible Ender Chest revision for this login. Commits go through
/// the same owner-checked store and stack validation as the network menu.
pub struct EnderInventory {
    player: PlayerHandle,
    snapshot: rustolia::play::EnderSnapshot,
}

impl EnderInventory {
    pub fn capture(player: PlayerHandle) -> Option<Self> {
        let live = crate::plugins::bridge_access(player.session)?;
        if !live.players.owns_entity(player.id) {
            return None;
        }
        let snapshot = live.players.ender_chest(player.id)?;
        Some(Self { player, snapshot })
    }

    pub fn slots(&self) -> &[Option<Item>] {
        &self.snapshot.slots
    }

    pub fn project_slot(&self, slot: usize) -> Option<Option<ItemProjection>> {
        project_slot(&self.snapshot.slots, slot)
    }

    pub fn position(&self) -> Option<[i32; 3]> {
        self.snapshot.position
    }

    pub fn commit(self, slots: &[Option<Item>]) -> bool {
        crate::plugins::bridge_access(self.player.session).is_some_and(|live| {
            live.players.owns_entity(self.player.id)
                && live
                    .players
                    .update_ender_chest(self.player.id, self.snapshot.revision, slots)
        })
    }
}

fn project_slot(slots: &[Option<Item>], slot: usize) -> Option<Option<ItemProjection>> {
    match slots.get(slot)? {
        Some(item) => Some(Some(project_item(item)?)),
        None => Some(None),
    }
}

#[cfg(test)]
mod handle_tests {
    use super::*;

    #[test]
    fn inventory_batch_rejects_invalid_masks_and_flags() {
        for mask in [0, -1, 1 << 43] {
            assert_eq!(set_stacks(1, mask, 0, 2, None), Some(-3));
        }
        assert_eq!(set_stacks(1, 1, 2, 2, None), Some(-3));
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn inventory_batch_decodes_all_slots_or_rejects_the_entire_payload() {
        extern "C" fn clears(_: i32) -> i64 {
            i64::from_be_bytes([1, 0, 1, 0, 1, 0, 1, 0])
        }
        let registry = RegistrySnapshot::load(rustolia::assets_path::resolve(
            rustolia::registry::VANILLA_SNAPSHOT,
        ))
        .unwrap();
        assert_eq!(
            read_stacks(&registry, 43, 86, Some(clears)),
            Some(vec![None; 43])
        );
        assert_eq!(read_stacks(&registry, 43, 85, Some(clears)), None);
        assert_eq!(read_stacks(&registry, 3, 7, Some(clears)), None);
        extern "C" fn malformed(_: i32) -> i64 {
            i64::from_be_bytes([1, 0, 1, 0, 2, 0, 0, 0])
        }
        assert_eq!(read_stacks(&registry, 3, 6, Some(malformed)), None);
    }

    #[test]
    #[ignore = "requires the Canvas registry snapshot"]
    fn inventory_batch_reads_java_item_model_and_attribute_modifiers() -> std::io::Result<()> {
        thread_local! {
            static PAYLOAD: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
        }
        extern "C" fn read_word(offset: i32) -> i64 {
            PAYLOAD.with_borrow(|payload| {
                let tail = &payload[offset as usize..];
                let mut word = [0; 8];
                let len = tail.len().min(word.len());
                word[..len].copy_from_slice(&tail[..len]);
                i64::from_be_bytes(word)
            })
        }
        fn varint(output: &mut Vec<u8>, mut value: u32) {
            while value > 127 {
                output.push(value as u8 | 128);
                value >>= 7;
            }
            output.push(value as u8);
        }

        let registry = RegistrySnapshot::load(rustolia::assets_path::resolve(
            rustolia::registry::VANILLA_SNAPSHOT,
        ))?;
        let mut model = vec![13];
        model.extend(b"fixture:model");
        let mut modifiers = vec![1];
        varint(
            &mut modifiers,
            registry
                .id("minecraft:attribute", "minecraft:attack_damage")
                .unwrap(),
        );
        modifiers.push(13);
        modifiers.extend(b"fixture:bonus");
        modifiers.extend(2.5f64.to_be_bytes());
        modifiers.extend([0, 1, 0]);
        let mut stack = vec![1];
        varint(
            &mut stack,
            registry.id("minecraft:item", "minecraft:stone").unwrap(),
        );
        stack.extend([2, 0]);
        for (key, bytes) in [
            ("minecraft:item_model", model),
            ("minecraft:attribute_modifiers", modifiers),
        ] {
            varint(
                &mut stack,
                registry.id("minecraft:data_component_type", key).unwrap(),
            );
            varint(&mut stack, bytes.len() as u32);
            stack.extend(bytes);
        }
        let mut payload = vec![1, 0];
        varint(&mut payload, stack.len() as u32);
        payload.extend(stack);
        let len = payload.len() as i32;
        PAYLOAD.replace(payload);

        let decoded = read_stacks(&registry, 2, len, Some(read_word)).unwrap();
        assert!(decoded[0].is_none());
        let item = decoded[1].as_ref().unwrap();
        assert!(matches!(item.components().get("minecraft:item_model"),
            Some(rustolia::nbt::Tag::String(model)) if *model == "fixture:model"));
        assert!(
            matches!(item.components().get("minecraft:attribute_modifiers"),
            Some(rustolia::nbt::Tag::List(entries)) if entries.len() == 1)
        );
        assert!(read_stacks(&registry, 2, len - 1, Some(read_word)).is_none());
        Ok(())
    }

    #[test]
    fn entity_presence_and_names() {
        assert!(valid_entity(1, None));
        assert!(valid_entity(1, Some(1.)));
        assert!(!valid_entity(0, None));
        for hp in [0., -1., f32::NAN, f32::INFINITY] {
            assert!(!valid_entity(1, Some(hp)));
        }
        assert_eq!(custom_name("雪"), Some("雪"));
        assert_eq!(custom_name(""), None);
        assert_eq!(custom_name("a\0b"), None);
        assert_eq!(custom_name(&"a".repeat(32768)), None);
        assert_eq!(entity_status(Ok(false)), Some(0));
        assert_eq!(entity_status(Err(PluginBlockError::WrongOwner)), Some(-2));
    }

    #[test]
    fn entity_name_bridge_decodes_nested_translation_and_style() {
        use rustolia::{chat::ComponentSerialization, nbt};

        let name = ComponentSerialization::from_json(&serde_json::json!({
            "translate": "entity.minecraft.cow",
            "color": "blue",
            "extra": [{"text": "!", "bold": true}]
        }))
        .unwrap();
        let tag = ComponentSerialization::to_nbt(&name).unwrap();
        let bytes = nbt::write_network(&tag).unwrap();
        let wire: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(decode_entity_component(&wire), Some(tag));
        assert!(decode_entity_component(&format!("{wire}00")).is_none());
        assert!(decode_entity_component("0z").is_none());
    }

    #[test]
    fn finite_attribute_ranges() {
        assert_eq!(max_health(-1.), 1.);
        assert_eq!(max_health(f32::NAN), 20.);
        assert_eq!(bounded_health(2048., 4096.), 1024.);
        assert_eq!(bounded_health(25., 20.), 20.);
        assert_eq!(bounded_health(f32::NAN, 20.), 0.);
        assert_eq!(absorption(-1.), 0.);
        assert_eq!(absorption(f32::INFINITY), 0.);
        assert_eq!(absorption(6.5), 6.5);
        assert_eq!(absorption(3000.), 2048.);
    }
}
