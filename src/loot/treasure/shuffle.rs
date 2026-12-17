//! LootTable.fill for an empty container, continuing the loot pools' stream.
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::random::RandomSource;
use std::io;

fn shuffle<T>(rng: &mut impl RandomSource, list: &mut [T]) {
    for size in (2..=list.len()).rev() {
        list.swap(size - 1, rng.next_bounded(size as i32) as usize);
    }
}

// Mth.nextInt returns the lower endpoint without drawing for a singleton.
fn choose(rng: &mut impl RandomSource, choices: usize) -> usize {
    if choices == 1 {
        0
    } else {
        rng.next_bounded(choices as i32) as usize
    }
}

pub(crate) fn fill(
    rng: &mut impl RandomSource,
    items: Vec<Item>,
    capacity: usize,
) -> io::Result<Vec<Option<Item>>> {
    if capacity.max(items.len()) > i32::MAX as usize {
        return Err(invalid("loot container exceeds Java list size"));
    }
    // getAvailableSlots shuffles first, even when the pools yielded nothing.
    let mut slots: Vec<_> = (0..capacity).collect();
    shuffle(rng, &mut slots);

    let mut ready = Vec::new();
    let mut splittable = Vec::new();
    for item in items {
        if item.count == 0 || item.id == "minecraft:air" {
            continue;
        }
        if item.count > 1 {
            splittable.push(item);
        } else {
            ready.push(item);
        }
    }
    while !splittable.is_empty() && ready.len() + splittable.len() < capacity {
        // List.remove shifts the suffix. The remainder is considered first.
        let mut stack = splittable.remove(choose(rng, splittable.len()));
        let mut copy = stack.clone();
        copy.count = 1 + choose(rng, usize::from(stack.count / 2)) as u8;
        stack.count -= copy.count;
        for part in [stack, copy] {
            if part.count > 1 && rng.next_boolean() {
                splittable.push(part);
            } else {
                ready.push(part);
            }
        }
    }
    ready.append(&mut splittable);
    shuffle(rng, &mut ready);

    // LootTable removes the last shuffled slot and stops on overfill.
    let mut result = vec![None; capacity];
    for (slot, item) in slots.into_iter().rev().zip(ready) {
        result[slot] = Some(item);
    }
    Ok(result)
}
