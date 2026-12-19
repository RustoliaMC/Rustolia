//! Requests scoped to a command on the invoking player's region worker or
//! an asynchronous chat event on the sender's connection worker.
//! Pack text and optional item stacks in big-endian words. No borrowed
//! pointers cross the JVM ABI.

use crate::plugins::ffi;
use rustolia::play::{
    BedEnterResult, ChatEvents, ControlReply, GameModeCause, PlayerControl, PlayerControls,
    PlayerHands, PluginCommand, PluginCommands, TeleportCause,
};
use std::cell::RefCell;
use std::sync::Arc;

mod death;
mod disconnect;
pub(crate) mod experience;
mod life;
mod players;
mod tags;
pub(crate) use life::rocket_source;
pub(crate) mod movement;

pub(super) type Dispatch = extern "C" fn(player: i32, action: i32, length: i32) -> i32;

#[derive(Default)]
struct Exchange {
    input: Vec<u8>,
    output: Vec<String>,
    partial: Vec<u8>,
    bytes: usize,
    packed_limit: usize,
    menu_reply: Option<Vec<u8>>,
}

thread_local! {
    static FRAME: RefCell<Option<Exchange>> = const { RefCell::new(None) };
}

pub(super) fn provider(dispatch: Dispatch) -> PluginCommands {
    Arc::new(move |id, action| {
        let (kind, input) = match action {
            PluginCommand::Roots => (0, String::new()),
            PluginCommand::Help => (1, String::new()),
            PluginCommand::Execute(text) => (2, text),
            PluginCommand::Suggest(text) => (3, text),
            PluginCommand::Permissions(keys) => (27, keys.join("\n")),
        };
        exchange(dispatch, id, kind, input)
    })
}

pub(super) fn permissions(dispatch: Dispatch) -> rustolia::play::PlayerPermissions {
    Arc::new(move |id, key| {
        let values = exchange(dispatch, id, 27, key.into())?;
        let [answer] = values.as_slice() else {
            return None;
        };
        answer.parse().ok()
    })
}

pub(super) fn chat_provider(dispatch: Dispatch) -> ChatEvents {
    Arc::new(move |id, text| {
        let output = exchange(dispatch, id, 4, text.into()).unwrap_or_default();
        // Each authorized viewer has one ID and one rendered line. Reject
        // malformed output in full so a partial reply cannot become a broadcast.
        let mut rows = output.into_iter();
        let mut deliveries = Vec::new();
        while let Some(id) = rows.next() {
            let (Ok(id), Some(text)) = (id.parse(), rows.next()) else {
                return Vec::new();
            };
            deliveries.push((id, text));
        }
        deliveries
    })
}

fn teleport_action(cause: TeleportCause) -> i32 {
    match cause {
        TeleportCause::Command => 14,
        TeleportCause::Plugin => 15,
        TeleportCause::EnderPearl => 59,
        TeleportCause::EndGateway => 96,
        TeleportCause::Api(index) => 256 + i32::from(index),
    }
}

fn connection_message(
    dispatch: Dispatch,
    id: i32,
    action: i32,
    channel: String,
    data: Option<Vec<u8>>,
) -> ControlReply {
    let mut bytes = Vec::new();
    bytes.extend((channel.len() as u32).to_be_bytes());
    bytes.extend(channel.as_bytes());
    bytes.push(u8::from(data.is_some()));
    if let Some(data) = data {
        bytes.extend(data);
    }
    let mut messages = exchange_bytes(dispatch, id, action, bytes).unwrap_or_default();
    ControlReply {
        cancelled: messages.pop().as_deref() != Some("allow"),
        messages,
        ..Default::default()
    }
}

