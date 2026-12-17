//! TripWireBlock and TripWireHookBlock. A source edit is sampled once
//! in each axis, starting at the south or west end of the line.
use super::*;

pub(crate) const STRING: &str = "minecraft:string";
pub(crate) const WIRE: &str = "minecraft:tripwire";
pub(crate) const HOOK: &str = "minecraft:tripwire_hook";
pub(super) const LIMIT: usize = 42;

/// Entity.isIgnoringBlockTriggers overrides. Spectators are excluded
/// when the player contact list is built.
pub(crate) fn ignores_block_triggers(kind: &str, marker_armor_stand: bool) -> bool {
    marker_armor_stand
        || matches!(
            kind,
            "minecraft:bat"
                | "minecraft:marker"
                | "minecraft:block_display"
                | "minecraft:item_display"
                | "minecraft:text_display"
                | "minecraft:interaction"
                | "minecraft:ominous_item_spawner"
        )
}

pub(crate) fn attached(state: &BlockState) -> bool {
    prop(state, "attached") == "true"
}

pub(crate) fn bounds(pos: Pos, attached: bool) -> crate::registry::CollisionBox {
    let (min, max) = if attached {
        (1. / 16., 2.5 / 16.)
    } else {
        (0., 0.5)
    };
    crate::registry::CollisionBox {
        min: [0., min, 0.],
        max: [1., max, 1.],
    }
    .translated(pos.map(f64::from))
}

fn connects(state: &BlockState, dir: usize) -> bool {
    state.name == WIRE || state.name == HOOK && direction(state) == (dir ^ 1)
}

pub(crate) fn placement(
    registry: &RegistrySnapshot,
    item: &str,
    pos: Pos,
    clicked: Option<usize>,
    rotation: [f32; 2],
    read: impl Fn(Pos) -> Option<u32>,
) -> Option<crate::chunk::BlockState> {
    let initial = crate::chunk::BlockState::new(if item == STRING { WIRE } else { HOOK })
        .with_property("powered", "false")
        .with_property("attached", "false");
    if item == STRING {
        let mut placed = initial.with_property("disarmed", "false");
        for (d, &name) in NAMES.iter().enumerate().skip(2) {
            let state = registry.block_state(read(offset(pos, d))?)?;
            placed = placed.with_property(name, boolean(connects(state, d)));
        }
        Some(placed)
    } else {
        let mut order = placement::nearest(rotation);
        if let Some(face) = clicked {
            let i = order.iter().position(|&d| d == (face ^ 1))?;
            order[..=i].rotate_right(1);
        }
        let side = order.into_iter().find(|&d| {
            d >= 2
                && read(offset(pos, d))
                    .and_then(|id| registry.block_metadata(id))
                    .is_some_and(|meta| meta.sturdy_faces & (1 << (d ^ 1)) != 0)
        })?;
        Some(initial.with_property("facing", NAMES[side ^ 1]))
    }
}

pub(super) fn arm(v: &Signals<'_>, pos: Pos, id: u32, d: usize) -> u32 {
    let Some(next) = v.state(offset(pos, d)) else {
        return id;
    };
    let state = v.registry.block_state(id).unwrap();
    let value = boolean(connects(next, d));
    if prop(state, NAMES[d]) == value {
        id
    } else {
        change(v.registry, state, NAMES[d], value)
    }
}

pub(crate) fn refresh(v: &Signals<'_>, pos: Pos, id: u32) -> u32 {
    (2..6).fold(id, |state, d| arm(v, pos, state, d))
}

pub(super) struct Line {
    pub receiver: Option<Pos>,
    pub segments: Vec<Pos>,
    pub attached: bool,
    pub powered: bool,
}

// A broken wire participates once as a synthetic powered segment. The
// subsequent hook tick sees the actual gap. A stale disarmed segment
// elsewhere in the line cannot emit, but only the source breaks the line.
pub(super) fn scan(
    view: &Signals<'_>,
    pos: Pos,
    dir: usize,
    destroyed: bool,
    source: Option<(Pos, &BlockState)>,
) -> Option<Line> {
    let mut line = Line {
        receiver: None,
        segments: Vec::new(),
        attached: !destroyed,
        powered: false,
    };
    let mut at = pos;
    for distance in 1..LIMIT {
        at = offset(at, dir);
        let current = view.state(at)?;
        if current.name == HOOK {
            if direction(current) == (dir ^ 1) {
                line.receiver = Some(at);
                line.attached &= distance > 1;
            }
            break;
        }
        if current.name == WIRE {
            line.segments.push(at);
        }
        let wire = if let Some((_, state)) = source.filter(|&(p, _)| p == at) {
            line.attached &= prop(state, "disarmed") != "true";
            state
        } else if current.name == WIRE {
            current
        } else {
            line.attached = false;
            continue;
        };
        line.powered |= prop(wire, "disarmed") != "true" && powered(wire);
    }
    line.attached &= line.receiver.is_some();
    line.powered &= line.attached;
    Some(line)
}

#[test]
fn nonphysical_entities_ignore_block_triggers() {
    for kind in [
        "minecraft:marker",
        "minecraft:block_display",
        "minecraft:item_display",
        "minecraft:text_display",
        "minecraft:interaction",
        "minecraft:ominous_item_spawner",
    ] {
        assert!(ignores_block_triggers(kind, false), "{kind}");
    }
    assert!(!ignores_block_triggers("minecraft:item", false));
    assert!(!ignores_block_triggers("minecraft:minecart", false));
}
