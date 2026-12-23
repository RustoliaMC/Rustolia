//! A value-only player status and bounded, request-local stack bytes. The
//! game retains ownership of each slot. No Java object aliases the inventory.
use crate::plugins::{ffi, live_access};
use rustolia::play::EnderSnapshot;
use std::cell::RefCell;

use super::LiveAccess;

#[repr(C)]
#[derive(Default)]
pub struct Status {
    health: f32,
    food: i32,
    saturation: f32,
    exhaustion: f32,
    fall_distance: f32,
    pub(crate) progress: f32,
    pub(crate) level: i32,
    pub(crate) total: i32,
    pub(crate) needed: i32,
    seed: i32,
    pub(crate) selected: i32,
    max_health: f32,
    xp_delay: i32,
}

impl From<rustolia::play::PlayerDetails> for Status {
    fn from(view: rustolia::play::PlayerDetails) -> Self {
        let life = view.vitals;
        let xp = view.experience;
        let max_health = view.max_health;
        Self {
            health: life.health.clamp(0., max_health),
            food: life.food,
            saturation: life.saturation,
            exhaustion: life.exhaustion,
            fall_distance: life.fall_distance as f32,
            progress: xp.progress,
            level: xp.level,
            total: xp.total,
            needed: xp.needed(),
            seed: xp.seed,
            selected: view.selected as i32,
            max_health,
            xp_delay: view.xp_delay,
        }
    }
}

// SAFETY: this library owns this symbol and accepts only primitive values.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_edit_experience(id: i32, kind: i32, value: i32) -> i32 {
    use rustolia::play::ExperienceEdit;
    ffi(|| {
        let edit = match kind {
            0 => {
                let progress = f32::from_bits(value as u32);
                if !(0.0..=1.0).contains(&progress) {
                    return Some(-3);
                }
                ExperienceEdit::Progress(progress)
            }
            1..=3 if value < 0 => return Some(-3),
            1 => ExperienceEdit::Level(value),
            2 => ExperienceEdit::Total(value),
            3 => ExperienceEdit::Points(value),
            4 => ExperienceEdit::Give(value),
            5 => ExperienceEdit::Levels(value),
            6 => ExperienceEdit::Cooldown(value),
            _ => return None,
        };
        let players = &live_access()?.players;
        players.dimension(id)?;
        if !players.owns_entity(id) {
            return Some(-2);
        }
        Some(i32::from(players.edit_experience(id, edit)))
    })
}

// A cancelled deep sleep reaches i32::MIN, so use a wider error sentinel.
// SAFETY: this library owns this symbol and returns an integer by value.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_sleep_ticks(id: i32) -> i64 {
    std::panic::catch_unwind(|| Some(i64::from(live_access()?.players.details(id)?.sleep_ticks)))
        .ok()
        .flatten()
        .unwrap_or(i64::MIN)
}

// SAFETY: this library owns this symbol and returns a C struct by value.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_player_status(id: i32) -> Status {
    std::panic::catch_unwind(|| live_access()?.players.details(id).map(Status::from))
        .ok()
        .flatten()
        .unwrap_or(Status {
            selected: -1,
            ..Status::default()
        })
}

struct PendingMend {
    owner: i32,
    slot: usize,
    item: rustolia::player_data::Item,
    replacement: Vec<u8>,
}

thread_local! {
    // A listener may recursively invoke applyMending. Never hold this
    // borrow or a native owner lock across an upcall.
    static MENDS: RefCell<Vec<PendingMend>> = const { RefCell::new(Vec::new()) };
    static REPLY: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

// SAFETY: the bridge supplies only primitive values. A successful prepare
// always pairs with a commit or discard on this callback thread.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_mend(id: i32, slot: i32, value: i32) -> i32 {
    ffi(|| {
        if slot == -1 {
            let live = live_access()?;
            let index = live.players.mending_slot(id, u32::try_from(value).ok()?)?;
            let item = live.players.details(id)?.inventory[index].clone()?;
            MENDS.with_borrow_mut(|pending| pending.push(PendingMend { owner: id, slot: index, item, replacement: Vec::new() }));
            return i32::try_from(index).ok();
        }
        // The host streams the length-delimited stack through the existing
        // primitive ABI. The negative slot records the word's byte count.
        if (-6..=-3).contains(&slot) {
            return MENDS.with_borrow_mut(|pending| {
                let mend = pending.last_mut().filter(|mend| mend.owner == id)?;
                let bytes = &value.to_be_bytes()[..(-slot - 2) as usize];
                if mend.replacement.len() + bytes.len() > LIMIT {
                    return None;
                }
                mend.replacement.extend_from_slice(bytes);
                Some(1)
            });
        }
        let mend = MENDS.with_borrow_mut(|pending| {
            (pending.last()?.owner == id).then(|| pending.pop()).flatten()
        })?;
        if usize::try_from(slot).ok()? != mend.slot {
            return None;
        }
        let live = live_access()?;
        let replacement = if mend.replacement.is_empty() {
            None
        } else {
            Some(rustolia::menu::read_plugin_stacks(&mend.replacement, 1, &live.registry).ok()?.pop()?)
        };
        Some(i32::from(live.players.apply_mending(
            id,
            mend.slot,
            &mend.item,
            value,
            replacement,
            &live.registry,
        )))
    })
}