pub(super) fn configure(dispatch: Dispatch) -> rustolia::play::ConfigureEvents {
    use rustolia::play::ConfigureEvent;
    fn text(data: &mut Vec<u8>, value: &str) {
        data.extend((value.len() as u32).to_be_bytes());
        data.extend(value.as_bytes());
    }
    Arc::new(move |id, event| {
        let (action, data) = match event {
            ConfigureEvent::Open(profile) => {
                let mut bytes = profile.id.to_vec();
                text(&mut bytes, &profile.name);
                bytes.extend((profile.properties.len() as u32).to_be_bytes());
                for property in profile.properties {
                    text(&mut bytes, &property.name);
                    text(&mut bytes, &property.value);
                    text(
                        &mut bytes,
                        property.signature.as_deref().unwrap_or_default(),
                    );
                }
                (234, bytes)
            }
            ConfigureEvent::Links(link) => (235, link.unwrap_or_default().into_bytes()),
            ConfigureEvent::Payload(channel, data) => {
                return !connection_message(dispatch, id, 236, channel, Some(data)).cancelled;
            }
            ConfigureEvent::Cookie(key, data) => {
                return !connection_message(dispatch, id, 237, key, data).cancelled;
            }
            ConfigureEvent::Close => (238, Vec::new()),
        };
        exchange_bytes(dispatch, id, action, data)
            .is_some_and(|mut reply| reply.pop().as_deref() == Some("allow"))
    })
}

