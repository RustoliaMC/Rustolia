// SPDX-License-Identifier: GPL-3.0-only
use super::hud;
use api::{
    inventory::{EquipmentSlot, ItemStack},
    permissions::{Permissible, PermissibleBase},
    player::{GameMode, PlayerSnapshot},
    scoreboard::{BoardSnapshot, Objective, TeamOptions},
    server::{DatapackManager, MapView, Recipe, ResourcePack, SchedulerMetrics, ServicesManager},
    world::SpawnCategory,
};
use rustolia_wasm_host::convert;
use std::collections::BTreeSet;

type Subject = Arc<Mutex<PermissibleBase>>;

struct NativeSettings {
    root: Option<std::path::PathBuf>,
    default_mode: GameMode,
    idle: u32,
    motd: Option<Component>,
    packs: DatapackManager,
    recipes: BTreeMap<NamespacedKey, Recipe>,
    base_recipes: BTreeMap<NamespacedKey, Recipe>,
    maps: BTreeMap<i32, Uuid>,
}
pub(in crate::rust_plugins) fn mode(value: crate::properties::GameMode) -> GameMode {
    match value {
        crate::properties::GameMode::Survival => GameMode::Survival,
        crate::properties::GameMode::Creative => GameMode::Creative,
        crate::properties::GameMode::Adventure => GameMode::Adventure,
        crate::properties::GameMode::Spectator => GameMode::Spectator,
    }
}
fn packs(summary: &str) -> DatapackManager {
    let mut lists = summary.lines().take(2).map(|line| {
        line.split_once("): ")
            .map(|(_, packs)| {
                packs
                    .split(", ")
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    });
    let enabled = lists.next().unwrap_or_default();
    let mut disabled = lists.next().unwrap_or_default();
    disabled.retain(|p| !enabled.contains(p));
    DatapackManager { enabled, disabled }
}
impl NativeSettings {
    fn from_play(settings: &PlaySettings) -> Self {
        Self {
            root: settings.config_root.clone(),
            default_mode: mode(settings.default_mode),
            idle: settings.player_idle_timeout.max(0) as u32,
            motd: None,
            packs: Default::default(),
            recipes: Default::default(),
            base_recipes: Default::default(),
            maps: Default::default(),
        }
    }
}

use hud::LoginState;
impl NativeRuntime {
    pub(in crate::rust_plugins) fn record_map(&self, id: i32, world: Uuid) {
        self.settings.lock().unwrap().maps.insert(id, world);
    }
    pub(in crate::rust_plugins) fn command_labels(
        &self,
        id: i32,
        mut labels: Vec<String>,
    ) -> Vec<String> {
        if let Some(player) = self.player_id(id)
            && let Event::PlayerCommandSend(event) =
                self.event(Event::PlayerCommandSend(events::PlayerCommandSendEvent {
                    player,
                    commands: labels.clone(),
                    cancelled: false,
                }))
        {
            if event.cancelled {
                return vec![];
            }
            labels.retain(|s| event.commands.contains(s));
        }
        labels
    }
    pub(in crate::rust_plugins) fn world_for_owner(&self, owner: &Arc<TickWorld>) -> Option<Uuid> {
        self.worlds
            .iter()
            .find_map(|(&id, w)| Arc::ptr_eq(&w.access.scheduler(), owner).then_some(id))
    }
    pub(in crate::rust_plugins) fn end_login(&self, player: Uuid) {
        for plugin in self
            .plugins
            .lock()
            .unwrap()
            .iter()
            .filter_map(Weak::upgrade)
        {
            plugin.subjects.lock().unwrap().remove(&player);
        }
    }
    pub(in crate::rust_plugins) fn motd_override(&self) -> Option<Component> {
        self.settings.lock().unwrap().motd.clone()
    }
}

impl hud::Sink for NativeRuntime {
    fn send(
        &self,
        login: i32,
        change: crate::play::ViewerChange,
    ) -> std::result::Result<(), super::Error> {
        if self.players.send_view_change(login, &self.registry, change) {
            Ok(())
        } else if self.players.plugin_player_uuid(login).is_none() {
            Err(super::Error::Retired)
        } else {
            Err(super::unavailable())
        }
    }
}

impl NativeBridge {
    fn owned_login(&self, player: Uuid) -> Result<i32> {
        let id = self.player(player)?;
        self.runtime
            .players
            .check_plugin_owner(id)
            .map_err(debug_error)?;
        Ok(id)
    }
    fn with_login<T>(&self, player: Uuid, f: impl FnOnce(&mut LoginState) -> T) -> Result<T> {
        self.owned_login(player)?;
        Ok(f(self
            .runtime
            .hud
            .states
            .lock()
            .unwrap()
            .entry(player)
            .or_default()))
    }
    fn board_key(&self, board: &str) -> (String, String) {
        (self.meta.name.clone(), board.into())
    }
    fn edit_board(
        &self,
        board: &str,
        create: bool,
        edit: impl FnOnce(&mut hud::Board) -> std::result::Result<(), super::Error>,
    ) -> Result {
        self.runtime
            .hud
            .edit(self.runtime.as_ref(), self.board_key(board), create, edit)
            .map_err(debug_error)
    }
    fn config(&self, file: &str) -> Result<String> {
        let root = self
            .runtime
            .settings
            .lock()
            .unwrap()
            .root
            .clone()
            .ok_or("no server configuration directory")?;
        std::fs::read_to_string(root.join(file)).map_err(debug_error)
    }
    fn properties(&self) -> Result<crate::properties::ServerProperties> {
        let root = self.runtime.settings.lock().unwrap().root.clone();
        match root {
            Some(root) => crate::properties::ServerProperties::load(root.join("server.properties")),
            None => crate::properties::ServerProperties::from_bytes(&[]),
        }
        .map_err(debug_error)
    }
    fn console(&self, line: &str) -> Result<Vec<String>> {
        let lines = (self.runtime.commands)(line).ok_or("command unavailable on this thread")?;
        if let Some(error) = lines
            .iter()
            .find(|l| l.starts_with("Command failed:") || l.starts_with("Usage:"))
        {
            return Err(error.clone());
        }
        Ok(lines)
    }
    fn primary_rules(&self) -> Result<&GameRuleAccess> {
        self.runtime
            .worlds
            .values()
            .find(|w| Arc::ptr_eq(&w.access.scheduler(), &self.runtime.primary))
            .map(|w| &w.rules)
            .ok_or_else(|| "primary world unloaded".into())
    }
}

#[derive(Default)]
struct Tasks(Mutex<Vec<Weak<AtomicBool>>>);
impl Tasks {
    fn track(&self, task: Task) -> Task {
        let running = Arc::new(AtomicBool::new(false));
        let mut tasks = self.0.lock().unwrap();
        tasks.retain(|t| t.strong_count() > 0);
        tasks.push(Arc::downgrade(&running));
        Arc::new(move || {
            struct Running<'a>(&'a AtomicBool);
            impl Drop for Running<'_> {
                fn drop(&mut self) {
                    self.0.store(false, Ordering::Release);
                }
            }
            running.store(true, Ordering::Release);
            let _guard = Running(&running);
            task();
        })
    }
    fn metrics(&self) -> SchedulerMetrics {
        let mut metrics = SchedulerMetrics::default();
        for task in self.0.lock().unwrap().iter().filter_map(Weak::upgrade) {
            if task.load(Ordering::Acquire) {
                metrics.active_tasks += 1;
            } else {
                metrics.pending_tasks += 1;
            }
        }
        metrics
    }
}
fn validate_channel(channel: &str) -> Result {
    let (ns, key) = channel
        .split_once(':')
        .ok_or("expected namespaced plugin channel")?;
    if channel.len() > 64 || (ns == "minecraft" && key != "brand") {
        return Err("reserved or oversized plugin channel".into());
    }
    NamespacedKey::new(ns, key).map(drop)
}
pub(super) fn send_packet(players: &PlayerEntities, id: i32, packet: Vec<u8>) -> Result {
    players
        .send_virtual_packet(id, &packet)
        .then_some(())
        .ok_or_else(|| "player packet rejected".into())
}
pub(super) fn send_health(players: &PlayerEntities, id: i32, scale: Option<f32>) -> Result {
    let d = players.details(id).ok_or("player details unavailable")?;
    let health = scale.map_or(d.vitals.health, |max| d.vitals.health / d.max_health * max);
    if !health.is_finite() {
        return Err("invalid scaled health".into());
    }
    let mut packet = vec![106];
    packet.extend(health.to_be_bytes());
    crate::protocol::put_varint(&mut packet, d.vitals.food.max(0) as usize);
    packet.extend(d.vitals.saturation.to_be_bytes());
    send_packet(players, id, packet)
}
pub(super) fn send_op(players: &PlayerEntities, id: i32, level: u8) -> Result {
    if level > 4 {
        return Err("operator level must be between 0 and 4".into());
    }
    let mut packet = vec![34];
    packet.extend(id.to_be_bytes());
    packet.push(24 + level);
    send_packet(players, id, packet)
}
pub(super) fn hurt(players: &PlayerEntities, id: i32, yaw: f32) -> Result {
    if !yaw.is_finite() {
        return Err("invalid yaw".into());
    }
    let mut packet = vec![43];
    crate::protocol::put_varint(&mut packet, id as usize);
    packet.extend(yaw.to_be_bytes());
    send_packet(players, id, packet)
}
pub(super) fn look(players: &PlayerEntities, id: i32, target: Vector3) -> Result {
    let mut packet = vec![72, 1];
    for coord in [target.x, target.y, target.z] {
        if !coord.is_finite() {
            return Err("invalid target".into());
        }
        packet.extend(coord.to_be_bytes());
    }
    packet.push(0);
    send_packet(players, id, packet)
}
pub(super) fn sign(players: &PlayerEntities, id: i32, pos: BlockPos, front: bool) -> Result {
    let mut packet = vec![61];
    let coords = [pos.x, pos.y, pos.z];
    let packed = crate::protocol::pack_position(coords);
    if crate::protocol::unpack_position(packed) != coords {
        return Err("invalid sign position".into());
    }
    packet.extend(packed.to_be_bytes());
    packet.push(u8::from(front));
    send_packet(players, id, packet)
}