const LIMIT: usize = 256 * 1024;

pub(crate) fn select_slot(id: i32, slot: i32) -> Option<i32> {
    use rustolia::play::PluginBlockError;
    let slot = usize::try_from(slot).ok().filter(|&slot| slot < 9)?;
    let live = live_access()?;
    match live.players.check_plugin_owner(id) {
        Ok(()) => Some(i32::from(
            live.players
                .plugin_inventory(id, Vec::new(), false, Some(slot))
                .unwrap_or(false),
        )),
        Err(PluginBlockError::WrongOwner) => Some(-2),
        Err(PluginBlockError::Unavailable) => Some(0),
    }
}

/// Start one contiguous read. -1 selects the main hand atomically with the
/// inventory snapshot. The final word read consumes the response.
// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_inventory(id: i32, start: i32, count: i32) -> i32 {
    ffi(|| {
        REPLY.with_borrow_mut(Vec::clear);
        let live = live_access()?;
        let (view, hidden) = live.players.plugin_inventory_snapshot(id)?;
        let start = match (start, count) {
            (-1, 1) => view.selected,
            (start, 1..=43) => usize::try_from(start).ok()?,
            _ => return None,
        };
        let end = start.checked_add(count as usize)?;
        if end > 43 {
            return None;
        }
        let items = view.inventory.iter().chain(&hidden).take(end).skip(start);
        let mut bytes = Vec::new();
        // Animal.mobInteract consumes before dispatch. Only this actor's
        // owner callback sees that debit until the player finishes the action.
        let consumed = super::FRAME.with_borrow(|f| f.as_ref()?.consumed_feed);
        for (offset, item) in items.enumerate() {
            let mut remainder;
            let shown = if consumed == Some((id, start + offset)) {
                remainder = item.as_ref()?.clone();
                remainder.count = remainder.count.checked_sub(1)?;
                (remainder.count != 0).then_some(&remainder)
            } else {
                item.as_ref()
            };
            rustolia::menu::write_stack(&mut bytes, &live.registry, shown).ok()?;
            if bytes.len() > LIMIT * count as usize {
                return None;
            }
        }
        let length = bytes.len() as i32;
        REPLY.set(bytes);
        Some(length)
    })
}

/// The candidate is visible only to the synchronous open callback.
/// The accepted snapshot is available even without any event listeners.
// SAFETY: this library owns this symbol and exchanges only primitive values.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_menu(id: i32, opening: i32) -> i32 {
    ffi(|| {
        REPLY.with_borrow_mut(Vec::clear);
        let live = live_access()?;
        let mut menu = live.players.plugin_menu_snapshot(id, opening != 0)?;
        // The owner may have edited EnderItems since the last network poll.
        if opening == 0
            && menu.kind == "ENDER_CHEST"
            && let Some(ender) = live.players.ender_chest_snapshot(id)
            && ender.position.is_some()
            && ender.slots.len() == menu.top.len()
        {
            menu.top = ender.slots.into();
        }
        if menu.token == 0 {
            return None;
        }
        let mut bytes = menu.token.to_be_bytes().to_vec();
        bytes.push(menu.window);
        bytes.push(
            u8::from(menu.plugin_closed)
                | (u8::from(menu.disconnect_personal == Some(false)) << 1)
                | (u8::from(menu.holder_entity.is_some()) << 2),
        );
        for text in [menu.kind, menu.title.as_str()] {
            bytes.extend(u16::try_from(text.len()).ok()?.to_be_bytes());
            bytes.extend(text.as_bytes());
        }
        bytes.push(u8::try_from(menu.top.len()).ok()?);
        for item in std::iter::once(&menu.cursor).chain(menu.top.iter()) {
            rustolia::menu::write_stack(&mut bytes, &live.registry, item.as_ref()).ok()?;
            if bytes.len() > LIMIT {
                return None;
            }
        }
        if let Some(holder) = menu.holder_entity {
            bytes.extend(holder.to_be_bytes());
        }
        if let Some((entity, hint, offers)) = menu.trade {
            bytes.extend(entity.to_be_bytes());
            bytes.extend(hint.to_be_bytes());
            let result = menu.top.get(2).and_then(Option::as_ref);
            let selected = offers.get(hint as usize).filter(|offer| Some(&offer.sell) == result)
                .or_else(|| offers.iter().find(|offer| Some(&offer.sell) == result));
            bytes.push(u8::from(selected.is_some()));
            if let Some(offer) = selected {
                super::villagers::write_offer(&mut bytes, &live.registry, offer)?;
            }
            if entity == 0 {
                bytes.push(u8::try_from(offers.len()).ok()?);
                for offer in offers.iter() {
                    bytes.extend(offer.uses.to_be_bytes());
                }
            }
            if bytes.len() > LIMIT {
                return None;
            }
        }
        let length = bytes.len() as i32;
        REPLY.set(bytes);
        Some(length)
    })
}