pub(super) fn controls(dispatch: Dispatch) -> PlayerControls {
    Arc::new(move |id, action| {
        let (kind, input) = match action {
            PlayerControl::Command(command) => (5, command),
            PlayerControl::ResourcePackStatus {
                uuid,
                status,
                previous,
            } => {
                let mut payload = uuid.to_vec();
                payload.extend([status, previous.unwrap_or(u8::MAX)]);
                let mut messages = exchange_bytes(dispatch, id, 228, payload).unwrap_or_default();
                messages.pop();
                return ControlReply {
                    messages,
                    ..Default::default()
                };
            }
            PlayerControl::PluginPayload { channel, data } => {
                return connection_message(dispatch, id, 224, channel, Some(data));
            }
            PlayerControl::CookieResponse { key, data } => {
                return connection_message(dispatch, id, 225, key, data);
            }
            PlayerControl::Kick { reason, cause } => {
                return disconnect::kick(dispatch, id, reason, cause).unwrap_or_default();
            }
            PlayerControl::Attack { target, cooled } => {
                let mut payload = target.to_be_bytes().to_vec();
                payload.extend(cooled.to_be_bytes());
                let mut messages = exchange_bytes(dispatch, id, 54, payload).unwrap_or_default();
                let decision = messages.pop();
                return ControlReply {
                    cancelled: !matches!(decision.as_deref(), Some("allow" | "keep")),
                    keep_attack_charge: decision.as_deref() == Some("keep"),
                    messages,
                    ..Default::default()
                };
            }
            PlayerControl::UncheckedSignChange { pos, front, lines } => {
                return crate::live::signs::unchecked(dispatch, id, pos, front, &lines);
            }
            PlayerControl::PortalTransfer { from, to, mounted } => {
                return movement::portal(dispatch, id, from, to, &mounted, false, false);
            }
            PlayerControl::PostPortalTransfer { from, to, mounted } => {
                return movement::portal(dispatch, id, from, to, &mounted, true, false);
            }
            PlayerControl::EndPortalTransfer { from, to, mounted } => {
                return movement::portal(dispatch, id, from, to, &mounted, false, true);
            }
            PlayerControl::PostEndPortalTransfer { from, to, mounted } => {
                return movement::portal(dispatch, id, from, to, &mounted, true, true);
            }
            PlayerControl::Death(death) => return death::send(dispatch, id, death),
            PlayerControl::SetSpawn {
                point,
                cause,
                notify,
            } => {
                return movement::set_spawn(dispatch, id, point, cause, notify);
            }
            PlayerControl::BedEnter { pos, result, dark } => {
                return bed(dispatch, id, pos, Some(result), dark, false);
            }
            PlayerControl::BedFail { pos, result, dark } => {
                return bed(dispatch, id, pos, Some(result), dark, true);
            }
            PlayerControl::BedLeave { pos } => return bed(dispatch, id, pos, None, false, false),
            PlayerControl::DeepSleep => (41, String::new()),
            PlayerControl::Respawn {
                spawn,
                source,
                alive,
                dimension,
            } => {
                return movement::send(
                    dispatch,
                    id,
                    29,
                    [spawn],
                    Some((source, alive, Some(dimension))),
                );
            }
            PlayerControl::PostRespawn {
                spawn,
                source,
                alive,
            } => {
                return movement::send(dispatch, id, 30, [spawn], Some((source, alive, None)));
            }
            PlayerControl::DropItem(item) => {
                return crate::live::drops::item_event(dispatch, id, &item, None);
            }
            PlayerControl::EntityDropItem(item) => {
                return crate::live::drops::entity_drop(dispatch, id, &item);
            }
            PlayerControl::PickupItem { item, remaining } => {
                return crate::live::drops::item_event(dispatch, id, &item, Some(remaining));
            }
            PlayerControl::PickupExperience { orb, cooldown } => {
                return experience::send(dispatch, id, 21, &orb, cooldown);
            }
            PlayerControl::ExperienceChange { orb, amount } => {
                return experience::send(dispatch, id, 22, &orb, amount);
            }
            PlayerControl::LevelChanged { old, new } => {
                let input = [old.to_be_bytes(), new.to_be_bytes()].concat();
                let mut messages = exchange_bytes(dispatch, id, 40, input).unwrap_or_default();
                if messages.pop().as_deref() != Some("allow") {
                    return ControlReply::default();
                }
                return ControlReply {
                    messages,
                    ..Default::default()
                };
            }
            PlayerControl::Mend {
                orb,
                slot,
                item,
                repair,
                cost,
            } => {
                return experience::mend(dispatch, id, &orb, slot, &item, repair, cost);
            }
            event @ (PlayerControl::Launch { .. }
            | PlayerControl::RocketBoost { .. }
            | PlayerControl::RocketLaunch { .. }
            | PlayerControl::Bow { .. }
            | PlayerControl::TridentLaunch { .. }
            | PlayerControl::RightClickAir { .. }
            | PlayerControl::EditBook { .. }
            | PlayerControl::StopUsingItem { .. }
            | PlayerControl::Resurrect { .. }
            | PlayerControl::Riptide { .. }
            | PlayerControl::Spectate { .. }
            | PlayerControl::SpinAttack { .. }
            | PlayerControl::ArrowCount { .. }
            | PlayerControl::ArrowCombust(_)
            | PlayerControl::FireballCombust(_)
            | PlayerControl::LightningCombust(_)
            | PlayerControl::RocketExplode { .. }
            | PlayerControl::ItemCooldown { .. }
            | PlayerControl::SwapEquipment { .. }
            | PlayerControl::PortalInside(_)
            | PlayerControl::PortalEnter(_)
            | PlayerControl::GatewayInside(_)
            | PlayerControl::GatewayEnter(_)
            | PlayerControl::EndPortalInside(_)
            | PlayerControl::EndPortalEnter(_)
            | PlayerControl::ViewEndCredits { .. }
            | PlayerControl::RecipeClick { .. }
            | PlayerControl::DiscoverRecipe { .. }
            | PlayerControl::RecipeSettings { .. }
            | PlayerControl::InventorySlotChange { .. }
            | PlayerControl::BundleSelect { .. }
            | PlayerControl::WindAttack { .. }
            | PlayerControl::ElderGuardian { .. }
            | PlayerControl::EffectTick { .. }
            | PlayerControl::EffectChange { .. }
            | PlayerControl::Damage { .. }
            | PlayerControl::ShieldDisable { .. }
            | PlayerControl::ItemDamage { .. }
            | PlayerControl::ItemBreak { .. }
            | PlayerControl::Heal { .. }
            | PlayerControl::Exhaust { .. }
            | PlayerControl::Food { .. }
            | PlayerControl::Consume { .. }) => return life::send(dispatch, id, event),
            PlayerControl::InventoryOpen { .. }
            | PlayerControl::InventoryClose { .. }
            | PlayerControl::InventoryClick { .. }
            | PlayerControl::LeftClickBlock { .. }
            | PlayerControl::LeftClickAir { .. }
            | PlayerControl::EmptyRightClickAir { .. }
            | PlayerControl::InteractEntity { .. } => return ControlReply::default(),
            PlayerControl::Input(bits) => (8, (bits & 0x7f).to_string()),
            PlayerControl::ToggleSneak(enabled) => (9, enabled.to_string()),
            PlayerControl::ToggleSprint(enabled) => (10, enabled.to_string()),
            PlayerControl::ToggleFlight(enabled) => (11, enabled.to_string()),
            PlayerControl::ToggleGlide(enabled) => (101, enabled.to_string()),
            PlayerControl::Move { from, to } => {
                return movement::send(dispatch, id, 13, [from, to], None);
            }
            PlayerControl::PostTeleport {
                from,
                to,
                cause,
                origin,
            } => {
                return movement::post(dispatch, id, teleport_action(cause), [from, to], origin);
            }
            PlayerControl::WorldTeleport {
                from,
                to,
                cause,
                destination,
            } => {
                let kind = teleport_action(cause);
                return movement::send_in_world(
                    dispatch,
                    id,
                    kind,
                    [from, to],
                    None,
                    Some(destination),
                );
            }
            PlayerControl::Teleport { from, to, cause } => {
                let kind = teleport_action(cause);
                return movement::send(dispatch, id, kind, [from, to], None);
            }
            PlayerControl::SwapHands(hands) => {
                return swap(dispatch, id, hands).unwrap_or_else(|| ControlReply {
                    cancelled: true,
                    ..Default::default()
                });
            }
            PlayerControl::HeldSlot { from, to } => (6, format!("{from} {to}")),
            PlayerControl::GameMode { from, to, cause } => {
                let cause = match cause {
                    GameModeCause::Command => "COMMAND",
                    GameModeCause::Switcher => "GAMEMODE_SWITCHER",
                    GameModeCause::Default => "DEFAULT_GAMEMODE",
                    GameModeCause::Plugin => "PLUGIN",
                };
                (7, format!("{} {} {cause}", from.id(), to.id()))
            }
        };
        // Direct player messages precede the decision record. A missing,
        // malformed, or incomplete response never authorizes an action.
        let mut messages = exchange(dispatch, id, kind, input).unwrap_or_default();
        let decision = messages.pop();
        let mut result = ControlReply {
            cancelled: true,
            messages,
            ..Default::default()
        };
        match decision {
            Some(line) if line == "allow" => result.cancelled = false,
            Some(line) if kind == 7 && line.starts_with("cancel ") => {
                result.command = Some(line[7..].to_owned());
            }
            Some(line) if kind == 5 && line.starts_with('/') => {
                result.cancelled = false;
                result.command = Some(line);
            }
            _ => {}
        }
        result
    })
}

