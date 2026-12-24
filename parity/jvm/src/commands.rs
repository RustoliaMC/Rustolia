//! Requests scoped to a command on the invoking player's region worker or
//! an asynchronous chat event on the sender's connection worker.
//! Pack text and optional item stacks in big-endian words. No borrowed
//! pointers cross the JVM ABI.

use crate::live::event_mask;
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
    chat_output: bool,
    command_output: bool,
    packed_limit: usize,
    block_list_limit: usize,
    explosion_reply_limit: usize,
    menu_reply_limit: usize,
    menu_reply: Option<Vec<u8>>,
    binary_limit: usize,
}

thread_local! {
    static FRAME: RefCell<Option<Exchange>> = const { RefCell::new(None) };
    // An outbound Bukkit dispatch can be nested inside any inbound exchange.
    static NATIVE_COMMAND: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

const COMMAND_BYTES: usize =
    3 * rustolia::protocol_game::ServerboundCommandSuggestionPacket::COMMAND_LIMIT + 1;

const COMMAND_TREE_ACTION: i32 = 273;
pub(super) const CRITERION_REVOKE_SUBTYPE: u8 = 11;

pub(super) fn provider(dispatch: Dispatch) -> PluginCommands {
    Arc::new(move |id, action| {
        let (kind, input) = match action {
            PluginCommand::Roots => (0, String::new()),
            PluginCommand::Tree { packet, response } => {
                let tree = binary_exchange(dispatch, id, COMMAND_TREE_ACTION, packet.to_vec())?;
                if tree.is_empty() {
                    return None;
                }
                response.set(tree).ok()?;
                return Some(Vec::new());
            }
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
            ConfigureEvent::Async(world) => (265, vec![5, crate::live::dimensions::code(world)]),
            ConfigureEvent::Close => (238, Vec::new()),
        };
        exchange_bytes(dispatch, id, action, data)
            .is_some_and(|mut reply| reply.pop().as_deref() == Some("allow"))
    })
}

pub(super) fn initial_spawn(dispatch: Dispatch) -> rustolia::play::InitialSpawnEvents {
    use rustolia::{level::BuiltinDimension, play::PlayerLocation};
    Arc::new(move |id, dimension, location, first_join| {
        let mut data = vec![3, crate::live::dimensions::code(dimension)];
        for coordinate in location.pos {
            data.extend(coordinate.to_be_bytes());
        }
        for angle in location.rotation {
            data.extend(angle.to_be_bytes());
        }
        data.push(u8::from(first_join));
        let reply = exchange_bytes(dispatch, id, 265, data)?.pop()?;
        let mut words = reply.split_ascii_whitespace();
        let dimension = match words.next()? {
            "to" => dimension,
            "world" => match words.next()? {
                "0" => BuiltinDimension::Overworld,
                "1" => BuiltinDimension::Nether,
                "2" => BuiltinDimension::End,
                _ => return None,
            },
            _ => return None,
        };
        let pos = [words.next()?.parse().ok()?, words.next()?.parse().ok()?, words.next()?.parse().ok()?];
        let rotation = [words.next()?.parse().ok()?, words.next()?.parse().ok()?];
        words.next().is_none().then_some((dimension, PlayerLocation { pos, rotation }))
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
                    Some((source, alive, dimension)),
                );
            }
            PlayerControl::PostRespawn {
                spawn,
                source,
                alive,
                dimension,
            } => {
                return movement::send(dispatch, id, 30, [spawn], Some((source, alive, dimension)));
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
            | PlayerControl::ReadyArrow { .. }
            | PlayerControl::LoadCrossbow { .. }
            | PlayerControl::Bow { .. }
            | PlayerControl::TridentLaunch { .. }
            | PlayerControl::RightClickAir { .. }
            | PlayerControl::EditBook { .. }
            | PlayerControl::StopUsingItem { .. }
            | PlayerControl::Resurrect { .. }
            | PlayerControl::Riptide { .. }
            | PlayerControl::Spectate { .. }
            | PlayerControl::SpinAttack { .. }
            | PlayerControl::SmashAttack { .. }
            | PlayerControl::ArrowCount { .. }
            | PlayerControl::ArrowCombust(_)
            | PlayerControl::FireballCombust(_)
            | PlayerControl::FireAspectCombust { .. }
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
            | PlayerControl::Land { .. }
            | PlayerControl::Exhaust { .. }
            | PlayerControl::Consume { .. }) => return life::send(dispatch, id, event),
            event @ PlayerControl::InventoryClick { .. } => {
                let Some(live) = crate::plugins::live_access() else {
                    return ControlReply::default();
                };
                return native_click(dispatch, id, event, |payload, stack| {
                    rustolia::menu::write_stack(payload, &live.registry, stack)
                });
            }
            // Routed by the gameplay bridge after native controls have run.
            PlayerControl::Food { .. }
            | PlayerControl::InventoryOpen { .. }
            | PlayerControl::InventoryClose { .. }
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
                return movement::player_move(dispatch, id, [from, to]);
            }
            PlayerControl::CorrectionTeleport { from, to } => {
                return movement::correction(dispatch, id, [from, to]);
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
                    GameModeCause::HardcoreDeath => "HARDCORE_DEATH",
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

fn native_click(
    dispatch: Dispatch,
    id: i32,
    event: PlayerControl,
    write_stack: impl Fn(&mut Vec<u8>, Option<&rustolia::player_data::Item>) -> std::io::Result<()>,
) -> ControlReply {
    let PlayerControl::InventoryClick {
        id: window,
        slot,
        button,
        mode,
        clicked,
        cursor,
    } = event
    else {
        return ControlReply::default();
    };
    // The connection validates the slot against its current menu. Java
    // checks the window again before resolving the Bukkit inventory view.
    if mode == 5 {
        return ControlReply::default();
    }
    let mut payload = window.to_be_bytes().to_vec();
    payload.extend(slot.to_be_bytes());
    payload.extend([button, mode]);
    let allowed = write_stack(&mut payload, clicked.as_ref()).is_ok()
        && write_stack(&mut payload, cursor.as_ref()).is_ok()
        && menu_exchange(dispatch, id, 3005, payload).as_deref() == Some(&[1]);
    ControlReply {
        cancelled: !allowed,
        ..Default::default()
    }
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
    decode_hex_bounded(encoded, 4090)
}

pub(crate) fn decode_hex_bounded(encoded: &str, limit: usize) -> Option<Vec<u8>> {
    let (pairs, rest) = encoded.as_bytes().as_chunks::<2>();
    if !rest.is_empty() || pairs.len() > limit {
        return None;
    }
    pairs
        .iter()
        .map(|&[hi, lo]| Some(((hi as char).to_digit(16)? * 16 + (lo as char).to_digit(16)?) as u8))
        .collect()
}

fn bed_overlay(line: &str) -> Option<rustolia::nbt::Tag> {
    component(&decode_hex(line.strip_prefix("overlay ")?)?)
}

fn component(bytes: &[u8]) -> Option<rustolia::nbt::Tag> {
    use rustolia::nbt::{Tag, read_network};
    match read_network(bytes, Default::default()).ok()? {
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
            if let Some(item) = live.item_change(main)? {
                hands.main = item;
            }
            if let Some(item) = live.item_change(off)? {
                hands.off = item;
            }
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
    // The legacy statistics provider is installed before Bridge::attach.
    // Its ownership checks still run, but never deliver a second Java event.
    if kind == 144 && gameplay::dispatching_statistic() {
        return Some(vec!["allow".into()]);
    }
    let limit = match kind {
        2 | 5 => COMMAND_BYTES,
        27 => 8192,
        16
        | 23..=24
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
        | 193..=195
        | 197..=199
        | 202
        | 205..=207
        | 224..=226
        | 234..=238
        | 229..=230
        | 209..=212
        | 12 | 19
        | 218..=221
        | 223
        | 227
        | 255
        | 258..=265
        | 270..=272
        | 277
        | 280 => 256 * 1024, // Whole inventories, including component-bearing stacks.
        204 | 231 => crate::live::explosion::MAX_ENTITY_INPUT,
        34 => crate::live::growth::MAX_INPUT,
        78 => crate::live::portal_creation::MAX_INPUT,
        84 => crate::live::explosion::MAX_INPUT,
        87 => crate::live::explosion::MAX_INPUT + 30,
        99 => crate::live::explosion::MAX_INPUT + 64, // Full dragon snapshot + bounded cells.
        121 => crate::live::explosion::MAX_INPUT + 66, // Creeper, radius, decay and bounded cells.
        156 => 89 + 6 * 257,
        65 => 9 + 195 + 6 * 257, // Source, proposal and up to 256 suspended/visible layers.
        18 | 25 | 26 | 36 | 44 | 45 | 61 | 158 => 8192,
        _ => 1024,
    };
    // A plugin can revoke an advancement from another synchronous event.
    // Preserve the outer exchange while it receives the criterion veto.
    let can_nest = matches!(kind, 137 | 253) || (kind == 265 && input.first() == Some(&CRITERION_REVOKE_SUBTYPE));
    if (!can_nest && FRAME.with_borrow(Option::is_some)) || input.len() > limit {
        return None;
    }
    let length = input.len() as i32;
    let outer = FRAME.replace(Some(Exchange {
        chat_output: kind == 4,
        command_output: kind == 5,
        packed_limit: if kind == 34 {
            crate::live::growth::packed_limit(input.len())
        } else {
            0
        },
        block_list_limit: crate::live::growth::BLOCK_LIST.len()
            + crate::live::growth::BLOCK_ENTRY
                * match kind {
                    34 => crate::live::growth::MAX_CHANGES,
                    78 => crate::live::portal_creation::MAX_BLOCKS,
                    _ => 0,
                },
        menu_reply_limit: if matches!(kind, 12 | 19 | 39 | 139 | 212) {
            4 * crate::api_bridge::menus::LIMIT + 32 // Two hex-encoded stacks and decision tokens.
        } else if matches!(kind, 23 | 93 | 150 | 154 | 187) {
            2 * 256 * 1024 + 64
        } else if kind == 280 {
            2 * 256 * 1024
        } else if kind == 265 && input.first() == Some(&6) {
            256 * 1024
        } else {
            0
        },
        explosion_reply_limit: if matches!(kind, 84 | 87 | 99 | 121 | 204 | 231) && id == -1 {
            crate::live::explosion::reply_limit(input.len())
        } else {
            0
        },
        input,
        ..Default::default()
    }));
    let status = rustolia::scheduler::profiler::measure_jvm_bridge(|| dispatch(id, kind, length));
    let reply = FRAME.replace(outer)?;
    (status == 1 && reply.partial.is_empty()).then_some(reply.output)
}

// LiveHost.extraEvent reads an unsigned subtype and dimension, then BE fields.
// A missing exchange (including a nested command) leaves the proposal intact.
pub(super) mod gameplay {
    use super::{Dispatch, exchange_bytes};
    use crate::live::event_mask::{self, *};
    use rustolia::level::BuiltinDimension;
    use rustolia::play::{
        AbsorbedBlocks, BlockDamageEvent, BlockFromToEvent, BlockLevelChange, EntityNotice,
        GameplayActor, ItemLifecycle, KnockbackCause, KnockbackEvent, PlayerAction, PlayerNotice,
        ReloadCause, RemovalCause,
    };

    fn payload(sub: u8, world: BuiltinDimension) -> Vec<u8> {
        vec![sub, crate::live::dimensions::code(world)]
    }

    fn ints(data: &mut Vec<u8>, fields: impl IntoIterator<Item = i32>) {
        for value in fields {
            data.extend(value.to_be_bytes());
        }
    }

    fn reply(dispatch: Dispatch, id: i32, action: i32, data: Vec<u8>) -> Option<String> {
        let mut lines = exchange_bytes(dispatch, id, action, data).unwrap_or_default();
        let decision = lines.pop().unwrap_or_default();
        if id > 0
            && !lines.is_empty()
            && let Some(live) = crate::plugins::live_access()
        {
            live.players.plugin_messages(id, lines);
        }
        (decision != "cancel").then_some(decision)
    }

    fn scalar<T: std::str::FromStr>(line: &str, prefix: &str, proposed: T) -> Option<T> {
        match line.strip_prefix(prefix) {
            Some(value) => value.parse().ok(),
            None => Some(proposed),
        }
    }

    fn location(data: &mut Vec<u8>, loc: rustolia::play::PlayerLocation) {
        for coord in loc.pos {
            data.extend(coord.to_be_bytes());
        }
        for angle in loc.rotation {
            data.extend(angle.to_be_bytes());
        }
    }

    // The original meal exchange includes the optional stack, which is
    // absent from 258. Dispatch exactly once and preserve Bukkit getItem().
    pub(crate) fn meal(
        dispatch: Dispatch,
        player: GameplayActor,
        level: i32,
        item: &rustolia::player_data::Item,
    ) -> Option<i32> {
        if !event_mask::enabled(BIT_FOOD_CHANGE) {
            return Some(level);
        }
        let result = super::life::send(
            dispatch,
            player.id,
            super::PlayerControl::Food {
                level,
                item: Some(item.clone()),
            },
        );
        if !result.messages.is_empty()
            && let Some(live) = crate::plugins::live_access()
        {
            live.players.plugin_messages(player.id, result.messages);
        }
        if result.cancelled {
            return None;
        }
        Some(match result.life {
            Some(rustolia::play::LifeChange::Food(value)) => value,
            _ => level,
        })
    }

    pub(crate) fn food_level_change(
        dispatch: Dispatch,
        player: GameplayActor,
        level: i32,
    ) -> Option<i32> {
        if !event_mask::enabled(BIT_FOOD_CHANGE) {
            return Some(level);
        }
        let mut data = payload(0, player.world);
        ints(&mut data, [level]);
        scalar(&reply(dispatch, player.id, 258, data)?, "food ", level)
    }

    pub(crate) fn block_from_to(dispatch: Dispatch, event: BlockFromToEvent) -> bool {
        if !event_mask::enabled(BIT_BLOCK_FROM_TO) {
            return true;
        }
        let mut data = payload(0, event.world);
        ints(&mut data, event.from);
        ints(&mut data, event.to);
        reply(dispatch, -1, 259, data).is_some()
    }

    fn block_level(dispatch: Dispatch, sub: u8, event: BlockLevelChange) -> Option<u32> {
        let mut data = payload(sub, event.world);
        ints(&mut data, event.pos);
        data.extend(event.state.to_be_bytes());
        scalar(&reply(dispatch, -1, 259, data)?, "state ", event.state)
    }

    pub(crate) fn fluid_level_change(dispatch: Dispatch, event: BlockLevelChange) -> Option<u32> {
        if !event_mask::enabled(BIT_FLUID_LEVEL) {
            return Some(event.state);
        }
        block_level(dispatch, 1, event)
    }
    pub(crate) fn moisture_change(dispatch: Dispatch, event: BlockLevelChange) -> Option<u32> {
        if !event_mask::enabled(BIT_MOISTURE) {
            return Some(event.state);
        }
        block_level(dispatch, 2, event)
    }

    pub(crate) fn sponge_absorb(
        dispatch: Dispatch,
        world: BuiltinDimension,
        pos: [i32; 3],
        blocks: AbsorbedBlocks,
    ) -> Option<AbsorbedBlocks> {
        let mut data = payload(3, world);
        ints(&mut data, pos);
        for &(target, state) in &blocks {
            ints(&mut data, target);
            data.extend(state.to_be_bytes());
        }
        let line = reply(dispatch, -1, 259, data)?;
        let mut words = line.split_ascii_whitespace();
        if words.next() != Some("blocks") {
            return Some(blocks);
        }
        let mut edited = Vec::new();
        while let Some(x) = words.next() {
            let pos = [
                x.parse().ok()?,
                words.next()?.parse().ok()?,
                words.next()?.parse().ok()?,
            ];
            edited.push((pos, words.next()?.parse().ok()?));
        }
        Some(edited)
    }

    pub(crate) fn block_damage(dispatch: Dispatch, event: BlockDamageEvent) -> Option<bool> {
        let mut data = payload(0, event.player.world);
        ints(&mut data, event.pos);
        data.extend([event.face, u8::from(event.instant)]);
        scalar(
            &reply(dispatch, event.player.id, 260, data)?,
            "instant ",
            event.instant,
        )
    }

    pub(crate) fn block_damage_abort(dispatch: Dispatch, player: GameplayActor, pos: [i32; 3]) {
        let mut data = payload(1, player.world);
        ints(&mut data, pos);
        reply(dispatch, player.id, 260, data);
    }

    pub(crate) fn item_lifecycle(
        dispatch: Dispatch,
        item: GameplayActor,
        event: ItemLifecycle,
    ) -> bool {
        let bit = match event {
            ItemLifecycle::Spawn => BIT_ITEM_SPAWN,
            ItemLifecycle::Despawn => BIT_ITEM_DESPAWN,
            ItemLifecycle::Merge { .. } => BIT_ITEM_MERGE,
        };
        if !event_mask::enabled(bit) {
            return true;
        }
        let data = match event {
            ItemLifecycle::Spawn => payload(0, item.world),
            ItemLifecycle::Despawn => payload(1, item.world),
            ItemLifecycle::Merge { target } => {
                let mut data = payload(2, item.world);
                ints(&mut data, [target]);
                data
            }
        };
        reply(dispatch, item.id, 261, data).is_some()
    }

    pub(super) fn sulfur_swallow_payload(
        mut data: Vec<u8>,
        registry: &rustolia::registry::RegistrySnapshot,
        old: Option<&rustolia::player_data::Item>,
        held: &rustolia::player_data::Item,
    ) -> std::io::Result<Vec<u8>> {
        let mut old_bytes = Vec::new();
        rustolia::menu::write_stack(&mut old_bytes, registry, old)?;
        ints(&mut data, [old_bytes.len() as i32]);
        data.extend(old_bytes);
        rustolia::menu::write_stack(&mut data, registry, Some(held))?;
        Ok(data)
    }

    pub(crate) fn player_action(
        dispatch: Dispatch,
        player: GameplayActor,
        event: PlayerAction,
    ) -> bool {
        if match event {
            PlayerAction::InteractEntity { .. } | PlayerAction::InteractAtEntity { .. } => false,
            PlayerAction::ArmSwing { .. } => !event_mask::enabled(BIT_PLAYER_SWING),
            PlayerAction::Jump { .. } => !event_mask::enabled(BIT_PLAYER_JUMP),
        } {
            return true;
        }
        let mut data = payload(0, player.world);
        match event {
            PlayerAction::InteractEntity { target, offhand } => {
                ints(&mut data, [target]);
                data.push(offhand.into());
                if let Some((old, held)) =
                    rustolia::play::WorldAccess::sulfur_swallow_items(player, target)
                {
                    let Some(live) = crate::plugins::live_access() else {
                        return false;
                    };
                    let Ok(payload) =
                        sulfur_swallow_payload(data, &live.registry, old.as_ref(), &held)
                    else {
                        return false;
                    };
                    data = payload;
                }
            }
            PlayerAction::InteractAtEntity {
                target,
                offhand,
                hit,
            } => {
                data[0] = 10;
                // Wide action 257 header: unused block position, target, hand.
                ints(&mut data, [0, 0, 0, target, i32::from(offhand)]);
                for coordinate in hit {
                    data.extend(coordinate.to_be_bytes());
                }
                return reply(dispatch, player.id, 257, data).is_some();
            }
            PlayerAction::ArmSwing { offhand } => {
                data[0] = 1;
                data.push(offhand.into());
            }
            PlayerAction::Jump { from, to } => {
                data[0] = 2;
                location(&mut data, from);
                location(&mut data, to);
            }
        }
        reply(dispatch, player.id, 262, data).is_some()
    }

    pub(crate) fn player_notice(dispatch: Dispatch, player: GameplayActor, event: &PlayerNotice) {
        if match event {
            PlayerNotice::ClientTickEnd => !event_mask::enabled(BIT_PLAYER_CLIENT_TICK_END),
            PlayerNotice::Track { .. } => !event_mask::enabled(BIT_PLAYER_TRACK_ENTITY),
            PlayerNotice::Untrack { .. } => !event_mask::enabled(BIT_PLAYER_UNTRACK_ENTITY),
            PlayerNotice::Locale(_) | PlayerNotice::MainHand(_) => false,
        } {
            return;
        }
        let mut data = payload(3, player.world);
        match event {
            PlayerNotice::Locale(locale) => data.extend(locale.as_bytes()),
            PlayerNotice::MainHand(hand) => {
                data[0] = 4;
                data.push(*hand);
            }
            PlayerNotice::Track { target, .. } | PlayerNotice::Untrack { target } => {
                data[0] = if matches!(event, PlayerNotice::Track { .. }) {
                    5
                } else {
                    6
                };
                ints(&mut data, [*target]);
            }
            PlayerNotice::ClientTickEnd => data[0] = 7,
        }
        if reply(dispatch, player.id, 262, data).is_none() {
            event.cancel_tracking();
        }
    }

    thread_local! {
        static STATISTIC: std::cell::Cell<bool> = const {std::cell::Cell::new(false)};
    }

    pub(crate) fn dispatching_statistic() -> bool {
        STATISTIC.get()
    }

    pub(crate) fn previous_statistic(run: impl FnOnce() -> bool) -> bool {
        struct Restore(bool);
        impl Drop for Restore {
            fn drop(&mut self) {
                STATISTIC.set(self.0);
            }
        }
        let _restore = Restore(STATISTIC.replace(true));
        run()
    }

    pub(crate) fn statistic(
        dispatch: Dispatch,
        player: GameplayActor,
        kind: &str,
        key: &str,
        old: i32,
        updated: i32,
    ) -> bool {
        // Bukkit Statistic.values() order, using CraftStatistic's registry names.
        const CUSTOM: &[&str] = &[
            "animals_bred",
            "aviate_one_cm",
            "bell_ring",
            "boat_one_cm",
            "clean_armor",
            "clean_banner",
            "clean_shulker_box",
            "climb_one_cm",
            "crouch_one_cm",
            "damage_absorbed",
            "damage_blocked_by_shield",
            "damage_dealt",
            "damage_dealt_absorbed",
            "damage_dealt_resisted",
            "damage_resisted",
            "damage_taken",
            "deaths",
            "drop",
            "eat_cake_slice",
            "enchant_item",
            "fall_one_cm",
            "fill_cauldron",
            "fish_caught",
            "fly_one_cm",
            "happy_ghast_one_cm",
            "horse_one_cm",
            "inspect_dispenser",
            "inspect_dropper",
            "inspect_hopper",
            "interact_with_anvil",
            "interact_with_beacon",
            "interact_with_blast_furnace",
            "interact_with_brewingstand",
            "interact_with_campfire",
            "interact_with_cartography_table",
            "interact_with_crafting_table",
            "interact_with_furnace",
            "interact_with_grindstone",
            "interact_with_lectern",
            "interact_with_loom",
            "interact_with_smithing_table",
            "interact_with_smoker",
            "interact_with_stonecutter",
            "jump",
            "leave_game",
            "minecart_one_cm",
            "mob_kills",
            "nautilus_one_cm",
            "open_barrel",
            "open_chest",
            "open_enderchest",
            "open_shulker_box",
            "pig_one_cm",
            "play_noteblock",
            "play_record",
            "play_time",
            "player_kills",
            "pot_flower",
            "raid_trigger",
            "raid_win",
            "sleep_in_bed",
            "sleep_in_straw_bed",
            "crouch_time",
            "sprint_one_cm",
            "strider_one_cm",
            "swim_one_cm",
            "talked_to_villager",
            "target_hit",
            "time_since_death",
            "time_since_rest",
            "total_world_time",
            "traded_with_villager",
            "trigger_trapped_chest",
            "tune_noteblock",
            "use_cauldron",
            "walk_on_water_one_cm",
            "walk_one_cm",
            "walk_under_water_one_cm",
        ];
        const TYPED: &[&str] = &[
            "broken",
            "crafted",
            "dropped",
            "killed",
            "killed_by",
            "mined",
            "picked_up",
            "used",
        ];
        let kind = kind.strip_prefix("minecraft:").unwrap_or(kind);
        let custom = kind == "custom";
        let ordinal = if custom {
            CUSTOM
                .iter()
                .position(|&value| Some(value) == key.strip_prefix("minecraft:"))
        } else {
            TYPED
                .iter()
                .position(|&value| value == kind)
                .map(|n| n + CUSTOM.len())
        };
        let Some(ordinal) = ordinal else {
            return true;
        };
        let mut data = payload(8, player.world);
        ints(&mut data, [ordinal as i32, old, updated]);
        if !custom {
            data.extend(key.as_bytes());
        }
        reply(dispatch, player.id, 262, data).is_some()
    }

    pub(crate) fn entity_notice(dispatch: Dispatch, entity: GameplayActor, event: EntityNotice) {
        let bit = match event {
            EntityNotice::Pose(_) => BIT_ENTITY_POSE,
            EntityNotice::Remove(_) => BIT_ENTITY_REMOVE,
            EntityNotice::VehicleBlockCollision(_) => BIT_VEHICLE_COLLISION,
        };
        if !event_mask::enabled(bit) {
            return;
        }
        let mut data = payload(0, entity.world);
        match event {
            EntityNotice::Pose(pose) => data.push(pose),
            EntityNotice::Remove(cause) => {
                data[0] = 2;
                data.push(match cause {
                    RemovalCause::Despawn => 1,
                    RemovalCause::Merge => 6,
                    RemovalCause::Plugin => 10,
                    RemovalCause::Discard => 13,
                });
            }
            EntityNotice::VehicleBlockCollision(pos) => {
                data[0] = 7;
                ints(&mut data, pos);
            }
        }
        reply(dispatch, entity.id, 263, data);
    }

    pub(crate) fn air_change(
        dispatch: Dispatch,
        entity: GameplayActor,
        amount: i32,
    ) -> Option<i32> {
        if !event_mask::enabled(BIT_ENTITY_AIR) {
            return Some(amount);
        }
        let mut data = payload(1, entity.world);
        ints(&mut data, [amount]);
        scalar(&reply(dispatch, entity.id, 263, data)?, "amount ", amount)
    }

    pub(crate) fn toggle_swim(dispatch: Dispatch, entity: GameplayActor, swimming: bool) -> bool {
        if !event_mask::enabled(BIT_ENTITY_SWIM) {
            return true;
        }
        let mut data = payload(3, entity.world);
        data.push(swimming.into());
        reply(dispatch, entity.id, 263, data).is_some()
    }

    pub(crate) fn entity_jump(dispatch: Dispatch, entity: GameplayActor) -> bool {
        !event_mask::enabled(BIT_ENTITY_JUMP)
            || reply(dispatch, entity.id, 263, payload(4, entity.world)).is_some()
    }

    pub(crate) fn entity_damage_item(
        dispatch: Dispatch,
        entity: GameplayActor,
        item: &rustolia::player_data::Item,
        damage: i32,
    ) -> Option<i32> {
        if !event_mask::enabled(BIT_ENTITY_DAMAGE_ITEM) {
            return Some(damage);
        }
        let Some(live) = crate::plugins::live_access() else {
            return Some(damage);
        };
        entity_damage_item_exchange(dispatch, entity, item, damage, &live.registry)
    }

    pub(super) fn entity_damage_item_exchange(
        dispatch: Dispatch,
        entity: GameplayActor,
        item: &rustolia::player_data::Item,
        damage: i32,
        registry: &rustolia::registry::RegistrySnapshot,
    ) -> Option<i32> {
        let mut data = payload(11, entity.world);
        ints(&mut data, [damage]);
        if rustolia::menu::write_stack(&mut data, registry, Some(item)).is_err() {
            return Some(damage);
        }
        let line = reply(dispatch, entity.id, 263, data)?;
        Some(scalar(&line, "damage ", damage).unwrap_or(damage))
    }

    pub(crate) fn mob_movement(dispatch: Dispatch) -> rustolia::play::MobMoveEvents {
        std::sync::Arc::new(move |actor, from, to| {
            if !event_mask::enabled(BIT_ENTITY_MOVE) {
                return Some(to);
            }
            entity_move(dispatch, actor, from, to)
        })
    }

    pub(super) fn entity_move(
        dispatch: Dispatch,
        actor: GameplayActor,
        from: rustolia::play::PlayerLocation,
        to: rustolia::play::PlayerLocation,
    ) -> Option<rustolia::play::PlayerLocation> {
        let mut data = payload(5, actor.world);
        location(&mut data, from);
        location(&mut data, to);
        let line = reply(dispatch, actor.id, 263, data)?;
        if matches!(line.as_str(), "" | "allow") {
            return Some(to);
        }
        let mut values = line.strip_prefix("to ")?.split_ascii_whitespace();
        let pos = [
            values.next()?.parse().ok()?,
            values.next()?.parse().ok()?,
            values.next()?.parse().ok()?,
        ];
        let rotation = [values.next()?.parse().ok()?, values.next()?.parse().ok()?];
        (values.next().is_none()
            && pos.into_iter().all(f64::is_finite)
            && rotation.into_iter().all(f32::is_finite))
        .then_some(rustolia::play::PlayerLocation { pos, rotation })
    }

    pub(crate) fn knockback(dispatch: Dispatch, event: KnockbackEvent) -> Option<[f64; 3]> {
        if !event_mask::enabled(BIT_ENTITY_KNOCKBACK) {
            return Some(event.result);
        }
        let by_entity = u8::from(event.attacker.is_some());
        let cause = match event.cause {
            KnockbackCause::Damage => 0,
            KnockbackCause::Attack => 1,
            KnockbackCause::Explosion => 2,
            KnockbackCause::ShieldBlock => 3,
            KnockbackCause::Sweep => 4,
        };
        let mut data = payload(12 + by_entity, event.entity.world);
        data.push(cause);
        let final_velocity: [f64; 3] = std::array::from_fn(|i| event.velocity[i] + event.result[i]);
        for value in std::iter::once(event.force)
            .chain(event.result)
            .chain(final_velocity)
        {
            data.extend(value.to_be_bytes());
        }
        ints(&mut data, event.attacker);
        let legacy = reply(dispatch, event.entity.id, 263, data);
        let mut cancelled = legacy.is_none();
        let mut result = event.result;
        if let Some(line) = legacy.as_deref() {
            let response = line.strip_prefix("cancelled-");
            cancelled = response.is_some();
            if let Some(vector) = response.unwrap_or(line).strip_prefix("vector ") {
                let edited = knockback_vector(vector)?;
                result = std::array::from_fn(|i| edited[i] - event.velocity[i]);
            }
        }

        let mut data = payload(14 + by_entity, event.entity.world);
        data.push(cause);
        data.push(cancelled.into());
        for value in result {
            data.extend(value.to_be_bytes());
        }
        if let Some(attacker) = event.attacker {
            ints(&mut data, [attacker]);
            data.extend((event.force as f32).to_be_bytes());
        }
        let line = reply(dispatch, event.entity.id, 263, data)?;
        match line.strip_prefix("vector ") {
            Some(vector) => knockback_vector(vector),
            None => (!cancelled).then_some(result),
        }
    }

    fn knockback_vector(vector: &str) -> Option<[f64; 3]> {
        let mut words = vector.split_ascii_whitespace();
        let result: [f64; 3] = [
            words.next()?.parse().ok()?,
            words.next()?.parse().ok()?,
            words.next()?.parse().ok()?,
        ];
        (words.next().is_none() && result.into_iter().all(f64::is_finite)).then_some(result)
    }

    pub(crate) fn resources_reloaded(dispatch: Dispatch, cause: ReloadCause) {
        let cause = match cause {
            ReloadCause::Command => 0,
            ReloadCause::Plugin => 1,
        };
        reply(dispatch, -1, 265, vec![4, 0, cause]);
    }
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
    chunk_lifecycle_with_listeners(dispatch, event, event_mask::enabled);
}

fn chunk_lifecycle_with_listeners(
    dispatch: Dispatch,
    event: rustolia::play::ChunkLifecycleEvent,
    enabled: impl Fn(u64) -> bool,
) {
    let send = |sub| {
        let mut payload = chunk_header(sub, event.world, event.chunk.x, event.chunk.z).to_vec();
        payload.push(u8::from(event.flag));
        exchange_bytes(dispatch, -1, 253, payload)
    };
    if enabled(event_mask::chunk_bit(event.loaded)) {
        let result = send(u8::from(!event.loaded));
        if !event.loaded && result.is_some_and(|lines| lines == ["discard"]) {
            event.suppress_save();
        }
    }
    if event.loaded && event.flag && enabled(event_mask::BIT_CHUNK_POPULATE) {
        send(2);
    }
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
    use rustolia::play::ContainerAction;
    if matches!(
        event.action,
        ContainerAction::Drag | ContainerAction::Creative
    ) {
        return event.edit_inventory(|old, cursor, slots| {
            let live = crate::plugins::live_access()?;
            let registry = &live.registry;
            let mut payload = event.aux1.to_be_bytes().to_vec();
            let drag = event.action == ContainerAction::Drag;
            if drag {
                payload.push(event.aux2 as u8);
            }
            rustolia::menu::write_stack(&mut payload, registry, old).ok()?;
            rustolia::menu::write_stack(&mut payload, registry, cursor).ok()?;
            if drag {
                payload.push(u8::try_from(slots.len()).ok()?);
                for (slot, stack) in slots {
                    payload.push(*slot);
                    rustolia::menu::write_stack(&mut payload, registry, Some(stack)).ok()?;
                }
            }
            let action = if drag { 3006 } else { 3007 };
            let reply = menu_exchange(dispatch, event.player?, action, payload)?;
            let [1, stack @ ..] = reply.as_slice() else {
                return None;
            };
            rustolia::menu::read_plugin_stacks(stack, 1, registry)
                .ok()?
                .pop()
        });
    }
    let mut payload = Vec::with_capacity(22 + event.metadata.len());
    payload.extend([
        event.action as u8,
        crate::live::dimensions::code(event.world),
    ]);
    for field in event.pos.into_iter().chain([event.aux1, event.aux2]) {
        payload.extend(field.to_be_bytes());
    }
    if matches!(event.action, ContainerAction::PrepareEnchant | ContainerAction::Enchant) {
        return event.edit_changes(|change| {
            let (Some(registry), Some(enchant)) = (&change.registry, &mut change.enchant) else {
                return false;
            };
            payload.extend(enchant.seed.to_be_bytes());
            for offer in &enchant.offers {
                payload.extend(offer.cost.to_be_bytes());
                let (id, level) = offer.clue.map_or((-1, -1), |clue| (clue.id as i32, clue.level));
                payload.extend(id.to_be_bytes());
                payload.extend(level.to_be_bytes());
            }
            payload.extend((enchant.enchantments.len() as i32).to_be_bytes());
            for entry in &enchant.enchantments {
                payload.extend(entry.id.to_be_bytes());
                payload.extend(i32::from(entry.level).to_be_bytes());
            }
            for item in [Some(&enchant.item), enchant.lapis.as_ref()] {
                if rustolia::menu::write_stack(&mut payload, registry, item).is_err() {
                    return false;
                }
            }
            let Some(reply) = binary_exchange(dispatch, event.player.unwrap_or(-1), 255, payload) else {
                return false;
            };
            enchant_reply(enchant, event.action, &reply, registry).is_some()
        });
    }
    if event.action == ContainerAction::LockCheck {
        return event.edit_changes(|change| {
            let Some(lock) = change.lock.as_mut() else { return false };
            let Some(message) = &lock.message else { return false };
            payload.extend_from_slice(message);
            let Some(reply) = binary_exchange(dispatch, event.player.unwrap_or(-1), 255, payload)
            else {
                return false;
            };
            match reply.as_slice() {
                [1] => true,
                [2] => {
                    lock.allowed = Some(true);
                    true
                }
                [result @ (3 | 4), data @ ..] => {
                    let Some((message, sound, key)) = lock_reply(data) else { return false };
                    if !key.is_empty() {
                        let Some(registry) = change.registry.as_deref() else { return false };
                        let Ok(mut stacks) = rustolia::menu::read_plugin_stacks(key, 1, registry)
                        else {
                            return false;
                        };
                        lock.key = stacks.pop().flatten();
                    }
                    lock.allowed = (*result == 4).then_some(false);
                    lock.message = message;
                    lock.sound = sound;
                    true
                }
                _ => false,
            }
        });
    }
    if matches!(
        event.action,
        ContainerAction::PrepareCraft
            | ContainerAction::PrepareAnvil
            | ContainerAction::PrepareSmithing
            | ContainerAction::PrepareGrindstone
            | ContainerAction::Smith
            | ContainerAction::PrepareResult
            | ContainerAction::ItemCrafted
            | ContainerAction::FurnaceBurn
            | ContainerAction::FurnaceStart
            | ContainerAction::FurnaceSmelt
            | ContainerAction::FurnaceExtract
            | ContainerAction::Brew
            | ContainerAction::BrewingFuel
            | ContainerAction::BrewingStart
    ) {
        return event.edit_changes(|change| {
            let Some(registry) = change.registry.as_deref() else {
                return false;
            };
            let machine = &mut change.machine;
            payload.extend((event.metadata.len() as u32).to_be_bytes());
            payload.extend(event.metadata.as_bytes());
            payload.extend(machine.value.to_be_bytes());
            payload.extend(machine.total.to_be_bytes());
            payload.push(u8::from(machine.consuming) | (u8::from(machine.burning) << 1));
            for stack in machine.inputs.iter().chain(&machine.results) {
                if rustolia::menu::write_stack(&mut payload, registry, stack.as_ref()).is_err() {
                    return false;
                }
            }
            let Some(reply) = binary_exchange(dispatch, event.player.unwrap_or(-1), 255, payload)
            else {
                return false;
            };
            machine_reply(machine, &reply, registry)
        });
    }
    payload.extend_from_slice(event.metadata.as_bytes());
    if event.action == ContainerAction::Open {
        let Some(reply) = binary_exchange(dispatch, event.player.unwrap_or(-1), 255, payload)
        else {
            return false;
        };
        return match reply.as_slice() {
            [1] => true,
            [1, title @ ..] if component(title).is_some() => event.edit_changes(|change| {
                change.title = Some(title.to_vec());
                true
            }),
            _ => false,
        };
    }
    exchange_bytes(dispatch, event.player.unwrap_or(-1), 255, payload)
        .is_none_or(|lines| !lines.iter().any(|line| line == "cancel"))
}

fn enchant_reply(
    change: &mut rustolia::play::EnchantChange,
    action: rustolia::play::ContainerAction,
    reply: &[u8],
    registry: &rustolia::registry::RegistrySnapshot,
) -> Option<()> {
    use rustolia::enchanting::{Clue, Enchantment};
    let [status, data @ ..] = reply else {
        return None;
    };
    let mut data = data;
    match status {
        1 if data.is_empty() => return Some(()),
        2 => (),
        _ => return None,
    }
    fn field(data: &mut &[u8]) -> Option<i32> {
        let (bytes, tail) = data.split_first_chunk::<4>()?;
        *data = tail;
        Some(i32::from_be_bytes(*bytes))
    }
    let registry_id = |id: i32| {
        let id = u32::try_from(id).ok()?;
        registry.name("minecraft:enchantment", id)?;
        Some(id)
    };
    if action == rustolia::play::ContainerAction::PrepareEnchant {
        let mut offers = change.offers.clone();
        for offer in &mut offers {
            offer.cost = field(&mut data)?;
            let id = field(&mut data)?;
            let level = field(&mut data)?;
            offer.clue = match (id, level) {
                (-1, -1) => None,
                _ => Some(Clue { id: registry_id(id)?, level }),
            };
        }
        if !data.is_empty() {
            return None;
        }
        change.offers = offers;
    } else {
        let cost = field(&mut data)?;
        let count = usize::try_from(field(&mut data)?).ok()?;
        if count == 0 || count > data.len() / 8 {
            return None;
        }
        let mut enchantments = Vec::with_capacity(count);
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..count {
            let id = registry_id(field(&mut data)?)?;
            let level = u8::try_from(field(&mut data)?).ok()?;
            if !seen.insert(id) {
                return None;
            }
            enchantments.push(Enchantment { id, level });
        }
        if !data.is_empty() {
            change.item = rustolia::menu::read_plugin_stacks(data, 1, registry).ok()?.pop()??;
        }
        change.cost = cost;
        change.enchantments = enchantments;
    }
    Some(())
}

type LockedSound = (String, u8, f32, f32);

fn lock_reply(data: &[u8]) -> Option<(Option<Vec<u8>>, Option<LockedSound>, &[u8])> {
    let (length, data) = data.split_first_chunk::<4>()?;
    let (message, data) = data.split_at_checked(u32::from_be_bytes(*length) as usize)?;
    let message = if message.is_empty() {
        None
    } else {
        component(message)?;
        Some(message.to_vec())
    };
    let (length, data) = data.split_first_chunk::<2>()?;
    let (name, data) = data.split_at_checked(usize::from(u16::from_be_bytes(*length)))?;
    if name.is_empty() {
        return Some((message, None, data));
    }
    let name = std::str::from_utf8(name).ok()?.to_owned();
    let (&source, data) = data.split_first()?;
    let (volume, data) = data.split_first_chunk::<4>()?;
    let (pitch, key) = data.split_first_chunk::<4>()?;
    let volume = f32::from_be_bytes(*volume);
    let pitch = f32::from_be_bytes(*pitch);
    if source > 10 || !volume.is_finite() || !pitch.is_finite() {
        return None;
    }
    Some((message, Some((name, source, volume, pitch)), key))
}

fn machine_reply(
    machine: &mut rustolia::furnace::MachineChange,
    reply: &[u8],
    registry: &rustolia::registry::RegistrySnapshot,
) -> bool {
    match reply {
        [1] => true,
        [2, data @ ..] if data.len() >= 9 && data[8] <= 3 => {
            let Ok(results) =
                rustolia::menu::read_plugin_stacks(&data[9..], machine.results.len(), registry)
            else {
                return false;
            };
            machine.value = i32::from_be_bytes(data[..4].try_into().unwrap());
            machine.total = i32::from_be_bytes(data[4..8].try_into().unwrap());
            machine.consuming = data[8] & 1 != 0;
            machine.burning = data[8] & 2 != 0;
            machine.results = results;
            true
        }
        _ => false,
    }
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

pub(crate) const MOB_DEATH_ACTION: i32 = 266;

/// A synchronous mob death can run inside the command that caused it.
pub(super) fn mob_death_exchange(dispatch: Dispatch, input: Vec<u8>) -> Option<Vec<u8>> {
    binary_exchange(dispatch, -1, MOB_DEATH_ACTION, input)
}

pub(super) fn binary_exchange(
    dispatch: Dispatch,
    id: i32,
    action: i32,
    input: Vec<u8>,
) -> Option<Vec<u8>> {
    let binary_limit = if action == COMMAND_TREE_ACTION {
        rustolia::protocol_game::MAX_PACKET_BODY
    } else {
        crate::api_bridge::menus::LIMIT
    };
    if input.len() > binary_limit {
        return None;
    }
    let length = input.len() as i32;
    let outer = FRAME.replace(Some(Exchange {
        input,
        menu_reply: Some(Vec::new()),
        binary_limit,
        ..Default::default()
    }));
    let status = rustolia::scheduler::profiler::measure_jvm_bridge(|| dispatch(id, action, length));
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
    // The structure transformer packs coordinates relative to its buffered
    // region into the low bits of a negative read request.
    if offset < 0 {
        let pos = [offset & 63, (offset >> 12) & 511, (offset >> 6) & 63];
        return rustolia::terrain::structure::StructureRegion::bridged_block(pos)
            .map_or(-1, i64::from);
    }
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

// Negative lengths use the same big-endian words in the reverse direction.
// Reset before writing, append 1..8 bytes at a time, then submit with the
// login ID. Never borrow or change the enclosing callback's reply buffer.
fn native_command(word: i64, length: i32) -> Option<i32> {
    match length {
        -10 => {
            NATIVE_COMMAND.with_borrow_mut(Vec::clear);
            Some(0)
        }
        -8..=-1 => NATIVE_COMMAND.with_borrow_mut(|input| {
            let bytes = &word.to_be_bytes()[..(-length) as usize];
            if input.len() + bytes.len() > COMMAND_BYTES {
                return None;
            }
            input.extend_from_slice(bytes);
            Some(0)
        }),
        -9 => {
            let input = String::from_utf8(NATIVE_COMMAND.take()).ok()?;
            let live = crate::plugins::live_access()?;
            Some(i32::from(
                live.players
                    .dispatch_command(i32::try_from(word).ok()?, input),
            ))
        }
        -11 => {
            let live = crate::plugins::live_access()?;
            Some(i32::from(live.players.refresh_commands(i32::try_from(word).ok()?)))
        }
        _ => None,
    }
}

/// A zero length terminates the current line. Bound per-line, cumulative
/// and record counts independently, including the zero-length case.
// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_command_write(word: i64, length: i32) -> i32 {
    ffi(|| {
        if length < 0 {
            return native_command(word, length);
        }
        FRAME.with_borrow_mut(|frame| {
            let frame = frame.as_mut()?;
            let count = usize::try_from(length).ok()?;
            if let Some(reply) = &mut frame.menu_reply {
                if !(1..=8).contains(&count) || reply.len() + count > frame.binary_limit {
                    return None;
                }
                reply.extend_from_slice(&word.to_be_bytes()[..count]);
                return Some(0);
            }
            let (line_limit, total_limit) = if frame.chat_output {
                (256 * 1024, 2 * 1024 * 1024)
            } else if frame.command_output {
                (COMMAND_BYTES, COMMAND_BYTES + 65536)
            } else {
                (
                    8192.max(frame.explosion_reply_limit).max(frame.menu_reply_limit),
                    65536.max(frame.explosion_reply_limit).max(frame.menu_reply_limit + 8192),
                )
            };
            // Block-list decisions may exceed the line limit if they are last.
            let size = frame.partial.len() + count;
            if count > 8
                || (size > line_limit
                    && !(size <= frame.packed_limit
                        && frame
                            .partial
                            .starts_with(crate::live::growth::PACKED.as_bytes()))
                    && !(size <= frame.block_list_limit
                        && frame
                            .partial
                            .starts_with(crate::live::growth::BLOCK_LIST.as_bytes())))
                || frame
                    .output
                    .last()
                    .is_some_and(|line| line.len() > line_limit)
                || frame.bytes + count > total_limit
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
    fn lock_reply_separates_optional_feedback_from_the_custom_key() {
        let (message, sound, key) = lock_reply(&[0; 6]).unwrap();
        assert!(message.is_none() && sound.is_none() && key.is_empty());
        let mut data = vec![0, 0, 0, 4, 8, 0, 1, b'X'];
        let name = "example:denied";
        data.extend((name.len() as u16).to_be_bytes());
        data.extend_from_slice(name.as_bytes());
        data.push(4);
        data.extend(0.5_f32.to_be_bytes());
        data.extend(1.25_f32.to_be_bytes());
        assert!(lock_reply(&data[..data.len() - 1]).is_none());
        data.extend([1, 0]); // Explicit empty key
        let (message, sound, key) = lock_reply(&data).unwrap();
        assert_eq!(message.unwrap(), [8, 0, 1, b'X']);
        assert_eq!(sound, Some((name.into(), 4, 0.5, 1.25)));
        assert_eq!(key, [1, 0]);
    }

    #[test]
    fn native_container_and_outside_clicks_require_an_explicit_allow() {
        thread_local! {
            static INPUT: RefCell<Vec<Vec<u8>>> = const { RefCell::new(Vec::new()) };
        }
        extern "C" fn veto(id: i32, action: i32, length: i32) -> i32 {
            if id != 42 || action != 3005 {
                return 0;
            }
            let mut bytes = Vec::new();
            for offset in (0..length).step_by(8) {
                bytes.extend(rustolia_command_read(offset).to_be_bytes());
            }
            bytes.truncate(length as usize);
            INPUT.with_borrow_mut(|calls| calls.push(bytes));
            i32::from(rustolia_command_write(0, 1) == 0)
        }
        extern "C" fn malformed(_: i32, _: i32, _: i32) -> i32 {
            i32::from(rustolia_command_write(1 << 56, 2) == 0)
        }
        let click = |dispatch, id, slot| {
            native_click(
                dispatch,
                42,
                PlayerControl::InventoryClick {
                    id,
                    slot,
                    button: 1,
                    mode: 0,
                    clicked: None,
                    cursor: None,
                },
                |bytes, _| {
                    bytes.push(0);
                    Ok(())
                },
            )
        };
        for (window, raw) in [(7, 0), (1, 40), (7, -999), (0, -999)] {
            assert!(click(veto, window, raw).cancelled);
            let mut expected = window.to_be_bytes().to_vec();
            expected.extend(raw.to_be_bytes());
            expected.extend([1, 0, 0, 0]);
            assert_eq!(INPUT.take(), [expected]);
        }
        assert!(click(malformed, 1, 9).cancelled);
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn personal_hotbar_click_exchanges_pre_click_stacks_and_veto() -> std::io::Result<()> {
        use rustolia::player_data::Item;
        use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
        thread_local! {
            static INPUT: RefCell<Vec<(i32, i32, Vec<u8>)>> = const { RefCell::new(Vec::new()) };
        }
        extern "C" fn dispatch(id: i32, action: i32, length: i32) -> i32 {
            let mut input = Vec::new();
            for offset in (0..length).step_by(8) {
                input.extend(rustolia_command_read(offset).to_be_bytes());
            }
            input.truncate(length as usize);
            let allow = INPUT.with_borrow_mut(|calls| {
                calls.push((id, action, input));
                calls.len() > 1
            });
            i32::from(rustolia_command_write(i64::from(allow) << 56, 1) == 0)
        }
        let registry = RegistrySnapshot::load(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(VANILLA_SNAPSHOT),
        )?;
        let stack = Some(Item::new("diamond", 5)?);
        let click = |id, slot, button, mode, clicked, cursor| {
            native_click(
                dispatch,
                42,
                PlayerControl::InventoryClick {
                    id,
                    slot,
                    button,
                    mode,
                    clicked,
                    cursor,
                },
                |payload, stack| rustolia::menu::write_stack(payload, &registry, stack),
            )
        };
        assert!(click(0, 36, 1, 0, stack.clone(), None).cancelled);
        assert!(!click(0, 37, 0, 0, None, stack.clone()).cancelled);
        assert!(!click(0, 37, 0, 5, stack.clone(), None).cancelled);
        let mut pickup = vec![0; 8];
        pickup.extend([0, 0, 0, 36, 1, 0]);
        rustolia::menu::write_stack(&mut pickup, &registry, stack.as_ref())?;
        pickup.push(0);
        let mut deposit = vec![0; 8];
        deposit.extend([0, 0, 0, 37, 0, 0, 0]);
        rustolia::menu::write_stack(&mut deposit, &registry, stack.as_ref())?;
        assert_eq!(INPUT.take(), [(42, 3005, pickup), (42, 3005, deposit)]);
        Ok(())
    }

    #[test]
    fn population_only_listener_observes_new_loads_once() {
        use rustolia::level::BuiltinDimension::Nether;
        use rustolia::play::ChunkLifecycleEvent;
        use rustolia::region::ChunkPos;

        thread_local! {
            static PACKETS: RefCell<Vec<(i32, i32, i32, i64)>> = const { RefCell::new(Vec::new()) };
        }

        extern "C" fn dispatch(id: i32, action: i32, len: i32) -> i32 {
            PACKETS.with_borrow_mut(|packets| packets.push((id, action, len, rustolia_command_read(0))));
            1
        }

        let new = ChunkLifecycleEvent {
            world: Nether,
            chunk: ChunkPos::new(-2, 3),
            loaded: true,
            flag: true,
        };
        let populate = |bit| bit == event_mask::BIT_CHUNK_POPULATE;
        chunk_lifecycle_with_listeners(dispatch, new, populate);
        chunk_lifecycle_with_listeners(dispatch, ChunkLifecycleEvent { flag: false, ..new }, populate);
        chunk_lifecycle_with_listeners(dispatch, ChunkLifecycleEvent { loaded: false, ..new }, populate);
        assert_eq!(
            PACKETS.take(),
            [(-1, 253, 11, i64::from_be_bytes([2, 1, 255, 255, 255, 254, 0, 0]))]
        );
    }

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
                let _ = rustolia_command_write(0, 1);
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
        assert!(!container(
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
        assert_eq!(
            CALLS.take(),
            [
                (-1, 253, vec![0, 1, 255, 255, 255, 254, 0, 1, 2, 3, 1]),
                (-1, 253, vec![2, 1, 255, 255, 255, 254, 0, 1, 2, 3, 1]),
                (-1, 253, vec![1, 2, 255, 255, 255, 254, 0, 1, 2, 3, 0]),
                (-1, 253, vec![3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
                (42, 254, vec![0, 2, 255, 255, 255, 254, 0, 1, 2, 3]),
                (42, 254, vec![1, 2, 255, 255, 255, 254, 0, 1, 2, 3]),
                (42, 255, open),
            ]
        );
    }

    #[test]
    fn machine_reply_keeps_fuel_flags_and_requires_complete_stack_edits() -> std::io::Result<()> {
        let registry = rustolia::registry::RegistrySnapshot::load(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(rustolia::registry::VANILLA_SNAPSHOT),
        )?;
        let mut machine = rustolia::furnace::MachineChange::default();
        machine.results = vec![Some(rustolia::player_data::Item::new("iron_ingot", 1)?)];
        let mut reply = vec![2, 0, 0, 0, 8, 0, 0, 0, 9, 2];
        assert!(!machine_reply(&mut machine, &reply, &registry));
        assert!(machine.consuming);
        assert!(machine.results[0].is_some());
        reply.extend([1, 0]);
        assert!(machine_reply(&mut machine, &reply, &registry));
        assert_eq!((machine.value, machine.total), (8, 9));
        assert!(machine.burning && !machine.consuming);
        assert_eq!(machine.results, [None]);
        assert!(!machine_reply(&mut machine, &[0], &registry));
        Ok(())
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
    fn chat_accepts_large_rendered_components_for_multiple_recipients() {
        fn rendered_chat() -> String {
            // An NBT compound with 12 KiB + 2 bytes of text, hex color and bold.
            format!(
                "\0nbt:CggABHRleHQwAkFB{}CAAFY29sb3IAByNmZjU1YWEBAARib2xkAQA=",
                "QUFB".repeat(4096)
            )
        }

        extern "C" fn dispatch(_: i32, _: i32, _: i32) -> i32 {
            let rendered = rendered_chat();
            for recipient in ["12", "23", "34", "45", "56"] {
                for line in [recipient, rendered.as_str()] {
                    for chunk in line.as_bytes().chunks(8) {
                        let mut word = [0; 8];
                        word[..chunk.len()].copy_from_slice(chunk);
                        if rustolia_command_write(i64::from_be_bytes(word), chunk.len() as i32) != 0
                        {
                            return -1;
                        }
                    }
                    if rustolia_command_write(0, 0) != 0 {
                        return -1;
                    }
                }
            }
            1
        }

        let rendered = rendered_chat();
        let recipients = [12, 23, 34, 45, 56];
        assert!(rendered.len() > 8192);
        assert!(rendered.len() * recipients.len() > 65536);
        assert_eq!(
            chat_provider(dispatch)(1, "input"),
            recipients.map(|id| (id, rendered.clone()))
        );
        assert_eq!(exchange(dispatch, 1, 2, "input".into()), None);
    }

    #[test]
    fn targeted_command_tree_round_trips_binary_nodes_in_one_frame() {
        extern "C" fn dispatch(id: i32, action: i32, length: i32) -> i32 {
            if (id, action) != (37, 273) {
                return 0;
            }
            for offset in (0..length).step_by(8) {
                let word = rustolia_command_read(offset);
                if rustolia_command_write(word, (length - offset).min(8)) != 0 {
                    return 0;
                }
            }
            1
        }

        let invoke = provider(dispatch);
        // Root -> literal x -> integer n with signed minimum -1.
        let packet: Arc<[u8]> = Arc::from([
            3, 0, 1, 1, 1, 1, 2, 1, b'x', 6, 0, 1, b'n', 3, 1, 255, 255, 255, 255, 0,
        ]);
        for id in [37, 38] {
            let response = Arc::new(std::sync::OnceLock::new());
            let result = invoke(id, PluginCommand::Tree {
                packet: packet.clone(),
                response: response.clone(),
            });
            assert_eq!(result.is_some(), id == 37);
            assert_eq!(response.get().map(Vec::as_slice), (id == 37).then_some(packet.as_ref()));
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

#[cfg(test)]
mod gameplay_tests {
    use super::{gameplay::*, *};
    use rustolia::level::BuiltinDimension::End;
    use rustolia::play::{
        BlockDamageEvent, BlockFromToEvent, BlockLevelChange, EntityNotice, GameplayActor,
        ItemLifecycle, KnockbackCause, KnockbackEvent, PlayerAction, PlayerLocation, PlayerNotice,
        ReloadCause, RemovalCause,
    };

    const ACTOR: GameplayActor = GameplayActor { world: End, id: 42 };
    const POS: [i32; 3] = [-7, 64, 0x10203];
    thread_local! {
        static REQUEST:RefCell<(i32,i32,Vec<u8>)> = const {RefCell::new((0,0,Vec::new()))};
        static REPLY:RefCell<&'static str> = const {RefCell::new("allow")};
        static KNOCKBACK_EXCHANGES: RefCell<Vec<(u8, Vec<u8>)>> = const { RefCell::new(Vec::new()) };
        static KNOCKBACK_REPLIES: RefCell<[&'static str; 2]> = const { RefCell::new(["allow"; 2]) };
    }

    extern "C" fn dispatch(id: i32, action: i32, len: i32) -> i32 {
        let mut data = Vec::new();
        for offset in (0..len).step_by(8) {
            data.extend(rustolia_command_read(offset).to_be_bytes());
        }
        data.truncate(len as usize);
        REQUEST.set((id, action, data));
        REPLY.with_borrow(|text| {
            for part in text.as_bytes().chunks(8) {
                let mut word = [0; 8];
                word[..part.len()].copy_from_slice(part);
                rustolia_command_write(i64::from_be_bytes(word), part.len() as i32);
            }
            rustolia_command_write(0, 0);
        });
        1
    }
    fn expect(id: i32, action: i32, sub: u8, body: &[u8]) {
        let dim = if action == 265 { 0 } else { 2 };
        assert_eq!(
            REQUEST.take(),
            (id, action, [&[sub, dim][..], body].concat())
        );
    }

    #[test]
    fn criterion_revoke_can_dispatch_inside_a_plugin_event() {
        FRAME.set(Some(Exchange {
            input: vec![42],
            output: vec!["outer reply".into()],
            ..Default::default()
        }));
        REPLY.set("cancel");
        let reply = exchange_bytes(dispatch, 42, 265, vec![CRITERION_REVOKE_SUBTYPE, 0]);
        let outer = FRAME.take().unwrap();
        assert_eq!(reply, Some(vec!["cancel".into()]));
        expect(42, 265, CRITERION_REVOKE_SUBTYPE, &[]);
        assert_eq!(outer.input, [42]);
        assert_eq!(outer.output, ["outer reply"]);
    }

    fn be(fields: &[i32]) -> Vec<u8> {
        fields.iter().flat_map(|v| v.to_be_bytes()).collect()
    }

    extern "C" fn knockback_dispatch(id: i32, action: i32, len: i32) -> i32 {
        let sub = rustolia_command_read(0).to_be_bytes()[0];
        let phase = usize::from(sub >= 14);
        REPLY.set(KNOCKBACK_REPLIES.with_borrow(|replies| replies[phase]));
        let rc = dispatch(id, action, len);
        let (_, _, data) = REQUEST.take();
        KNOCKBACK_EXCHANGES.with_borrow_mut(|exchanges| exchanges.push((sub, data)));
        rc
    }

    #[test]
    fn async_configuration_uses_the_live_connection_and_waits_for_its_reply() {
        let configure = configure(dispatch);
        REPLY.set("allow");
        assert!(configure(42, rustolia::play::ConfigureEvent::Async(End)));
        assert_eq!(REQUEST.take(), (42, 265, vec![5, 2]));
        REPLY.set("cancel");
        assert!(!configure(42, rustolia::play::ConfigureEvent::Async(End)));
    }

    #[test]
    fn entity_jump_and_item_damage_round_trip_mob_decisions() -> std::io::Result<()> {
        use rustolia::{menu, player_data::Item, registry::RegistrySnapshot};

        REPLY.set("cancel");
        assert!(!entity_jump(dispatch, ACTOR));
        expect(42, 263, 4, &[]);
        REPLY.set("allow");
        assert!(entity_jump(dispatch, ACTOR));
        expect(42, 263, 4, &[]);

        let registry = RegistrySnapshot::load(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(rustolia::registry::VANILLA_SNAPSHOT),
        )?;
        let mut item = Item::new("wolf_armor", 1)?;
        item.set_damage(62)?;
        let mut body = be(&[3]);
        menu::write_stack(&mut body, &registry, Some(&item))?;
        for (decision, expected) in [("cancel", None), ("damage -2", Some(-2)), ("allow", Some(3))] {
            REPLY.set(decision);
            assert_eq!(
                entity_damage_item_exchange(dispatch, ACTOR, &item, 3, &registry),
                expected
            );
            expect(42, 263, 11, &body);
        }
        Ok(())
    }

    #[test]
    fn entity_move_round_trips_locations_and_rejects_invalid_replies() {
        let from = PlayerLocation { pos: [1., 64., -1.], rotation: [30., 5.] };
        let to = PlayerLocation { pos: [1.5, 63.75, -1.], rotation: [45., 0.] };
        let mut payload = Vec::new();
        for location in [from, to] {
            payload.extend(location.pos.map(f64::to_be_bytes).concat());
            payload.extend(location.rotation.map(f32::to_be_bytes).concat());
        }
        REPLY.set("to 3.5 70 -4 90 -17");
        assert_eq!(
            entity_move(dispatch, ACTOR, from, to),
            Some(PlayerLocation { pos: [3.5, 70., -4.], rotation: [90., -17.] }),
        );
        expect(42, 263, 5, &payload);
        for response in ["cancel", "to NaN 70 0 90 0", "to 3 70 0 90 inf", "to 3 70 0 90 0 tail"] {
            REPLY.set(response);
            assert_eq!(entity_move(dispatch, ACTOR, from, to), None);
        }
        REPLY.set("allow");
        assert_eq!(entity_move(dispatch, ACTOR, from, to), Some(to));
    }

    #[test]
    fn initial_spawn_round_trips_a_different_world_and_rotation() {
        use rustolia::level::BuiltinDimension;
        let original = PlayerLocation { pos: [1., 63., -1.], rotation: [20., 5.] };
        let mut payload = Vec::new();
        for value in original.pos {
            payload.extend(value.to_be_bytes());
        }
        for value in original.rotation {
            payload.extend(value.to_be_bytes());
        }
        payload.push(1);

        REPLY.set("world 1 -128.5 70 240 145 -20");
        let selected = initial_spawn(dispatch)(42, BuiltinDimension::Overworld, original, true);
        expect(42, 265, 3, &payload);
        assert_eq!(selected, Some((BuiltinDimension::Nether, PlayerLocation {
            pos: [-128.5, 70., 240.], rotation: [145., -20.],
        })));
        REPLY.set("world 7 0 70 0 0 0");
        assert!(initial_spawn(dispatch)(42, BuiltinDimension::Overworld, original, false).is_none());
    }

    #[test]
    fn food_block_damage_and_edited_sponge_round_trip() {
        REPLY.set("food 9");
        assert_eq!(food_level_change(dispatch, ACTOR, 18), Some(9));
        expect(42, 258, 0, &be(&[18]));
        REPLY.set("cancel");
        assert_eq!(food_level_change(dispatch, ACTOR, 18), None);
        assert!(!block_from_to(
            dispatch,
            BlockFromToEvent {
                world: End,
                from: POS,
                to: [1, 2, 3],
                block: rustolia::chunk::BlockState::new("minecraft:water")
            }
        ));
        expect(-1, 259, 0, &[be(&POS), be(&[1, 2, 3])].concat());
        let event = BlockLevelChange {
            world: End,
            pos: POS,
            state: 4000,
        };
        REPLY.set("state 8000");
        assert_eq!(fluid_level_change(dispatch, event), Some(8000));
        expect(-1, 259, 1, &[be(&POS), be(&[4000])].concat());
        assert_eq!(moisture_change(dispatch, event), Some(8000));
        expect(-1, 259, 2, &[be(&POS), be(&[4000])].concat());
        let blocks = vec![(POS, 99); 64];
        REPLY.set("blocks -1 2 3 7 8 9 10 11");
        assert_eq!(
            sponge_absorb(dispatch, End, POS, blocks.clone()),
            Some(vec![([-1, 2, 3], 7), ([8, 9, 10], 11)])
        );
        expect(
            -1,
            259,
            3,
            &[be(&POS), [be(&POS), be(&[99])].concat().repeat(64)].concat(),
        );
        REPLY.set("blocks 1 2");
        assert!(sponge_absorb(dispatch, End, POS, blocks.clone()).is_none());
        REPLY.set("allow");
        assert_eq!(
            sponge_absorb(dispatch, End, POS, blocks.clone()),
            Some(blocks)
        );
        let damage = BlockDamageEvent {
            player: ACTOR,
            pos: POS,
            face: 5,
            instant: false,
        };
        REPLY.set("instant true");
        assert_eq!(block_damage(dispatch, damage), Some(true));
        expect(42, 260, 0, &[be(&POS), vec![5, 0]].concat());
        REPLY.set("cancel");
        assert_eq!(block_damage(dispatch, damage), None);
        block_damage_abort(dispatch, ACTOR, POS);
        expect(42, 260, 1, &be(&POS));
    }

    #[test]
    fn sulfur_swallow_payload_keeps_offhand_and_exact_offered_stack() -> std::io::Result<()> {
        use rustolia::{menu, player_data::Item, registry::RegistrySnapshot};

        let registry = RegistrySnapshot::load(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(rustolia::registry::VANILLA_SNAPSHOT),
        )?;
        let old = Item::new("minecraft:stone", 1)?;
        // The two hands may hold identical stacks. The packet hand remains
        // authoritative and the offered stack does not depend on either slot.
        let held = Item::new("minecraft:magma_block", 11)?;
        let header = [vec![0, 2], be(&[99]), vec![1]].concat();
        let payload =
            gameplay::sulfur_swallow_payload(header.clone(), &registry, Some(&old), &held)?;
        let mut expected_old = Vec::new();
        let mut expected_held = Vec::new();
        menu::write_stack(&mut expected_old, &registry, Some(&old))?;
        menu::write_stack(&mut expected_held, &registry, Some(&held))?;
        assert_eq!(
            payload,
            [
                header,
                be(&[expected_old.len() as i32]),
                expected_old,
                expected_held
            ]
            .concat()
        );
        Ok(())
    }

    #[test]
    fn items_and_player_actions_use_actor_dimension_and_exact_hand() {
        REPLY.set("cancel");
        for (sub, event) in [
            ItemLifecycle::Spawn,
            ItemLifecycle::Despawn,
            ItemLifecycle::Merge { target: 99 },
        ]
        .into_iter()
        .enumerate()
        {
            assert!(!item_lifecycle(dispatch, ACTOR, event));
            expect(
                42,
                261,
                sub as u8,
                &if sub == 2 { be(&[99]) } else { vec![] },
            );
        }
        assert!(!player_action(
            dispatch,
            ACTOR,
            PlayerAction::InteractEntity {
                target: 99,
                offhand: true
            }
        ));
        expect(42, 262, 0, &[be(&[99]), vec![1]].concat());
        assert!(!player_action(
            dispatch,
            ACTOR,
            PlayerAction::ArmSwing { offhand: false }
        ));
        expect(42, 262, 1, &[0]);
        let from = PlayerLocation {
            pos: [0., 1., 2.],
            rotation: [45., -20.],
        };
        let to = PlayerLocation {
            pos: [0., 2., 2.],
            ..from
        };
        assert!(!player_action(
            dispatch,
            ACTOR,
            PlayerAction::Jump { from, to }
        ));
        let mut bytes = Vec::new();
        for at in [from, to] {
            bytes.extend(at.pos.map(f64::to_be_bytes).concat());
            bytes.extend(at.rotation.map(f32::to_be_bytes).concat());
        }
        expect(42, 262, 2, &bytes);
        player_notice(dispatch, ACTOR, &PlayerNotice::Locale("fr_fr".into()));
        expect(42, 262, 3, b"fr_fr");
        player_notice(dispatch, ACTOR, &PlayerNotice::MainHand(1));
        expect(42, 262, 4, &[1]);
        let tracking = PlayerNotice::Track {
            target: 777,
            cancelled: Default::default(),
        };
        player_notice(dispatch, ACTOR, &tracking);
        expect(42, 262, 5, &be(&[777]));
        player_notice(dispatch, ACTOR, &PlayerNotice::Untrack { target: 777 });
        expect(42, 262, 6, &be(&[777]));
        player_notice(dispatch, ACTOR, &PlayerNotice::ClientTickEnd);
        expect(42, 262, 7, &[]);
        let mask =
            u64::MAX & !(event_mask::BIT_PLAYER_CLIENT_TICK_END | event_mask::BIT_PLAYER_MOVE);
        let clear_status = event_mask::rustolia_live_set_event_mask(mask);
        player_notice(dispatch, ACTOR, &PlayerNotice::ClientTickEnd);
        let control = controls(dispatch);
        let movement = control(42, PlayerControl::Move { from, to });
        let masked_request = REQUEST.take();
        let teleport = control(
            42,
            PlayerControl::Teleport {
                from,
                to,
                cause: rustolia::play::TeleportCause::Plugin,
            },
        );
        let teleport_request = REQUEST.take();
        assert_eq!(event_mask::rustolia_live_set_event_mask(u64::MAX), 1);
        assert_eq!(clear_status, 1);
        assert_eq!(movement, ControlReply::default());
        assert_eq!(masked_request, (0, 0, Vec::new()));
        assert!(teleport.cancelled);
        assert_eq!(teleport_request, (42, 15, bytes.clone()));
        assert!(control(42, PlayerControl::Move { from, to }).cancelled);
        assert_eq!(REQUEST.take(), (42, 13, bytes));
        player_notice(dispatch, ACTOR, &PlayerNotice::ClientTickEnd);
        expect(42, 262, 7, &[]);
        assert!(!statistic(
            dispatch,
            ACTOR,
            "minecraft:custom",
            "minecraft:jump",
            7,
            8
        ));
        expect(42, 262, 8, &be(&[43, 7, 8]));
        assert!(!statistic(
            dispatch,
            ACTOR,
            "minecraft:mined",
            "minecraft:stone",
            4,
            8
        ));
        expect(
            42,
            262,
            8,
            &[be(&[83, 4, 8]), b"minecraft:stone".to_vec()].concat(),
        );
    }

    #[test]
    fn track_listener_veto_reaches_the_notice() {
        let notice = PlayerNotice::Track {
            target: 777,
            cancelled: Default::default(),
        };
        REPLY.set("cancel");
        player_notice(dispatch, ACTOR, &notice);
        expect(42, 262, 5, &be(&[777]));
        let PlayerNotice::Track { cancelled, .. } = notice else {
            unreachable!()
        };
        assert!(cancelled.get());
    }

    #[test]
    fn precise_interaction_sends_all_coordinates_and_returns_veto() {
        let hit: [f64; 3] = [-0.125, 1.625, 0.375];
        REPLY.set("cancel");
        assert!(!player_action(
            dispatch,
            ACTOR,
            PlayerAction::InteractAtEntity {
                target: 777,
                offhand: true,
                hit,
            }
        ));
        expect(
            42,
            257,
            10,
            &[be(&[0, 0, 0, 777, 1]), hit.map(f64::to_be_bytes).concat()].concat(),
        );
    }

    #[test]
    fn paper_knockback_vetoes_or_edits_after_bukkit() {
        let mut event = KnockbackEvent {
            entity: ACTOR,
            cause: KnockbackCause::Attack,
            force: 0.5,
            raw: [1., 0., -1.],
            velocity: [1., 2., 3.],
            result: [2., 3., 4.],
            attacker: None,
        };
        KNOCKBACK_REPLIES.set(["allow", "cancel"]);
        assert_eq!(knockback(knockback_dispatch, event), None);
        let exchanges = KNOCKBACK_EXCHANGES.take();
        let legacy = [0.5, 2., 3., 4., 3., 5., 7.].map(f64::to_be_bytes).concat();
        assert_eq!(exchanges[0], (12, [&[12, 2, 1][..], &legacy].concat()));
        let original = event.result.map(f64::to_be_bytes).concat();
        assert_eq!(exchanges[1], (14, [&[14, 2, 1, 0][..], &original].concat()));

        event.attacker = Some(88);
        KNOCKBACK_REPLIES.set(["cancelled-vector 2 4 6", "vector 0.5 0 -0.25"]);
        assert_eq!(knockback(knockback_dispatch, event), Some([0.5, 0., -0.25]));
        let exchanges = KNOCKBACK_EXCHANGES.take();
        let attacker = 88_i32.to_be_bytes();
        assert_eq!(
            exchanges[0],
            (13, [&[13, 2, 1][..], &legacy, &attacker].concat())
        );
        let edited = [1., 2., 3.].map(f64::to_be_bytes).concat();
        assert_eq!(
            exchanges[1],
            (
                15,
                [
                    &[15, 2, 1, 1][..],
                    &edited,
                    &attacker,
                    &0.5_f32.to_be_bytes()
                ]
                .concat()
            )
        );

        KNOCKBACK_REPLIES.set(["cancelled-vector 2 4 6", "allow"]);
        assert_eq!(knockback(knockback_dispatch, event), None);
        KNOCKBACK_REPLIES.set(["allow", "vector NaN 1 2"]);
        assert_eq!(knockback(knockback_dispatch, event), None);
    }

    #[test]
    fn entity_and_lifecycle_decisions_and_large_inventory_exchange() {
        entity_notice(dispatch, ACTOR, EntityNotice::Pose(3));
        expect(42, 263, 0, &[3]);
        REPLY.set("amount -10");
        assert_eq!(air_change(dispatch, ACTOR, 20), Some(-10));
        expect(42, 263, 1, &be(&[20]));
        entity_notice(dispatch, ACTOR, EntityNotice::Remove(RemovalCause::Plugin));
        expect(42, 263, 2, &[10]);
        REPLY.set("cancel");
        assert!(!toggle_swim(dispatch, ACTOR, true));
        expect(42, 263, 3, &[1]);
        entity_notice(dispatch, ACTOR, EntityNotice::VehicleBlockCollision(POS));
        expect(42, 263, 7, &be(&POS));
        REPLY.set("allow");
        assert_eq!(
            exchange_bytes(dispatch, 42, 264, vec![0; 256 * 1024]),
            Some(vec!["allow".into()])
        );
        assert!(exchange_bytes(dispatch, 42, 264, vec![0; 256 * 1024 + 1]).is_none());
        resources_reloaded(dispatch, ReloadCause::Command);
        expect(-1, 265, 4, &[0]);
    }
}
