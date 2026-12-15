//! Player-only visual and sound requests. These are typed requests to the
//! connection outbox, never arbitrary clientbound packet numbers.
use super::{ffi, live_access};
use crate::components::Transfer;
use rustolia::play::ClientFeedback;

thread_local! {
    static INPUT: Transfer = const { Transfer::new() };
}

fn take<const N: usize>(source: &mut &[u8]) -> Option<[u8; N]> {
    let (bytes, rest) = source.split_first_chunk()?;
    *source = rest;
    Some(*bytes)
}

fn integer(bytes: &mut &[u8]) -> Option<i32> {
    Some(i32::from_be_bytes(take(bytes)?))
}

fn float(bytes: &mut &[u8]) -> Option<f32> {
    Some(f32::from_be_bytes(take(bytes)?))
}

fn string(bytes: &[u8]) -> Option<String> {
    (bytes.len() <= 32767 && bytes.is_ascii())
        .then(|| std::str::from_utf8(bytes).ok().map(str::to_owned))?
}

// SAFETY: The return value is a packed block position or an out-of-world sentinel.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_compass(id: i32) -> i64 {
    std::panic::catch_unwind(|| live_access()?.players.compass_target(id))
        .ok()
        .flatten()
        .unwrap_or(i64::MIN)
}

// SAFETY: No pointers cross the ABI. The final empty word takes ownership of
// the assembled request before it can call into the player registry.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_feedback(
    id: i32,
    mode: i32,
    offset: i32,
    word: i64,
    count: i32,
) -> i32 {
    ffi(|| {
        let bytes = INPUT.with(|input| input.accept(id, mode, offset, word, count, 1024 * 1024))?;
        let Some(bytes) = bytes else { return Some(1) };
        let live = live_access()?;
        let mut data = bytes.as_slice();
        let update = match mode {
            0 => ClientFeedback::ActionBar(bytes),
            1 => ClientFeedback::Title(bytes),
            2 => ClientFeedback::Subtitle(bytes),
            3 if data.len() == 12 => ClientFeedback::TitleTimes([
                integer(&mut data)?,
                integer(&mut data)?,
                integer(&mut data)?,
            ]),
            4 | 5 if data.is_empty() => ClientFeedback::ClearTitle { reset: mode == 5 },
            6 if data.len() == 24 => ClientFeedback::Compass {
                dimension: live.dimension(integer(&mut data)?)?.dimension(),
                pos: [
                    integer(&mut data)?,
                    integer(&mut data)?,
                    integer(&mut data)?,
                ],
                rotation: [float(&mut data)?, float(&mut data)?],
            },
            7 if data.len() == 12 => ClientFeedback::Experience {
                progress: float(&mut data)?,
                level: integer(&mut data)?,
                total: integer(&mut data)?,
            },
            8 | 9 => {
                let [category, direct] = take(&mut data)?;
                let volume = float(&mut data)?;
                let pitch = float(&mut data)?;
                let seed = i64::from_be_bytes(take(&mut data)?);
                let mut pos = [0.; 3];
                let entity = if mode == 9 {
                    Some(integer(&mut data)?)
                } else {
                    for coordinate in &mut pos {
                        *coordinate = f64::from_be_bytes(take(&mut data)?);
                    }
                    None
                };
                let key = string(data)?;
                let registered = match direct {
                    0 => live.registry.id("minecraft:sound_event", &key),
                    1 => None,
                    _ => return None,
                };
                ClientFeedback::Sound {
                    key,
                    registered,
                    category,
                    pos,
                    entity,
                    volume,
                    pitch,
                    seed,
                }
            }
            10 => {
                let [category] = take(&mut data)?;
                ClientFeedback::StopSound {
                    key: if data.is_empty() {
                        None
                    } else {
                        Some(string(data)?)
                    },
                    category: (category != u8::MAX).then_some(category),
                }
            }
            11 if data.is_empty() => ClientFeedback::DemoScreen,
            _ => return None,
        };
        Some(i32::from(live.players.client_feedback(id, update)))
    })
}
