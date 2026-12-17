use super::*;
use crate::region::ChunkPos;

mod window;

const LOW: [i32; 3] = [-16, -64, 32];
const MID: [i32; 3] = [-14, 0, 37];
const HIGH: [i32; 3] = [-1, 319, 47];

fn sample() -> ChunkData {
    let mut data =
        ChunkData::new_flat(ChunkPos::new(-1, 2), -4, 24, &[], "minecraft:plains").unwrap();
    let mut rows = vec![Tag::List(Vec::new()); SECTIONS];
    rows[0] = Tag::List(vec![Tag::Short(0)]);
    rows[4] = Tag::List(vec![Tag::Short(0x502), Tag::Short(0x502)]);
    rows[23] = Tag::List(vec![Tag::Short(4095)]);
    data.fields.insert("PostProcessing", Tag::List(rows));
    data
}

fn tick(kind: Kind, position: [i32; 3], order: u32) -> Tick {
    Tick {
        kind,
        position,
        order,
    }
}

fn change(mut entry: Tag, field: &str, value: Tag) -> Tag {
    let Tag::Compound(fields) = &mut entry else {
        unreachable!()
    };
    fields.insert(field, value);
    entry
}

fn reject(data: &mut ChunkData, plan: &Plan) {
    let before = data.to_nbt();
    assert!(data.apply_terrain_plan(plan).is_err());
    assert_eq!(data.to_nbt(), before);
}

#[test]
fn preserves_offsets_and_appends_saved_requests_once() {
    let mut data = sample();
    let marks = data.terrain_marks().unwrap();
    assert_eq!(marks[0], [0]);
    assert_eq!(marks[4], [0x502, 0x502]);
    assert_eq!(marks[23], [4095]);
    assert_eq!(data.fluid_post_positions().unwrap(), [LOW, MID, MID, HIGH]);
    let gravel = change(saved_tick(&tick(Kind::Gravel, LOW, 0)), "t", Tag::Int(-4));
    let gravel = change(gravel, "custom", Tag::Long(555));
    let flowing = change(
        saved_tick(&tick(Kind::Water, MID, 0)),
        "i",
        Tag::String("minecraft:flowing_water".into()),
    );
    data.set_block_ticks(vec![gravel.clone()]);
    data.set_fluid_ticks(vec![flowing.clone()]);
    assert_eq!(
        data.terrain_tick_keys(),
        Some(BTreeSet::from([
            (Kind::Gravel, LOW),
            (Kind::FlowingWater, MID)
        ]))
    );
    let plan = Plan {
        attempts: 24,
        ticks: vec![
            tick(Kind::Gravel, LOW, 0),
            tick(Kind::Water, MID, 6),
            tick(Kind::Water, MID, 12),
            tick(Kind::Gravel, HIGH, 18),
        ],
    };
    data.apply_terrain_plan(&plan).unwrap();
    assert_eq!(data.terrain_tick_keys().unwrap().len(), 4);
    for (queue, original, kind, at) in [
        (
            data.block_ticks().unwrap(),
            gravel,
            "minecraft:gravel",
            HIGH,
        ),
        (data.fluid_ticks().unwrap(), flowing, "minecraft:water", MID),
    ] {
        assert_eq!(queue.len(), 2);
        assert_eq!(queue[0], original);
        let Tag::Compound(added) = &queue[1] else {
            unreachable!()
        };
        assert_eq!(*field_string(added, "i").unwrap(), kind);
        assert_eq!(
            ["x", "y", "z"].map(|key| field_int(added, key).unwrap()),
            at
        );
        assert_eq!(
            field_int(added, "t").unwrap(),
            if at == HIGH { 2 } else { 5 }
        );
        assert_eq!(field_int(added, "p").unwrap(), 0);
    }
    assert_eq!(
        data.fields.get("PostProcessing"),
        Some(&Tag::List(vec![Tag::List(Vec::new()); SECTIONS]))
    );
    assert!(data.fields.get(DONE).is_none());
    assert!(data.terrain_marks().is_none());
    reject(&mut data, &plan);
}

