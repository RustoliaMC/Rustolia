use super::*;
use crate::{chunk::BlockState, region::ChunkPos};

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
        Some(BTreeSet::from([(Kind::Gravel, LOW)]))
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
    assert_eq!(data.terrain_tick_keys().unwrap().len(), 3);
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
    let other = change(row.clone(), "i", Tag::String("minecraft:sand".into()));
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
