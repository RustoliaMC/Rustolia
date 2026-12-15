use rustolia::chunk::{BlockState, ChunkData};
use rustolia::fluids::*;
use rustolia::nbt::{Compound, Tag};
use rustolia::random::LegacyRandomSource;
use rustolia::region::ChunkPos;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::sync::OnceLock;

const POS: [i32; 3] = [-17, 65, 47];
const CELL: ChunkPos = ChunkPos::new(-2, 2);
fn chunk() -> ChunkData {
    ChunkData::new_flat(
        CELL,
        4,
        1,
        &[(1, BlockState::new("minecraft:stone"))],
        "minecraft:plains",
    )
    .unwrap()
}
fn tables() -> (&'static Fluids, &'static RegistrySnapshot) {
    static DATA: OnceLock<(Fluids, RegistrySnapshot)> = OnceLock::new();
    let (f, r) = DATA.get_or_init(|| {
        let r = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
        (Fluids::load(VANILLA_FLUIDS, &r).unwrap(), r)
    });
    (f, r)
}

#[test]
fn queue_keeps_first_request_and_overdue_inactive_ticks_until_unfrozen() {
    let mut queue = FluidTicks::default();
    let water = FluidTick::new(POS, FluidKind::Water, 5);
    assert!(queue.schedule(100, water));
    assert!(!queue.schedule(100, FluidTick { delay: 1, ..water }));
    assert!(queue.schedule(
        100,
        FluidTick {
            kind: FluidKind::FlowingWater,
            ..water
        }
    ));
    assert!(queue.schedule(
        100,
        FluidTick {
            kind: FluidKind::Lava,
            priority: -1,
            ..water
        }
    ));
    let other = FluidTick::new([-16, 65, 47], FluidKind::Lava, 30);
    assert!(queue.schedule(100, other));
    assert_eq!(queue.next_due(), Some(105));
    assert!(queue.drain_due(104, 50).is_empty());
    assert!(queue.drain_due(130, 0).is_empty());
    assert_eq!(
        queue.drain_due_where(130, 1, |p| p != CELL),
        [FluidTick { delay: 0, ..other }]
    );
    assert_eq!(queue.next_due(), Some(105));
    queue.offset_ticks(-50);
    assert_eq!(queue.next_due(), Some(55));
    let mut data = chunk();
    assert!(queue.is_dirty(100));
    queue.save_chunk(&mut data, 100).unwrap();
    assert!(!queue.chunk_dirty(CELL, 100));
    assert!(queue.chunk_dirty(CELL, 101));
    let mut loaded = FluidTicks::default();
    loaded.load_chunk(&data, 700).unwrap();
    assert!(!loaded.is_dirty(700));
    assert_eq!(loaded.next_due(), Some(655));
    assert!(loaded.load_chunk(&data, 700).is_err());
    let due = loaded.drain_due(700, 99);
    assert_eq!(
        due.iter().map(|t| t.kind).collect::<Vec<_>>(),
        [FluidKind::Lava, FluidKind::Water, FluidKind::FlowingWater]
    );
    assert!(due.iter().all(|t| t.delay == -45));
    assert!(loaded.is_empty());
    assert!(loaded.is_dirty(700));
    loaded.save_chunk(&mut data, 700).unwrap();
    assert!(!loaded.is_dirty(701));
    assert!(data.fluid_ticks().unwrap().is_empty());
}

