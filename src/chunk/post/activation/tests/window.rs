use super::*;

mod water;

fn image(pos: ChunkPos, layers: &[&str], marks: &[i16]) -> ChunkData {
    let layers: Vec<_> = layers
        .iter()
        .map(|&name| (1, BlockState::new(name)))
        .collect();
    let mut data = ChunkData::new_flat(pos, -4, 24, &layers, "minecraft:plains").unwrap();
    let mut rows = vec![Tag::List(Vec::new()); SECTIONS];
    rows[0] = Tag::List(marks.iter().copied().map(Tag::Short).collect());
    data.fields.insert("PostProcessing", Tag::List(rows));
    data
}

#[test]
fn window_keeps_input_order_and_single_column_identity() {
    let first = sample();
    let second = image(ChunkPos::new(-2, 1), &[], &[0x101]);
    let at = [-31, -64, 17];
    let mut plan = Transition {
        changes: vec![],
        queues: Plan {
            attempts: 30,
            ticks: vec![tick(Kind::Water, MID, 6), tick(Kind::Sand, at, 24)],
        },
    };
    let outputs = ChunkData::stage_terrain_window(&[&first, &second], &plan, |_| None).unwrap();
    assert_eq!(outputs.len(), 2);
    assert_eq!(outputs[0].pos(), first.pos());
    assert_eq!(outputs[1].pos(), second.pos());
    assert_eq!(
        outputs[0].fluid_ticks().unwrap(),
        [saved_tick(&plan.queues.ticks[0])]
    );
    assert_eq!(
        outputs[1].block_ticks().unwrap(),
        [saved_tick(&plan.queues.ticks[1])]
    );
    assert!(outputs.iter().all(|data| data.terrain_marks().is_none()));
    assert!(ChunkData::stage_terrain_window(&[&second, &first], &plan, |_| None).is_err());

    plan.queues.attempts = 24;
    plan.queues.ticks.pop();
    let single = ChunkData::stage_terrain_window(&[&first], &plan, |_| None).unwrap();
    let mut direct = first.clone();
    direct.apply_terrain_transition(&plan, |_| None).unwrap();
    assert_eq!(single[0].to_nbt(), direct.to_nbt());
    assert_eq!(single[0].to_nbt(), outputs[0].to_nbt());
    assert_eq!(first.to_nbt(), sample().to_nbt());
}

#[test]
fn window_disallows_empty_stale_duplicate_distant_or_oversized_inputs() {
    let first = sample();
    let empty = image(ChunkPos::new(0, 2), &[], &[]);
    assert!(empty.terrain_rows_empty());
    assert!(
        empty
            .terrain_window_marks()
            .unwrap()
            .iter()
            .all(Vec::is_empty)
    );
    assert!(empty.terrain_marks().is_none());
    let far = image(ChunkPos::new(2, 1), &[], &[0]);
    let limit = image(ChunkPos::new(-1_875_001, 0), &[], &[0]);
    let mut edited = image(ChunkPos::new(0, 2), &[], &[0]);
    edited
        .set_block(0, 0, 32, BlockState::new("minecraft:stone"))
        .unwrap();
    let mut broken = image(ChunkPos::new(0, 2), &[], &[0]);
    broken.set_fluid_ticks(vec![Tag::Byte(0)]);
    let before = first.to_nbt();
    let reject = |images: &[&ChunkData]| {
        assert!(ChunkData::stage_terrain_window(images, &Transition::default(), |_| None).is_err());
    };
    reject(&[]);
    reject(&[&empty]);
    reject(&[&first; 10]);
    reject(&[&first, &first.clone()]);
    reject(&[&limit]);
    for bad in [&far, &empty, &edited, &broken] {
        reject(&[&first, bad]);
    }
    let all: Vec<_> = (-1..=1)
        .flat_map(|x| (-1..=1).map(move |z| image(ChunkPos::new(x, z), &[], &[0])))
        .collect();
    let images = all.iter().collect::<Vec<_>>();
    let mut plan = Transition::default();
    plan.queues.attempts = 54;
    plan.queues
        .ticks
        .push(tick(Kind::Gravel, [16, -64, 16], 53));
    assert_eq!(
        ChunkData::stage_terrain_window(&images, &plan, |_| None)
            .unwrap()
            .len(),
        9
    );
    plan.queues.attempts += 1;
    assert!(ChunkData::stage_terrain_window(&images, &plan, |_| None).is_err());
    assert_eq!(first.to_nbt(), before);
}

