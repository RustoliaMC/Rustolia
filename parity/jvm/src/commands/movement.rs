//! Return a coherent position to Java in one call. No reference to the
//! player or the staging lock survives the copy.
use super::{Dispatch, exchange_bytes};
use rustolia::level::BuiltinDimension;
use rustolia::play::{ControlReply, PlayerLocation, RespawnSource, SpawnChangeCause};
use rustolia::player_data::RespawnConfig;

#[repr(C)]
#[derive(Default)]
pub struct Position {
    x: f64,
    y: f64,
    z: f64,
    yaw: f32,
    pitch: f32,
    eye: f64,
    // Grounded in bit 0, dimension code above it, captured with the pose.
    state: i64,
}

// SAFETY: this library owns this symbol and returns a C struct by value.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_player_position(id: i32) -> Position {
    std::panic::catch_unwind(|| {
        let snapshot = crate::plugins::live_access()?.players.state(id)?;
        let [x, y, z] = snapshot.location.pos;
        let [yaw, pitch] = snapshot.location.rotation;
        Some(Position {
            x,
            y,
            z,
            yaw,
            pitch,
            eye: snapshot.eye_height,
            state: i64::from(snapshot.grounded)
                | (i64::from(crate::live::dimensions::code(snapshot.dimension)) << 1),
        })
    })
    .ok()
    .flatten()
    .unwrap_or(Position {
        x: f64::NAN,
        ..Position::default()
    })
}

pub(super) fn player_move(
    dispatch: Dispatch,
    id: i32,
    locations: [PlayerLocation; 2],
) -> ControlReply {
    use crate::live::event_mask::{self, BIT_PLAYER_MOVE};

    if !event_mask::enabled(BIT_PLAYER_MOVE) {
        return ControlReply::default();
    }
    send(dispatch, id, 13, locations, None)
}

pub(super) fn send<const N: usize>(
    dispatch: Dispatch,
    id: i32,
    kind: i32,
    locations: [PlayerLocation; N],
    source: Option<(RespawnSource, bool, Option<BuiltinDimension>)>,
) -> ControlReply {
    send_in_world(dispatch, id, kind, locations, source, None)
}

pub(crate) fn positions<const N: usize>(locations: [PlayerLocation; N]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(32 * N + 2);
    for location in locations {
        for coordinate in location.pos {
            payload.extend(coordinate.to_be_bytes());
        }
        for angle in location.rotation {
            payload.extend(angle.to_be_bytes());
        }
    }
    payload
}

pub(super) fn post(
    dispatch: Dispatch,
    id: i32,
    cause: i32,
    locations: [PlayerLocation; 2],
    origin: BuiltinDimension,
) -> ControlReply {
    let mut payload = positions(locations);
    payload.extend([
        crate::live::dimensions::code(origin),
        cause as u8,
        u8::from(cause >= 256),
    ]);
    let mut messages = exchange_bytes(dispatch, id, 200, payload).unwrap_or_default();
    messages.pop();
    ControlReply {
        messages,
        ..Default::default()
    }
}

pub(super) fn send_in_world<const N: usize>(
    dispatch: Dispatch,
    id: i32,
    kind: i32,
    locations: [PlayerLocation; N],
    source: Option<(RespawnSource, bool, Option<BuiltinDimension>)>,
    world: Option<BuiltinDimension>,
) -> ControlReply {
    let mut payload = positions(locations);
    if let Some((source, alive, destination)) = source {
        // During pre-respawn the detached actor still belongs to the
        // origin. Post-respawn reads the destination from the placed actor.
        let dimension = destination.map_or(0, crate::live::dimensions::code);
        let flags = match source {
            RespawnSource::World => 0,
            RespawnSource::Bed => 1,
            RespawnSource::Missing => 2,
            RespawnSource::Anchor => 3,
        };
        payload.push(flags | (dimension << 2) | (u8::from(alive) << 7));
    }
    if let Some(world) = world {
        payload.push(crate::live::dimensions::code(world));
    }
    let kind = if kind >= 256 {
        payload.push(kind as u8);
        201
    } else {
        kind
    };
    let mut messages = exchange_bytes(dispatch, id, kind, payload).unwrap_or_default();
    let decision = messages.pop();
    let mut portal_destination = None;
    let destination = decision.as_deref().and_then(|text| {
        if matches!(kind, 13..=15 | 59 | 201)
            && let Some(rest) = text.strip_prefix("world ")
        {
            let (code, pos) = rest.split_once(' ')?;
            portal_destination = Some(match code {
                "0" => BuiltinDimension::Overworld,
                "1" => BuiltinDimension::Nether,
                "2" => BuiltinDimension::End,
                _ => return None,
            });
            read(pos)
        } else {
            read(text)
        }
    });
    ControlReply {
        cancelled: destination.is_none() && decision.as_deref() != Some("allow"),
        portal_destination,
        destination,
        messages,
        ..Default::default()
    }
}