#[test]
fn saved_ticks_preserve_unknown_fields_and_reject_misplaced_or_partial_lists() {
    let mut data = chunk().into_nbt();
    let mut entry: Compound = [
        ("i", Tag::String("minecraft:flowing_lava".into())),
        ("x", Tag::Int(-17)),
        ("y", Tag::Int(65)),
        ("z", Tag::Int(47)),
        ("t", Tag::Int(-4)),
        ("p", Tag::Int(7)),
        ("Custom", Tag::Byte(7)),
    ]
    .into_iter()
    .collect();
    data.insert("fluid_ticks", Tag::List(vec![Tag::Compound(entry.clone())]));
    let mut current = ChunkData::from_nbt(data.clone()).unwrap();
    let mut queue = FluidTicks::default();
    queue.load_chunk(&current, 100).unwrap();
    queue.save_chunk(&mut current, 107).unwrap();
    let [Tag::Compound(out)] = current.fluid_ticks().unwrap() else {
        panic!("missing saved tick")
    };
    assert_eq!(out.get("p"), Some(&Tag::Int(3)));
    assert_eq!(out.get("t"), Some(&Tag::Int(-11)));
    assert_eq!(out.get("Custom"), Some(&Tag::Byte(7)));
    let good = Tag::Compound(entry.clone());
    for (field, bad) in [
        ("x", Tag::Int(-16)),
        ("i", Tag::String("minecraft:fog".into())),
        ("p", Tag::Byte(1)),
    ] {
        let mut broken = entry.clone();
        broken.insert(field, bad);
        data.insert(
            "fluid_ticks",
            Tag::List(vec![good.clone(), Tag::Compound(broken)]),
        );
        let mut pending = FluidTicks::default();
        assert!(
            pending
                .load_chunk(&ChunkData::from_nbt(data.clone()).unwrap(), 100)
                .is_err()
        );
        assert!(pending.is_empty());
    }
    entry.insert("t", Tag::Int(1));
    data.insert("fluid_ticks", Tag::List(vec![good, Tag::Compound(entry)]));
    assert!(
        FluidTicks::default()
            .load_chunk(&ChunkData::from_nbt(data).unwrap(), 0)
            .is_err()
    );
}

#[test]
#[ignore = "requires vanilla registry and fluid snapshots"]
fn source_spread_stale_tick_and_missing_cells() {
    let (f, r) = tables();
    let source = f.source_block(FluidKind::Water);
    let stone = r.default_block_state("minecraft:stone").unwrap();
    let air = r.default_block_state("minecraft:air").unwrap();
    let setting = FluidSettings::default();
    let mut rng = LegacyRandomSource::new(123);
    let view = |x, y, z| {
        if x >= -16 {
            return None;
        }
        Some(if [x, y, z] == POS {
            source
        } else if y < 65 {
            stone
        } else {
            air
        })
    };
    let tick = FluidTick::new(POS, FluidKind::Water, 0);
    let update = f.tick(r, &setting, tick, &mut rng, view).unwrap();
    assert_eq!(update.changes.len(), 3);
    for entry in &update.changes {
        assert_eq!(entry.old, air);
        assert_eq!(
            f.state(entry.new),
            Some(FluidState {
                kind: FluidKind::FlowingWater,
                amount: 7,
                falling: false
            })
        );
        assert_eq!(entry.pos[1], 65);
        assert!(entry.pos[0] < -16);
    }
    assert_eq!(update.ticks.len(), 4);
    assert!(update.ticks.iter().all(|t| t.delay == 5));
    assert!(
        f.tick(
            r,
            &setting,
            FluidTick {
                kind: FluidKind::FlowingWater,
                ..tick
            },
            &mut rng,
            view
        )
        .unwrap()
        .is_empty()
    );
    assert!(
        f.tick(r, &setting, tick, &mut rng, |_, _, _| None)
            .unwrap()
            .is_empty()
    );
    assert!(
        f.tick(r, &setting, tick, &mut rng, |_, _, _| Some(u32::MAX))
            .is_err()
    );
    assert!(
        f.neighbor_update(r, &setting, [i32::MAX, 0, 0], view)
            .is_err()
    );
}

