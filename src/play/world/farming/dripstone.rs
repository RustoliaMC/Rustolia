//! PointedDripstoneBlock.maybeTransferFluid and AbstractCauldronBlock.tick.
//! The delayed callback rechecks the column, including the source fluid.
use super::*;
use crate::random::RandomSource;
use crate::registry::CollisionBox;

pub(super) const POINTED: &str = "minecraft:pointed_dripstone";
const EMPTY: &str = "minecraft:cauldron";
const WATER: &str = "minecraft:water_cauldron";
const LAVA: &str = "minecraft:lava_cauldron";
const WATER_CHANCE: f32 = 0.17578125;
const LAVA_CHANCE: f32 = 0.05859375;
const GROWTH_CHANCE: f32 = 0.011_377_778;
const MAX_GROWTH_LENGTH: usize = 7;
const DISTANCE: i32 = 10; // findBlockVertical starts at 1 and stops before 11.

pub(super) fn scheduled(name: &str) -> bool {
    matches!(name, EMPTY | WATER)
}

fn read<'a>(p: &'a Patch<'_>, pos @ [x, y, z]: Pos) -> Option<&'a BlockState> {
    if !p.sim.dimension.build_range().contains(&y) {
        return None;
    }
    p.terrain.get(&cell(pos))?.block(x, y, z)
}

fn pointed(state: &BlockState) -> bool {
    *state.name() == POINTED || *state.name() == "minecraft:sulfur_spike"
}
fn down(state: &BlockState) -> bool {
    pointed(state)
        && state
            .property("vertical_direction")
            .is_some_and(|v| *v == "down")
}
fn tip(state: &BlockState) -> bool {
    pointed(state) && state.property("thickness").is_none_or(|v| *v == "tip")
}