const EDGE: [i32; 3] = [-1, -63, -8];
const UPPER: [i32; 3] = [-1, -62, -8];
const EAST: [i32; 3] = [0, -63, -8];
const SIDE: [i32; 3] = [0, -62, -8];
const CAP: [i32; 3] = [-1, -61, -8];
const LOCAL: [i32; 3] = [2, -62, -8];

fn edge_pair() -> (ChunkData, ChunkData, impl Fn(StateId) -> Option<u32> + Copy) {
    let (bound, map) = bound_column();
    let mut left = image(
        ChunkPos::new(-1, -1),
        &[
            "minecraft:magma_block",
            "minecraft:water",
            "minecraft:water",
            "minecraft:sand",
        ],
        &[0x81f, 0x82f],
    );
    let mut right = image(
        ChunkPos::new(0, -1),
        &["minecraft:stone", "minecraft:water", "minecraft:gravel"],
        &[0x822],
    );
    left.live_blocks = bound.live_blocks.clone();
    right.live_blocks = bound.live_blocks;
    (left, right, map)
}

fn edge_plan() -> Transition {
    use Kind::*;
    // Eleven callbacks from two changes, seven attempts on the upper
    // segment's second visit and six from the receiver's own gravel mark.
    Transition {
        changes: [EDGE, UPPER]
            .map(|position| Change {
                position,
                before: SOURCE,
                after: DRAG,
            })
            .to_vec(),
        queues: Plan {
            attempts: 24,
            ticks: vec![
                tick(Water, [-2, -63, -8], 0),
                tick(Water, EAST, 1),
                tick(Water, [-1, -63, -9], 2),
                tick(Water, [-1, -63, -7], 3),
                tick(Water, UPPER, 4),
                tick(Water, [-2, -62, -8], 5),
                tick(Gravel, SIDE, 6),
                tick(Water, [-1, -62, -9], 7),
                tick(Water, [-1, -62, -7], 8),
                tick(Water, EDGE, 9),
                tick(Sand, CAP, 10),
                tick(BubbleColumn, UPPER, 16),
                tick(Gravel, LOCAL, 18),
            ],
        },
    }
}

