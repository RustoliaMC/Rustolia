//! DoorBlock. A hand change flips OPEN but leaves the sampled POWERED
//! bit untouched. The next signal edge sets both properties together.
use super::*;

/// VanillaBlockTagsProvider.MOB_INTERACTABLE_DOORS includes all
/// wooden and copper doors, but not iron doors.
pub(crate) fn mob_interactable(name: &str) -> bool {
    name.ends_with("_door") && name != "minecraft:iron_door" && kind(name) == Kind::Door
}

pub(crate) fn by_hand(state: &BlockState) -> bool {
    state.name != "minecraft:iron_door"
}

pub(crate) fn upper(state: &BlockState) -> bool {
    prop(state, "half") == "upper"
}

pub(crate) fn other(pos: Pos, state: &BlockState) -> Pos {
    offset(pos, usize::from(!upper(state)))
}

pub(crate) fn open(state: &BlockState) -> bool {
    prop(state, "open") == "true"
}

pub(crate) fn aligned(a: &BlockState, b: &BlockState) -> bool {
    a.name == b.name
        && upper(a) != upper(b)
        && ["facing", "hinge", "open", "powered"]
            .iter()
            .all(|key| prop(a, key) == prop(b, key))
}

/// Check the actual companion before opening, powering or breaking a
/// door. A world boundary is never a writable companion, even if reads
/// outside it normally return air.
pub(crate) fn pair(view: &Signals<'_>, pos: Pos) -> Option<[(Pos, u32); 2]> {
    let id = (view.read)(pos)?;
    let state = view.registry.block_state(id)?;
    if kind(&state.name) != Kind::Door || !(-64..320).contains(&pos[1]) {
        return None;
    }
    let mate = other(pos, state);
    if !(-64..320).contains(&mate[1]) {
        return None;
    }
    let second = (view.read)(mate)?;
    aligned(state, view.registry.block_state(second)?).then_some([(pos, id), (mate, second)])
}

/// BlockItem.canPlace and DoorBlock.getStateForPlacement. Snow is
/// replaceable by a different item only at one layer.
pub(crate) fn supported(view: &Signals<'_>, pos: Pos) -> bool {
    (-63..319).contains(&pos[1])
        && view.sturdy(offset(pos, 0), 1)
        && [pos, offset(pos, 1)].into_iter().all(|p| {
            let Some(id) = (view.read)(p) else {
                return false;
            };
            let Some(meta) = view.registry.block_metadata(id) else {
                return false;
            };
            let Some(state) = view.registry.block_state(id) else {
                return false;
            };
            !meta.has_block_entity
                && if state.name == "minecraft:snow" {
                    prop(state, "layers") == "1"
                } else {
                    meta.is_air || meta.replaceable
                }
        })
}

fn halves(
    registry: &RegistrySnapshot,
    name: &str,
    facing: &str,
    hinge: &str,
    open: bool,
    power: bool,
) -> Option<[u32; 2]> {
    let half = |half| {
        registry.block_state_id(
            name,
            &[
                ("facing", facing),
                ("half", half),
                ("hinge", hinge),
                ("open", boolean(open)),
                ("powered", boolean(power)),
            ],
        )
    };
    Some([half("lower")?, half("upper")?])
}

/// Hit X/Z are relative to the lower placement position, which can be
/// different from the clicked block. Results are ordered lower, upper.
pub(crate) fn placement(
    view: &Signals<'_>,
    pos: Pos,
    name: &str,
    yaw: f32,
    hit: [f64; 2],
) -> Option<[u32; 2]> {
    if kind(name) != Kind::Door || !supported(view, pos) {
        return None;
    }
    let on = view.door_powered(pos, offset(pos, 1))?;
    let (facing, hinge) = placement::door_facing(view, pos, yaw, hit)?;
    halves(view.registry, name, facing, hinge, on, on)
}