// Keep plugin pins separate from the JVM host's low, sequential plugin IDs.
static NEXT_TICKET: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1 << 31);
pub(super) fn recipe_from_json(id: &str, json: &serde_json::Value) -> Option<Recipe> {
    fn parse(id: &str) -> Option<NamespacedKey> {
        let id = id.trim_start_matches('#');
        let (ns, key) = id.split_once(':').unwrap_or(("minecraft", id));
        NamespacedKey::new(ns, key).ok()
    }
    let result = json.get("result")?;
    let item = parse(result.as_str().or_else(|| result.get("id")?.as_str())?)?;
    let count = u32::try_from(result.get("count").and_then(|c| c.as_u64()).unwrap_or(1)).ok()?;
    let ingredients = if let Some(pattern) = json.get("pattern").and_then(|p| p.as_array()) {
        let key = json.get("key")?;
        pattern
            .iter()
            .filter_map(|row| row.as_str())
            .flat_map(str::chars)
            .filter(|&c| c != ' ')
            .filter_map(|c| key.get(c.to_string())?.as_str().and_then(parse))
            .collect()
    } else {
        ["ingredients", "ingredient", "base", "addition", "template"]
            .into_iter()
            .filter_map(|name| json.get(name))
            .flat_map(|v| v.as_array().map_or(std::slice::from_ref(v), Vec::as_slice))
            .filter_map(|v| parse(v.as_str()?))
            .collect()
    };
    Some(Recipe {
        key: parse(id)?,
        ingredients,
        result: ItemStack::new(item, count),
    })
}
pub(super) fn blocking(players: &PlayerEntities, id: i32) -> Result<bool> {
    let flags = players
        .living_state(id)
        .ok_or("living state unavailable")?
        .living;
    if flags & 1 == 0 {
        return Ok(false);
    }
    let details = players.details(id).ok_or("inventory unavailable")?;
    let slot = if flags & 2 == 0 { details.selected } else { 40 };
    Ok(details
        .inventory
        .get(slot)
        .and_then(Option::as_ref)
        .is_some_and(|s| s.id == "minecraft:shield"))
}
pub(super) fn open_book(
    players: &PlayerEntities,
    registry: &crate::registry::RegistrySnapshot,
    id: i32,
    book: &ItemStack,
) -> Result {
    if pdc_key(&book.material)? != "minecraft:written_book" || book.count != 1 {
        return Err("expected one written book".into());
    }
    let details = players.details(id).ok_or("inventory unavailable")?;
    let held = details
        .inventory
        .get(details.selected)
        .ok_or("missing selected slot")?
        .as_ref();
    let item = live_imports::item_from_abi(registry, book.clone().into()).map_err(debug_error)?;
    let slot_packet = |stack: Option<&crate::player_data::Item>| -> Result<Vec<u8>> {
        let mut packet = vec![110];
        crate::protocol::put_varint(&mut packet, details.selected);
        crate::menu::write_stack(&mut packet, registry, stack).map_err(debug_error)?;
        Ok(packet)
    };
    let restore = slot_packet(held)?;
    send_packet(players, id, slot_packet(Some(&item))?)?;
    let result = send_packet(players, id, vec![59, 0]);
    send_packet(players, id, restore)?;
    result
}