#[test]
#[ignore = "requires local 26.3 registry"]
fn mark_free_neighbor_can_receive_only_verified_face_ticks() {
    let (left, mut right, map) = edge_pair();
    right.fields.insert(
        "PostProcessing",
        Tag::List(vec![Tag::List(Vec::new()); SECTIONS]),
    );
    let mut plan = edge_plan();
    plan.queues.ticks.pop(); // no local gravel mark
    plan.queues.attempts -= 6;
    let water = saved_tick(&plan.queues.ticks[1]);
    let gravel = saved_tick(&plan.queues.ticks[6]);
    let before = right.to_nbt();
    for inputs in [[&left, &right], [&right, &left]] {
        let results = ChunkData::stage_terrain_window(&inputs, &plan, map).unwrap();
        let receiver = usize::from(inputs[0].pos() == left.pos());
        assert_eq!(results[receiver].pos(), right.pos());
        assert_eq!(results[receiver].block_revision(), 0);
        assert_eq!(
            results[receiver].fluid_ticks().unwrap(),
            std::slice::from_ref(&water)
        );
        assert_eq!(
            results[receiver].block_ticks().unwrap(),
            std::slice::from_ref(&gravel)
        );
        assert_eq!(results[1 - receiver].block_revision(), 2);
        assert!(results.iter().all(ChunkData::terrain_rows_empty));
    }
    assert_eq!(right.to_nbt(), before);
    // The unrelated gravel tick at LOCAL has no source mark in this receiver.
    assert!(ChunkData::stage_terrain_window(&[&left, &right], &edge_plan(), map).is_err());
    let mut broken = right.clone();
    broken.set_block_ticks(vec![Tag::Byte(0)]);
    assert!(ChunkData::stage_terrain_window(&[&left, &broken], &plan, map).is_err());
    let mut broken = right.clone();
    broken.fields.insert(DONE, Tag::Byte(1));
    assert!(ChunkData::stage_terrain_window(&[&left, &broken], &plan, map).is_err());
    let mut broken = right.clone();
    broken.fields.insert(
        "PostProcessing",
        Tag::List(vec![Tag::List(Vec::new()); SECTIONS - 1]),
    );
    assert!(!broken.terrain_rows_empty());
    assert!(ChunkData::stage_terrain_window(&[&left, &broken], &plan, map).is_err());

    // Both callbacks were already pending. The planner suppresses both
    // additions but still requires the receiver and all of its original NBT.
    right.set_fluid_ticks(vec![change(water, "t", Tag::Int(-5))]);
    right.set_block_ticks(vec![change(gravel, "custom", Tag::Long(185))]);
    plan.queues.ticks.retain(|tick| tick.position[0] < 0);
    let results = ChunkData::stage_terrain_window(&[&left, &right], &plan, map).unwrap();
    assert_eq!(results[1].to_nbt(), right.to_nbt());

    // Inert faces issue no scheduling attempts, but must also be present.
    let mut inert = image(right.pos(), &["minecraft:stone"; 3], &[]);
    inert.live_blocks = right.live_blocks;
    for tick in &mut plan.queues.ticks {
        tick.order -= u32::from(tick.order > 1) + u32::from(tick.order > 6);
    }
    plan.queues.attempts -= 2;
    let results = ChunkData::stage_terrain_window(&[&left, &inert], &plan, map).unwrap();
    assert_eq!(results[1].to_nbt(), inert.to_nbt());
    assert!(ChunkData::stage_terrain_window(&[&left], &plan, map).is_err());
}

#[test]
#[ignore = "requires local 26.3 registry"]
fn edge_callbacks_route_before_local_marks_and_preserve_prior_payloads() {
    let (left, mut right, map) = edge_pair();
    let plan = edge_plan();
    let ticks = &plan.queues.ticks;
    let old = change(
        saved_tick(&ticks[1]),
        "i",
        Tag::String("minecraft:flowing_water".into()),
    );
    let old = change(old, "custom", Tag::Long(769));
    right.set_fluid_ticks(vec![old.clone()]);
    right.fields.insert("owner", Tag::Long(377));
    let before = [left.to_nbt(), right.to_nbt()];
    let outputs = ChunkData::stage_terrain_window(&[&left, &right], &plan, map).unwrap();
    let source = &outputs[0];
    let receiver = &outputs[1];
    assert_eq!(source.block_revision(), 2);
    assert_eq!(receiver.block_revision(), 0);
    assert_eq!(receiver.fields.get("owner"), Some(&Tag::Long(377)));
    assert_eq!(
        receiver.fluid_ticks().unwrap(),
        [old, saved_tick(&ticks[1])]
    );
    assert_eq!(
        receiver.block_ticks().unwrap(),
        [saved_tick(&ticks[6]), saved_tick(&ticks[12])]
    );
    assert_eq!(
        source.block_ticks().unwrap(),
        [saved_tick(&ticks[10]), saved_tick(&ticks[11])]
    );
    assert_eq!(source.fluid_ticks().unwrap().len(), 8);
    assert!(outputs.iter().all(|data| data.terrain_marks().is_none()));
    assert_eq!([left.to_nbt(), right.to_nbt()], before);

    let gravel = change(saved_tick(&ticks[6]), "t", Tag::Int(-7));
    let gravel = change(gravel, "custom", Tag::Long(800));
    right.set_block_ticks(vec![gravel.clone()]);
    let outputs = ChunkData::stage_terrain_window(&[&left, &right], &plan, map).unwrap();
    assert_eq!(
        outputs[1].block_ticks().unwrap(),
        [gravel, saved_tick(&ticks[12])]
    );
}

