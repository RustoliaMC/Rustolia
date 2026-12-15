//! Repeater facing points toward its input. The output is on the opposite
//! block, which queries the repeater along the facing direction.
use super::*;

const HIGH: i32 = -1;
pub(super) const VERY_HIGH: i32 = -2;
const EXTREMELY_HIGH: i32 = -3;

fn setting(state: &BlockState) -> u8 {
    prop(state, "delay").parse().expect("pinned repeater delay")
}

pub(super) fn delay(state: &BlockState) -> u8 {
    2 * setting(state)
}

pub(crate) fn cycle(registry: &RegistrySnapshot, state: &BlockState) -> u32 {
    change(
        registry,
        state,
        "delay",
        LEVELS[usize::from(setting(state) % 4 + 1)],
    )
}

pub(super) fn connects(state: &BlockState, side: usize) -> bool {
    direction(state) / 2 == side / 2
}

pub(super) fn input_strength(v: &Signals<'_>, p: Pos, state: &BlockState) -> Option<u8> {
    let d = direction(state);
    let from = offset(p, d);
    // DiodeBlock checks the wire property even after a disabled signal
    // lookup. A wire need not point into the back of the repeater.
    v.checked(|v| v.signal(from, d, true).max(v.wire(from).map_or(0, number)))
}

pub(crate) fn placement_schedule(v: &Signals<'_>, p: Pos, state: &BlockState) -> Option<(u8, i32)> {
    (input_strength(v, p, state)? > 0).then_some((1, 0))
}

pub(super) fn locked(v: &Signals<'_>, p: Pos, state: &BlockState) -> Option<bool> {
    if v.disabled {
        return Some(false);
    }
    let sides = if direction(state) <= 3 {
        [4, 5]
    } else {
        [2, 3]
    };
    v.checked(|v| {
        sides.into_iter().any(|d| {
            let at = offset(p, d);
            v.state(at)
                .is_some_and(|s| matches!(kind(&s.name), Kind::Repeater | Kind::Comparator))
                && v.output(at, d, true, true) > 0
        })
    })
}

pub(crate) fn shape(v: &Signals<'_>, p: Pos, state: &BlockState) -> Option<u32> {
    Some(change(
        v.registry,
        state,
        "locked",
        boolean(locked(v, p, state)?),
    ))
}

pub(super) fn updated_shape(
    v: &Signals<'_>,
    p: Pos,
    state: &BlockState,
    side: usize,
) -> Option<u32> {
    if side == 0 && !v.supported(p, state)? {
        return v.registry.default_block_state("minecraft:air");
    }
    if connects(state, side) {
        v.registry
            .block_state_id(&state.name, &state.pairs().collect::<Vec<_>>())
    } else {
        shape(v, p, state)
    }
}

pub(super) fn prioritize(v: &Signals<'_>, p: Pos, state: &BlockState) -> Option<bool> {
    let front = direction(state) ^ 1;
    let next = v.state(offset(p, front))?;
    Some(
        matches!(
            next.name.as_str(),
            "minecraft:repeater" | "minecraft:comparator"
        ) && direction(next) != front,
    )
}

pub(super) fn neighbor(v: &Signals<'_>, p: Pos, state: &BlockState) -> Option<(u8, i32)> {
    if locked(v, p, state)? || powered(state) == (input_strength(v, p, state)? > 0) {
        return None;
    }
    let priority = if prioritize(v, p, state)? {
        EXTREMELY_HIGH
    } else if powered(state) {
        VERY_HIGH
    } else {
        HIGH
    };
    Some((delay(state), priority))
}

/// Once scheduled, a rising edge survives a short input pulse. A second
/// tick turns it off unless the input returns or the diode locks.
pub(super) fn tick(v: &Signals<'_>, p: Pos, state: &BlockState) -> Option<(bool, u8)> {
    if locked(v, p, state)? {
        return None;
    }
    let high = input_strength(v, p, state)? > 0;
    if powered(state) {
        (!high).then_some((false, 0))
    } else {
        Some((true, if high { 0 } else { delay(state) }))
    }
}

#[cfg(test)]
mod tests;
