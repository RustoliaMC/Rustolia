//! End-to-end staging with synthetic pockets in a bound Overworld owner.

use super::*;
use crate::{
    level::BuiltinDimension,
    registry::{RegistrySnapshot, VANILLA_SNAPSHOT},
};
use std::sync::Arc;

const AT: [i32; 3] = [-8, -63, -8];
const WEST: [i32; 3] = [-9, -63, -8];
const AIR: StateId = StateId::new(0);
const SHALLOW: StateId = StateId::new(90);

fn mapping(registry: &RegistrySnapshot) -> impl Fn(StateId) -> Option<u32> + Copy {
    let air = registry.default_block_state("minecraft:air");
    let flow = registry.block_state_id("minecraft:water", &[("level", "1")]);
    let source = registry.default_block_state("minecraft:water");
    move |id| match id {
        AIR => air,
        SHALLOW => flow,
        SOURCE => source,
        _ => None,
    }
}

fn pocket(
    registry: &Arc<RegistrySnapshot>,
    [dx, dz]: [i32; 2],
    wall: &str,
) -> (ChunkData, Transition) {
    let [x, y, z] = AT;
    let target = [x + dx, y, z + dz];
    let mut data = image(ChunkPos::new(-1, -1), &[wall, wall], &[0x818]);
    data.bind_live_blocks(BuiltinDimension::Overworld, registry.clone());
    for [px, py, pz] in [AT, [x - dx, y, z - dz]] {
        data.set_block(px, py, pz, BlockState::new("minecraft:water"))
            .unwrap();
    }
    data.set_block(target[0], y, target[2], BlockState::new("minecraft:air"))
        .unwrap();
    let mut data = ChunkData::from_nbt(data.into_nbt()).unwrap();
    data.bind_live_blocks(BuiltinDimension::Overworld, registry.clone());
    data.set_section_light(-4, Some(vec![17; 2048]), Some(vec![255; 2048]))
        .unwrap();
    data.mark_lit();
    (data, transition(target))
}

fn transition(target: [i32; 3]) -> Transition {
    Transition {
        changes: vec![Change {
            position: target,
            before: AIR,
            after: SHALLOW,
        }],
        queues: Plan {
            attempts: 3,
            ticks: vec![
                tick(Kind::FlowingWater, target, 0),
                tick(Kind::Water, AT, 1),
            ],
        },
    }
}

#[test]
#[ignore = "requires local 26.3 registry"]
fn flowing_cell_invalidates_light_and_updates_all_live_heightmaps() {
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap());
    let map = mapping(&registry);
    for (direction, wall) in [
        ([-1, 0], "minecraft:deepslate"),
        ([1, 0], "minecraft:stone"),
        ([0, -1], "minecraft:stone"),
        ([0, 1], "minecraft:deepslate"),
    ] {
        let (input, plan) = pocket(&registry, direction, wall);
        let [x, y, z] = plan.changes[0].position;
        assert!(input.is_lit());
        let output = ChunkData::stage_terrain_window(&[&input], &plan, map)
            .unwrap()
            .pop()
            .unwrap();
        assert_eq!(input.block_revision(), 0);
        assert!(!input.terrain_rows_empty());
        assert!(output.terrain_rows_empty());
        assert_eq!(output.block_revision(), 1);
        assert!(!output.is_lit());
        assert!(output.block_light(x, y, z).is_none());
        assert!(output.sky_light(x, y, z).is_none());
        let saved = ChunkData::from_nbt(output.into_nbt()).unwrap();
        assert_eq!(
            saved.block(x, y, z),
            Some(&BlockState::new("minecraft:water").with_property("level", "1"))
        );
        assert_eq!(saved.block(AT[0], y, AT[2]), input.block(AT[0], y, AT[2]));
        for name in [
            "WORLD_SURFACE",
            "MOTION_BLOCKING",
            "MOTION_BLOCKING_NO_LEAVES",
            "OCEAN_FLOOR",
        ] {
            assert_eq!(input.heightmap(name, x, z, 384).unwrap(), Some(y));
            assert_eq!(
                saved.heightmap(name, x, z, 384).unwrap(),
                Some(y + i32::from(name != "OCEAN_FLOOR"))
            );
        }
        assert!(saved.block_ticks().unwrap().is_empty());
        assert_eq!(
            saved.fluid_ticks().unwrap(),
            plan.queues.ticks.iter().map(saved_tick).collect::<Vec<_>>()
        );
        assert_eq!(Kind::FlowingWater.delay(), 5);
    }
}