/// Read one coherent visible Ender Chest revision through the same bounded
/// word buffer as the main inventory. Hidden slots never cross the ABI.
// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_ender_get(id: i32) -> i32 {
    ffi(|| {
        REPLY.with_borrow_mut(Vec::clear);
        let live = live_access()?;
        let view = live.players.ender_chest(id)?;
        encode_ender_view(&live, view)
    })
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_ender_read(id: i32) -> i32 {
    ffi(|| {
        REPLY.with_borrow_mut(Vec::clear);
        let live = live_access()?;
        let view = live.players.ender_chest_snapshot(id)?;
        encode_ender_view(&live, view)
    })
}

fn encode_ender_view(live: &LiveAccess, view: EnderSnapshot) -> Option<i32> {
    let mut bytes = view.revision.to_be_bytes().to_vec();
    bytes.push(view.slots.len() as u8);
    bytes.push(u8::from(view.position.is_some()));
    if let Some(pos) = view.position {
        for coordinate in pos {
            bytes.extend(coordinate.to_be_bytes());
        }
    }
    for slot in &view.slots {
        rustolia::menu::write_stack(&mut bytes, &live.registry, slot.as_ref()).ok()?;
        if bytes.len() > LIMIT {
            return None;
        }
    }
    let length = bytes.len() as i32;
    REPLY.set(bytes);
    Some(length)
}

/// Apply the detached CraftInventory's changes only if the whole batch is
/// valid and the live menu still has the original revision and shape.
// SAFETY: this library owns this symbol. The synchronous reader is not retained.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_ender_edit(
    id: i32,
    revision: i64,
    size: i32,
    read: Option<extern "C" fn(i32) -> i64>,
) -> i32 {
    ffi(|| {
        let read = read?;
        let live = live_access()?;
        let mut view = live.players.ender_chest(id)?;
        if view.revision != revision as u64 || view.slots.len() as i32 != size {
            return None;
        }
        for (index, item) in view.slots.iter_mut().enumerate() {
            live.apply_item(item, read(index as i32))?;
        }
        live.players
            .update_ender_chest(id, view.revision, &view.slots)
            .then_some(0)
    })
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_inventory_word(offset: i32) -> i64 {
    REPLY.with_borrow_mut(|bytes| {
        let Some(rest) = bytes.get(offset as usize..) else {
            return 0;
        };
        let mut word = [0; 8];
        let take = rest.len().min(8);
        word[..take].copy_from_slice(&rest[..take]);
        if take == rest.len() {
            bytes.clear();
        }
        i64::from_be_bytes(word)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_matches_the_by_value_layout_and_keeps_earned_and_current_xp_separate() {
        assert_eq!(size_of::<Status>(), 52);
        assert_eq!(std::mem::offset_of!(Status, selected), 40);
        let state = Status::from(rustolia::play::PlayerDetails {
            max_health: 20.,
            inventory: std::sync::Arc::new(std::array::from_fn(|_| None)),
            vitals: rustolia::player_data::Vitals {
                health: 17.5,
                food: 13,
                saturation: 1.5,
                exhaustion: 0.25,
                fall_distance: 3.75,
                ..Default::default()
            },
            experience: rustolia::experience::Experience {
                level: 17,
                total: 590,
                seed: -613,
                progress: 0.5,
                ..Default::default()
            },
            selected: 7,
            xp_delay: 4,
            sleep_ticks: 0,
        });
        assert_eq!(state.health, 17.5);
        assert_eq!(state.food, 13);
        assert_eq!(state.saturation, 1.5);
        assert_eq!(state.exhaustion, 0.25);
        assert_eq!(state.fall_distance, 3.75);
        assert_eq!(state.needed, 47);
        assert_eq!(state.seed, -613);
        assert_eq!(state.selected, 7);
        assert_eq!(state.xp_delay, 4);
        assert_eq!(state.progress, 0.5);
        assert_eq!(state.total, 590);
        assert_eq!(rustolia_live_player_status(-1).selected, -1);
        assert_eq!(rustolia_live_sleep_ticks(-1), i64::MIN);
    }

    #[test]
    fn reply_is_scoped_and_a_failed_request_cannot_replay_previous_stacks() {
        REPLY.set(b"12345678a".to_vec());
        assert_eq!(rustolia_live_inventory_word(0).to_be_bytes(), *b"12345678");
        assert_eq!(rustolia_live_inventory_word(8).to_be_bytes()[0], b'a');
        assert_eq!(rustolia_live_inventory_word(0), 0);
        REPLY.set(b"stale".to_vec());
        assert_eq!(rustolia_live_inventory(-1, 0, 41), -1);
        assert_eq!(rustolia_live_inventory_word(0), 0);
    }
}