/// Only visit resident columns owned by the calling region. The caller
/// never blocks another owner or generates terrain as a side effect.
fn resident_columns(
    access: &WorldAccess,
    origin: BlockPos,
    radius: u32,
    mut visit: impl FnMut(&crate::chunk::ChunkData) -> Result,
) -> Result {
    if radius > 256 {
        return Err("resident search radius exceeds 256 blocks".into());
    }
    let BlockPos { x, z, .. } = origin;
    access
        .owned_chunk(ChunkPos::new(x >> 4, z >> 4))
        .ok_or("origin outside owned chunks")?;
    let r = radius as i32;
    for cx in (x.saturating_sub(r) >> 4)..=(x.saturating_add(r) >> 4) {
        for cz in (z.saturating_sub(r) >> 4)..=(z.saturating_add(r) >> 4) {
            if let Some(chunk) = access.owned_chunk(ChunkPos::new(cx, cz)) {
                visit(&chunk)?;
            }
        }
    }
    Ok(())
}

fn distance_squared(a: BlockPos, b: BlockPos) -> u128 {
    [a.x.abs_diff(b.x), a.y.abs_diff(b.y), a.z.abs_diff(b.z)]
        .into_iter()
        .map(|v| u128::from(v).pow(2))
        .sum()
}

fn closest(
    origin: BlockPos,
    radius: u32,
    positions: impl IntoIterator<Item = BlockPos>,
) -> Option<BlockPos> {
    let max = u128::from(radius).pow(2);
    positions
        .into_iter()
        .map(|pos| (distance_squared(origin, pos), pos))
        .filter(|(d, _)| *d <= max)
        .min_by_key(|(d, _)| *d)
        .map(|(_, p)| p)
}