#[test]
#[ignore = "requires vanilla registry and fluid snapshots"]
fn lava_stone_contact_and_soul_soil_basalt() {
    let (f, r) = tables();
    let state = |name: &str| r.default_block_state(&format!("minecraft:{name}")).unwrap();
    let settings = FluidSettings::default();
    let source = f.source_block(FluidKind::Lava);
    let flowing = f
        .block(FluidState {
            kind: FluidKind::FlowingLava,
            amount: 6,
            falling: false,
        })
        .unwrap();
    for (start, neighbor, expected) in [
        (source, "water", "obsidian"),
        (flowing, "water", "cobblestone"),
        (source, "blue_ice", "basalt"),
    ] {
        let update = f
            .neighbor_update(r, &settings, POS, |x, y, z| {
                Some(match [x, y, z] {
                    POS => start,
                    [-17, 64, 47] => state("soul_soil"),
                    [-17, 65, 48] => state(neighbor),
                    _ => state("air"),
                })
            })
            .unwrap();
        assert_eq!(
            update.changes,
            [FluidChange {
                pos: POS,
                old: start,
                new: state(expected)
            }]
        );
        assert_eq!(update.fizz, [POS]);
    }
    let water = state("water");
    let below = [-17, 64, 47];
    let update = f
        .tick(
            r,
            &settings,
            FluidTick::new(POS, FluidKind::Lava, 0),
            &mut LegacyRandomSource::new(33),
            |x, y, z| {
                Some(match [x, y, z] {
                    POS => source,
                    [-17, 64, 47] => water,
                    _ => state("air"),
                })
            },
        )
        .unwrap();
    assert_eq!(
        update.changes,
        [FluidChange {
            pos: below,
            old: water,
            new: state("stone")
        }]
    );
    assert_eq!(update.fizz, [below]);
}

#[test]
#[ignore = "requires vanilla registry and fluid snapshots"]
fn snapshot_checks_integrity_and_all_legacy_levels() {
    let (f, r) = tables();
    for name in ["minecraft:water", "minecraft:lava"] {
        for level in 0..16u8 {
            let id = r
                .block_state_id(name, &[("level", &level.to_string())])
                .unwrap();
            let fluid = f.state(id).unwrap();
            assert_eq!(fluid.legacy_level(), level.min(8));
            assert_eq!(fluid.falling, level >= 8);
            assert_eq!(fluid.kind.source(), level == 0);
            if level <= 8 {
                assert_eq!(f.block(fluid).unwrap(), id);
            }
        }
    }
    let mut bytes = std::fs::read(VANILLA_FLUIDS).unwrap();
    bytes[43] ^= 1;
    assert!(Fluids::from_bytes(&bytes, r).is_err());
    assert!(Fluids::from_bytes(&bytes[..17], r).is_err());
}