fn open(p: &Patch<'_>, state: &BlockState) -> bool {
    // canDripThrough uses a central 4x16x4 pixel column. Unavailable
    // position-dependent collision cannot establish a clear path.
    const SPACE: CollisionBox = CollisionBox {
        min: [0.375, 0., 0.375],
        max: [0.625, 1., 0.625],
    };
    p.registry.chunk_metadata(state).is_some_and(|m| {
        m.is_air
            || (!m.solid_render
                && !m.has_fluid
                && !m.dynamic_shape
                && !m.collision.iter().any(|shape| shape.intersects(&SPACE)))
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fluid {
    Water,
    Lava,
    Mud,
}

fn source(p: &Patch<'_>, root: Pos) -> Option<Fluid> {
    let state = read(p, offset(root, 1))?;
    if *state.name() == "minecraft:mud" && !p.sim.dimension.water_evaporates() {
        return Some(Fluid::Mud);
    }
    let meta = p.registry.chunk_metadata(state)?;
    match p.registry.fluid_state(meta.fluid_state)?.name.as_str() {
        "minecraft:water" => Some(Fluid::Water),
        "minecraft:lava" => Some(Fluid::Lava),
        _ => None,
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Drip {
    tip: Pos,
    target: Pos,
    name: &'static str,
    delay: u8,
}

fn transfer(p: &Patch<'_>, pos: Pos, roll: f32) -> Option<Drip> {
    if roll >= WATER_CHANCE || !down(read(p, pos)?) {
        return None;
    }
    let root = offset(pos, 1);
    if *read(p, root)?.name() == POINTED {
        return None;
    }
    let fluid = source(p, root)?;
    // Mud uses the separate clay formation path, never a cauldron request.
    if fluid == Fluid::Mud || (fluid == Fluid::Lava && roll >= LAVA_CHANCE) {
        return None;
    }
    let mut top = pos;
    for _ in 0..DISTANCE {
        if tip(read(p, top)?) {
            break;
        }
        top = offset(top, 0);
        let state = read(p, top)?;
        if !tip(state) && (*state.name() != POINTED || !down(state)) {
            return None;
        }
    }
    if !tip(read(p, top)?) {
        return None;
    }
    let mut target = top;
    for distance in 1..=DISTANCE {
        target = offset(target, 0);
        let state = read(p, target)?;
        let name = if *state.name() == EMPTY {
            EMPTY
        } else if *state.name() == WATER && fluid == Fluid::Water {
            WATER // A full water cauldron can still request a delayed tick.
        } else if open(p, state) {
            continue;
        } else {
            return None;
        };
        return Some(Drip {
            tip: top,
            target,
            name,
            delay: 50 + distance as u8,
        });
    }
    None
}

pub(super) fn random_tick(
    p: &mut Patch<'_>,
    pos: Pos,
    random: &mut impl RandomSource,
    timers: &mut fire::schedule::Updates,
) -> io::Result<()> {
    if let Some(drip) = transfer(p, pos, random.next_float()) {
        p.batch.events.push((drip.tip, 1504, 0));
        timers.drip(drip.target, drip.name, drip.delay);
    }
    if random.next_float() < GROWTH_CHANCE
        && let Some(tip) = growth_tip(p, pos)
    {
        if random.next_boolean() {
            pointed::grow(p, tip, 0)?;
        } else {
            grow_stalagmite(p, tip)?;
        }
    }
    Ok(())
}

fn dry(p: &Patch<'_>, state: &BlockState) -> bool {
    p.registry
        .chunk_metadata(state)
        .is_some_and(|m| !m.has_fluid)
}

fn unmerged(state: &BlockState, downwards: bool) -> bool {
    *state.name() == POINTED && down(state) == downwards && tip(state)
}

fn growth_space(p: &Patch<'_>, pos: Pos, downwards: bool) -> bool {
    read(p, pos).is_some_and(|state| {
        dry(p, state) && (p.registry.is_air(state) || unmerged(state, !downwards))
    })
}

fn growth_tip(p: &Patch<'_>, mut pos: Pos) -> Option<Pos> {
    let base = offset(pos, 1);
    if *read(p, base)?.name() != "minecraft:dripstone_block" {
        return None;
    }
    let water = read(p, offset(base, 1))?;
    let fluid = p
        .registry
        .fluid_state(p.registry.chunk_metadata(water)?.fluid_state)?;
    if fluid.name != "minecraft:water" {
        return None;
    }
    for _ in 0..MAX_GROWTH_LENGTH {
        let state = read(p, pos)?;
        if *state.name() != POINTED || !down(state) {
            return None;
        }
        if tip(state) {
            return (dry(p, state) && growth_space(p, offset(pos, 0), true)).then_some(pos);
        }
        pos = offset(pos, 0);
    }
    None
}

fn grow_stalagmite(p: &mut Patch<'_>, mut pos: Pos) -> io::Result<()> {
    for _ in 0..DISTANCE {
        pos = offset(pos, 0);
        let Some(state) = read(p, pos).filter(|state| dry(p, state)) else {
            break;
        };
        if unmerged(state, false) && growth_space(p, offset(pos, 1), false) {
            return pointed::grow(p, pos, 1);
        }
        if p.registry.is_air(state)
            && read(p, offset(pos, 0)).is_some_and(|base| {
                p.registry.chunk_metadata(base).is_some_and(|meta| {
                    meta.sturdy_faces & (1 << 1) != 0
                        && p.registry
                            .fluid_state(meta.fluid_state)
                            .is_none_or(|f| f.name != "minecraft:water")
                })
            })
        {
            return pointed::grow(p, offset(pos, 0), 1);
        }
        if !open(p, state) {
            break;
        }
    }
    Ok(())
}

fn arriving(p: &Patch<'_>, mut pos: Pos) -> Option<Fluid> {
    for _ in 0..DISTANCE {
        pos = offset(pos, 1);
        let state = read(p, pos)?;
        if tip(state) && down(state) && state.property("waterlogged").is_none_or(|v| *v == "false")
        {
            for _ in 0..DISTANCE {
                pos = offset(pos, 1);
                let next = read(p, pos)?;
                if next.name() != state.name() {
                    return source(p, pos);
                }
                if !down(next) {
                    return None;
                }
            }
            return None;
        }
        if !open(p, state) {
            return None;
        }
    }
    None
}

pub(super) fn tick(p: &mut Patch<'_>, pos: Pos, state: &BlockState) -> io::Result<()> {
    let (new, event) = match arriving(p, pos) {
        Some(Fluid::Lava) if *state.name() == EMPTY => (BlockState::new(LAVA), 1046),
        Some(Fluid::Water | Fluid::Mud) => {
            let Some(new) = precipitation::water_layer(state) else {
                return Ok(());
            };
            (new, 1047)
        }
        _ => return Ok(()),
    };
    if precipitation::natural_fill(p, pos, state, new)? {
        p.batch.events.push((pos, event, 0));
    }
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn dripstone_cauldron_checks_source_delay_path_and_natural_fill_veto() -> io::Result<()> {
    use crate::fluids::containers::Reason;
    use std::sync::atomic::{AtomicBool, Ordering};
    let veto = AtomicBool::new(true);
    let settings = crate::play::PlaySettings {
        cauldron_events: Some(Arc::new(move |e, reason| {
            assert_eq!(reason, Reason::NaturalFill);
            assert_eq!(e.source, events::CauldronSource::Natural);
            assert!(e.owner.owns(e.chunk.pos()));
            (!veto.swap(false, Ordering::Relaxed)).then_some(e.new)
        })),
        ..Default::default()
    };
    crops::with_owner(settings, |p| {
        let base = [40, 64, 40];
        let top = [40, 74, 40];
        let at = [40, 76, 40];
        let state = BlockState::new(POINTED)
            .with_property("vertical_direction", "down")
            .with_property("thickness", "tip")
            .with_property("waterlogged", "false");
        let empty = BlockState::new(EMPTY);
        p.set(base, empty.clone())?;
        p.set(top, state.clone())?;
        p.set(offset(top, 1), BlockState::new("minecraft:stone"))?;
        p.set(at, BlockState::new("minecraft:lava"))?;
        assert!(transfer(p, top, LAVA_CHANCE).is_none());
        assert_eq!(
            transfer(p, top, LAVA_CHANCE.next_down()),
            Some(Drip {
                tip: top,
                target: base,
                name: EMPTY,
                delay: 60
            })
        );
        tick(p, base, &empty)?; // cancelled
        assert_eq!(p.block(base), Some(empty.clone()));
        assert!(p.batch.events.is_empty());
        p.set([40, 66, 40], BlockState::new("minecraft:glass"))?;
        assert!(transfer(p, top, 0.).is_none());
        tick(p, base, &empty)?;
        assert_eq!(p.block(base), Some(empty.clone()));
        p.set([40, 66, 40], BlockState::new("minecraft:air"))?;
        tick(p, base, &empty)?;
        assert_eq!(*p.block(base).unwrap().name(), LAVA);
        assert_eq!(p.batch.events, [(base, 1046, 0)]);
        p.set(base, empty.clone())?;
        p.set(
            at,
            BlockState::new("minecraft:water").with_property("level", "1"),
        )?;
        tick(p, base, &empty)?;
        assert_eq!(p.block(base), Some(empty));
        p.set(at, BlockState::new("minecraft:water"))?;
        assert!(transfer(p, top, WATER_CHANCE).is_none());
        for level in ["1", "2", "3", "3"] {
            assert!(transfer(p, top, WATER_CHANCE.next_down()).is_some());
            let now = p.block(base).unwrap();
            tick(p, base, &now)?;
            assert_eq!(
                p.block(base),
                Some(BlockState::new(WATER).with_property("level", level))
            );
        }
        assert_eq!(p.batch.events.len(), 4);
        assert_eq!(p.batch.events[3], (base, 1047, 0));
        Ok(())
    })
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn seeded_dripstone_grows_down_then_builds_a_stalagmite() -> io::Result<()> {
    use crate::random::LegacyRandomSource;
    crops::with_owner(Default::default(), |p| {
        let root = [40, 74, 40];
        p.set(
            offset(root, 1),
            BlockState::new("minecraft:dripstone_block"),
        )?;
        p.set([40, 76, 40], BlockState::new("minecraft:water"))?;
        p.set([40, 71, 40], BlockState::new("minecraft:stone"))?;
        p.set(
            root,
            BlockState::new(POINTED)
                .with_property("vertical_direction", "down")
                .with_property("thickness", "tip")
                .with_property("waterlogged", "false"),
        )?;
        let mut timers = fire::schedule::Updates::default();
        for downwards in [true, false, true] {
            let seed = (0..10_000)
                .find(|&seed| {
                    let mut random = LegacyRandomSource::new(seed);
                    random.next_float();
                    random.next_float() < GROWTH_CHANCE && random.next_boolean() == downwards
                })
                .unwrap();
            random_tick(p, root, &mut LegacyRandomSource::new(seed), &mut timers)?;
        }
        for (pos, direction, thickness) in [
            (root, "down", "frustum"),
            ([40, 73, 40], "down", "tip_merge"),
            ([40, 72, 40], "up", "tip_merge"),
        ] {
            let state = p.block(pos).unwrap();
            assert_eq!(*state.name(), POINTED);
            assert_eq!(*state.property("vertical_direction").unwrap(), direction);
            assert_eq!(*state.property("thickness").unwrap(), thickness);
        }
        Ok(())
    })
}
