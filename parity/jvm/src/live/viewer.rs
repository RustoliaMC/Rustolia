//! Typed, bounded viewer requests. Packet ids and framing are native.
use super::{ffi, live_access};
use crate::components::Transfer;
use rustolia::level::BuiltinDimension;
use rustolia::play::ViewerChange;

thread_local! {
    static REQUEST: Transfer = const { Transfer::new() };
    static BOARD_REPLY: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn take<const N: usize>(bytes: &mut &[u8]) -> Option<[u8; N]> {
    let (first, rest) = bytes.split_first_chunk()?;
    *bytes = rest;
    Some(*first)
}

fn integer(bytes: &mut &[u8]) -> Option<i32> {
    Some(i32::from_be_bytes(take(bytes)?))
}

fn block_changes(mut bytes: &[u8]) -> Option<ViewerChange> {
    let dimension = match integer(&mut bytes)? {
        0 => BuiltinDimension::Overworld,
        1 => BuiltinDimension::Nether,
        2 => BuiltinDimension::End,
        _ => return None,
    };
    let records = bytes.as_chunks::<16>();
    if !records.1.is_empty() || !(1..=4096).contains(&records.0.len()) {
        return None;
    }
    let changes = records
        .0
        .iter()
        .map(|record| {
            let [x, y, z, state] = record.as_chunks::<4>().0 else {
                unreachable!("a block record has four words")
            };
            (
                [
                    i32::from_be_bytes(*x),
                    i32::from_be_bytes(*y),
                    i32::from_be_bytes(*z),
                ],
                u32::from_be_bytes(*state),
            )
        })
        .collect();
    Some(ViewerChange::Blocks { dimension, changes })
}

fn decode(mode: i32, mut bytes: &[u8]) -> Option<ViewerChange> {
    match mode {
        5 if bytes.len() == 8 => {
            return Some(ViewerChange::Hurt {
                entity: integer(&mut bytes)?,
                yaw: f32::from_be_bytes(take(&mut bytes)?),
            });
        }
        6 if bytes.len() == 5 => {
            return Some(ViewerChange::EntityEffect {
                entity: integer(&mut bytes)?,
                effect: take::<1>(&mut bytes)?[0],
            });
        }
        7 if bytes.len() == 1 => {
            return Some(ViewerChange::ElderGuardian {
                silent: bytes[0] != 0,
            });
        }
        9 if bytes.len() == 8 || bytes.len() == 14 => {
            let entity = integer(&mut bytes)?;
            let effect = u32::from_be_bytes(take(&mut bytes)?);
            let details = if bytes.is_empty() {
                None
            } else {
                let duration = integer(&mut bytes)?;
                let [amplifier, flags] = take(&mut bytes)?;
                Some(rustolia::effects::Details {
                    duration,
                    amplifier,
                    ambient: flags & 1 != 0,
                    visible: flags & 2 != 0,
                    icon: flags & 4 != 0,
                })
            };
            return Some(ViewerChange::Potion {
                entity,
                effect,
                details,
            });
        }
        10 => {
            let mut center = [0.; 3];
            for axis in &mut center {
                *axis = f64::from_be_bytes(take(&mut bytes)?);
            }
            let mut motion = [0.; 6];
            for axis in &mut motion {
                *axis = f32::from_be_bytes(take(&mut bytes)?);
            }
            let count = integer(&mut bytes)?;
            let [force, randomization] = take(&mut bytes)?;
            return Some(ViewerChange::Particle {
                options: bytes.to_vec(),
                center,
                motion,
                force: force != 0,
                count,
                randomization,
            });
        }
        20 | 21 => {
            return Some(ViewerChange::Message {
                component: bytes.to_vec(),
                overlay: mode == 21,
            });
        }
        22 if bytes.first() == Some(&5) => {
            bytes = &bytes[1..];
            let kind = u32::try_from(integer(&mut bytes)?).ok()?;
            let [target] = take(&mut bytes)?;
            return Some(ViewerChange::BoundMessage {
                kind,
                target: target != 0,
                components: bytes.to_vec(),
            });
        }
        23 => return ViewerChange::boss_event(bytes),
        24..=28 => return ViewerChange::scoreboard(mode, bytes),
        29 => return block_changes(bytes),
        _ => {}
    }
    if mode == 4 {
        let entity = integer(&mut bytes)?;
        let mut slots = Vec::new();
        while !bytes.is_empty() {
            if slots.len() == 8 {
                return None;
            }
            let [slot] = take(&mut bytes)?;
            let len = usize::try_from(integer(&mut bytes)?).ok()?;
            let (stack, rest) = bytes.split_at_checked(len)?;
            slots.push((slot, stack.to_vec()));
            bytes = rest;
        }
        return Some(ViewerChange::Equipment { entity, slots });
    }
    let pos = [
        integer(&mut bytes)?,
        integer(&mut bytes)?,
        integer(&mut bytes)?,
    ];
    match mode {
        0 if bytes.len() == 4 => Some(ViewerChange::Block {
            pos,
            state: u32::from_be_bytes(take(&mut bytes)?),
        }),
        1 if bytes.len() <= 6 * 4096 => {
            let mut changes = Vec::with_capacity(bytes.len() / 6);
            while !bytes.is_empty() {
                let local = u16::from_be_bytes(take(&mut bytes)?);
                let state = u32::from_be_bytes(take(&mut bytes)?);
                changes.push((local, state));
            }
            Some(ViewerChange::Section {
                section: pos,
                changes,
            })
        }
        2 => Some(ViewerChange::Tile {
            pos,
            kind: u32::from_be_bytes(take(&mut bytes)?),
            tag: bytes.to_vec(),
        }),
        8 if bytes.len() == 8 => Some(ViewerChange::LevelEvent {
            pos,
            event: integer(&mut bytes)?,
            value: integer(&mut bytes)?,
        }),
        3 if bytes.len() == 8 => Some(ViewerChange::Damage {
            pos,
            source: integer(&mut bytes)?,
            progress: f32::from_be_bytes(take(&mut bytes)?),
        }),
        _ => None,
    }
}

// SAFETY: the caller passes only scalar words. The empty word ends one
// complete request, validated before accessing the player's outbound queue.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_view_change(
    id: i32,
    mode: i32,
    offset: i32,
    word: i64,
    count: i32,
) -> i32 {
    ffi(|| {
        // Read requests return a byte length, then big-endian scalar words.
        // The Java caller consumes the snapshot on this same thread.
        if matches!(mode, 30 | 31) {
            if offset == -1 {
                let live = live_access()?;
                let board = live.rules[0].as_ref()?;
                let bytes = if mode == 30 {
                    board.scoreboard_snapshot(id)?
                } else {
                    board.scoreboard_awards()?
                };
                let length = i32::try_from(bytes.len()).ok()?;
                BOARD_REPLY.with(|reply| reply.replace(bytes));
                return Some(length);
            }
            return BOARD_REPLY.with(|reply| {
                let mut bytes = reply.borrow_mut();
                let tail = bytes.get(usize::try_from(offset).ok()?..)?;
                let mut word = [0; 4];
                let n = tail.len().min(4);
                word[..n].copy_from_slice(&tail[..n]);
                if tail.len() <= 4 {
                    *bytes = Vec::new();
                }
                Some(i32::from_be_bytes(word))
            });
        }
        if mode == 33 {
            return Some(i32::from(live_access()?.players.assign_scoreboard(id, word != 0)));
        }
        let bytes =
            REQUEST.with(|input| input.accept(id, mode, offset, word, count, 1024 * 1024))?;
        let Some(bytes) = bytes else { return Some(1) };
        let live = live_access()?;
        if mode == 32 {
            let (version, visible) = live.rules[0].as_ref()?.edit_scoreboard(id, &bytes)?;
            if let Some(end) = visible {
                live.players.queue_scoreboard(end);
            }
            return Some(version);
        }
        if mode == 34 {
            live.rules[0].as_ref()?.scoreboard_criteria(std::str::from_utf8(&bytes).ok()?, id != 0)?;
            return Some(1);
        }
        let change = decode(mode, &bytes)?;
        Some(i32::from(live.players.send_view_change(
            id,
            &live.registry,
            change,
        )))
    })
}