#[test]
#[ignore = "requires vanilla registry and fluid snapshots"]
fn channel_advances_after_overdue_chunk_reload_and_recedes_without_source() {
    use std::collections::HashMap;
    let (table, registry) = tables();
    let settings = FluidSettings::default();
    let air = registry.default_block_state("minecraft:air").unwrap();
    let stone = registry.default_block_state("minecraft:stone").unwrap();
    let mut blocks = HashMap::from([(POS, table.source_block(FluidKind::Water))]);
    let view = |blocks: &HashMap<[i32; 3], u32>, x: i32, y: i32, z: i32| {
        Some(if x < POS[0] || z != POS[2] || y < 65 {
            stone
        } else {
            *blocks.get(&[x, y, z]).unwrap_or(&air)
        })
    };
    let mut rng = LegacyRandomSource::new(75);
    let mut queue = FluidTicks::default();
    let notify = |queue: &mut FluidTicks, blocks: &HashMap<[i32; 3], u32>, now| {
        let update = table
            .neighbor_update(registry, &settings, POS, |x, y, z| view(blocks, x, y, z))
            .unwrap();
        assert!(update.changes.is_empty());
        for tick in update.ticks {
            queue.schedule(now, tick);
        }
    };
    let mut advance =
        |queue: &mut FluidTicks, blocks: &mut HashMap<[i32; 3], u32>, now, frozen: bool| {
            for tick in queue.drain_due_where(now, 64, |cell| !frozen || cell == CELL) {
                let update = table
                    .tick(registry, &settings, tick, &mut rng, |x, y, z| {
                        view(blocks, x, y, z)
                    })
                    .unwrap();
                for change in update.changes {
                    let [x, y, z] = change.pos;
                    assert_eq!(view(blocks, x, y, z), Some(change.old));
                    if change.new == air {
                        blocks.remove(&change.pos);
                    } else {
                        blocks.insert(change.pos, change.new);
                    }
                }
                for next in update.ticks {
                    queue.schedule(now, next);
                }
            }
        };
    notify(&mut queue, &blocks, 0);
    for now in 1..=30 {
        advance(&mut queue, &mut blocks, now, true);
    }
    assert_eq!(blocks.len(), 2);
    assert_eq!(queue.next_due(), Some(10));
    let mut east =
        ChunkData::new_flat(ChunkPos::new(-1, 2), 4, 1, &[], "minecraft:plains").unwrap();
    queue.save_chunk(&mut east, 30).unwrap();
    let mut queue = FluidTicks::default();
    queue.load_chunk(&east, 1000).unwrap();
    assert_eq!(queue.next_due(), Some(980));
    for now in 1000..=1050 {
        advance(&mut queue, &mut blocks, now, false);
    }
    assert_eq!(blocks.len(), 8);
    assert!(queue.is_empty());
    for level in 0..8 {
        let id = blocks[&[POS[0] + level, 65, 47]];
        assert_eq!(table.state(id).unwrap().legacy_level(), level as u8);
    }
    blocks.remove(&POS);
    notify(&mut queue, &blocks, 1050);
    for now in 1051..=1150 {
        advance(&mut queue, &mut blocks, now, false);
    }
    assert!(blocks.is_empty());
    assert!(queue.is_empty());
}

#[test]
#[ignore = "requires vanilla registry and fluid snapshots"]
fn currents_push_items_twice_and_orbs_once_and_respect_the_loaded_edge() {
    use rustolia::drops::GroundItem;
    use rustolia::experience::Orb;
    use rustolia::player_data::Item;
    let (table, registry) = tables();
    let air = registry.default_block_state("minecraft:air").unwrap();
    let water = registry.default_block_state("minecraft:water").unwrap();
    let shallower = table
        .block(FluidState {
            kind: FluidKind::FlowingWater,
            amount: 5,
            falling: false,
        })
        .unwrap();
    let pos = [-16.5, 65.1, 47.5];
    let block = |x, y, z| {
        Some(match [x, y, z] {
            [-17, 65, 47] => water,
            [-16, 65, 47] => shallower,
            _ => air,
        })
    };
    let mut drop = GroundItem::new(
        1,
        [1; 16],
        Item::new("stone", 3).unwrap(),
        pos,
        [0.; 3],
        registry,
    )
    .unwrap();
    let mut orb = Orb::new(2, [2; 16], 7, pos, [0.; 3]).unwrap();
    let fluid_body = FluidBody {
        bounds: drop.bounds(),
        eye_y: pos[1] + 0.2125,
    };
    let unloaded = table
        .contact(registry, fluid_body, |x, y, z| {
            if x >= -16 { None } else { block(x, y, z) }
        })
        .unwrap();
    assert!(!unloaded.present());
    let result = drop
        .tick_with_fluids(&Default::default(), registry, Some(table), block)
        .unwrap();
    assert!(result.needs_sync);
    orb.tick_with_fluids(&Default::default(), registry, &[], Some(table), block)
        .unwrap();
    let initial = 0.014 * f64::from(0.99_f32);
    let after = initial * f64::from(0.98_f32);
    assert_eq!(drop.pos()[0], pos[0] + initial);
    assert_eq!(drop.motion()[0], after + 0.014);
    assert_eq!(orb.pos()[0], pos[0] + initial);
    assert_eq!(orb.motion()[0], after);
}