fn bed(
    dispatch: Dispatch,
    id: i32,
    pos: [i32; 3],
    result: Option<BedEnterResult>,
    dark: bool,
    failed: bool,
) -> ControlReply {
    let mut payload = Vec::with_capacity(14);
    for axis in pos {
        payload.extend_from_slice(&axis.to_be_bytes());
    }
    // Failures reuse the four ordinary reasons, with OTHER_PROBLEM in
    // place of OK. Canvas returns that reason for a denied entry.
    let code = match (result, failed) {
        (Some(BedEnterResult::Ok), false) | (Some(BedEnterResult::OtherProblem), true) => 0,
        (Some(BedEnterResult::TooFarAway), _) => 1,
        (Some(BedEnterResult::Obstructed), _) => 2,
        (Some(BedEnterResult::NotPossibleNow), _) => 3,
        (Some(BedEnterResult::NotSafe), _) => 4,
        (Some(BedEnterResult::Explosion), _) => 11,
        (None, false) => 5,
        _ => {
            return ControlReply {
                cancelled: true,
                ..Default::default()
            };
        }
    };
    payload.push(match (code, failed) {
        (11, true) => 12,
        (_, true) => code + 6,
        _ => code,
    });
    payload.push(u8::from(dark));
    let mut messages = exchange_bytes(dispatch, id, 37, payload).unwrap_or_default();
    let decision = messages.pop();
    let mut reply = ControlReply {
        messages,
        ..Default::default()
    };
    let decision = match decision.as_deref() {
        Some(line) if failed && line.starts_with("1 ") => {
            reply.bed_explode = Some(true);
            Some(&line[2..])
        }
        Some(line) if failed && line.starts_with("0 ") => {
            reply.bed_explode = Some(false);
            Some(&line[2..])
        }
        line => line,
    };
    match decision {
        Some("default") if result.is_some() => (),
        Some("allow") if !failed => reply.allow_bed = result.is_some(),
        Some("none") if failed => reply.bed_message = Some(None),
        Some(line) if failed => match bed_overlay(line) {
            Some(component) => reply.bed_message = Some(Some(component)),
            None => reply.cancelled = true,
        },
        _ => reply.cancelled = true,
    }
    reply
}

