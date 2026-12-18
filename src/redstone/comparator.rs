//! ComparatorBlock samples both inputs again at the deadline. Its saved
//! output may change without a POWERED transition, including on a veto.
use super::*;
use crate::player_data::Item;

pub(super) fn subtract(state: &BlockState) -> bool {
    prop(state, "mode") == "subtract"
}

pub(super) fn cycle(registry: &RegistrySnapshot, state: &BlockState) -> u32 {
    change(
        registry,
        state,
        "mode",
        if subtract(state) {
            "compare"
        } else {
            "subtract"
        },
    )
}

enum Source {
    State(u8),
    Shelf(usize),
    Inventory,
}

fn source(state: &BlockState) -> Option<Source> {
    let level = |key| {
        prop(state, key)
            .parse::<u8>()
            .expect("pinned analog property")
    };
    let power = match state.name.as_str() {
        crate::chunk::heart::ID if prop(state, "creaking_heart_state") == "uprooted" => 0,
        crate::chunk::heart::ID | crate::chunk::JUKEBOX => return Some(Source::Inventory),
        name if crate::chunk::WoodenShelf::named(name) => {
            return Some(Source::Shelf(direction(state)));
        }
        "minecraft:sculk_sensor" | "minecraft:calibrated_sculk_sensor" => {
            if prop(state, "sculk_sensor_phase") == "active" {
                return Some(Source::Inventory);
            }
            0
        }
        rail::DETECTOR if powered(state) => return Some(Source::Inventory),
        rail::DETECTOR | "minecraft:cauldron" => 0,
        "minecraft:beehive" | "minecraft:bee_nest" => level("honey_level"),
        name if crate::chunk::statue::named(name) => {
            let pose = prop(state, crate::chunk::statue::POSE);
            crate::chunk::statue::POSES
                .iter()
                .position(|p| *p == pose)? as u8
                + 1
        }
        "minecraft:lava_cauldron" => 3,
        "minecraft:composter" | "minecraft:water_cauldron" | "minecraft:powder_snow_cauldron" => {
            level("level")
        }
        "minecraft:cake" => 2 * (7 - level("bites")),
        name if name.ends_with("candle_cake") => 14,
        name if name.ends_with("copper_bulb") => 15 * u8::from(prop(state, "lit") == "true"),
        "minecraft:end_portal_frame" => 15 * u8::from(prop(state, "eye") == "true"),
        "minecraft:respawn_anchor" => 15 * level("charges") / 4,
        crate::chunk::LECTERN if prop(state, "has_book") != "true" => 0,
        name if crate::chunk::ChestPair::named_variant(name) => return Some(Source::Inventory),
        "minecraft:chest"
        | "minecraft:barrel"
        | "minecraft:dispenser"
        | "minecraft:dropper"
        | crate::chunk::CRAFTER
        | crate::chunk::LECTERN
        | crate::chunk::SHELF
        | crate::chunk::pot::ID
        | crate::chunk::hopper::HOPPER
        | "minecraft:furnace"
        | "minecraft:blast_furnace"
        | "minecraft:smoker"
        | "minecraft:brewing_stand" => {
            return Some(Source::Inventory);
        }
        _ => return None,
    };
    Some(Source::State(power))
}

pub(super) fn has_analog(state: &BlockState) -> bool {
    source(state).is_some()
}

fn input_strength(v: &Signals<'_>, pos: Pos, state: &BlockState) -> Option<u8> {
    let d = direction(state);
    let at = offset(pos, d);
    let output = |pos, input| match input {
        Source::State(value) => Some(value),
        // ComparatorBlock supplies the opposite of its FACING to the
        // target. ShelfBlock only outputs toward its back.
        Source::Shelf(facing) if facing != d => Some(0),
        Source::Shelf(_) => v.analog.block(pos),
        Source::Inventory => v.analog.block(pos),
    };
    if let Some(input) = source(v.state(at)?) {
        return output(at, input);
    }
    let power = repeater::input_strength(v, pos, state)?;
    if power == 15 || !v.conductor(at) {
        return Some(power);
    }
    let far = offset(at, d);
    let block = match source(v.state(far)?) {
        Some(input) => Some(output(far, input)?),
        None => None,
    };
    // An empty frame supplies zero. Only the absence of both sources
    // leaves the conductor's ordinary input intact.
    Some(block.max(v.analog.frame(far, d)).unwrap_or(power))
}

fn alternate(v: &Signals<'_>, pos: Pos, state: &BlockState) -> Option<u8> {
    if v.disabled {
        return Some(0);
    }
    let axis = if direction(state) <= 3 { 4 } else { 2 };
    v.checked(|v| {
        let side = |d| {
            let at = offset(pos, d);
            let Some(state) = v.state(at) else { return 0 };
            match kind(&state.name) {
                Kind::Block => 15,
                Kind::Wire => number(state),
                Kind::Repeater | Kind::Comparator => v.output(at, d, true, true),
                _ => 0,
            }
        };
        side(axis).max(side(axis + 1))
    })
}

pub(super) fn calculate(v: &Signals<'_>, pos: Pos, state: &BlockState) -> Option<u8> {
    let rear = input_strength(v, pos, state)?;
    if rear == 0 {
        return Some(0);
    }
    Some(output(rear, alternate(v, pos, state)?, subtract(state)))
}

fn output(rear: u8, side: u8, subtract: bool) -> u8 {
    if subtract {
        rear.saturating_sub(side)
    } else if rear >= side {
        rear
    } else {
        0
    }
}

pub(crate) fn placement_schedule(
    v: &Signals<'_>,
    pos: Pos,
    state: &BlockState,
) -> Option<(u8, i32)> {
    (calculate(v, pos, state)? > 0).then_some((1, 0))
}

pub(super) fn neighbor(v: &Signals<'_>, pos: Pos, state: &BlockState) -> Option<(u8, i32)> {
    let output = calculate(v, pos, state)?;
    if output == v.analog.block(pos)? && powered(state) == (output > 0) {
        return None;
    }
    let priority = if repeater::prioritize(v, pos, state)? {
        -1
    } else {
        0
    };
    Some((2, priority))
}

// AbstractContainerMenu and Mth.lerpDiscrete accumulate slot fractions
// as Java floats and reserve the first step for any non-empty stack.
pub(crate) fn fullness(registry: &RegistrySnapshot, slots: &[Option<Item>]) -> Option<u8> {
    let mut total = 0.0_f32;
    for item in slots.iter().flatten() {
        let meta = crate::menu::metadata(registry, item).ok()?;
        total += f32::from(item.count) / f32::from(meta.max_stack_size);
    }
    Some(((total / slots.len() as f32) * 14.) as u8 + u8::from(total > 0.))
}

#[cfg(test)]
mod tests;