pub(super) fn nearest(
    access: &WorldAccess,
    origin: BlockPos,
    radius: u32,
    biome: Option<&NamespacedKey>,
) -> Result<Option<BlockPos>> {
    let Some(biome) = biome else {
        return nearest_poi(
            access,
            origin,
            radius,
            &NamespacedKey::new("minecraft", "lightning_rod")?,
            true,
        );
    };
    let key = pdc_key(biome)?;
    let mut best = None;
    resident_columns(access, origin, radius, |chunk| {
        for section in chunk.sections() {
            let base = i32::from(section.y()) * 16;
            if base > origin.y.saturating_add(radius as i32)
                || base + 15 < origin.y.saturating_sub(radius as i32)
            {
                continue;
            }
            let Some(index) = section
                .biome_palette()
                .and_then(|p| p.iter().position(|v| v.to_string_lossy() == key))
            else {
                continue;
            };
            for i in 0..64 {
                if section.biome_index(i) != Some(index) {
                    continue;
                }
                let clamp = |min: i32, v: i32| v.clamp(min, min + 3);
                let pos = BlockPos {
                    x: clamp(chunk.pos().x * 16 + (i % 4) as i32 * 4, origin.x),
                    y: clamp(base + (i / 16) as i32 * 4, origin.y),
                    z: clamp(chunk.pos().z * 16 + (i / 4 % 4) as i32 * 4, origin.z),
                };
                if best
                    .is_none_or(|old| distance_squared(origin, pos) < distance_squared(origin, old))
                {
                    best = Some(pos);
                }
            }
        }
        Ok(())
    })?;
    Ok(closest(origin, radius, best))
}