pub(super) fn portal(
    dispatch: Dispatch,
    id: i32,
    from: BuiltinDimension,
    to: BuiltinDimension,
    mounted: &[BuiltinDimension],
    post: bool,
    end: bool,
) -> ControlReply {
    use crate::live::dimensions::code;
    let mask = mounted
        .iter()
        .fold(0, |bits, &world| bits | (1 << code(world)));
    // A listener may redirect either portal to another mounted dimension.
    // Keep the portal kind independent of the eventual destination.
    let payload = vec![code(from), code(to), mask | (u8::from(end) << 7)];
    let mut messages =
        exchange_bytes(dispatch, id, if post { 80 } else { 79 }, payload).unwrap_or_default();
    let decision = messages.pop();
    let target = decision
        .as_deref()
        .and_then(|s| s.strip_prefix("world "))
        .and_then(|id| mounted.iter().copied().find(|d| d.id() == id));
    ControlReply {
        cancelled: !post && target.is_none(),
        portal_destination: target.filter(|&d| !post && d != to),
        messages,
        ..Default::default()
    }
}

pub(super) fn set_spawn(
    dispatch: Dispatch,
    id: i32,
    point: RespawnConfig,
    cause: SpawnChangeCause,
    notify: bool,
) -> ControlReply {
    let mut payload = Vec::with_capacity(23);
    for axis in point.pos {
        payload.extend(axis.to_be_bytes());
    }
    for angle in point.rotation {
        payload.extend(angle.to_be_bytes());
    }
    payload.extend([
        match cause {
            SpawnChangeCause::Bed => 0,
            SpawnChangeCause::Reset => 1,
            SpawnChangeCause::Command => 2,
            SpawnChangeCause::Anchor => 3,
        },
        u8::from(cause != SpawnChangeCause::Reset && point.forced),
        u8::from(notify),
    ]);
    let mut messages = exchange_bytes(dispatch, id, 38, payload).unwrap_or_default();
    let decision = messages.pop();
    let mut reply = ControlReply {
        messages,
        ..Default::default()
    };
    if decision.as_deref() == Some("null") {
        reply.spawn_notify = Some(false);
    } else if let Some((point, notify)) = decision
        .as_deref()
        .and_then(|line| read_spawn(line, &point.dimension))
    {
        reply.spawn = Some(point);
        reply.spawn_notify = Some(notify);
    } else {
        reply.cancelled = true;
    }
    reply
}

fn read_spawn(text: &str, dimension: &str) -> Option<(RespawnConfig, bool)> {
    let mut parts = text.strip_prefix("spawn ")?.split(' ');
    let mut next = || parts.next()?.parse().ok();
    let pos = [next()?, next()?, next()?];
    let rotation = [parts.next()?.parse().ok()?, parts.next()?.parse().ok()?];
    let forced = parts.next()?.parse().ok()?;
    let notify = parts.next()?.parse().ok()?;
    let point = RespawnConfig {
        dimension: dimension.into(),
        pos,
        rotation,
        forced,
    };
    parts.next().is_none().then_some((point, notify))
}

