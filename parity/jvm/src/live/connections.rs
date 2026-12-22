//! Read client settings and spectator targets from one login snapshot.
//! The foreign caller never borrows packet storage or holds a roster lock.
use super::{ffi, live_access, write_mob};
use crate::components::Transfer;
use rustolia::protocol::online::LoginCookies;
use std::cell::RefCell;
use std::net::IpAddr;

thread_local! {
    static INPUT: Transfer = const { Transfer::new() };
    static PAYLOAD: Transfer = const { Transfer::new() };
    static OUTPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

fn snapshot(id: i32, mode: i32) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    if mode == 3 {
        let (key, value) = LoginCookies::get(id)?.next_response().ok()?;
        data.extend(u16::try_from(key.len()).ok()?.to_be_bytes());
        data.extend(key.as_bytes());
        data.push(u8::from(value.is_some()));
        data.extend(value.unwrap_or_default());
        return Some(data);
    }
    let live = live_access()?;
    match mode {
        10..=12 => {
            let world = live.dimension(mode - 10)?;
            if id == 0 {
                for (id, center, active) in world.raid_registry() {
                    data.extend(id.to_be_bytes());
                    for axis in center {
                        data.extend(axis.to_be_bytes());
                    }
                    data.push(u8::from(active));
                }
            } else {
                let (header, members) = world.raid_snapshot(id)?;
                data = header;
                data.extend(u16::try_from(members.len()).ok()?.to_be_bytes());
                for (actor, mob, wave, leader) in members {
                    data.extend(wave.to_be_bytes());
                    data.push(u8::from(leader));
                    data.extend(actor.to_be_bytes());
                    super::animals::write_mob(
                        &live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health,
                    )?;
                }
            }
        }
        0 => {
            let info = live.players.connection_info(id)?;
            match info.remote.ip() {
                IpAddr::V4(ip) => {
                    data.push(4);
                    data.extend(ip.octets());
                }
                IpAddr::V6(ip) => {
                    data.push(16);
                    data.extend(ip.octets());
                }
            }
            data.extend(info.remote.port().to_be_bytes());
            data.extend(info.port.to_be_bytes());
            data.extend(info.protocol.to_be_bytes());
            data.extend(info.latency.to_be_bytes());
            data.extend(info.view_distance.to_be_bytes());
            data.extend([
                u8::from(info.transferred),
                u8::try_from(info.chat_visibility).ok()?,
                u8::from(info.chat_colors),
                info.skin_parts,
                u8::try_from(info.main_hand).ok()?,
                u8::from(info.text_filtering),
                u8::from(info.allow_listing),
                u8::try_from(info.particles).ok()?,
            ]);
            for value in [info.locale, info.host] {
                data.extend(u16::try_from(value.len()).ok()?.to_be_bytes());
                data.extend(value.as_bytes());
            }
        }
        1 => {
            let (target, actor) = live.players.spectator_target(id)?;
            data.push(if actor.is_some() { 2 } else { 1 });
            data.extend(target.to_be_bytes());
            if let Some(mob) = actor {
                write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
            }
        }
        2 => data = live.players.client_brand(id)?.into_bytes(),
        _ => return None,
    }
    Some(data)
}

// SAFETY: A negative offset captures one immutable response. Each subsequent
// scalar read copies the next word and the last read drops the snapshot.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_client_info(id: i32, mode: i32, offset: i32) -> i64 {
    std::panic::catch_unwind(|| {
        if mode == 4 {
            return crate::login::cookie_session().map(i64::from);
        }
        if offset < 0 {
            let data = snapshot(id, mode)?;
            let length = i64::try_from(data.len()).ok()?;
            OUTPUT.set(data);
            return Some(length);
        }
        OUTPUT.with_borrow_mut(|data| {
            let remaining = data.get(offset as usize..)?;
            let count = remaining.len().min(8);
            let mut word = [0; 8];
            word[..count].copy_from_slice(&remaining[..count]);
            if count == remaining.len() {
                *data = Vec::new();
            }
            Some(i64::from_be_bytes(word))
        })
    })
    .ok()
    .flatten()
    .unwrap_or(-1)
}

// SAFETY: Both IDs are validated by the receiving player's mailbox.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_spectator_target(id: i32, target: i32) -> i32 {
    ffi(|| {
        let target = (target > 0 && target != id).then_some(target);
        Some(i32::from(
            live_access()?.players.set_spectator_target(id, target),
        ))
    })
}

// SAFETY: All bytes are copied in bounded scalar words. The final, empty
// word commits a UTF-8 host to the same player's connection.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_transfer_server(
    id: i32,
    port: i32,
    offset: i32,
    word: i64,
    count: i32,
) -> i32 {
    ffi(|| {
        let bytes = INPUT.with(|input| input.accept(id, port, offset, word, count, 32767 * 3))?;
        let Some(bytes) = bytes else { return Some(1) };
        let host = std::str::from_utf8(&bytes).ok()?;
        let port = u16::try_from(port).ok()?;
        Some(i32::from(
            live_access()?.players.transfer_server(id, host, port),
        ))
    })
}

// SAFETY: Names and payloads are owned copies, never borrowed native addresses.
// Clientbound plugin messages carry at most 1 MiB in addition to the key.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_custom_payload(
    id: i32,
    mode: i32,
    offset: i32,
    word: i64,
    count: i32,
) -> i32 {
    ffi(|| {
        let limit = 4
            + 32767 * 3
            + match mode {
                0 => 1024 * 1024,
                1 => 0,
                2 => 5120,
                3 | 4 | 6 | 10..=12 => 1024 * 1024,
                5 => 2,
                7..=9 => 0,
                _ => return None,
            };
        let bytes = PAYLOAD.with(|input| input.accept(id, mode, offset, word, count, limit))?;
        let Some(bytes) = bytes else { return Some(1) };
        let size = u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
        let name = std::str::from_utf8(bytes.get(4..4 + size)?).ok()?;
        let body = bytes.get(4 + size..)?;
        if mode == 8 && body.is_empty() {
            return Some(i32::from(LoginCookies::get(id)?.request(name).is_ok()));
        }
        if mode == 9 && name.is_empty() && body.is_empty() {
            return Some(i32::from(LoginCookies::get(id)?.callback_complete()));
        }
        let live = live_access()?;
        let success = match mode {
            10..=12 if name.is_empty() && body.len() <= 1024 * 1024 => {
                live.dimension(mode - 10)?.edit_raid(id, body).is_some()
            }
            0 if body.len() <= 1024 * 1024 => live.players.send_payload(id, name, body),
            1 if body.is_empty() => live.players.request_cookie(id, name),
            2 if body.len() <= 5120 => live.players.store_cookie(id, name, body),
            3 if name.is_empty() => live.players.send_server_links(id, body),
            4 if name.is_empty() => live.players.send_report_details(id, body),
            5 => live.players.configuration_transfer(
                id,
                name,
                u16::from_be_bytes(body.try_into().ok()?),
            ),
            6 if name.is_empty() => live.players.configuration_disconnect(id, body),
            7 if name.is_empty() && body.is_empty() => live.players.configuration_clear_chat(id),
            _ => return None,
        };
        Some(i32::from(success))
    })
}