#[test]
#[ignore = "requires local 26.3 registry"]
fn pocket_preserves_prior_ticks_and_relative_order_among_unrelated_marks() {
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap());
    let (mut data, mut plan) = pocket(&registry, [-1, 0], "minecraft:stone");
    // A previous flowing tick suppresses just the first attempt. A prior
    // still-water tick at that same target is a separate key.
    let prior = change(saved_tick(&plan.queues.ticks.remove(0)), "t", Tag::Int(11));
    let prior = change(change(prior, "p", Tag::Int(-1)), "extra", Tag::Long(45));
    let still = saved_tick(&tick(Kind::Water, WEST, 0));
    data.set_fluid_ticks(vec![prior.clone(), still.clone()]);
    data.set_block(-14, -63, -14, BlockState::new("minecraft:gravel"))
        .unwrap();
    let mut data = ChunkData::from_nbt(data.into_nbt()).unwrap();
    data.bind_live_blocks(BuiltinDimension::Overworld, registry.clone());
    let Tag::List(rows) = data.fields.get_mut("PostProcessing").unwrap() else {
        unreachable!()
    };
    rows[0] = Tag::List(vec![
        Tag::Short(0x212),
        Tag::Short(0x818),
        Tag::Short(0x212),
    ]);
    plan.queues.attempts = 15;
    plan.queues.ticks[0].order = 7;
    plan.queues
        .ticks
        .insert(0, tick(Kind::Gravel, [-14, -63, -14], 0));
    data.apply_terrain_transition(&plan, mapping(&registry))
        .unwrap();
    assert_eq!(
        data.fluid_ticks().unwrap(),
        [prior, still, saved_tick(&plan.queues.ticks[1])]
    );
    assert_eq!(
        data.block_ticks().unwrap(),
        [saved_tick(&plan.queues.ticks[0])]
    );
}

#[test]
#[ignore = "requires local 26.3 registry"]
fn water_rejects_stale_or_ambiguous_writes_and_malformed_queues_atomically() {
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap());
    let map = mapping(&registry);
    let (data, plan) = pocket(&registry, [-1, 0], "minecraft:stone");
    let reject = |mut image: ChunkData, candidate: &Transition| {
        let before = image.to_nbt();
        assert!(image.apply_terrain_transition(candidate, map).is_err());
        assert_eq!(image.to_nbt(), before);
        assert!(image.is_lit());
    };
    for marks in [
        vec![0x817],
        vec![0x818, 0x817],
        vec![0x817, 0x818],
        vec![0x818, 0x818],
        vec![0x819],
    ] {
        let mut bad = data.clone();
        let Tag::List(rows) = bad.fields.get_mut("PostProcessing").unwrap() else {
            unreachable!()
        };
        rows[0] = Tag::List(marks.into_iter().map(Tag::Short).collect());
        reject(bad, &plan);
    }
    for (before, after) in [(SOURCE, SHALLOW), (AIR, SOURCE), (AIR, AIR), (AIR, DRAG)] {
        let mut bad = transition(WEST);
        bad.changes[0] = Change {
            position: WEST,
            before,
            after,
        };
        reject(data.clone(), &bad);
    }
    for attempts in [2, 4] {
        let mut bad = transition(WEST);
        bad.queues.attempts = attempts;
        reject(data.clone(), &bad);
    }
    let mut bad = transition(WEST);
    bad.queues.ticks.push(tick(Kind::Water, AT, 2));
    reject(data.clone(), &bad);
    let mut bad = transition(WEST);
    bad.changes.push(bad.changes[0]);
    reject(data.clone(), &bad);
    bad.changes[1].position = [-7, -63, -8]; // a second write to the rear source
    reject(data.clone(), &bad);
    let mut bad = data.clone();
    bad.set_fluid_ticks(vec![saved_tick(&plan.queues.ticks[0])]);
    reject(bad, &plan);
    let mut unchanged = data.clone();
    let before = data.to_nbt();
    assert!(unchanged.apply_terrain_plan(&plan.queues).is_err());
    assert_eq!(unchanged.to_nbt(), before);
}