pub(super) fn nearest_poi(
    access: &WorldAccess,
    origin: BlockPos,
    radius: u32,
    key: &NamespacedKey,
    exposed: bool,
) -> Result<Option<BlockPos>> {
    use crate::auxiliary::PoiType;
    let kind = PoiType::get(&pdc_key(key)?).ok_or("unknown POI type")?;
    let mut best = None;
    resident_columns(access, origin, radius, |chunk| {
        PoiType::visit(chunk, false, |[x, y, z], candidate, _| {
            if kind != candidate {
                return;
            }
            let pos = BlockPos { x, y, z };
            if best
                .is_some_and(|old| distance_squared(origin, old) <= distance_squared(origin, pos))
            {
                return;
            }
            if exposed && access.plugin_highest_block_y(x, z).ok() != Some(y) {
                return;
            }
            best = Some(pos);
        });
        Ok(())
    })?;
    Ok(closest(origin, radius, best))
}

pub(super) fn nearest_structure(
    access: &WorldAccess,
    origin: BlockPos,
    kind: &NamespacedKey,
    radius: u32,
    unexplored: bool,
) -> Result<Option<BlockPos>> {
    use crate::nbt::Tag;
    let key = pdc_key(kind)?;
    let mut best = None;
    // The structure API measures the search radius in chunks.
    resident_columns(access, origin, radius.saturating_mul(16), |chunk| {
        let Some(boxes) = chunk.structure_start_boxes(&key) else {
            return Ok(());
        };
        let Some(bounds) = boxes.first() else {
            return Ok(());
        };
        if unexplored {
            let root = chunk.to_nbt();
            let Some(Tag::Compound(structures)) = root.get("structures") else {
                return Ok(());
            };
            let Some(Tag::Compound(starts)) = structures.get("starts") else {
                return Ok(());
            };
            let Some(Tag::Compound(start)) = starts.get(&key) else {
                return Ok(());
            };
            if matches!(start.get("references"),Some(Tag::Int(n)) if *n>0) {
                return Ok(());
            }
        }
        let pos = BlockPos {
            x: chunk.pos().x * 16 + 8,
            y: bounds[1],
            z: chunk.pos().z * 16 + 8,
        };
        if best.is_none_or(|old| distance_squared(origin, pos) < distance_squared(origin, old)) {
            best = Some(pos);
        }
        Ok(())
    })?;
    Ok(best)
}

pub(super) fn nearest_raid(
    hud: &hud::HudState,
    world: Uuid,
    origin: BlockPos,
    radius: u32,
) -> Option<BlockPos> {
    closest(
        origin,
        radius,
        hud.raids
            .lock()
            .unwrap()
            .iter()
            .filter_map(|((w, _), pos)| (*w == world).then_some(*pos)),
    )
}
pub(super) fn lightning_target(access: &WorldAccess, origin: BlockPos) -> Result<Option<BlockPos>> {
    let mut pos = nearest(access, origin, 128, None)?.unwrap_or(origin);
    pos.y = access
        .plugin_highest_block_y(pos.x, pos.z)
        .map_err(debug_error)?
        + 1;
    Ok(Some(pos))
}

pub(super) fn spawn_flags(
    rules: &GameRuleAccess,
    access: &WorldAccess,
    monsters: bool,
    animals: bool,
) -> Result {
    use crate::gamerules::{Rule, Value};
    for (rule, value) in [
        (Rule::SpawnMonsters, monsters),
        (Rule::SpawnMobs, monsters || animals),
    ] {
        if !rules.set(rule, Value::Bool(value)).map_err(debug_error)? {
            return Err("spawn change rejected".into());
        }
    }
    let category = SpawnCategory::Animal.name();
    let current = access
        .spawn_limit(category)
        .ok_or("animal spawn limit unavailable")?;
    if (current == 0) == animals && !access.set_spawn_limit(category, if animals { -1 } else { 0 })
    {
        return Err("animal spawn change rejected".into());
    }
    Ok(())
}

