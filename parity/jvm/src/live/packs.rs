//! Player resource packs, with one packet bundle for an Adventure request.
//! NBT components are length-delimited and validated by the play encoder.
use super::{ffi, live_access};
use crate::components::Transfer;
use rustolia::nbt::{Tag, read_network};

thread_local! {
    static PACKS: Transfer = const { Transfer::new() };
}

fn take<'a>(source: &mut &'a [u8], length: usize) -> Option<&'a [u8]> {
    let (value, rest) = source.split_at_checked(length)?;
    *source = rest;
    Some(value)
}

fn field<'a>(source: &mut &'a [u8]) -> Option<&'a [u8]> {
    let length = u32::from_be_bytes(take(source, 4)?.try_into().ok()?) as usize;
    take(source, length)
}

type Push = ([u8; 16], String, String, bool, Option<Vec<u8>>);

fn push(source: &mut &[u8]) -> Option<Push> {
    let uuid = take(source, 16)?.try_into().ok()?;
    let required = match take(source, 1)? {
        [0] => false,
        [1] => true,
        _ => return None,
    };
    let url = std::str::from_utf8(field(source)?).ok()?.to_owned();
    let hash = std::str::from_utf8(field(source)?).ok()?.to_owned();
    let prompt = field(source)?;
    let prompt = if prompt.is_empty() {
        None
    } else {
        match read_network(prompt, Default::default()).ok()? {
            Tag::String(_) | Tag::Compound(_) | Tag::List(_) => Some(prompt.to_vec()),
            _ => return None,
        }
    };
    Some((uuid, url, hash, required, prompt))
}

// SAFETY: No retained pointers. All packet fields are copied from a bounded
// sequence of scalar words. Negative mode queries the most recent status.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_resource_pack(
    id: i32,
    mode: i32,
    offset: i32,
    word: i64,
    count: i32,
) -> i32 {
    ffi(|| {
        if mode == -1 {
            return live_access()?
                .players
                .resource_pack_status(id)
                .map(i32::from);
        }
        let data =
            PACKS.with(|input| input.accept(id, mode, offset, word, count, 4 * 1024 * 1024))?;
        let Some(bytes) = data else { return Some(1) };
        let mut source = bytes.as_slice();
        let live = live_access()?;
        let players = &live.players;
        let accepted = match mode {
            0 => {
                let (uuid, url, hash, required, prompt) = push(&mut source)?;
                if !source.is_empty() {
                    return None;
                }
                players.push_resource_pack(id, uuid, &url, &hash, required, prompt)
            }
            1 => {
                let uuid = if source.is_empty() {
                    None
                } else {
                    Some(source.try_into().ok()?)
                };
                players.pop_resource_pack(id, uuid)
            }
            2 => {
                let mut packs = Vec::new();
                while !source.is_empty() {
                    if packs.len() >= 4096 {
                        return None;
                    }
                    packs.push(push(&mut source)?);
                }
                players.resource_pack_bundle(id, packs, Vec::new())
            }
            3 if source.len().is_multiple_of(16) && source.len() <= 4096 * 16 => {
                let pops = source.as_chunks::<16>().0.to_vec();
                players.resource_pack_bundle(id, Vec::new(), pops)
            }
            _ => return None,
        };
        Some(i32::from(accepted))
    })
}