pub(super) fn decode_hex(encoded: &str) -> Option<Vec<u8>> {
    let (pairs, rest) = encoded.as_bytes().as_chunks::<2>();
    if !rest.is_empty() || pairs.len() > 4090 {
        return None;
    }
    pairs
        .iter()
        .map(|&[hi, lo]| Some(((hi as char).to_digit(16)? * 16 + (lo as char).to_digit(16)?) as u8))
        .collect()
}

fn bed_overlay(line: &str) -> Option<rustolia::nbt::Tag> {
    use rustolia::nbt::{Tag, read_network};
    let bytes = decode_hex(line.strip_prefix("overlay ")?)?;
    match read_network(&bytes, Default::default()).ok()? {
        tag @ (Tag::String(_) | Tag::Compound(_) | Tag::List(_)) => Some(tag),
        _ => None,
    }
}

fn swap(dispatch: Dispatch, id: i32, mut hands: PlayerHands) -> Option<ControlReply> {
    let live = crate::plugins::live_access()?;
    let mut payload = Vec::new();
    for item in [&hands.main, &hands.off] {
        rustolia::menu::write_stack(&mut payload, &live.registry, item.as_ref()).ok()?;
    }
    let mut messages = exchange_bytes(dispatch, id, 12, payload)?;
    let decision = messages.pop()?;
    let mut reply = ControlReply {
        messages,
        ..Default::default()
    };
    match decision.as_str() {
        "cancel" => reply.cancelled = true,
        "allow" => (),
        text => {
            let (main, off) = text.strip_prefix("swap ")?.split_once(' ')?;
            live.apply_item(&mut hands.main, main.parse().ok()?)?;
            live.apply_item(&mut hands.off, off.parse().ok()?)?;
            reply.hands = Some(hands);
        }
    }
    Some(reply)
}

fn exchange(dispatch: Dispatch, id: i32, kind: i32, input: String) -> Option<Vec<String>> {
    exchange_bytes(dispatch, id, kind, input.into_bytes())
}

pub(super) fn exchange_bytes(
    dispatch: Dispatch,
    id: i32,
    kind: i32,
    input: Vec<u8>,
) -> Option<Vec<String>> {
    let limit = match kind {
        16
        | 24
        | 28
        | 31
        | 39
        | 43
        | 46..=49
        | 51
        | 52
        | 55..=57
        | 60
        | 62
        | 63
        | 66
        | 67
        | 170
        | 69
        | 83
        | 85
        | 93
        | 102
        | 103
        | 105..=107
        | 175..=176
        | 118
        | 164
        | 174
        | 131..=134
        | 177..=178
        | 171
        | 145..=146
        | 150
        | 154
        | 157
        | 162
        | 169
        | 58
        | 113
        | 136..=139
        | 182..=187
        | 189..=190
        | 192
        | 194..=195
        | 197..=199
        | 202
        | 204..=207
        | 224..=226
        | 234..=238
        | 229..=230
        | 231
        | 209..=212
        | 218..=221
        | 223
        | 227
        | 255 => 256 * 1024, // Whole inventories, including component-bearing stacks.
        34 => crate::live::growth::MAX_INPUT,
        78 => crate::live::portal_creation::MAX_INPUT,
        84 => crate::live::explosion::MAX_INPUT,
        87 => crate::live::explosion::MAX_INPUT + 30,
        99 => crate::live::explosion::MAX_INPUT + 64, // Full dragon snapshot + bounded cells.
        121 => crate::live::explosion::MAX_INPUT + 66, // Creeper, radius, decay and bounded cells.
        156 => 89 + 6 * 257,
        65 => 9 + 195 + 6 * 257, // Source, proposal and up to 256 suspended/visible layers.
        12 | 18 | 19 | 23 | 25 | 26 | 36 | 44 | 45 | 61 | 158 => 8192,
        _ => 1024,
    };
    if FRAME.with_borrow(Option::is_some) || input.len() > limit {
        return None;
    }
    let length = input.len() as i32;
    FRAME.set(Some(Exchange {
        packed_limit: if kind == 34 {
            crate::live::growth::packed_limit(input.len())
        } else {
            0
        },
        input,
        ..Default::default()
    }));
    let status = dispatch(id, kind, length);
    let reply = FRAME.take()?;
    (status == 1 && reply.partial.is_empty()).then_some(reply.output)
}