#[cfg(test)]
mod native_api_tests {
    use super::*;

    #[test]
    fn recipe_projection_tracks_shaped_counts_and_custom_ids() {
        let recipe = recipe_from_json(
            "test:torch",
            &serde_json::json!({
                "pattern":[" CC"," S "],"key":{"C":"minecraft:coal","S":"minecraft:stick"},
                "result":{"id":"minecraft:torch","count":4}
            }),
        )
        .unwrap();
        assert_eq!(recipe.ingredients.len(), 3);
        assert_eq!(recipe.ingredients[0], recipe.ingredients[1]);
        assert_eq!(recipe.ingredients[2].key, "stick");
        assert_eq!(recipe.result.count, 4);
        assert_eq!(recipe.key.namespace, "test");
        assert!(recipe_from_json("example", &serde_json::json!({"result":{}})).is_none());
    }
    #[test]
    fn task_metrics_follow_execution_and_retirement() {
        let tasks = Arc::new(Tasks::default());
        let inside = tasks.clone();
        let task = tasks.track(Arc::new(move || {
            assert_eq!(
                inside.metrics(),
                SchedulerMetrics {
                    active_tasks: 1,
                    pending_tasks: 0
                }
            );
        }));
        assert_eq!(tasks.metrics().pending_tasks, 1);
        task();
        assert_eq!(tasks.metrics().pending_tasks, 1);
        drop(task);
        assert_eq!(tasks.metrics(), SchedulerMetrics::default());
    }
    #[test]
    fn channels_are_validated_before_registration() {
        assert!(validate_channel("minecraft:brand").is_ok());
        assert!(validate_channel("plugin:events/v1").is_ok());
        for name in [
            "minecraft:register",
            "plugin:TEST",
            "bare",
            ":test",
            "test:",
        ] {
            assert!(validate_channel(name).is_err(), "{name}");
        }
    }
}

impl NativeRuntime {
    fn admit(&self, input: crate::play::LoginEvent) -> Option<crate::play::LoginDenial> {
        use crate::play::{LoginDenial, LoginDenialKind, LoginMessage};
        use events::*;
        let player = uuid(input.profile.id);
        let name = input.profile.name;
        let deny = |message: Option<Component>| LoginDenial {
            kind: LoginDenialKind::Other,
            message: LoginMessage::Text(
                message
                    .as_ref()
                    .map(plain_message)
                    .unwrap_or_else(|| "Login denied".into()),
            ),
        };
        // Preserve the server's original ban, capacity or whitelist decision.
        // Plugin denials can only further restrict admission.
        let blocked = input.denial.is_some();
        let (cancelled, reason) = if input.player.is_none() {
            if let Event::ProfileWhitelistVerify(e) =
                self.event(Event::ProfileWhitelistVerify(ProfileWhitelistVerifyEvent {
                    player,
                    name: name.clone(),
                    allowed: !input
                        .denial
                        .as_ref()
                        .is_some_and(|d| d.kind == LoginDenialKind::Whitelist),
                    cancelled: false,
                }))
                && (e.cancelled || !e.allowed)
            {
                return input.denial.or_else(|| Some(deny(None)));
            }
            let Event::AsyncPlayerPreLogin(e) =
                self.event(Event::AsyncPlayerPreLogin(AsyncPlayerPreLoginEvent {
                    player,
                    name,
                    address: input.connection.remote.ip().to_string(),
                    denial: None,
                    cancelled: blocked,
                }))
            else {
                return input.denial;
            };
            (e.cancelled, e.denial)
        } else {
            let Event::PlayerLogin(e) = self.event(Event::PlayerLogin(PlayerLoginEvent {
                player,
                name,
                denial: None,
                cancelled: blocked,
            })) else {
                return input.denial;
            };
            (e.cancelled, e.denial)
        };
        input
            .denial
            .or_else(|| (cancelled || reason.is_some()).then(|| deny(reason)))
    }
}