#[test]
#[ignore = "requires local 26.3 registry"]
fn rejects_missing_receivers_invalid_callback_types_and_stale_edges() {
    let (left, right, map) = edge_pair();
    let before = [left.to_nbt(), right.to_nbt()];
    let plan = edge_plan();
    let reject = |inputs: &[&ChunkData], plan: &Transition| {
        assert!(ChunkData::stage_terrain_window(inputs, plan, map).is_err());
    };
    reject(&[&left], &plan);
    let mut absent = edge_plan();
    absent.queues.ticks.retain(|tick| tick.position[0] < 0);
    reject(&[&left], &absent); // no requests doesn't excuse a missing face
    for (index, invalid) in [
        (1, tick(Kind::Water, [16, -63, -8], 1)),
        (1, tick(Kind::Water, EAST, 0)), // previous order in another chunk
        (6, tick(Kind::Sand, SIDE, 6)),
        (6, tick(Kind::Water, SIDE, 6)),
        (10, tick(Kind::Gravel, CAP, 10)),
        (11, tick(Kind::BubbleColumn, EDGE, 16)), // no repeat of the base
        (12, tick(Kind::Gravel, [3, -62, -8], 18)),
    ] {
        let mut wrong = edge_plan();
        wrong.queues.ticks[index] = invalid;
        reject(&[&left, &right], &wrong);
    }
    for state in [
        BlockState::new("minecraft:water").with_property("level", "1"),
        BlockState::new("minecraft:bubble_column"),
        BlockState::new("minecraft:snow"),
        BlockState::new("minecraft:stone"),
    ] {
        let mut bad = right.clone();
        bad.set_block(EAST[0], EAST[1], EAST[2], state).unwrap();
        let mut stale = ChunkData::from_nbt(bad.into_nbt()).unwrap();
        stale.live_blocks = right.live_blocks.clone();
        reject(&[&left, &stale], &plan);
    }
    assert_eq!([left.to_nbt(), right.to_nbt()], before);
}

#[test]
fn edge_mushroom_needs_only_its_marked_owner_and_adds_no_tick() {
    use crate::{level::BuiltinDimension, registry::terrain_registry};
    let mut data = image(
        ChunkPos::new(-1, -1),
        &["minecraft:packed_ice", "minecraft:red_mushroom"],
        &[0x81f],
    );
    let registry = terrain_registry(&["minecraft:packed_ice", "minecraft:red_mushroom"]);
    let raw = registry
        .default_block_state("minecraft:red_mushroom")
        .unwrap();
    let air = registry.default_block_state("minecraft:air").unwrap();
    data.bind_live_blocks(BuiltinDimension::Overworld, registry.into());
    let map = |id| match id {
        SOURCE => Some(raw),
        DRAG => Some(air),
        _ => None,
    };
    let mut plan = Transition {
        changes: vec![Change {
            position: EDGE,
            before: SOURCE,
            after: DRAG,
        }],
        queues: Plan::default(),
    };
    let output = ChunkData::stage_terrain_window(&[&data], &plan, map).unwrap();
    let [x, y, z] = EDGE;
    assert_eq!(
        output[0].block(x, y, z),
        Some(&BlockState::new("minecraft:air"))
    );
    assert!(output[0].terrain_marks().is_none());
    assert!(output[0].fluid_ticks().unwrap().is_empty());
    plan.queues.attempts = 1;
    plan.queues.ticks.push(tick(Kind::Water, EDGE, 0));
    assert!(ChunkData::stage_terrain_window(&[&data], &plan, map).is_err());
    assert_eq!(data.block_revision(), 0);
}