#[test]
fn complete_no_effect_plan_consumes_marks_without_scheduling() {
    let mut data = sample();
    data.apply_terrain_plan(&Plan::default()).unwrap();
    assert!(data.terrain_marks().is_none());
    assert!(data.block_ticks().unwrap().is_empty());
    assert!(data.fluid_ticks().unwrap().is_empty());
}

#[test]
fn rejects_nonstandard_chunks_prior_processing_edits_and_malformed_offsets() {
    let mut data = sample();
    data.version -= 1;
    assert!(data.terrain_marks().is_none());
    let mut data = sample();
    data.status = "minecraft:biomes".into();
    assert!(data.terrain_marks().is_none());
    let mut data = sample();
    data.by_y.remove(&19);
    assert!(data.terrain_marks().is_none());
    let mut data = sample();
    data.set_block(-1, 319, 47, BlockState::new("minecraft:stone"))
        .unwrap();
    assert!(data.terrain_marks().is_none());
    let mut data = sample();
    data.fields.insert(DONE, Tag::Byte(1));
    reject(&mut data, &Plan::default());
    let mut data = sample();
    for size in [0, 23, 25] {
        data.fields.insert(
            "PostProcessing",
            Tag::List(vec![Tag::List(vec![Tag::Short(0)]); size]),
        );
        assert!(data.terrain_marks().is_none());
    }
    for bad in [Tag::Int(4), Tag::Short(-1), Tag::Short(4096)] {
        let mut data = sample();
        let Tag::List(rows) = data.fields.get_mut("PostProcessing").unwrap() else {
            unreachable!()
        };
        rows[23] = Tag::List(vec![bad]);
        reject(&mut data, &Plan::default());
    }
    let mut data = sample();
    let Tag::List(rows) = data.fields.get_mut("PostProcessing").unwrap() else {
        unreachable!()
    };
    rows[0] = Tag::List(vec![Tag::Short(0); MAX_MARKS]);
    assert!(data.terrain_marks().is_none());
}

#[test]
fn rejects_unknown_misplaced_or_duplicate_ticks_without_consuming_marks() {
    let mut data = sample();
    let old = saved_tick(&tick(Kind::Water, LOW, 0));
    for queue in [
        vec![old.clone(), old.clone()],
        vec![change(old.clone(), "p", Tag::Int(4))],
        vec![change(old.clone(), "t", Tag::Short(0))],
        vec![change(
            old.clone(),
            "i",
            Tag::String("minecraft:ice".into()),
        )],
        vec![change(old.clone(), "x", Tag::Int(0))],
        vec![change(old, "y", Tag::Int(-65))],
    ] {
        data.set_fluid_ticks(queue);
        assert!(data.terrain_tick_keys().is_none());
        reject(&mut data, &Plan::default());
    }
    data.set_fluid_ticks(Vec::new());
    data.set_block_ticks(vec![Tag::Int(1); MAX_TICKS + 1]);
    assert!(data.terrain_tick_keys().is_none());
}

#[test]
fn invalid_final_request_rolls_back_earlier_additions() {
    let mut data = sample();
    let first = tick(Kind::Water, MID, 3);
    for last in [
        tick(Kind::Gravel, HIGH, 3),
        tick(Kind::Gravel, HIGH, 12),
        tick(Kind::Gravel, LOW, 6),
        tick(Kind::Gravel, [0, 319, 47], 6),
        tick(Kind::Gravel, [-1, 320, 47], 6),
        tick(Kind::Gravel, [-2, 319, 47], 6),
    ] {
        reject(
            &mut data,
            &Plan {
                attempts: 12,
                ticks: vec![first, last],
            },
        );
    }
    reject(
        &mut data,
        &Plan {
            attempts: 25,
            ticks: vec![first],
        },
    );
}