pub(super) fn resource_pack(
    p: &crate::properties::ServerProperties,
) -> Result<Option<ResourcePack>> {
    if p.resource_pack.is_empty() {
        return Ok(None);
    }
    let id = if p.resource_pack_id.is_empty() {
        let mut bytes = md5::compute(p.resource_pack.as_bytes()).0;
        bytes[6] = (bytes[6] & 15) | 0x30;
        bytes[8] = (bytes[8] & 63) | 0x80;
        uuid(bytes)
    } else {
        uuid(
            u128::from_str_radix(&p.resource_pack_id.replace('-', ""), 16)
                .map_err(debug_error)?
                .to_be_bytes(),
        )
    };
    Ok(Some(ResourcePack {
        id,
        url: p.resource_pack.clone(),
        hash: p.resource_pack_hash.clone(),
        required: p.require_resource_pack,
        prompt: (!p.resource_pack_prompt.is_empty()).then(|| p.resource_pack_prompt.clone()),
    }))
}
pub(super) fn send_commands(
    players: &PlayerEntities,
    id: i32,
    labels: &[String],
    unrestricted: bool,
) -> Result {
    use crate::commands::{CommandKind::*, CommandSet};
    let permitted = if unrestricted {
        CommandSet::all()
    } else {
        CommandSet::only(&[Spawn, Help, Message, Emote, TeamMessage, Trigger])
    };
    let mut packet = vec![16];
    packet.extend(permitted.tree_with_plugins(labels));
    send_packet(players, id, packet)
}

pub(super) fn allocate_ticket() -> u32 {
    NEXT_TICKET.fetch_add(1, Ordering::Relaxed)
}
pub(super) fn keep_spawn(
    access: &WorldAccess,
    world: Uuid,
    keep: bool,
    ticket_id: u32,
    tickets: &mut BTreeMap<Uuid, ChunkPos>,
) -> Result {
    let next = if keep {
        let [x, _, z] = access.world_spawn().ok_or("spawn unavailable")?.pos;
        Some(ChunkPos::new(x.floor() as i32 >> 4, z.floor() as i32 >> 4))
    } else {
        None
    };
    if tickets.get(&world).copied() == next {
        return Ok(());
    }
    if let Some(pos) = next {
        access
            .plugin_chunk_ticket(pos, ticket_id, true)
            .ok_or("spawn ticket unavailable")?;
    }
    if let Some(&pos) = tickets.get(&world) {
        access
            .plugin_chunk_ticket(pos, ticket_id, false)
            .ok_or("spawn ticket unavailable")?;
    }
    match next {
        Some(pos) => tickets.insert(world, pos),
        None => tickets.remove(&world),
    };
    Ok(())
}
/// Release only an explicit load. Live holders finish queued work and
/// unload on their owner. Do not revoke player or forced tickets.
pub(super) fn request_unload(access: &WorldAccess, pos: ChunkPos) -> Result<bool> {
    let scheduler = access.scheduler();
    if scheduler.ticket_level(pos) <= crate::ticket::FULL_CHUNK_LEVEL
        || access.is_chunk_force_loaded(pos).unwrap_or(false)
        || access
            .plugin_chunk_tickets(Some(pos))
            .is_some_and(|v| !v.is_empty())
    {
        return Ok(false);
    }
    match scheduler.unload(pos) {
        Ok(()) => Ok(true),
        Err(crate::region::RegionError::MissingChunk(_)) => Ok(false),
        Err(error) => Err(debug_error(error)),
    }
}
#[test]
fn nearest_search_respects_inclusive_radius_and_extreme_coordinates() {
    let origin = BlockPos {
        x: i32::MIN,
        y: 80,
        z: 0,
    };
    let boundary = BlockPos {
        x: origin.x + 3,
        y: 84,
        z: 0,
    };
    let far = BlockPos {
        x: i32::MAX,
        y: i32::MIN,
        z: i32::MAX,
    };
    assert_eq!(closest(origin, 5, [far, boundary]), Some(boundary));
    assert_eq!(closest(origin, 4, [boundary]), None);
    assert_eq!(closest(origin, 0, [origin]), Some(origin));
}