fn dry_lichen(mask: u8) -> crate::registry::BlockState {
    let mut properties: Vec<_> = ["west", "east", "north", "south", "down", "up"]
        .into_iter()
        .enumerate()
        .map(|(i, face)| (face.to_owned(), (mask & (1 << i) != 0).to_string()))
        .collect();
    properties.push(("waterlogged".into(), "false".into()));
    properties.sort_unstable();
    crate::registry::BlockState {
        name: "minecraft:glow_lichen".into(),
        properties,
    }
}

fn lichen_block(mask: u8) -> BlockState {
    let shape = dry_lichen(mask);
    let mut block = BlockState::new(shape.name.as_str());
    for (key, value) in shape.pairs() {
        block = block.with_property(key, value);
    }
    block
}

#[test]
fn dry_lichen_accepts_only_strict_nonempty_subsets_or_air() {
    use super::super::window::lichen_loss;

    let air = crate::registry::BlockState {
        name: "minecraft:air".into(),
        properties: vec![],
    };
    let mut accepted = 0;
    for before in 1..64 {
        let source = dry_lichen(before);
        assert_eq!(lichen_loss(&source, &air).unwrap(), None);
        for after in 0..64 {
            let candidate = lichen_loss(&source, &dry_lichen(after));
            if after != 0 && before != after && after & !before == 0 {
                assert_eq!(candidate.unwrap(), Some(lichen_block(after)));
                accepted += 1;
            } else {
                assert!(
                    candidate.is_err(),
                    "invalid lichen change {before} to {after}"
                );
            }
        }
    }
    assert_eq!(accepted, 602);
    let mut wet = dry_lichen(2);
    wet.properties
        .iter_mut()
        .find(|(key, _)| key == "waterlogged")
        .unwrap()
        .1 = "true".into();
    let mut missing = dry_lichen(2);
    missing.properties.pop();
    let mut duplicated = dry_lichen(2);
    duplicated.properties[0].0 = "east".into();
    let mut malformed = dry_lichen(2);
    malformed.properties[0].1 = "no".into();
    let mut other = dry_lichen(2);
    other.name = "minecraft:stone".into();
    for bad in [wet, missing, duplicated, malformed, other, dry_lichen(0)] {
        assert!(lichen_loss(&bad, &air).is_err());
        assert!(lichen_loss(&dry_lichen(34), &bad).is_err());
    }
}