#[test]
#[ignore = "requires local 26.3 registry"]
fn bound_registry_allows_unrelated_saved_block_ticks() {
    use crate::{
        level::BuiltinDimension,
        registry::{RegistrySnapshot, VANILLA_SNAPSHOT},
    };
    let mut data = sample();
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    data.bind_live_blocks(BuiltinDimension::Overworld, registry.into());
    let row = saved_tick(&tick(Kind::Gravel, LOW, 0));
    let other = change(row.clone(), "i", Tag::String("minecraft:red_sand".into()));
    data.set_block_ticks(vec![other.clone()]);
    assert!(data.terrain_tick_keys().unwrap().is_empty());
    data.apply_terrain_plan(&Plan::default()).unwrap();
    assert_eq!(data.block_ticks().unwrap(), [other]);
    data.set_block_ticks(vec![change(
        row,
        "i",
        Tag::String("minecraft:unknown".into()),
    )]);
    assert!(data.terrain_tick_keys().is_none());
}

// Engine-local IDs deliberately differ from the host's registry.
const SOURCE: StateId = StateId::new(17);
const DRAG: StateId = StateId::new(22);
const BASE: [i32; 3] = [-8, -63, 40];
const TOP: [i32; 3] = [-8, -62, 40];

fn column() -> Transition {
    // Two sources over magma surrounded by still water. Each write notifies
    // four horizontal neighbors and one vertical water-bearing neighbor.
    let neighbors = [
        [-9, -63, 40],
        [-7, -63, 40],
        [-8, -63, 39],
        [-8, -63, 41],
        TOP,
        [-9, -62, 40],
        [-7, -62, 40],
        [-8, -62, 39],
        [-8, -62, 41],
        BASE,
    ];
    Transition {
        changes: [BASE, TOP]
            .map(|position| Change {
                position,
                before: SOURCE,
                after: DRAG,
            })
            .to_vec(),
        queues: Plan {
            attempts: 10,
            ticks: neighbors
                .into_iter()
                .zip(0..)
                .map(|(at, order)| tick(Kind::Water, at, order))
                .collect(),
        },
    }
}

#[test]
fn transitions_without_changes_preserve_strict_mark_checks() {
    let mut data = sample();
    let mut plan = Transition::default();
    plan.queues.attempts = 1;
    plan.queues.ticks.push(tick(Kind::Water, [-13, 0, 37], 0));
    let before = data.to_nbt();
    assert!(data.apply_terrain_transition(&plan, |_| None).is_err());
    assert!(data.apply_terrain_transition(&column(), |_| None).is_err());
    assert_eq!(data.to_nbt(), before);
    plan.queues.ticks[0].position = MID;
    data.apply_terrain_transition(&plan, |_| panic!("unexpected mapping"))
        .unwrap();
    assert_eq!(
        data.fluid_ticks().unwrap(),
        [saved_tick(&plan.queues.ticks[0])]
    );
}

fn bound_column() -> (ChunkData, impl Fn(StateId) -> Option<u32> + Copy) {
    use crate::{
        level::BuiltinDimension,
        registry::{RegistrySnapshot, VANILLA_SNAPSHOT},
    };
    let mut data = ChunkData::new_flat(
        ChunkPos::new(-1, 2),
        -4,
        24,
        &[
            (1, BlockState::new("minecraft:magma_block")),
            (1, BlockState::new("minecraft:water")),
            (
                1,
                BlockState::new("minecraft:water").with_property("level", "0"),
            ),
        ],
        "minecraft:plains",
    )
    .unwrap();
    let mut rows = vec![Tag::List(Vec::new()); SECTIONS];
    rows[0] = Tag::List(vec![Tag::Short(0x818)]);
    data.fields.insert("PostProcessing", Tag::List(rows));
    data.set_section_light(-4, Some(vec![17; 2048]), Some(vec![255; 2048]))
        .unwrap();
    data.mark_lit();
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let water = registry
        .block_state_id("minecraft:water", &[("level", "0")])
        .unwrap();
    let drag = registry
        .block_state_id("minecraft:bubble_column", &[("drag", "true")])
        .unwrap();
    data.bind_live_blocks(BuiltinDimension::Overworld, registry.into());
    (data, move |id| match id {
        SOURCE => Some(water),
        DRAG => Some(drag),
        _ => None,
    })
}