fn chunk_header(sub: u8, world: rustolia::level::BuiltinDimension, x: i32, z: i32) -> [u8; 10] {
    let mut header = [
        sub,
        crate::live::dimensions::code(world),
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
    ];
    header[2..6].copy_from_slice(&x.to_be_bytes());
    header[6..10].copy_from_slice(&z.to_be_bytes());
    header
}

pub(super) fn chunk_lifecycle(dispatch: Dispatch, event: rustolia::play::ChunkLifecycleEvent) {
    let mut payload = chunk_header(
        u8::from(!event.loaded),
        event.world,
        event.chunk.x,
        event.chunk.z,
    )
    .to_vec();
    payload.push(u8::from(event.flag));
    exchange_bytes(dispatch, -1, 253, payload);
}

pub(super) fn world_save(dispatch: Dispatch, world: rustolia::level::BuiltinDimension) {
    let mut payload = chunk_header(3, world, 0, 0).to_vec();
    payload.push(0);
    exchange_bytes(dispatch, -1, 253, payload);
}

pub(super) fn player_chunk(dispatch: Dispatch, event: rustolia::play::PlayerChunkEvent) {
    let payload = chunk_header(
        u8::from(!event.loaded),
        event.world,
        event.chunk.x,
        event.chunk.z,
    );
    exchange_bytes(dispatch, event.player, 254, payload.to_vec());
}

pub(super) fn container(dispatch: Dispatch, event: rustolia::play::ContainerEvent<'_>) -> bool {
    let mut payload = Vec::with_capacity(22 + event.metadata.len());
    payload.extend([
        event.action as u8,
        crate::live::dimensions::code(event.world),
    ]);
    for field in event.pos.into_iter().chain([event.aux1, event.aux2]) {
        payload.extend(field.to_be_bytes());
    }
    payload.extend_from_slice(event.metadata.as_bytes());
    exchange_bytes(dispatch, event.player.unwrap_or(-1), 255, payload)
        .is_none_or(|lines| !lines.iter().any(|line| line == "cancel"))
}

/// Menu callbacks exchange binary stack payloads on the command channel.
pub(crate) fn menu_exchange(
    dispatch: Dispatch,
    id: i32,
    action: i32,
    input: Vec<u8>,
) -> Option<Vec<u8>> {
    if FRAME.with_borrow(Option::is_some) {
        return None;
    }
    binary_exchange(dispatch, id, action, input)
}

pub(crate) const MOB_DEATH_ACTION: i32 = 253;

/// A synchronous mob death can run inside the command that caused it.
pub(super) fn mob_death_exchange(dispatch: Dispatch, input: Vec<u8>) -> Option<Vec<u8>> {
    binary_exchange(dispatch, -1, MOB_DEATH_ACTION, input)
}

fn binary_exchange(dispatch: Dispatch, id: i32, action: i32, input: Vec<u8>) -> Option<Vec<u8>> {
    if input.len() > crate::api_bridge::menus::LIMIT {
        return None;
    }
    let length = input.len() as i32;
    let outer = FRAME.replace(Some(Exchange {
        input,
        menu_reply: Some(Vec::new()),
        ..Default::default()
    }));
    let status = dispatch(id, action, length);
    let frame = FRAME.replace(outer)?;
    (status == 1).then_some(frame.menu_reply).flatten()
}