pub(crate) fn read(text: &str) -> Option<PlayerLocation> {
    let mut parts = text.strip_prefix("to ")?.split(' ');
    let next = |word: &str| word.parse::<f64>().ok().filter(|n| n.is_finite());
    let angle = |word: &str| word.parse::<f32>().ok().filter(|n| n.is_finite());
    let pos = [
        next(parts.next()?)?,
        next(parts.next()?)?,
        next(parts.next()?)?,
    ];
    let rotation = [angle(parts.next()?)?, angle(parts.next()?)?];
    parts
        .next()
        .is_none()
        .then_some(PlayerLocation { pos, rotation })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{controls, rustolia_command_read, rustolia_command_write};
    use rustolia::play::PlayerControl;

    #[test]
    fn pearl_teleport_uses_its_own_cause_and_accepts_a_redirect_or_veto() {
        extern "C" fn dispatch(id: i32, action: i32, length: i32) -> i32 {
            if action != 59
                || length != 64
                || rustolia_command_read(0) != 40.5_f64.to_bits() as i64
                || rustolia_command_read(32) != 49.5_f64.to_bits() as i64
                || rustolia_command_read(24) != rustolia_command_read(56)
            {
                return 0;
            }
            if id == 1 {
                rustolia_command_write(i64::from_be_bytes(*b"to 4 5 6"), 8);
                rustolia_command_write(i64::from_be_bytes(*b" 90 -15\0"), 7);
            } else {
                rustolia_command_write(i64::from_be_bytes(*b"cancel\0\0"), 6);
            }
            rustolia_command_write(0, 0);
            1
        }
        let send = controls(dispatch);
        let from = PlayerLocation {
            pos: [40.5, 64., 40.5],
            rotation: [30., 0.],
        };
        let event = || PlayerControl::Teleport {
            from,
            to: PlayerLocation {
                pos: [49.5, 64., 40.5],
                ..from
            },
            cause: rustolia::play::TeleportCause::EnderPearl,
        };
        let reply = send(1, event());
        assert!(!reply.cancelled);
        assert_eq!(
            reply.destination,
            Some(PlayerLocation {
                pos: [4., 5., 6.],
                rotation: [90., -15.]
            })
        );
        assert!(send(2, event()).cancelled);
    }

    #[test]
    fn end_portal_contact_transfer_and_credits_keep_distinct_decisions() {
        use BuiltinDimension::{End, Overworld};
        extern "C" fn dispatch(_: i32, action: i32, length: i32) -> i32 {
            let first = rustolia_command_read(0).to_be_bytes();
            let answer: &[u8] = match (action, length) {
                (81, 13) if rustolia_command_read(12).to_be_bytes()[0] == 0 => b"allow",
                (81, 13) if rustolia_command_read(12).to_be_bytes()[0] == 1 => b"cancel",
                (79, 3) if first[..3] == [0, 2, 0x85] => b"world minecraft:overworld",
                (82, 1) if first[0] == 1 => b"hide",
                (82, 1) if first[0] == 0 => b"show",
                _ => return 0,
            };
            for part in answer.chunks(8) {
                let mut bytes = [0; 8];
                bytes[..part.len()].copy_from_slice(part);
                rustolia_command_write(i64::from_be_bytes(bytes), part.len() as i32);
            }
            rustolia_command_write(0, 0);
            1
        }
        let send = controls(dispatch);
        assert!(!send(1, PlayerControl::EndPortalInside([1, 60, 4])).cancelled);
        assert!(send(1, PlayerControl::EndPortalEnter([1, 60, 4])).cancelled);
        let transfer = PlayerControl::EndPortalTransfer {
            from: Overworld,
            to: End,
            mounted: [Overworld, End].into(),
        };
        assert_eq!(send(1, transfer).portal_destination, Some(Overworld));
        for show in [false, true] {
            assert_eq!(
                send(1, PlayerControl::ViewEndCredits { show }).show_credits,
                Some(!show)
            );
        }
    }

    #[test]
    fn portal_redirect_must_be_mounted_and_post_is_observational() {
        use BuiltinDimension::{End, Nether, Overworld};
        extern "C" fn dispatch(_: i32, action: i32, length: i32) -> i32 {
            if length != 3 || rustolia_command_read(0).to_be_bytes()[..2] != [0, 1] {
                return 0;
            }
            if action == 79 {
                for part in b"world minecraft:the_end".chunks(8) {
                    let mut bytes = [0; 8];
                    bytes[..part.len()].copy_from_slice(part);
                    rustolia_command_write(i64::from_be_bytes(bytes), part.len() as i32);
                }
            } else if action == 80 {
                rustolia_command_write(i64::from_be_bytes(*b"cancel\0\0"), 6);
            } else {
                return 0;
            }
            rustolia_command_write(0, 0);
            1
        }
        let call = |worlds: &[BuiltinDimension], post| {
            portal(dispatch, 5, Overworld, Nether, worlds, post, false)
        };
        assert!(call(&[Overworld, Nether], false).cancelled);
        assert_eq!(
            call(&[Overworld, Nether, End], false).portal_destination,
            Some(End)
        );
        assert!(!call(&[Overworld, Nether], true).cancelled);
    }

    #[test]
    fn anchor_redirect_preserves_the_session_dimension() {
        extern "C" fn dispatch(_: i32, action: i32, length: i32) -> i32 {
            if action != 38
                || length != 23
                || rustolia_command_read(20).to_be_bytes()[..3] != [3, 0, 1]
            {
                return 0;
            }
            for part in b"spawn -2 64 1 0 0 false true".chunks(8) {
                let mut bytes = [0; 8];
                bytes[..part.len()].copy_from_slice(part);
                rustolia_command_write(i64::from_be_bytes(bytes), part.len() as i32);
            }
            rustolia_command_write(0, 0);
            1
        }
        let mut point = RespawnConfig {
            dimension: "minecraft:the_nether".into(),
            pos: [1, 64, 1],
            rotation: [0.; 2],
            forced: false,
        };
        let reply = controls(dispatch)(
            1,
            PlayerControl::SetSpawn {
                point: point.clone(),
                cause: SpawnChangeCause::Anchor,
                notify: true,
            },
        );
        point.pos[0] = -2;
        assert_eq!(reply.spawn, Some(point));
        assert_eq!(reply.spawn_notify, Some(true));
    }

    #[test]
    fn respawn_source_follows_the_original_location_on_both_callbacks() {
        extern "C" fn dispatch(id: i32, action: i32, length: i32) -> i32 {
            let source = rustolia_command_read(32).to_be_bytes()[0];
            if length != 33
                || rustolia_command_read(0) != 40.5_f64.to_bits() as i64
                || id != 10 * action + i32::from(source)
                || rustolia_command_write(i64::from_be_bytes(*b"allow\0\0\0"), 5) != 0
                || rustolia_command_write(0, 0) != 0
            {
                return 0;
            }
            1
        }
        let send = controls(dispatch);
        let spawn = PlayerLocation {
            pos: [40.5, 64., 40.5],
            rotation: [90., 0.],
        };
        for (code, source) in [
            (0, RespawnSource::World),
            (1, RespawnSource::Bed),
            (2, RespawnSource::Missing),
            (3, RespawnSource::Anchor),
        ] {
            for alive in [false, true] {
                let reason = i32::from(alive) << 7;
                let dimension = BuiltinDimension::Nether;
                let pre = PlayerControl::Respawn {
                    spawn,
                    source,
                    alive,
                    dimension,
                };
                let post = PlayerControl::PostRespawn {
                    spawn,
                    source,
                    alive,
                };
                assert!(!send(290 + code + reason + 4, pre).cancelled);
                assert!(!send(300 + code + reason, post).cancelled);
            }
        }
    }

    #[test]
    fn location_layout_and_malformed_replies() {
        assert_eq!(size_of::<Position>(), 48);
        assert_eq!(std::mem::offset_of!(Position, eye), 32);
        assert_eq!(std::mem::offset_of!(Position, state), 40);
        assert_eq!(read("to 32.5 64 -5 -7 12").unwrap().rotation, [-7., 12.]);
        for bad in [
            "cancel",
            "to NaN 64 -5 -7 12",
            "to 1 2 3 4",
            "to 1 2 3 4 5 6",
            "to 0 64 0 1e56 0",
        ] {
            assert_eq!(read(bad), None);
        }
    }
}