#[test]
#[ignore = "requires local 26.3 registry"]
fn downward_column_and_water_neighbors_survive_save_together() {
    let (mut data, map) = bound_column();
    let mut transition = column();
    let old = change(
        saved_tick(&transition.queues.ticks.remove(1)),
        "t",
        Tag::Int(-9),
    );
    data.set_fluid_ticks(vec![old.clone()]);
    let mut expected = vec![old];
    expected.extend(transition.queues.ticks.iter().map(saved_tick));
    assert!(data.is_lit());
    data.apply_terrain_transition(&transition, map).unwrap();
    assert_eq!(data.block_revision(), 2);
    assert!(!data.is_lit());
    assert!(data.block_light(-8, -63, 40).is_none());
    assert!(data.sky_light(-8, -63, 40).is_none());
    assert!(data.apply_terrain_transition(&transition, map).is_err());
    let saved = ChunkData::from_nbt(data.into_nbt()).unwrap();
    for [x, y, z] in [BASE, TOP] {
        assert_eq!(
            saved.block(x, y, z),
            Some(&BlockState::new("minecraft:bubble_column"))
        );
    }
    assert_eq!(
        saved.heightmap("WORLD_SURFACE", -8, 40, 384).unwrap(),
        Some(-61)
    );
    assert_eq!(
        saved.heightmap("OCEAN_FLOOR", -8, 40, 384).unwrap(),
        Some(-63)
    );
    assert_eq!(saved.fluid_ticks().unwrap(), expected);
    assert!(saved.block_ticks().unwrap().is_empty());
    assert!(saved.fluid_post_positions().is_none());
    assert!(saved.block_entities().unwrap().is_empty());
}

#[test]
#[ignore = "requires local 26.3 registry"]
fn rejects_stale_mappings_broken_columns_and_unrelated_callbacks_atomically() {
    let (mut data, map) = bound_column();
    let before = data.to_nbt();
    let mut transition = column();
    assert!(
        data.apply_terrain_transition(&transition, |_| None)
            .is_err()
    );
    // The same marks and mapping cannot authorize an edit on flowing water.
    let mut stale = data.clone();
    stale
        .set_block(
            BASE[0],
            BASE[1],
            BASE[2],
            BlockState::new("minecraft:water").with_property("level", "1"),
        )
        .unwrap();
    let mut stale = ChunkData::from_nbt(stale.into_nbt()).unwrap();
    stale.live_blocks = data.live_blocks.clone();
    let stale_before = stale.to_nbt();
    assert!(stale.apply_terrain_transition(&transition, map).is_err());
    assert_eq!(stale.to_nbt(), stale_before);
    assert!(
        data.apply_terrain_transition(&transition, |id| map(if id == SOURCE {
            DRAG
        } else {
            SOURCE
        }))
        .is_err()
    );
    transition.changes[1].after = SOURCE;
    assert!(data.apply_terrain_transition(&transition, map).is_err());
    transition.changes[1].after = DRAG;
    transition.changes[1].before = DRAG;
    assert!(data.apply_terrain_transition(&transition, map).is_err());
    for position in [
        BASE,
        [-16, -63, 40],
        [-8, -64, 40],
        [-8, 319, 40],
        [-7, -62, 40],
    ] {
        let mut transition = column();
        transition.changes[1].position = position;
        assert!(data.apply_terrain_transition(&transition, map).is_err());
    }
    let mut missing = column();
    missing.changes.truncate(1);
    assert!(data.apply_terrain_transition(&missing, map).is_err());
    for bad in [
        tick(Kind::Water, [-9, -62, 39], 9),
        tick(Kind::Water, [-8, -64, 40], 9),
        tick(Kind::Gravel, [-9, -62, 40], 9),
        tick(Kind::Water, [-9, -62, 40], 8),
    ] {
        let mut invalid = column();
        invalid.queues.ticks[9] = bad;
        assert!(data.apply_terrain_transition(&invalid, map).is_err());
    }
    assert_eq!(data.to_nbt(), before);
    assert_eq!(data.block_revision(), 0);
    let occupied = Tag::Compound(
        [
            ("id", Tag::String("minecraft:chest".into())),
            ("x", Tag::Int(TOP[0])),
            ("y", Tag::Int(TOP[1])),
            ("z", Tag::Int(TOP[2])),
        ]
        .into_iter()
        .collect(),
    );
    data.fields
        .insert("block_entities", Tag::List(vec![occupied]));
    let before = data.to_nbt();
    assert!(data.apply_terrain_transition(&column(), map).is_err());
    assert_eq!(data.to_nbt(), before);
    assert!(data.is_lit());
}