#[test]
#[ignore = "requires local 26.3 registry"]
fn dry_lichen_edge_and_duplicate_mark_preserve_partial_light_and_clear_full_loss() {
    use crate::{
        level::BuiltinDimension,
        registry::{RegistrySnapshot, VANILLA_SNAPSHOT},
    };
    use std::sync::Arc;

    // The structured 26.3 witness has the same two marks on its eastern
    // border. Support reads belong to the provider's immutable neighborhood.
    const EAST_ONLY: [i32; 3] = [16367, -26, 16460];
    const EAST_UP: [i32; 3] = [16367, -30, 16460];
    let reg = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap());
    let mut data = image(ChunkPos::new(1022, 1028), &[], &[]);
    data.bind_live_blocks(BuiltinDimension::Overworld, reg.clone());
    data.set_block(
        16367,
        -29,
        16460,
        BlockState::new("minecraft:polished_tuff"),
    )
    .unwrap();
    data.set_block(16367, -26, 16460, lichen_block(2)).unwrap();
    data.set_block(16367, -30, 16460, lichen_block(34)).unwrap();
    let mut data = ChunkData::from_nbt(data.into_nbt()).unwrap();
    data.bind_live_blocks(BuiltinDimension::Overworld, reg.clone());
    data.set_section_light(-2, Some(vec![119; 2048]), Some(vec![255; 2048]))
        .unwrap();
    data.mark_lit();
    let set_marks = |data: &mut ChunkData, values: &[i16]| {
        let Tag::List(rows) = data.fields.get_mut("PostProcessing").unwrap() else {
            unreachable!()
        };
        rows[2] = Tag::List(values.iter().copied().map(Tag::Short).collect());
    };
    set_marks(&mut data, &[0xc2f, 0xc2f]);
    let map = |id: StateId| match id.get() {
        0 => reg.default_block_state("minecraft:air"),
        1..=63 => reg.block_id(&lichen_block(id.get() as u8)),
        64 => reg.block_id(&lichen_block(32).with_property("waterlogged", "true")),
        65 => reg.default_block_state("minecraft:stone"),
        66 => Some(u32::MAX),
        _ => None,
    };
    let trim = Change {
        position: EAST_UP,
        before: StateId::new(34),
        after: StateId::new(32),
    };
    let remove = Change {
        position: EAST_ONLY,
        before: StateId::new(2),
        after: StateId::new(0),
    };
    let plan = |changes| Transition {
        changes,
        queues: Plan::default(),
    };
    let stage = |data: &ChunkData, transition: &Transition| {
        ChunkData::stage_terrain_window(&[data], transition, map)
    };
    let before = data.to_nbt();
    let reduced = stage(&data, &plan(vec![trim])).unwrap();
    let one = &reduced[0];
    assert!(one.is_lit());
    assert_eq!(one.block_revision(), 1);
    assert_eq!(one.block_light(16367, -30, 16460), Some(7));
    assert_eq!(one.sky_light(16367, -30, 16460), Some(15));
    assert_eq!(one.fields.get("Heightmaps"), data.fields.get("Heightmaps"));
    assert_eq!(one.block(16367, -30, 16460), Some(&lichen_block(32)));
    assert!(one.terrain_rows_empty());
    assert!(one.block_ticks().unwrap().is_empty() && one.fluid_ticks().unwrap().is_empty());

    assert!(stage(&data, &plan(vec![trim, trim])).is_err());
    assert!(stage(&data, &plan(vec![remove])).is_err()); // the east-only cell is unmarked
    for id in [1, 34, 35, 64, 65, 66, 67] {
        let invalid = Change {
            after: StateId::new(id),
            ..trim
        };
        assert!(stage(&data, &plan(vec![invalid])).is_err());
    }
    let stale = Change {
        before: StateId::new(2),
        ..trim
    };
    assert!(stage(&data, &plan(vec![stale])).is_err());
    let mut wet = plan(vec![trim]);
    wet.queues.attempts = 1;
    wet.queues.ticks.push(tick(Kind::Water, EAST_UP, 0));
    assert!(stage(&data, &wet).is_err());
    assert_eq!(data.to_nbt(), before);

    set_marks(&mut data, &[0xc6f, 0xc2f, 0xc2f]);
    assert!(stage(&data, &plan(vec![trim, remove])).is_err());
    data.apply_terrain_transition(&plan(vec![remove, trim]), map)
        .unwrap();
    assert_eq!(data.block_revision(), 2);
    assert!(!data.is_lit());
    assert!(data.block_light(16367, -30, 16460).is_none());
    assert!(data.terrain_rows_empty());
    assert!(data.block_ticks().unwrap().is_empty() && data.fluid_ticks().unwrap().is_empty());
    let saved = ChunkData::from_nbt(data.into_nbt()).unwrap();
    assert_eq!(
        saved.block(16367, -26, 16460),
        Some(&BlockState::new("minecraft:air"))
    );
    assert_eq!(saved.block(16367, -30, 16460), Some(&lichen_block(32)));
    assert_eq!(
        saved.heightmap("WORLD_SURFACE", 16367, 16460, 384).unwrap(),
        Some(-28)
    );
}