/// A single snapshot, low byte first: mode, flags, raw input with flight in
/// bit 7, stance, then signed air and unsigned frozen ticks (16 bits each).
/// Mode 255 is invalid.
// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_player_state(id: i32) -> i64 {
    std::panic::catch_unwind(|| {
        let state = crate::plugins::live_access()?.players.state(id)?;
        let air = i16::try_from(state.air).ok()?.to_le_bytes();
        let frozen = u16::try_from(state.frozen).ok()?.to_le_bytes();
        Some(i64::from_le_bytes([
            state.mode.id(),
            state.flags,
            state.input | (u8::from(state.flying) << 7),
            state.stance,
            air[0],
            air[1],
            frozen[0],
            frozen[1],
        ]))
    })
    .ok()
    .flatten()
    .unwrap_or(-1)
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_command_read(offset: i32) -> i64 {
    FRAME.with_borrow(|frame| {
        let Some(data) = frame.as_ref().and_then(|e| e.input.get(offset as usize..)) else {
            return 0;
        };
        let mut bytes = [0; 8];
        let len = data.len().min(8);
        bytes[..len].copy_from_slice(&data[..len]);
        i64::from_be_bytes(bytes)
    })
}

/// A zero length terminates the current line. Bound per-line, cumulative
/// and record counts independently, including the zero-length case.
// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_command_write(word: i64, length: i32) -> i32 {
    ffi(|| {
        FRAME.with_borrow_mut(|frame| {
            let frame = frame.as_mut()?;
            let count = usize::try_from(length).ok()?;
            if let Some(reply) = &mut frame.menu_reply {
                if !(1..=8).contains(&count)
                    || reply.len() + count > crate::api_bridge::menus::LIMIT
                {
                    return None;
                }
                reply.extend_from_slice(&word.to_be_bytes()[..count]);
                return Some(0);
            }
            // Only a final packed growth decision can exceed a message line.
            let size = frame.partial.len() + count;
            if count > 8
                || (size > 8192
                    && (size > frame.packed_limit
                        || !frame
                            .partial
                            .starts_with(crate::live::growth::PACKED.as_bytes())))
                || frame.output.last().is_some_and(|line| line.len() > 8192)
                || frame.bytes + count > 65536
                || frame.output.len() >= 1000
            {
                return None;
            }
            if count == 0 {
                let line = String::from_utf8(std::mem::take(&mut frame.partial)).ok()?;
                frame.output.push(line);
            } else {
                frame
                    .partial
                    .extend_from_slice(&word.to_be_bytes()[..count]);
                frame.bytes += count;
            }
            Some(0)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wave_two_events_dispatch_exact_bytes_and_honor_cancel() {
        use rustolia::level::BuiltinDimension::{End, Nether, Overworld};
        use rustolia::play::{
            ChunkLifecycleEvent, ContainerAction, ContainerEvent, PlayerChunkEvent,
        };
        use rustolia::region::ChunkPos;

        thread_local! {
            static CALLS: RefCell<Vec<(i32, i32, Vec<u8>)>> = const { RefCell::new(Vec::new()) };
        }

        extern "C" fn dispatch(id: i32, action: i32, length: i32) -> i32 {
            let mut bytes = Vec::new();
            for offset in (0..length).step_by(8) {
                let word = rustolia_command_read(offset).to_be_bytes();
                bytes.extend_from_slice(&word[..(length - offset).min(8) as usize]);
            }
            CALLS.with_borrow_mut(|calls| calls.push((id, action, bytes)));
            if action == 255 && id == 42 {
                let _ = rustolia_command_write(i64::from_be_bytes(*b"cancel\0\0"), 6);
                let _ = rustolia_command_write(0, 0);
            }
            1
        }

        let chunk = ChunkPos::new(-2, 0x10203);
        chunk_lifecycle(
            dispatch,
            ChunkLifecycleEvent {
                world: Nether,
                chunk,
                loaded: true,
                flag: true,
            },
        );
        chunk_lifecycle(
            dispatch,
            ChunkLifecycleEvent {
                world: End,
                chunk,
                loaded: false,
                flag: false,
            },
        );
        world_save(dispatch, Overworld);
        for loaded in [true, false] {
            player_chunk(
                dispatch,
                PlayerChunkEvent {
                    player: 42,
                    world: End,
                    chunk,
                    loaded,
                },
            );
        }
        let event = ContainerEvent {
            action: ContainerAction::Open,
            player: Some(42),
            world: Nether,
            pos: [-2, 64, 0x10203],
            aux1: 5,
            aux2: -1,
            metadata: "Café",
        };
        assert!(!container(dispatch, event));
        assert!(container(
            dispatch,
            ContainerEvent {
                action: ContainerAction::Brew,
                player: None,
                ..event
            }
        ));
        let mut open = vec![
            0, 1, 255, 255, 255, 254, 0, 0, 0, 64, 0, 1, 2, 3, 0, 0, 0, 5, 255, 255, 255, 255,
        ];
        open.extend_from_slice("Café".as_bytes());
        let mut brew = open.clone();
        brew[0] = 15;
        assert_eq!(
            CALLS.take(),
            [
                (-1, 253, vec![0, 1, 255, 255, 255, 254, 0, 1, 2, 3, 1]),
                (-1, 253, vec![1, 2, 255, 255, 255, 254, 0, 1, 2, 3, 0]),
                (-1, 253, vec![3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
                (42, 254, vec![0, 2, 255, 255, 255, 254, 0, 1, 2, 3]),
                (42, 254, vec![1, 2, 255, 255, 255, 254, 0, 1, 2, 3]),
                (42, 255, open),
                (-1, 255, brew),
            ]
        );
    }

    #[test]
    fn bed_failure_overlay_requires_one_complete_component() {
        assert_eq!(
            bed_overlay("overlay 08000472657374"),
            Some(rustolia::nbt::Tag::String("rest".into()))
        );
        for value in [
            "overlay 0",
            "overlay gg",
            "overlay 0101",
            "overlay 08000000",
        ] {
            assert_eq!(bed_overlay(value), None);
        }
    }

    #[test]
    fn chat_requires_complete_recipient_pairs_and_success() {
        extern "C" fn dispatch(id: i32, action: i32, _: i32) -> i32 {
            if action != 4 {
                return 0;
            }
            for line in ["12", "hi 🌱", "2", "second"].into_iter().take(id as usize) {
                let mut packet = [0_u8; 8];
                packet[..line.len()].copy_from_slice(line.as_bytes());
                if rustolia_command_write(i64::from_be_bytes(packet), line.len() as i32) != 0
                    || rustolia_command_write(0, 0) != 0
                {
                    return -1;
                }
            }
            i32::from(id < 5)
        }
        let chat = chat_provider(dispatch);
        assert_eq!(
            chat(4, "input"),
            vec![(12, "hi 🌱".into()), (2, "second".into())]
        );
        for id in [0, 1, 3, 5] {
            assert!(chat(id, "input").is_empty());
        }
    }

    #[test]
    fn scoped_command_bytes_are_bounded_and_lossless() {
        extern "C" fn dispatch(_: i32, action: i32, length: i32) -> i32 {
            if action != 2 {
                return 0;
            }
            for offset in (0..length).step_by(8) {
                if rustolia_command_write(rustolia_command_read(offset), (length - offset).min(8))
                    != 0
                {
                    return -1;
                }
            }
            if rustolia_command_write(0, 0) != 0 || rustolia_command_write(0, 9) == 0 {
                return -1;
            }
            1
        }
        let text = "garden 🪴 café".to_owned();
        let invoke = provider(dispatch);
        assert_eq!(
            invoke(1, PluginCommand::Execute(text.clone())),
            Some(vec![text])
        );
        assert_eq!(invoke(1, PluginCommand::Help), None);
        assert_eq!(rustolia_command_write(0, 0), -1);
        assert_eq!(rustolia_command_read(0), 0);
    }
}