#[test]
fn water_and_bubble_ticks_at_the_same_position_keep_separate_keys() {
    let mut data = sample();
    let water = saved_tick(&tick(Kind::Water, MID, 0));
    let bubble = saved_tick(&tick(Kind::BubbleColumn, MID, 0));
    let sand = saved_tick(&tick(Kind::Sand, LOW, 0));
    data.set_block_ticks(vec![bubble.clone(), sand.clone()]);
    data.set_fluid_ticks(vec![water.clone()]);
    assert_eq!(
        data.terrain_tick_keys(),
        Some(BTreeSet::from([
            (Kind::Water, MID),
            (Kind::BubbleColumn, MID),
            (Kind::Sand, LOW)
        ]))
    );
    data.apply_terrain_plan(&Plan::default()).unwrap();
    assert_eq!(data.block_ticks().unwrap(), [bubble, sand]);
    assert_eq!(data.fluid_ticks().unwrap(), [water]);
}

#[test]
#[ignore = "requires local 26.3 registry"]
fn marked_mushroom_removal_invalidates_light_and_survives_reload() {
    use crate::{
        level::BuiltinDimension,
        registry::{RegistrySnapshot, VANILLA_SNAPSHOT},
    };
    let mut data = ChunkData::new_flat(
        ChunkPos::new(-1, 2),
        -4,
        24,
        &[
            (1, BlockState::new("minecraft:packed_ice")),
            (1, BlockState::new("minecraft:brown_mushroom")),
        ],
        "minecraft:plains",
    )
    .unwrap();
    let mut rows = vec![Tag::List(Vec::new()); SECTIONS];
    rows[0] = Tag::List(vec![Tag::Short(0x818)]);
    data.fields.insert("PostProcessing", Tag::List(rows));
    data.set_section_light(-4, Some(vec![17; 2048]), Some(vec![255; 2048]))
        .unwrap();
    data.mark_lit();
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let raw = registry
        .default_block_state("minecraft:brown_mushroom")
        .unwrap();
    let air = registry.default_block_state("minecraft:air").unwrap();
    data.bind_live_blocks(BuiltinDimension::Overworld, registry.into());
    let change = Change {
        position: BASE,
        before: StateId::new(20),
        after: StateId::new(21),
    };
    let map = |id| {
        if id == change.before {
            Some(raw)
        } else if id == change.after {
            Some(air)
        } else {
            None
        }
    };
    let mut plan = Transition {
        changes: vec![change],
        queues: Plan::default(),
    };
    let original = data.to_nbt();
    assert!(data.apply_terrain_transition(&plan, |_| Some(raw)).is_err());
    plan.changes[0].position[0] += 1;
    assert!(data.apply_terrain_transition(&plan, map).is_err());
    plan.changes[0] = change;
    plan.queues.attempts = 1;
    plan.queues.ticks.push(tick(Kind::BubbleColumn, BASE, 0));
    assert!(data.apply_terrain_transition(&plan, map).is_err());
    assert_eq!(data.to_nbt(), original);
    plan.queues = Plan::default();
    data.apply_terrain_transition(&plan, map).unwrap();
    assert_eq!(data.block_revision(), 1);
    assert!(!data.is_lit());
    assert!(data.apply_terrain_transition(&plan, map).is_err());
    let saved = ChunkData::from_nbt(data.into_nbt()).unwrap();
    assert_eq!(
        saved.block(-8, -63, 40),
        Some(&BlockState::new("minecraft:air"))
    );
    assert_eq!(
        saved.block(-7, -63, 40),
        Some(&BlockState::new("minecraft:brown_mushroom"))
    );
    assert_eq!(
        saved.heightmap("WORLD_SURFACE", -8, 40, 384).unwrap(),
        Some(-63)
    );
    assert!(saved.fluid_post_positions().is_none());
    assert_eq!(
        saved.fields.get("PostProcessing"),
        Some(&Tag::List(vec![Tag::List(Vec::new()); SECTIONS]))
    );
}