fn transition(
    registry: &RegistrySnapshot,
    state: &BlockState,
    open: bool,
    power: bool,
) -> Option<[u32; 2]> {
    let mut ids = halves(
        registry,
        &state.name,
        prop(state, "facing"),
        prop(state, "hinge"),
        open,
        power,
    )?;
    if upper(state) {
        ids.reverse();
    }
    Some(ids)
}

pub(crate) fn toggle(registry: &RegistrySnapshot, state: &BlockState) -> Option<[u32; 2]> {
    if !by_hand(state) {
        return None;
    }
    transition(registry, state, !open(state), powered(state))
}

pub(crate) fn power(registry: &RegistrySnapshot, state: &BlockState, on: bool) -> Option<[u32; 2]> {
    if powered(state) == on {
        return None;
    }
    transition(registry, state, on, on)
}

/// A vertical shape update can transfer a new material from the other
/// half (e.g. copper oxidation). A missing loaded read means defer.
pub(crate) fn shape(view: &Signals<'_>, pos: Pos, from: usize) -> Option<u32> {
    let id = (view.read)(pos)?;
    let registry = view.registry;
    let state = registry.block_state(id)?;
    if kind(&state.name) != Kind::Door {
        return None;
    }
    if from == usize::from(!upper(state)) {
        let neighbor = view.state(other(pos, state))?;
        if kind(&neighbor.name) != Kind::Door || upper(state) == upper(neighbor) {
            return registry.default_block_state("minecraft:air");
        }
        if !aligned(state, neighbor) {
            return Some(change(registry, neighbor, "half", prop(state, "half")));
        }
    } else if from == 0 && !upper(state) && !view.supported(pos, state)? {
        return registry.default_block_state("minecraft:air");
    }
    Some(id)
}

pub(crate) fn sound(registry: &RegistrySnapshot, state: &BlockState, opening: bool) -> u32 {
    let material = match state.name.as_str() {
        "minecraft:iron_door" => "iron",
        "minecraft:cherry_door" => "cherry_wood",
        "minecraft:bamboo_door" => "bamboo_wood",
        "minecraft:crimson_door" | "minecraft:warped_door" => "nether_wood",
        name if name.ends_with("copper_door") => "copper",
        _ => "wooden",
    };
    let action = if opening { "open" } else { "close" };
    registry
        .id(
            "minecraft:sound_event",
            &format!("minecraft:block.{material}_door.{action}"),
        )
        .expect("pinned door sound")
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn a_door_never_updates_half_a_pair_while_the_other_half_is_reserved() {
    use super::chain::Action;

    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT).unwrap();
    let block = |name| registry.default_block_state(name).unwrap();
    let air = block("minecraft:air");
    let stone = block("minecraft:stone");
    let base = [47, 64, 47];
    let top = offset(base, 1);
    let floor = offset(base, 0);
    let lower = block("minecraft:oak_door");
    let upper = change(
        &registry,
        registry.block_state(lower).unwrap(),
        "half",
        "upper",
    );
    for action in [
        Action::Use(base),
        Action::Use(top),
        Action::Recheck(base),
        Action::Changed(floor, Some(stone)),
    ] {
        let support = !matches!(action, Action::Changed(..));
        let read = |pos| {
            Some(if pos == base {
                lower
            } else if pos == top {
                upper
            } else if pos == floor && support {
                stone
            } else if matches!(action, Action::Recheck(_)) && pos == offset(top, 5) {
                block("minecraft:redstone_block")
            } else {
                air
            })
        };
        let view = Signals {
            registry: &registry,
            read: &read,
            analog: &|_| Some(0),
            disabled: false,
        };
        for reserved in [base, top] {
            let blocked = view.propagate_guarded(
                &[action],
                512,
                &mut |_, _, _, _| panic!("vote before both halves are writable"),
                &mut |pos| pos != reserved,
            );
            assert!(blocked.states.is_empty() && blocked.effects.is_empty());
        }
        let applied = view.propagate(&[action], 512, &mut |_, _, _, new| i32::from(new));
        assert_eq!(applied.states.len(), 2, "{action:?}");
        for at in [base, top] {
            assert_eq!(applied.states[&at] == air, !support);
        }
    }
}
