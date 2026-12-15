//! Commands send mutable center and extent proposals outside the border
//! journal lock. Plugin API edits pass through the same Java event path.
use super::{dimensions, ffi, live_access};
use crate::commands::{Dispatch, exchange_bytes};
use rustolia::play::{BorderEdit, BorderEvent, BorderEvents};
use std::sync::Arc;

pub(super) fn provider(dispatch: Dispatch) -> BorderEvents {
    Arc::new(move |world, change| {
        let mut data = vec![dimensions::code(world)];
        match change {
            BorderEvent::Center { old, new } => {
                data.push(0);
                for value in old.into_iter().chain(new) {
                    data.extend(value.to_be_bytes());
                }
            }
            BorderEvent::Bounds {
                from,
                target,
                ticks,
            }
            | BorderEvent::Finished {
                from,
                target,
                ticks,
            } => {
                data.push(if matches!(change, BorderEvent::Finished { .. }) {
                    2
                } else {
                    1
                });
                data.extend(from.to_be_bytes());
                data.extend(target.to_be_bytes());
                data.extend(ticks.to_be_bytes());
            }
        }
        let result = exchange_bytes(dispatch, -1, 216, data)?;
        let [line] = result.as_slice() else {
            return None;
        };
        let mut fields = line.split_ascii_whitespace();
        let edit = match change {
            BorderEvent::Center { .. } if fields.next()? == "center" => {
                BorderEdit::Center([fields.next()?.parse().ok()?, fields.next()?.parse().ok()?])
            }
            BorderEvent::Bounds { from, .. } if fields.next()? == "bounds" => BorderEdit::Bounds {
                from,
                target: fields.next()?.parse().ok()?,
                ticks: fields.next()?.parse().ok()?,
                timed: fields.next()?.parse().ok()?,
            },
            _ => return None,
        };
        fields.next().is_none().then_some(edit)
    })
}

#[repr(C)]
#[derive(Default)]
pub struct Border {
    x: f64,
    z: f64,
    size: f64,
    damage: f64,
    buffer: f64,
    warning: i32,
    distance: i32,
    limit: i32,
    valid: i32,
}

// SAFETY: The FFM result is an owned aggregate containing only scalars.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_world_border(world: i32) -> Border {
    std::panic::catch_unwind(|| {
        let (state, limit) = live_access()?.dimension(world)?.world_border()?;
        Some(Border {
            x: state.center_x,
            z: state.center_z,
            size: state.size,
            damage: state.damage_per_block,
            buffer: state.safe_zone,
            warning: state.warning_time,
            distance: state.warning_blocks,
            limit,
            valid: 1,
        })
    })
    .ok()
    .flatten()
    .unwrap_or_default()
}

// SAFETY: Inputs and result are all scalars. Owner validation and commits
// are performed by the same level handle that supplied the snapshot.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_set_world_border(
    world: i32,
    field: i32,
    first: f64,
    second: f64,
    value: i64,
) -> i32 {
    ffi(|| {
        let change = match field {
            0 => BorderEdit::Center([first, second]),
            1 | 2 if (0..=i64::from(i32::MAX)).contains(&value) => BorderEdit::Bounds {
                from: first,
                target: second,
                ticks: value,
                timed: field == 2,
            },
            3 => BorderEdit::Damage(first),
            4 => BorderEdit::Buffer(first),
            5 => BorderEdit::WarningTime(i32::try_from(value).ok()?),
            6 => BorderEdit::WarningDistance(i32::try_from(value).ok()?),
            _ => return None,
        };
        Some(i32::from(
            live_access()?.dimension(world)?.apply_border(change),
        ))
    })
}

// SAFETY: Border listeners copy their scalar packet data. The listener does
// not lend a Java border or mutate the world's authoritative boundary.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_client_border(
    id: i32,
    action: u32,
    x: f64,
    z: f64,
    size: f64,
    target: f64,
    ticks: i64,
    warning: i32,
    distance: i32,
) -> i32 {
    ffi(|| {
        if ![x, z, size, target].into_iter().all(f64::is_finite) {
            return None;
        }
        live_access()?.players.client_border(
            id,
            action,
            rustolia::level::BorderState {
                center_x: x,
                center_z: z,
                size,
                lerp_target: target,
                lerp_time: ticks,
                warning_time: warning,
                warning_blocks: distance,
                damage_per_block: 0.,
                safe_zone: 0.,
            },
        )?;
        Some(1)
    })
}

// SAFETY: Only login IDs, time offsets and weather/clock modes cross the ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_client_environment(id: i32, mode: i32, offset: i64) -> i32 {
    ffi(|| {
        let live = live_access()?;
        match mode {
            0 | 1 => live.players.client_time(id, offset, mode == 1)?,
            2 => live.players.client_weather(id, None)?,
            3 | 4 => live.players.client_weather(id, Some(mode == 4))?,
            _ => return None,
        }
        Some(1)
    })
}
