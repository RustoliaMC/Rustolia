//! Listener bits shared with LiveHost.EVENT_HANDLERS.
use std::sync::atomic::{AtomicU64, Ordering};

static EVENT_MASK: AtomicU64 = AtomicU64::new(u64::MAX);

pub(crate) const BIT_PLAYER_CLIENT_TICK_END: u64 = 1 << 0;
pub(crate) const BIT_PLAYER_MOVE: u64 = 1 << 1;
pub(crate) const BIT_PLAYER_TRACK_ENTITY: u64 = 1 << 2;
pub(crate) const BIT_PLAYER_UNTRACK_ENTITY: u64 = 1 << 3;
pub(crate) const BIT_PLAYER_STATISTIC: u64 = 1 << 4;
pub(crate) const BIT_ENTITY_POSE: u64 = 1 << 5;
pub(crate) const BIT_ENTITY_AIR: u64 = 1 << 6;
pub(crate) const BIT_ENTITY_REMOVE: u64 = 1 << 7;
pub(crate) const BIT_ENTITY_SWIM: u64 = 1 << 8;
pub(crate) const BIT_ENTITY_KNOCKBACK: u64 = 1 << 9;
pub(crate) const BIT_BLOCK_FROM_TO: u64 = 1 << 10;
pub(crate) const BIT_FLUID_LEVEL: u64 = 1 << 11;
pub(crate) const BIT_MOISTURE: u64 = 1 << 12;
pub(crate) const BIT_ITEM_SPAWN: u64 = 1 << 13;
pub(crate) const BIT_ITEM_DESPAWN: u64 = 1 << 14;
pub(crate) const BIT_ITEM_MERGE: u64 = 1 << 15;
pub(crate) const BIT_HOPPER_MOVE: u64 = 1 << 16;
pub(crate) const BIT_HOPPER_PICKUP: u64 = 1 << 17;
pub(crate) const BIT_CHUNK_LOAD: u64 = 1 << 18;
pub(crate) const BIT_CHUNK_UNLOAD: u64 = 1 << 19;
pub(crate) const BIT_PLAYER_JUMP: u64 = 1 << 20;
pub(crate) const BIT_PLAYER_SWING: u64 = 1 << 21;
pub(crate) const BIT_VEHICLE_COLLISION: u64 = 1 << 22;
pub(crate) const BIT_FOOD_CHANGE: u64 = 1 << 23;
pub(crate) const BIT_CHUNK_POPULATE: u64 = 1 << 24;
pub(crate) const BIT_ENTITY_MOVE: u64 = 1 << 25;
pub(crate) const BIT_ENTITY_JUMP: u64 = 1 << 26;
pub(crate) const BIT_ENTITY_DAMAGE_ITEM: u64 = 1 << 27;

#[inline]
pub(crate) fn enabled(bit: u64) -> bool {
    EVENT_MASK.load(Ordering::Acquire) & bit != 0
}

pub(crate) fn chunk_bit(loaded: bool) -> u64 {
    if loaded {
        BIT_CHUNK_LOAD
    } else {
        BIT_CHUNK_UNLOAD
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_set_event_mask(mask: u64) -> i32 {
    EVENT_MASK.store(mask, Ordering::Release);
    1
}
