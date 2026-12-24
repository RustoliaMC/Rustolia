use super::{blocks, commands, entities, events, lifecycle, scheduling, services};

use std::{
    cell::RefCell,
    collections::BTreeMap,
    num::NonZeroUsize,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

use rustolia::{
    bukkit_api_events as bukkit,
    bukkit_api_misc::{
        map::{MapPalette, Rgba},
        permissions::{PermissibleBase, Permission, PermissionRegistry},
    },
    bukkit_api_systems::{
        command::{BufferedCommandSender, Command, CommandCall, CommandMap},
        scoreboard::Criteria,
    },
    craftbukkit_misc::map::CraftMapCanvas,
    paper_api_events as paper,
    paper_api_plugin_cmd::command::{CommandSyntaxError, Commands},
    paper_api_registry::RegistryKey,
    paper_api_surfaces::{
        persistence::{PersistentDataContainerView, Tag},
        threadedregions::scheduler::{Plugin, ScheduleError},
    },
    paper_destroystokyo_blocks::block::{CraftBlock, Direction},
    paper_plugin_lifecycle::{dependency::Rejection, metadata::DependencyPhase},
    paper_registry_commands::commands::{BuildContext, CommandHandle},
    play::{PlayerControlState, PlayerDetails, PlayerLocation},
    player_data::Item,
    region::ChunkPos,
    registry::RegistrySnapshot,
    scheduler::Scheduler,
    tick::TickRate,
};

const PROVIDER: &str = "name: Base\nmain: test.Base\nversion: 1\nfolia-supported: true\n";
const CONSUMER: &str =
    "name: Addon\nmain: test.Addon\nversion: 1\ncanvas-supported: true\ndepend: [Base]\n";

thread_local! {
    static DESCRIPTORS: RefCell<Vec<[Option<&'static str>; 2]>> = const { RefCell::new(Vec::new()) };
    static VISITS: RefCell<Vec<i32>> = const { RefCell::new(Vec::new()) };
    static STACK_PAYLOAD: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

extern "C" fn stack_word(offset: i32) -> i64 {
    STACK_PAYLOAD.with_borrow(|bytes| {
        let offset = offset as usize;
        let source = &bytes[offset..bytes.len().min(offset + 8)];
        let mut word = [0; 8];
        word[..source.len()].copy_from_slice(source);
        i64::from_be_bytes(word)
    })
}

extern "C" fn read_descriptor(plugin: i32, kind: i32, offset: i32) -> i32 {
    DESCRIPTORS.with_borrow(|descriptors| {
        let Some(yaml) = descriptors[plugin as usize][kind as usize] else {
            return -1;
        };
        if offset == -1 {
            yaml.len() as i32
        } else {
            i32::from(yaml.as_bytes()[offset as usize])
        }
    })
}

extern "C" fn visit_plugin(index: i32) {
    VISITS.with_borrow_mut(|visits| visits.push(index));
}

#[test]
fn preflight_validates_manifest_before_visiting_in_dependency_order() {
    use crate::plugins::rustolia_plugin_api_preflight;

    let run = |descriptors: Vec<[Option<&'static str>; 2]>| {
        let count = descriptors.len() as i32;
        DESCRIPTORS.set(descriptors);
        VISITS.with_borrow_mut(Vec::clear);
        let status =
            rustolia_plugin_api_preflight(count, 1, Some(read_descriptor), Some(visit_plugin));
        (status, VISITS.take())
    };
    let bukkit = |yaml: &'static str| [None, Some(yaml)];
    let provider = bukkit(PROVIDER);
    let consumer = bukkit(CONSUMER);
    assert_eq!(run(vec![consumer, provider]), (0, vec![1, 0]));
    assert_eq!(run(vec![consumer]), (2, vec![]));
    assert_eq!(run(vec![provider, provider]), (2, vec![]));
    assert_eq!(
        run(vec![bukkit("name: Bad\nmain: test.Bad\nversion: 1\n")]),
        (1, vec![])
    );
    assert_eq!(
        run(vec![
            bukkit(
                "name: Addon\nmain: test.Addon\nversion: 1\ncanvas-supported: true\ndepend: [SERVICE]\n"
            ),
            bukkit(
                "name: Base\nmain: test.Base\nversion: 1\nfolia-supported: true\nprovides: [service]\n"
            ),
        ]),
        (0, vec![1, 0])
    );
    let canvas_paper = "name: PaperOnly\nmain: test.Paper\nversion: 1\napi-version: '26.3'\ncanvas-supported: true\n";
    assert_eq!(
        run(vec![[Some(canvas_paper), Some(PROVIDER)]]),
        (0, vec![0])
    );
    assert_eq!(
        run(vec![[Some(canvas_paper), Some("invalid: [")]]),
        (1, vec![])
    );
    assert_eq!(run(vec![[Some("invalid: ["), Some(PROVIDER)]]), (1, vec![]));
    let mixed_paper = "name: PaperOnly
main: test.Paper
version: 1
api-version: '26.3'
canvas-supported: true
dependencies:
  server:
    Base:
      load: BEFORE
      required: true
      join-classpath: true
";
    assert_eq!(
        run(vec![[Some(mixed_paper), None], provider]),
        (0, vec![1, 0])
    );
    assert_eq!(run(vec![[Some(mixed_paper), None]]), (2, vec![]));
    assert!(lifecycle::Manifest::read(Some(canvas_paper), Some("invalid: [")).is_ok());
    assert!(lifecycle::Manifest::read(Some("broken: ["), Some(PROVIDER)).is_err());
    let descriptor = lifecycle::Manifest::read(None, Some(CONSUMER)).unwrap();
    assert_eq!(descriptor.bukkit_description().unwrap().depend, ["Base"]);
    assert!(matches!(
        lifecycle::load_plan(&[descriptor], &[], DependencyPhase::Server)
            .unwrap()
            .rejected
            .as_slice(),
        [Rejection::Missing { .. }]
    ));
}

#[test]
fn effect_abi_rejects_inactive_sessions_and_malformed_calls() {
    use crate::{
        rustolia_plugin_api_player_edit_effect as edit, rustolia_plugin_api_player_effects as read,
    };
    let _serial = LIVE_API_TEST.lock().unwrap();
    extern "C" fn visit(_: i32, _: i32, _: i32) {}
    extern "C" fn allow(_: i32, _: i32) -> i32 {
        1
    }
    assert_eq!(read(1, -1, Some(visit)), -1);
    assert_eq!(read(1, 0, None), -1);
    assert_eq!(read(1, i32::MAX, Some(visit)), -1);
    assert_eq!(edit(1, 2, -1, 0, 0, None), -1);
    for (op, kind, duration, packed) in [
        (0, 0, 200, 0x601),
        (0, 0, -2, 0x601),
        (0, 0, 200, 0x800),
        (0, -1, 200, 0),
        (1, i32::MAX, 0, 0),
        (2, -1, 0, 0),
        (3, -1, 0, 0),
    ] {
        assert_eq!(edit(1, op, kind, duration, packed, Some(allow)), -1);
    }
}

#[test]
fn player_abi_rejects_calls_without_a_live_session() {
    let _serial = LIVE_API_TEST.lock().unwrap();
    use crate::plugins::{
        rustolia_plugin_api_config_flags, rustolia_plugin_api_player_has_permission,
        rustolia_plugin_api_player_send_message, rustolia_plugin_api_player_set_gamemode,
    };
    extern "C" fn byte(_: i32) -> i32 {
        i32::from(b'x')
    }
    assert_eq!(
        rustolia_plugin_api_player_send_message(1, 1, Some(byte)),
        -1
    );
    assert_eq!(
        rustolia_plugin_api_player_has_permission(1, 1, Some(byte)),
        -1
    );
    assert_eq!(rustolia_plugin_api_player_set_gamemode(1, 0), -1);
    assert_eq!(rustolia_plugin_api_config_flags(), -1);
}

static LIVE_API_TEST: Mutex<()> = Mutex::new(());

#[test]
fn stack_write_abis_reject_malformed_and_oversized_payloads() {
    let _serial = LIVE_API_TEST.lock().unwrap();
    use super::menus::LIMIT;
    use crate::{
        rustolia_plugin_api_drop_stack as drop, rustolia_plugin_api_player_set_stack as set,
    };

    thread_local! {
        static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }
    extern "C" fn truncated(_: i32) -> i64 {
        READS.set(READS.get() + 1);
        // One diamond stack with a custom_data compound missing its end tag.
        i64::from_be_bytes([7, 1, 1, 1, 0, 0, 1, 10])
    }
    let registry = registry_fixture();
    for length in [-1, 0, LIMIT as i32 + 1, i32::MAX] {
        assert_eq!(
            entities::read_stack_payload(&registry, length, Some(truncated)),
            None
        );
        assert_eq!(set(1, 0, length, Some(truncated)), -1);
        assert_eq!(drop(0, 1.0, 64.0, 1.0, 0, length, Some(truncated)), -1);
    }
    assert_eq!(READS.get(), 0);
    assert_eq!(
        entities::read_stack_payload(&registry, 8, Some(truncated)),
        None
    );
    assert_eq!(READS.get(), 1);
    assert_eq!(set(1, 0, 8, Some(truncated)), -1);
    assert_eq!(drop(0, 1.0, 64.0, 1.0, 0, 8, Some(truncated)), -1);
}

#[test]
fn container_abis_reject_inactive_calls_and_invalid_slots() {
    use crate::{
        rustolia_plugin_api_container_read as read, rustolia_plugin_api_container_write as write,
    };

    let _serial = LIVE_API_TEST.lock().unwrap();
    thread_local! {
        static CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }
    extern "C" fn visit(_: i32, _: i32, _: i64) {
        CALLS.set(CALLS.get() + 1);
    }
    extern "C" fn empty(_: i32) -> i64 {
        CALLS.set(CALLS.get() + 1);
        1 << 56
    }
    assert_eq!(read(0, 0, 64, 0, 0, Some(visit)), -1);
    for slot in [0, -2, 27, i32::MAX] {
        assert_eq!(write(0, 0, 64, 0, 0, slot, -1, 2, Some(empty)), -1);
    }
    assert_eq!(CALLS.get(), 0);
}

#[test]
fn plugin_stack_patch_survives_player_and_ground_item_nbt() {
    use rustolia::{
        drops::GroundItem,
        nbt::{self, Tag},
        player_data::{PlayerData, PlayerPose},
    };

    let registry = registry_fixture();
    let values = [("rustolia:quest_id", Tag::String("dragon_slayer".into()))]
        .into_iter()
        .collect();
    let custom_data = Tag::Compound(
        [("PublicBukkitValues", Tag::Compound(values))]
            .into_iter()
            .collect(),
    );
    let nbt = nbt::write_network(&custom_data).unwrap();
    let mut payload = vec![(7 + nbt.len()) as u8, 1, 1, 1, 1, 0, nbt.len() as u8];
    payload.extend(nbt);
    payload.push(1); // Explicitly remove the default repair cost.
    let item = rustolia::menu::read_plugin_stacks(&payload, 1, &registry)
        .unwrap()
        .pop()
        .flatten()
        .unwrap();
    assert_eq!(
        item.components().get("minecraft:custom_data"),
        Some(&custom_data)
    );
    assert_eq!(
        item.components().get("!minecraft:repair_cost"),
        Some(&Tag::Compound(Default::default()))
    );

    let uuid = [7; 16];
    let mut player = PlayerData::new_creative("Bridge", uuid, PlayerPose::default()).unwrap();
    player.set_stack(0, Some(item.clone())).unwrap();
    let save = nbt::write_file(player.as_nbt()).unwrap();
    let restored =
        PlayerData::from_nbt(nbt::read_file(&save, Default::default()).unwrap(), uuid).unwrap();
    assert_eq!(restored.inventory(0).unwrap().as_ref(), Some(&item));

    let drop = GroundItem::new(1, uuid, item.clone(), [0., 64., 0.], [0.; 3], &registry).unwrap();
    let save = nbt::write_file(&drop.to_nbt().unwrap()).unwrap();
    let restored = GroundItem::from_nbt(
        1,
        &nbt::read_file(&save, Default::default()).unwrap(),
        &registry,
    )
    .unwrap();
    assert_eq!(restored.item(), Some(&item));
}

#[test]
fn mutator_abi_rejects_invalid_arguments_and_inactive_sessions() {
    use crate::plugins::{
        rustolia_plugin_api_block_set as block_set, rustolia_plugin_api_player_set_item as set_item,
    };

    let _serial = LIVE_API_TEST.lock().unwrap();
    extern "C" fn invalid_utf8(_: i32) -> i32 {
        0xff
    }
    assert_eq!(block_set(-1, 40, 63, 40, 0), -1);
    assert_eq!(block_set(0, 40, 63, 40, 0), -1);
    for (slot, count, length) in [
        (-1, 0, 0),
        (41, 0, 0),
        (0, -1, 1),
        (0, 0, 1),
        (0, 1, 0),
        (0, 1, -1),
        (0, 1, 257),
        (0, 1, 1),
    ] {
        assert_eq!(set_item(1, slot, count, length, Some(invalid_utf8)), -1);
    }
    assert_eq!(set_item(1, 0, 1, 1, None), -1);
    assert_eq!(set_item(1, 0, 0, 0, None), -1);
}

#[test]
fn spawn_abi_rejects_invalid_arguments_and_inactive_sessions() {
    use crate::plugins::rustolia_plugin_api_spawn_entity as spawn;

    let _serial = LIVE_API_TEST.lock().unwrap();
    extern "C" fn sheep_byte(offset: i32) -> i32 {
        i32::from(b"sheep"[offset as usize])
    }
    extern "C" fn invalid_utf8(_: i32) -> i32 {
        0xff
    }
    for length in [-1, 0, 257] {
        assert_eq!(
            spawn(0, 40.5, 64., 40.5, 0., 0., length, Some(sheep_byte)),
            -1
        );
    }
    assert_eq!(spawn(0, 40.5, 64., 40.5, 0., 0., 1, Some(invalid_utf8)), -1);
    assert_eq!(spawn(0, 40.5, 64., 40.5, 0., 0., 5, None), -1);
    assert_eq!(spawn(0, 40.5, 64., 40.5, 0., 0., 5, Some(sheep_byte)), -1);
}

#[test]
fn entity_view_abi_rejects_invalid_arguments_and_inactive_sessions() {
    use crate::{
        rustolia_plugin_api_entity_views as views,
        rustolia_plugin_api_entity_views_in_box as boxed,
        rustolia_plugin_api_entity_views_in_chunk as chunk, test_nearby_players as nearby,
    };

    let _serial = LIVE_API_TEST.lock().unwrap();
    extern "C" fn unexpected(_: i32, _: i32, _: i64) {
        std::process::abort();
    }
    extern "C" fn unexpected_row(_: *const u8, _: i32) {
        std::process::abort();
    }
    for (dimension, id) in [(0, 0), (0, 1), (0, -1), (-1, 0)] {
        assert_eq!(views(dimension, id, Some(unexpected), None), -1);
    }
    assert_eq!(views(0, 0, None, None), -1);
    assert_eq!(chunk(0, 0, 0, None, None), -1);
    assert_eq!(chunk(0, 0, 0, Some(unexpected), None), -1);
    assert_eq!(boxed(0, 0., 0., 0., 1., 1., 1., Some(unexpected), None), -1);
    assert_eq!(boxed(0, 0., 0., 0., f64::NAN, 1., 1., Some(unexpected), None), -1);
    assert_eq!(boxed(0, 1., 0., 0., 0., 1., 1., Some(unexpected), None), -1);
    assert_eq!(views(0, 1, None, Some(unexpected_row)), -1);
    assert_eq!(chunk(0, 0, 0, None, Some(unexpected_row)), -1);
    assert_eq!(boxed(0, 0., 0., 0., 1., 1., 1., None, Some(unexpected_row)), -1);
    assert_eq!(nearby(0, [0.; 3], 1., &mut []), -1);
    let mut output = [0; 2];
    assert_eq!(nearby(0, [0., f64::INFINITY, 0.], 1., &mut output), -1);
    assert_eq!(output, [0; 2]);
}

#[test]
fn spawned_entity_abis_reject_invalid_arguments_and_inactive_sessions() {
    use crate::{
        rustolia_plugin_api_entity_check_owner as owner,
        rustolia_plugin_api_mob_equipment_read as read,
        rustolia_plugin_api_mob_equipment_write as write,
        rustolia_plugin_api_teleport_entity as teleport,
        rustolia_plugin_api_world_chunk_loaded as loaded,
    };

    extern "C" fn visit(_: i32, _: i32, _: i64) {}
    let _serial = LIVE_API_TEST.lock().unwrap();
    assert_eq!(loaded(-1, 0, 0), -1);
    assert_eq!(loaded(0, i32::MIN, i32::MAX), -1);
    assert_eq!(owner(0, 0), -1);
    assert_eq!(owner(0, 1), -1);
    assert_eq!(teleport(0, 1, 0., 64., 0., 0., 0.), -1);
    assert_eq!(teleport(-1, 1, 0., 64., 0., 0., 0.), -1);
    assert_eq!(teleport(0, 0, 0., 64., 0., 0., 0.), -1);
    assert_eq!(teleport(0, 1, f64::NAN, 64., 0., 0., 0.), -1);
    assert_eq!(teleport(0, 1, 0., 64., 0., 0., f32::INFINITY), -1);
    for slot in [-1, 0, 5, 6, 7, i32::MAX] {
        assert_eq!(read(0, 1, slot, Some(visit)), -1);
        assert_eq!(write(0, 1, slot, 2, Some(stack_word)), -1);
    }
    assert_eq!(read(0, 1, 0, None), -1);
    assert_eq!(write(0, 1, 0, 2, None), -1);
}

#[test]
fn entity_metadata_abi_rejects_invalid_arguments_and_inactive_sessions() {
    use crate::rustolia_plugin_api_edit_entity as edit;

    let _serial = LIVE_API_TEST.lock().unwrap();
    extern "C" fn invalid_utf8(_: i32) -> i32 {
        0xff
    }
    for (id, field, value) in [(0, 2, 1), (-1, 2, 1), (1, 5, 0), (1, 2, 2), (1, 0, 1)] {
        assert_eq!(edit(0, id, field, value, None), -1);
    }
    for (field, value) in [(0, 32768), (0, 1), (1, 0)] {
        assert_eq!(edit(0, 1, field, value, Some(invalid_utf8)), -1);
    }
    assert_eq!(edit(0, 1, 0, -1, None), -1);
    assert_eq!(edit(0, 1, 2, 1, None), -1);
}

#[test]
fn world_spawn_abi_rejects_inactive_calls() {
    use crate::live::dimensions::rustolia_live_world_set_spawn as set_spawn;

    let _serial = LIVE_API_TEST.lock().unwrap();
    assert_eq!(set_spawn(0, 40, 64, 40, 20., -15.), Default::default());
    assert_eq!(set_spawn(-1, 40, 64, 40, 20., -15.), Default::default());
    assert_eq!(set_spawn(0, 40, 64, 40, f32::NAN, 0.), Default::default());
}

#[test]
fn world_abi_rejects_invalid_arguments_and_inactive_sessions() {
    use crate::plugins::{
        rustolia_plugin_api_drop_item as drop_item, rustolia_plugin_api_highest_block_y as highest,
        rustolia_plugin_api_set_difficulty as difficulty,
    };
    use crate::rustolia_plugin_api_strike_lightning as strike;

    let _serial = LIVE_API_TEST.lock().unwrap();
    extern "C" fn diamond_byte(offset: i32) -> i32 {
        i32::from(b"diamond"[offset as usize])
    }
    extern "C" fn invalid_utf8(_: i32) -> i32 {
        0xff
    }
    for (dimension, natural, count, length) in [
        (-1, 0, 1, 7),
        (0, 2, 1, 7),
        (0, 0, 0, 7),
        (0, 0, 65, 7),
        (0, 0, 1, 0),
        (0, 0, 1, 257),
        (0, 0, 1, 7),
    ] {
        assert_eq!(
            drop_item(
                dimension,
                40.5,
                64.,
                40.5,
                natural,
                count,
                length,
                Some(diamond_byte)
            ),
            -1
        );
    }
    assert_eq!(
        drop_item(0, 40.5, 64., 40.5, 0, 1, 1, Some(invalid_utf8)),
        -1
    );
    assert_eq!(drop_item(0, 40.5, 64., 40.5, 0, 1, 7, None), -1);
    assert_eq!(highest(0, 40, 40), i32::MIN + 1);
    assert_eq!(highest(-1, 40, 40), i32::MIN + 1);
    assert_eq!(highest(0, i32::MAX, 40), i32::MIN + 1);
    assert_eq!(difficulty(0, -1), -1);
    assert_eq!(difficulty(0, 4), -1);
    assert_eq!(difficulty(1, 3), -1);
    assert_eq!(strike(0, 40.5, 64., 40.5, 0), -1);
    assert_eq!(strike(0, 40.5, 64., 40.5, 1), -1);
    assert_eq!(strike(0, 40.5, 64., 40.5, 2), -1);
    assert_eq!(strike(-1, 40.5, 64., 40.5, 0), -1);
    assert_eq!(strike(0, f64::NAN, 64., 40.5, 0), -1);
    assert_eq!(difficulty(0, 3), -1);
}

#[test]
fn unload_and_chunk_ticket_abis_reject_inactive_sessions_and_invalid_arguments() {
    use crate::{
        rustolia_plugin_api_world_chunk_force as force,
        rustolia_plugin_api_world_chunk_ticket as ticket,
        rustolia_plugin_api_world_chunk_ticket_rows as rows,
        rustolia_plugin_api_world_unload as unload,
        rustolia_plugin_api_world_unload_check as check,
    };
    let _serial = LIVE_API_TEST.lock().unwrap();
    extern "C" fn complete(_: i64, _: i32) {}
    extern "C" fn visit(_: i32, _: i32, _: i32) {}
    for dimension in [-1, 0, 1, 2, 3] {
        assert_eq!(check(dimension), -1);
        assert_eq!(unload(dimension, 1, 1, Some(complete)), -1);
        assert_eq!(ticket(dimension, 0, 0, 0, 1), -1);
        assert_eq!(force(dimension, 0, 0, 0), -1);
        assert_eq!(rows(dimension, 0, 0, 0, Some(visit)), -1);
    }
    assert_eq!(unload(1, 2, 1, Some(complete)), -1);
    assert_eq!(unload(1, 1, 0, Some(complete)), -1);
    assert_eq!(unload(1, 1, 1, None), -1);
    assert_eq!(ticket(0, i32::MAX, 0, 0, 1), -1);
    assert_eq!(ticket(0, 0, i32::MIN, 0, 1), -1);
    assert_eq!(ticket(0, 0, 0, 0, 0), -1);
    assert_eq!(ticket(0, 0, 0, 3, 1), -1);
    assert_eq!(force(0, 0, 0, 3), -1);
    assert_eq!(rows(0, 0, 0, 3, Some(visit)), -1);
    assert_eq!(rows(0, 0, 0, 0, None), -1);
}

#[test]
fn health_json_includes_global_worlds_regions_and_phases() -> std::io::Result<()> {
    use crate::live::encode_health_json;
    use rustolia::canvas_runtime::spark::plugin::TpsWindow;
    use rustolia::level::BuiltinDimension;
    use rustolia::play::{LiveHealthSnapshot, PlayerSnapshot, WorldHealthSnapshot};

    let overworld = Scheduler::default().start(
        NonZeroUsize::new(3).unwrap(),
        NonZeroUsize::MIN,
        |_, _, _| {},
        |_, _| {},
    )?;
    let nether = Scheduler::default().start(
        NonZeroUsize::MIN,
        NonZeroUsize::MIN,
        |_, _, _| {},
        |_, _| {},
    )?;
    let primary = overworld.handle();
    let secondary = nether.handle();
    let first = primary.load(ChunkPos::new(-12, 3)).unwrap();
    let second = primary.load(ChunkPos::new(128, -64)).unwrap();
    let destination = secondary.load(ChunkPos::new(4, 8)).unwrap();
    for (world, count) in [(&primary, 2), (&secondary, 1)] {
        wait_for_world_state(|| {
            world.spark_snapshot().is_some_and(|snapshot| {
                snapshot.stats.global_ticks > 0
                    && snapshot.world.regions.len() == count
                    && snapshot.world.regions.iter().all(|region| {
                        region
                            .tick_statistics
                            .duration(TpsWindow::TenSeconds)
                            .sample_count()
                            > 0
                    })
            })
        })?;
    }

    let health = LiveHealthSnapshot {
        worlds: vec![
            WorldHealthSnapshot {
                name: "custom".into(),
                dimension: BuiltinDimension::Overworld,
                scheduler: overworld.spark_snapshot().unwrap(),
            },
            WorldHealthSnapshot {
                name: "custom_nether".into(),
                dimension: BuiltinDimension::Nether,
                scheduler: nether.spark_snapshot().unwrap(),
            },
        ],
        players: vec![PlayerSnapshot {
            name: "TestPlayer".into(),
            id: 7,
            uuid: [7; 16],
            dimension: BuiltinDimension::Nether,
            pos: [64.0, 80.0, 128.0],
            region: destination,
        }],
        phases: primary.tick_phase_tracker().snapshot(),
        stream_q_fg: 2,
        stream_q_bg: 3,
        gen_fg: 0,
        gen_bg: 1,
    };
    assert!(encode_health_json(&health, 8).is_none());
    let buffer = encode_health_json(&health, 256 * 1024).unwrap();
    let report: serde_json::Value = serde_json::from_slice(&buffer)?;
    assert_eq!(report["scheduler_type"], "EDF");
    assert_eq!(report["workers"], 4);
    assert_eq!(report["target_tps"], 20.0);
    assert_eq!(report["online_players"], 1);
    assert_eq!(
        report["player_regions"]["7"],
        serde_json::json!({
            "world": "custom_nether",
            "dimension": "minecraft:the_nether",
            "region_id": destination,
        })
    );
    assert!(report["global"]["ticks"].as_u64().unwrap() > 0);
    assert!(report["global"]["mspt_5s"].as_f64().unwrap() > 0.0);
    for key in ["util_5s", "util_15s", "util_1m"] {
        assert!((0.0..1.0).contains(&report["global"][key].as_f64().unwrap()));
    }
    assert_eq!(report["worlds"].as_array().unwrap().len(), 2);
    let world = &report["worlds"][0];
    assert_eq!(world["name"], "custom");
    assert_eq!(world["dimension"], "minecraft:overworld");
    let regions = world["regions"].as_array().unwrap();
    for (id, x, z) in [(first, -12, 3), (second, 128, -64)] {
        let region = regions.iter().find(|region| region["id"] == id).unwrap();
        assert_eq!(region["center_chunk_x"], x);
        assert_eq!(region["center_chunk_z"], z);
        assert_eq!(region["chunks"], 1);
        assert_eq!(region["frozen"], false);
        assert_eq!(region["sprinting"], false);
        for key in [
            "mspt_15s", "mspt_1m", "mspt_min", "mspt_p50", "mspt_p95", "mspt_max",
        ] {
            assert!(region[key].as_f64().unwrap() > 0.0);
        }
    }
    assert!(report["phases"]["ticks"].as_u64().unwrap() >= 3);
    assert!(report["phases"]["avg_total_ms"].as_f64().unwrap() > 0.0);
    assert!(report["phases"]["avg_tasks_ms"].as_f64().unwrap() > 0.0);
    assert_eq!(report["phases"]["stream_q_fg"], 2);
    assert_eq!(report["phases"]["stream_q_bg"], 3);
    assert_eq!(report["phases"]["gen_fg"], 0);
    assert_eq!(report["phases"]["gen_bg"], 1);

    nether.shutdown().unwrap();
    overworld.shutdown().unwrap();
    Ok(())
}

fn wait_for_world_state(mut condition: impl FnMut() -> bool) -> std::io::Result<()> {
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while !condition() {
        if std::time::Instant::now() >= deadline {
            return Err(std::io::Error::other(
                "timed out waiting for live world state",
            ));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

#[test]
fn explosion_abi_rejects_invalid_arguments_and_inactive_sessions() {

    let _serial = LIVE_API_TEST.lock().unwrap();
    for (dimension, x, power, fire, blocks) in [
        (0, 40.5, 4., 0, 1),
        (-1, 40.5, 4., 0, 1),
        (0, f64::NAN, 4., 0, 1),
        (0, 40.5, f32::NAN, 0, 1),
        (0, 40.5, f32::INFINITY, 0, 1),
        (0, 40.5, -1., 0, 1),
        (0, 40.5, 4., 2, 1),
        (0, 40.5, 4., 0, -1),
    ] {
        assert_eq!(explode(dimension, x, 64., 40.5, power, fire, blocks), -1);
    }
}

#[test]
fn vitals_abi_rejects_invalid_arguments_and_inactive_sessions() {
    use crate::plugins::rustolia_plugin_api_player_set_vitals as set_vitals;

    let _serial = LIVE_API_TEST.lock().unwrap();
    assert_eq!(set_vitals(0, 0, 14.), -1);
    assert_eq!(set_vitals(1, -1, 14.), -1);
    assert_eq!(set_vitals(1, 0, 0.), -1);
    assert_eq!(set_vitals(1, 0, f64::NAN), -1);
    assert_eq!(set_vitals(1, 1, 1.5), -1);
    assert_eq!(set_vitals(1, 2, f64::MAX), -1);
    assert_eq!(set_vitals(1, 3, f64::INFINITY), -1);
    for (field, value) in [(0, 14.), (1, 12.), (2, 3.5), (3, 1.25)] {
        assert_eq!(set_vitals(1, field, value), -1);
    }
}

#[test]
fn mob_death_callback_rejects_malformed_replies() {
    use crate::live::mob_death::decode;
    use rustolia::play::MobDeathDecision;

    let registry = registry_fixture();
    for reply in [
        &[][..],
        &[0],
        &[1],
        &[1, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        &[2],
        &[2, 0, 0, 0, 17, 0, 1],
        &[2, 0, 0, 0, 17, 0, 1, 2, 0],
        &[2, 0, 0, 0, 17, 0, 0, 0],
    ] {
        assert!(decode(&registry, reply).is_none(), "{reply:?}");
    }
    let revive = [&[1][..], &4.25_f64.to_be_bytes()].concat();
    assert!(matches!(
        decode(&registry, &revive),
        Some(MobDeathDecision::Revive(4.25))
    ));
    let clear = [2, 0, 0, 0, 17, 0, 0];
    assert!(matches!(
        decode(&registry, &clear),
        Some(MobDeathDecision::Drop { items, experience: 17 }) if items.is_empty()
    ));
}

#[test]
fn damage_and_mob_health_abi_reject_invalid_and_inactive_calls() {
    use crate::{
        rustolia_plugin_api_mob_check_owner as check_mob,
        rustolia_plugin_api_mob_damage as damage_mob,
        rustolia_plugin_api_mob_set_health as set_health,
        rustolia_plugin_api_player_damage as damage_player,
        rustolia_plugin_api_player_projected_health as player_health,
    };

    let _serial = LIVE_API_TEST.lock().unwrap();
    for (id, amount, source) in [
        (0, 3., 0),
        (-1, 3., 0),
        (1, f64::NAN, 0),
        (1, f64::INFINITY, 0),
        (1, -1., 0),
        (1, 0., 0),
        (1, 3., -1),
        (1, 3., 0),
        (1, 3., 2),
    ] {
        assert_eq!(damage_player(id, amount, source), -1);
        assert_eq!(damage_mob(0, id, amount, source), -1);
    }
    for (dimension, id, health) in [
        (-1, 1, 5.),
        (0, 0, 5.),
        (0, -1, 5.),
        (0, 1, f64::NAN),
        (0, 1, f64::INFINITY),
        (0, 1, -1.),
        (0, 1, 0.),
        (0, 1, 5.),
    ] {
        assert_eq!(set_health(dimension, id, health), -1);
        assert_eq!(check_mob(dimension, id), -1);
    }
    assert!(player_health(1).is_nan());
}

#[test]
fn remove_abi_rejects_invalid_arguments_and_inactive_sessions() {
    use crate::plugins::rustolia_plugin_api_remove_entity as remove;

    let _serial = LIVE_API_TEST.lock().unwrap();
    assert_eq!(remove(-1, 1), -1);
    assert_eq!(remove(0, 0), -1);
    assert_eq!(remove(0, -1), -1);
    assert_eq!(remove(0, 1), -1);
}

#[test]
fn player_state_abi_rejects_invalid_and_inactive_calls() {
    use crate::{
        rustolia_plugin_api_player_edit_state as edit_state,
        rustolia_plugin_api_player_state as player_state,
    };

    let _serial = LIVE_API_TEST.lock().unwrap();
    for field in 0..=4 {
        assert_eq!(player_state(1, field), i64::MIN);
        assert_eq!(edit_state(1, field, 0), -1);
    }
    assert_eq!(edit_state(0, 0, 1), -1);
    assert_eq!(edit_state(1, -1, 0), -1);
    assert_eq!(edit_state(1, 1, 2), -1);
}

fn malformed_motion_edits() -> [(i32, i32); 8] {
    [
        (5, f32::NAN.to_bits() as i32),
        (5, 1.5_f32.to_bits() as i32),
        (6, (-1.5_f32).to_bits() as i32),
        (6, f32::INFINITY.to_bits() as i32),
        (7, -1),
        (8, 140),
        (9, 2),
        (10, -1),
    ]
}

#[test]
fn player_motion_abi_rejects_invalid_and_inactive_edits() {
    use crate::{
        rustolia_plugin_api_player_edit_state as edit_state,
        rustolia_plugin_api_player_state as player_state,
    };

    let _serial = LIVE_API_TEST.lock().unwrap();
    for (field, value) in malformed_motion_edits() {
        assert_eq!(edit_state(1, field, value), -1);
    }
    for field in 5..=12 {
        assert_eq!(player_state(1, field), i64::MIN);
    }
    for field in [5, 6, 7, 9, 10] {
        assert_eq!(edit_state(1, field, 0), -1);
    }
}

fn assert_invalid_velocity_and_swing(id: i32) {
    use crate::{
        rustolia_plugin_api_player_set_velocity as set_velocity,
        rustolia_plugin_api_player_swing as swing, rustolia_plugin_api_player_velocity as velocity,
    };

    assert_eq!(velocity(id, None), -1);
    assert_eq!(set_velocity(id, f64::NAN, 0., 0.), -1);
    assert_eq!(set_velocity(id, 0., f64::INFINITY, 0.), -1);
    assert_eq!(set_velocity(id, 0., 0., f64::NEG_INFINITY), -1);
    assert_eq!(swing(id, -1), -1);
    assert_eq!(swing(id, 2), -1);
}

#[test]
fn player_velocity_and_swing_abi_reject_invalid_and_inactive_calls() {
    use crate::{
        rustolia_plugin_api_player_check_owner as check_owner,
        rustolia_plugin_api_player_set_velocity as set_velocity,
        rustolia_plugin_api_player_swing as swing, rustolia_plugin_api_player_velocity as velocity,
    };
    extern "C" fn visit(_: f64, _: f64, _: f64) {}

    let _serial = LIVE_API_TEST.lock().unwrap();
    assert_invalid_velocity_and_swing(1);
    assert_eq!(velocity(1, Some(visit)), -1);
    assert_eq!(check_owner(1), -1);
    assert_eq!(set_velocity(1, 0.5, 0.75, -0.25), -1);
    assert_eq!(swing(1, 0), -1);
    assert_eq!(swing(1, 1), -1);
}

const EMPTY_CHEST: [u8; 22] = [
    8, 0, 1, b'X', // Network NBT title.
    1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0,
];

extern "C" fn menu_word(offset: i32) -> i64 {
    let mut bytes = [0; 8];
    let remaining = &EMPTY_CHEST[offset as usize..];
    let count = remaining.len().min(bytes.len());
    bytes[..count].copy_from_slice(&remaining[..count]);
    i64::from_be_bytes(bytes)
}

extern "C" fn menu_dispatch(_: i32, _: i32, _: i32) -> i32 {
    1
}

#[test]
fn menu_abi_rejects_invalid_arguments_and_inactive_sessions() {
    use crate::{rustolia_plugin_api_menu_close as close, rustolia_plugin_api_menu_open as open};
    let _serial = LIVE_API_TEST.lock().unwrap();
    let length = EMPTY_CHEST.len() as i32;
    for (id, token, size, length) in [
        (0, 1, 9, length),
        (1, 0, 9, length),
        (1, 1, 5, length),
        (1, 1, 55, length),
        (1, 1, 9, -1),
        (1, 1, 9, 18),
        (1, 1, 9, super::menus::LIMIT as i32 + 1),
        (1, 1, 9, length),
    ] {
        assert_eq!(
            open(
                id,
                token,
                0,
                size,
                length,
                Some(menu_word),
                Some(menu_dispatch)
            ),
            -1
        );
    }
    assert_eq!(open(1, 1, 0, 9, length, None, Some(menu_dispatch)), -1);
    assert_eq!(open(1, 1, 0, 9, length, Some(menu_word), None), -1);
    assert_eq!(close(0, 1), -1);
    assert_eq!(close(1, 0), -1);
    assert_eq!(close(1, 1), -1);
}

#[test]
fn custom_menu_kind_and_drag_callback_bounds() {
    use super::menus::{LIMIT, decode_kind};
    use crate::commands::{menu_exchange, rustolia_command_write};
    use rustolia::menu::PluginMenuKind::{Chest, Grid, Hopper};

    for rows in 1..=6 {
        assert_eq!(decode_kind(0, usize::from(rows) * 9), Some(Chest(rows)));
    }
    assert_eq!(decode_kind(1, 5), Some(Hopper));
    assert_eq!(decode_kind(2, 9), Some(Grid));
    for (kind, size) in [(0, 5), (0, 10), (1, 9), (2, 5), (2, 27), (3, 9)] {
        assert_eq!(decode_kind(kind, size), None);
    }

    extern "C" fn reject(_: i32, _: i32, _: i32) -> i32 {
        0
    }
    extern "C" fn deny(_: i32, action: i32, length: i32) -> i32 {
        if action == 3004 && length == 8 && rustolia_command_write(0, 1) == 0 {
            return 1;
        }
        0
    }
    extern "C" fn invalid_write(_: i32, _: i32, _: i32) -> i32 {
        i32::from(rustolia_command_write(0, 9) == 0)
    }

    assert_eq!(menu_exchange(reject, 1, 3004, vec![0; 8]), None);
    assert_eq!(menu_exchange(deny, 1, 3004, vec![0; 8]), Some(vec![0]));
    assert_eq!(menu_exchange(deny, 1, 3004, vec![0; LIMIT + 1]), None);
    assert_eq!(menu_exchange(invalid_write, 1, 3004, vec![0; 8]), None);
}

#[test]
fn boss_event_viewer_payload_checks_bounds_and_actions() {
    use rustolia::play::ViewerChange;
    const NAME: &[u8] = &[8, 0, 1, b'A'];
    let request = |action, body: &[u8]| {
        let mut bytes = vec![0; 16];
        bytes.push(action);
        bytes.extend_from_slice(body);
        bytes
    };
    let add = [NAME, &[0x3f, 0x80, 0, 0, 1, 2, 4]].concat();
    let valid: [&[u8]; 6] = [&add, &[], &[0x3f, 0, 0, 0], NAME, &[2, 0], &[7]];
    for (action, body) in (0..).zip(valid) {
        let mut bytes = request(action, body);
        assert!(
            ViewerChange::boss_event(&bytes).is_some(),
            "action {action}"
        );
        bytes.push(0);
        assert!(
            ViewerChange::boss_event(&bytes).is_none(),
            "trailing data for {action}"
        );
        assert!(ViewerChange::boss_event(&bytes[..16]).is_none());
        if !body.is_empty() {
            assert!(ViewerChange::boss_event(&bytes[..bytes.len() - 2]).is_none());
        }
    }
    for (action, body) in [
        (0, &[0, 0x3f, 0x80, 0, 0, 1, 2, 4][..]),
        (2, &f32::NAN.to_be_bytes()),
        (2, &1.5f32.to_be_bytes()),
        (3, &[8, 0, 5, b'A']),
        (4, &[7, 0]),
        (4, &[0, 5]),
        (5, &[8]),
        (6, &[]),
        (0x81, &[0]),
    ] {
        assert!(ViewerChange::boss_event(&request(action, body)).is_none());
    }
    let mut oversized = request(3, NAME);
    oversized.resize(1024 * 1024 + 1, 0);
    assert!(ViewerChange::boss_event(&oversized).is_none());
}

#[test]
fn scoreboard_viewer_payload_checks_packet_shapes_and_bounds() {
    use rustolia::play::ViewerChange;

    let valid: &[(i32, &[u8])] = &[
        (24, b"\x01O\x00\x08\0\x01X\0\0"),
        (24, b"\x01O\x01"),
        (24, b"\x01O\x02\x08\0\x01X\x01\x01\x01\x0a\0"),
        (25, b"\x12\x01O"),
        (25, b"\x01\0"),
        (26, b"\x01A\x01O\xff\xff\xff\xff\x0f\0\0"),
        (26, b"\x01A\x01O\x2a\x01\x08\0\x01A\x01\x02\x08\0\x01X"),
        (27, b"\x01A\0"),
        (27, b"\x01A\x01\x01O"),
        (
            28,
            b"\x01T\0\x08\0\0\x08\0\0\x08\0\0\x03\x03\x01\x0f\x03\x01\x01A",
        ),
        (28, b"\x01T\x01"),
        (28, b"\x01T\x02\x08\0\0\x08\0\0\x08\0\0\0\0\0\0"),
        (28, b"\x01T\x03\x01\x01A"),
        (28, b"\x01T\x04\x01\x01A"),
    ];
    for &(mode, bytes) in valid {
        assert!(ViewerChange::scoreboard(mode, bytes).is_some(), "{bytes:?}");
        for len in 0..bytes.len() {
            assert!(ViewerChange::scoreboard(mode, &bytes[..len]).is_none());
        }
        assert!(ViewerChange::scoreboard(mode, &[bytes, &[0]].concat()).is_none());
    }
    let malformed: &[(i32, &[u8])] = &[
        (23, b"\x01O\x01"),
        (24, b"\x01O\x03"),
        (24, b"\x01O\x00\x08\0\x01X\x02\0"),
        (24, b"\x01O\x00\x08\0\x01X\0\x01\x03"),
        (25, b"\x13\0"),
        (25, b"\x81\0\0"),
        (25, b"\x01\x01\xff"),
        (26, b"\x01A\x01O\xff\xff\xff\xff\x10\0\0"),
        (26, b"\x01A\x01O\0\x02\0"),
        (26, b"\x01A\x01O\0\x01\x03\0\0\0\0\0"),
        (27, b"\x01A\x02"),
        (28, b"\x01T\x05"),
        (28, b"\x01T\x02\x08\0\0\x08\0\0\x08\0\0\x04\0\0\0"),
        (28, b"\x01T\x02\x08\0\0\x08\0\0\x08\0\0\0\x04\0\0"),
        (28, b"\x01T\x02\x08\0\0\x08\0\0\x08\0\0\0\0\x01\x10\0"),
        (28, b"\x01T\x02\x08\0\0\x08\0\0\x08\0\0\0\0\0\x04"),
        (28, b"\x01T\x03\xff\xff\xff\xff\x0f"),
    ];
    for &(mode, bytes) in malformed {
        assert!(ViewerChange::scoreboard(mode, bytes).is_none(), "{bytes:?}");
    }
    // This would encode a valid join with 1 MiB of empty entries without the limit.
    let mut oversized = b"\x01T\x03\x80\x80\x40".to_vec();
    oversized.resize(oversized.len() + 1024 * 1024, 0);
    assert!(ViewerChange::scoreboard(28, &oversized).is_none());
}

fn connect_live_fixture(
    address: std::net::SocketAddr,
    name: &str,
) -> std::io::Result<rustolia::protocol::Connection<std::net::TcpStream>> {
    use rustolia::protocol::Connection;
    use std::net::TcpStream;

    let socket = TcpStream::connect(address)?;
    socket.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut client = Connection::new(socket);
    let mut handshake = b"\x89\x06\x09localhost".to_vec();
    handshake.extend(address.port().to_be_bytes());
    handshake.push(2);
    client.send(0, &handshake)?;
    let mut hello = vec![name.len() as u8];
    hello.extend(name.as_bytes());
    hello.extend([0; 16]);
    client.send(0, &hello)?;
    assert_eq!(client.receive()?.id, 2);
    client.send(3, &[])?;
    while client.receive()?.id != 15 {}
    client.send(7, &[0])?;
    while client.receive()?.id != 3 {}
    client.send(3, &[])?;
    let teleport = loop {
        let packet = client.receive()?;
        if packet.id == 73 {
            break packet.payload;
        }
    };
    // Echo the teleport ID, position and rotation. Skip the velocity
    // between position and rotation and the relative flags at the end.
    let (id_and_position, velocity_and_rotation) = teleport.split_at(1 + 3 * 8);
    let rotation = &velocity_and_rotation[3 * 8..3 * 8 + 2 * 4];
    client.send(0, &[id_and_position, rotation].concat())?;
    client.send(44, &[])?; // ServerboundPlayerLoadedPacket
    Ok(client)
}

fn player_request(
    submit: extern "C" fn(i32, i32, i32, i64, i32) -> i32,
    id: i32,
    mode: i32,
    bytes: &[u8],
) -> i32 {
    for (index, chunk) in bytes.chunks(8).enumerate() {
        let mut word = [0; 8];
        word[..chunk.len()].copy_from_slice(chunk);
        assert_eq!(
            submit(
                id,
                mode,
                (index * 8) as i32,
                i64::from_be_bytes(word),
                chunk.len() as i32
            ),
            1
        );
    }
    submit(id, mode, bytes.len() as i32, 0, 0)
}

fn player_words(words: &[i32]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_be_bytes()).collect()
}

#[test]
fn private_player_abi_validates_inputs_and_inactive_sentinels() {
    use crate::live::{
        feedback::{rustolia_live_compass as compass, rustolia_live_feedback as feedback},
        inventory::{rustolia_live_edit_experience as edit, rustolia_live_player_status as status},
        viewer::rustolia_live_view_change as view,
    };
    let _serial = LIVE_API_TEST.lock().unwrap();
    assert_eq!(crate::rustolia_plugin_api_player_ping(1), -1);
    assert_eq!(compass(1), i64::MIN);
    assert_eq!(status(1).selected, -1);
    for progress in [-0.1f32, 1.1, f32::NAN, f32::INFINITY] {
        assert_eq!(edit(1, 0, progress.to_bits() as i32), -3);
    }
    for field in 1..=3 {
        assert_eq!(edit(1, field, -1), -3);
        assert_eq!(edit(1, field, 0), -1);
    }
    for progress in [0.0f32, 1.0] {
        assert_eq!(edit(1, 0, progress.to_bits() as i32), -1);
    }
    assert_eq!(edit(1, 7, 0), -1);
    assert_eq!(
        player_request(feedback, 1, 6, &player_words(&[0, 1, 80, 3, 0, 0])),
        -1
    );
    assert_eq!(
        player_request(view, 1, 29, &player_words(&[0, 1, 80, 3, 0])),
        -1
    );

    // Transfer offsets cannot skip a word or commit a partial record.
    assert_eq!(view(1, 29, 0, 0, 8), 1);
    assert_eq!(view(1, 29, 16, 0, 8), -1);
    assert_eq!(view(1, 29, 8, 0, 0), -1);
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn private_player_packets_latency_and_experience_survive_live_tcp() -> std::io::Result<()> {
    use crate::{
        live::{
            feedback::{rustolia_live_compass as compass, rustolia_live_feedback as feedback},
            inventory::{
                rustolia_live_edit_experience as edit, rustolia_live_player_status as status,
            },
            viewer::rustolia_live_view_change as view,
        },
        plugins::rustolia_plugin_api_block_at as block_at,
        rustolia_plugin_api_player_ping as ping,
    };
    use rustolia::{
        experience::{Experience, SET_EXPERIENCE},
        network_core::PacketReader,
        play::{LocalServer, PlaySettings, PlayerEventKind},
        player_data::PlayerStore,
    };
    use std::{fs, io, thread, time::Instant};

    const POS: [i32; 3] = [40, 80, 40];
    const TARGET: [i32; 3] = [-23, 78, 114];
    const PROGRESS: f32 = ((0.5f32 + 15. / 17.) - 1.) * 17. / 19.;
    let _serial = LIVE_API_TEST.lock().unwrap();
    let snapshot = std::env::var_os("RUSTOLIA_PLUGIN_REGISTRY")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(rustolia::registry::VANILLA_SNAPSHOT)
        });
    let registry = Arc::new(RegistrySnapshot::load(snapshot)?);
    let gold = registry
        .default_block_state("minecraft:gold_block")
        .unwrap() as i32;
    let air = registry.default_block_state("minecraft:air").unwrap() as i32;
    let root =
        std::env::temp_dir().join(format!("rustolia-player-feedback-{}", std::process::id()));
    fs::create_dir(&root)?;
    let result = (|| -> io::Result<()> {
        let (tx, rx) = mpsc::channel();
        let server = LocalServer::with_settings(
            &root,
            0,
            registry.clone(),
            PlaySettings {
                threshold: -1,
                player_details: true,
                player_events: Some(Arc::new(move |event| {
                    if event.kind != PlayerEventKind::Join {
                        return;
                    }
                    let id = event.id;
                    if event.name == "Private" {
                        let [x, y, z] = POS;
                        let viewer =
                            |words: &[i32]| player_request(view, id, 29, &player_words(words));
                        let states = || [x, x + 1, x + 2].map(|x| block_at(0, x, y, z));
                        assert_eq!(states(), [air; 3]);
                        assert_eq!(viewer(&[0, x, y, z, gold]), 1);
                        assert_eq!(viewer(&[0, x + 1, y, z, gold, x + 2, y, z, gold]), 1);
                        assert_eq!(viewer(&[1, x + 3, y, z, gold]), 0);
                        assert_eq!(viewer(&[0, x, 2048, z, gold]), 0);
                        assert_eq!(viewer(&[0, x, y, z, i32::MAX]), 0);
                        assert_eq!(viewer(&[0, x, y, z]), -1);
                        assert_eq!(viewer(&[3, x, y, z, gold]), -1);
                        let mut oversized = vec![0; 1 + 4 * 4097];
                        oversized[4] = gold;
                        assert_eq!(viewer(&oversized), -1);
                        assert_eq!(states(), [air; 3]);

                        assert_eq!(compass(id), i64::MIN);
                        let [x, y, z] = TARGET;
                        let request = |y, yaw: f32| {
                            player_request(
                                feedback,
                                id,
                                6,
                                &player_words(&[
                                    0,
                                    x,
                                    y,
                                    z,
                                    yaw.to_bits() as i32,
                                    (-10.0f32).to_bits() as i32,
                                ]),
                            )
                        };
                        let prior = compass(id);
                        assert_eq!(request(2048, 35.), 0);
                        assert_eq!(request(y, f32::NAN), 0);
                        assert_eq!(compass(id), prior);
                        assert_eq!(request(y, 395.), 1);
                        assert_ne!(compass(id), prior);

                        assert_eq!(edit(id, 0, (-0.1f32).to_bits() as i32), -3);
                        assert_eq!(edit(id, 0, (1.1f32).to_bits() as i32), -3);
                        for (kind, value) in [
                            (0, 1.0f32.to_bits() as i32),
                            (0, 0),
                            (1, 5),
                            (0, 0.5f32.to_bits() as i32),
                            (4, 15),
                            (5, 2),
                            (2, 301),
                        ] {
                            assert_eq!(edit(id, kind, value), 1);
                        }
                        let xp = status(id);
                        assert_eq!(
                            (xp.level, xp.total, xp.needed, xp.progress),
                            (8, 301, 23, PROGRESS)
                        );
                    }
                    tx.send((id, event.uuid)).unwrap();
                })),
                ..PlaySettings::default()
            },
        )?;
        extern "C" fn visit(_: i64, _: i64) {}
        let registration = crate::live::register_server(
            &server,
            registry,
            visit,
            (&rustolia::config::ServerConfig::default()).into(),
            None,
        )
        .unwrap();
        let session = (|| -> io::Result<_> {
            let receive_login = || {
                rx.recv_timeout(Duration::from_secs(5))
                    .map_err(io::Error::other)
            };
            let mut observer = connect_live_fixture(server.address(), "Observer")?;
            let (observer_id, _) = receive_login()?;
            let spawn = server.world_access().world_spawn();
            let mut client = connect_live_fixture(server.address(), "Private")?;
            let (id, uuid) = receive_login()?;
            assert_eq!(edit(id, 5, 1), -2);
            assert_eq!(status(id).level, 8);
            assert_eq!(server.world_access().world_spawn(), spawn);

            let unpack = |bytes: &[u8]| {
                let packed = i64::from_be_bytes(bytes[..8].try_into().unwrap());
                [
                    (packed >> 38) as i32,
                    (packed << 52 >> 52) as i32,
                    (packed << 26 >> 38) as i32,
                ]
            };
            assert_eq!(unpack(&compass(id).to_be_bytes()), TARGET);
            let expected = Experience {
                level: 8,
                total: 301,
                progress: PROGRESS,
                ..Default::default()
            }
            .packet();
            let mut fake = Vec::new();
            let mut compass_received = false;
            let mut xp_received = false;
            let mut replied = false;
            let deadline = Instant::now() + Duration::from_secs(8);
            while !(fake.len() == 3 && compass_received && xp_received && replied) {
                assert!(
                    Instant::now() < deadline,
                    "missing private packets or keepalive"
                );
                let packet = client.receive()?;
                let bytes = packet.payload.as_slice();
                match packet.id {
                    8 => {
                        let pos = unpack(bytes);
                        if pos[1..] == POS[1..] && (POS[0]..=POS[0] + 3).contains(&pos[0]) {
                            let mut state = PacketReader::new(&bytes[8..]);
                            assert_eq!(state.read_var_i32().map_err(io::Error::other)?, gold);
                            assert_eq!(state.remaining(), 0);
                            fake.push(pos[0]);
                        }
                    }
                    99 => {
                        let mut spawn = PacketReader::new(bytes);
                        assert_eq!(
                            spawn.read_utf(32).map_err(io::Error::other)?,
                            "minecraft:overworld"
                        );
                        let bytes = spawn.unread_bytes();
                        if unpack(bytes) == TARGET {
                            assert_eq!(
                                &bytes[8..],
                                &[35.0f32.to_be_bytes(), (-10.0f32).to_be_bytes()].concat()
                            );
                            compass_received = true;
                        }
                    }
                    SET_EXPERIENCE => xp_received |= bytes == expected,
                    45 if !replied => {
                        thread::sleep(Duration::from_millis(80));
                        client.send(28, bytes)?;
                        replied = true;
                    }
                    _ => {}
                }
            }
            assert_eq!(fake, [40, 41, 42]);
            while ping(id) == 0 && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(10));
            }
            assert!(
                ping(id) > 0,
                "delayed keepalive should update measured latency"
            );

            // A marker in the same outbox bounds the observer's packet trace.
            let marker =
                rustolia::nbt::write_network(&rustolia::nbt::Tag::String("private test".into()))
                    .map_err(io::Error::other)?;
            assert_eq!(player_request(view, observer_id, 20, &marker), 1);
            loop {
                assert!(Instant::now() < deadline, "missing observer marker");
                let packet = observer.receive()?;
                let bytes = packet.payload.as_slice();
                match packet.id {
                    8 => {
                        let pos = unpack(bytes);
                        assert!(pos[1..] != POS[1..] || !(POS[0]..=POS[0] + 3).contains(&pos[0]));
                    }
                    99 => {
                        let mut spawn = PacketReader::new(bytes);
                        spawn.read_utf(32).map_err(io::Error::other)?;
                        assert_ne!(unpack(spawn.unread_bytes()), TARGET);
                    }
                    SET_EXPERIENCE => assert_ne!(bytes, expected),
                    45 => observer.send(28, bytes)?,
                    124 if bytes.strip_suffix(&[0]) == Some(marker.as_slice()) => break,
                    _ => {}
                }
            }
            Ok(uuid)
        })();
        let shutdown = server.shutdown();
        drop(registration);
        let uuid = session?;
        shutdown?;
        let saved = PlayerStore::open_disposable(&root)?
            .load(uuid)?
            .unwrap()
            .experience()?;
        assert_eq!(
            (saved.level, saved.total, saved.progress),
            (8, 301, PROGRESS)
        );
        Ok(())
    })();
    result.and(fs::remove_dir_all(root))
}

#[test]
fn persistent_data_abi_rejects_invalid_holders_and_nbt() {
    use super::persistent_data::{LIMIT, payload};
    use crate::{rustolia_plugin_api_pdc_read as read, rustolia_plugin_api_pdc_write as write};

    let _serial = LIVE_API_TEST.lock().unwrap();
    extern "C" fn unused_visit(_: i32, _: i32, _: i64) {
        VISITS.with_borrow_mut(|visits| visits.push(1));
    }
    extern "C" fn unused_read(_: i32) -> i64 {
        VISITS.with_borrow_mut(|visits| visits.push(1));
        0
    }
    VISITS.with_borrow_mut(Vec::clear);
    for (kind, dimension, x, z) in [
        (-1, 0, 1, 0),
        (0, 1, 1, 0),
        (0, 0, 0, 0),
        (1, 0, -1, 0),
        (1, 4, 1, 0),
        (1, 0, 1, -1),
        (2, 0, 1_875_000, 0),
        (3, 0, 1, 0),
    ] {
        assert_eq!(read(kind, dimension, x, z, Some(unused_visit)), -1);
        assert_eq!(write(kind, dimension, x, z, 2, Some(unused_read)), -1);
    }
    for length in [i32::MIN, -1, 0, 1, LIMIT as i32 + 1, i32::MAX] {
        assert!(payload(length, Some(unused_read)).is_none());
        assert_eq!(write(3, 0, 0, 0, length, Some(unused_read)), -1);
    }
    assert_eq!(read(3, 0, 0, 0, None), -1);
    assert_eq!(write(3, 0, 0, 0, 2, None), -1);
    assert_eq!(read(3, 0, 0, 0, Some(unused_visit)), -1);
    assert_eq!(write(3, 0, 0, 0, 2, Some(unused_read)), -1);
    assert!(VISITS.take().is_empty());

    for malformed in [
        &[10, 3][..],
        &[10, 0, 0],
        &[1, 0],
        &[10, 7, 0, 1, b'a', 0x7f, 0xff, 0xff, 0xff, 0],
    ] {
        STACK_PAYLOAD.set(malformed.to_vec());
        assert!(payload(malformed.len() as i32, Some(stack_word)).is_none());
    }
    STACK_PAYLOAD.set(vec![10, 0]);
    assert!(payload(2, Some(stack_word)).unwrap().is_empty());
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn persistent_data_survives_tcp_session_and_world_reopen() -> std::io::Result<()> {
    use crate::{
        plugins::rustolia_plugin_api_spawn_entity as spawn, rustolia_plugin_api_pdc_read as read,
        rustolia_plugin_api_pdc_write as write,
    };
    use rustolia::{
        nbt::{self, Compound, Limits, Tag},
        play::{LocalServer, PlaySettings, PlayerEventKind},
        storage::{Compression, RegionFile},
    };
    use std::{fs, io};

    let _serial = LIVE_API_TEST.lock().unwrap();
    let snapshot = std::env::var_os("RUSTOLIA_PLUGIN_REGISTRY")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(rustolia::registry::VANILLA_SNAPSHOT)
        });
    let registry = Arc::new(RegistrySnapshot::load(snapshot)?);
    let world = std::env::temp_dir().join(format!("rustolia-pdc-{}", std::process::id()));
    fs::create_dir(&world)?;

    const NAMES: [&[u8]; 3] = [
        b"minecraft:sheep",
        b"minecraft:armor_stand",
        b"minecraft:oak_boat",
    ];
    const POSITION: ChunkPos = ChunkPos::new(2, 2);
    type Holder = (i32, i32, i32, i32);
    const WORLD: Holder = (3, 0, 0, 0);
    const CHUNK: Holder = (2, 0, POSITION.x, POSITION.z);
    thread_local! {
        static KIND: RefCell<&'static [u8]> = const { RefCell::new(b"") };
        static READBACK: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    }
    extern "C" fn visit(_: i64, _: i64) {}
    extern "C" fn kind_byte(index: i32) -> i32 {
        KIND.with_borrow(|kind| i32::from(kind[index as usize]))
    }
    extern "C" fn word(length: i32, offset: i32, word: i64) {
        READBACK.with_borrow_mut(|bytes| {
            let count = (length - offset).min(8) as usize;
            bytes.extend_from_slice(&word.to_be_bytes()[..count]);
        });
    }
    fn get((kind, dimension, x, z): Holder) -> Compound {
        READBACK.with_borrow_mut(Vec::clear);
        let length = read(kind, dimension, x, z, Some(word));
        let bytes = READBACK.take();
        assert_eq!(length, bytes.len() as i32);
        let Tag::Compound(data) = nbt::read_network(&bytes, Limits::default()).unwrap() else {
            panic!("PDC response was not a compound");
        };
        data
    }
    fn set((kind, dimension, x, z): Holder, value: &Compound) -> i32 {
        let bytes = nbt::write_network(&Tag::Compound(value.clone())).unwrap();
        let length = bytes.len() as i32;
        STACK_PAYLOAD.set(bytes);
        write(kind, dimension, x, z, length, Some(stack_word))
    }
    fn exercise(holder: Holder, expected: &Compound) {
        assert!(get(holder).is_empty());
        let mut initial = expected.clone();
        initial.insert("fixture:text", Tag::String("first".into()));
        initial.insert("fixture:number", Tag::Int(93));
        assert_eq!(set(holder, &initial), 1);
        assert_eq!(get(holder), initial);
        assert_eq!(set(holder, expected), 1);
        assert_eq!(&get(holder), expected);
    }

    let nested = [("fixture:inner", Tag::String("nested".into()))]
        .into_iter()
        .collect();
    let expected: Compound = [
        ("fixture:text", Tag::String("updated".into())),
        ("fixture:nested", Tag::Compound(nested)),
        ("fixture:bytes", Tag::ByteArray(vec![0, 255, 42])),
    ]
    .into_iter()
    .collect();
    let result = (|| -> io::Result<()> {
        let mut uuid = [0; 16];
        for reopen in [false, true] {
            let (send, receive) = mpsc::channel();
            let checks = expected.clone();
            let server = LocalServer::with_settings(
                &world,
                0,
                registry.clone(),
                PlaySettings {
                    threshold: -1,
                    player_events: Some(Arc::new(move |event| {
                        if event.kind != PlayerEventKind::Join {
                            return;
                        }
                        let holder = (0, 0, event.id, 0);
                        if reopen {
                            assert_eq!(get(holder), checks);
                            assert_eq!(get(CHUNK), checks);
                        } else {
                            exercise(holder, &checks);
                            exercise(CHUNK, &checks);
                            for (index, name) in NAMES.into_iter().enumerate() {
                                KIND.set(name);
                                let id = spawn(
                                    0,
                                    40.5 + index as f64,
                                    70.,
                                    40.5,
                                    0.,
                                    0.,
                                    name.len() as i32,
                                    Some(kind_byte),
                                );
                                assert!(id > 0, "spawn returned {id} for {name:?}");
                                exercise((1, 0, id, 0), &checks);
                            }
                        }
                        send.send((event.id, event.uuid)).unwrap();
                    })),
                    ..PlaySettings::default()
                },
            )?;
            let registration = crate::live::register_server(
                &server,
                registry.clone(),
                visit,
                (&rustolia::config::ServerConfig::default()).into(),
                None,
            )
            .unwrap();
            let outcome = (|| -> io::Result<()> {
                let player = connect_live_fixture(server.address(), "PdcFixture")?;
                let (id, player_uuid) = receive
                    .recv_timeout(Duration::from_secs(10))
                    .map_err(io::Error::other)?;
                uuid = player_uuid;
                let (send, receive) = mpsc::channel();
                let checks = expected.clone();
                let access = server.world_access();
                access
                    .scheduler()
                    .schedule_global(1, None, move |_, _| {
                        if reopen {
                            assert_eq!(get(WORLD), checks);
                        } else {
                            exercise(WORLD, &checks);
                        }
                        let _ = send.send(());
                    })
                    .map_err(io::Error::other)?;
                receive
                    .recv_timeout(Duration::from_secs(5))
                    .map_err(io::Error::other)?;
                assert_eq!(set(WORLD, &Compound::new()), -2);
                assert_eq!(set(CHUNK, &Compound::new()), -2);
                assert_eq!(set((0, 0, id, 0), &Compound::new()), -2);
                for name in NAMES {
                    let entity = access
                        .plugin_entities(0)
                        .into_iter()
                        .find(|entity| entity.kind.as_bytes() == name)
                        .expect("persistent entity");
                    let holder = (1, 0, entity.id, 0);
                    assert_eq!(get(holder), expected);
                    assert_eq!(set(holder, &Compound::new()), -2);
                }
                STACK_PAYLOAD.set(vec![10, 0, 0]);
                assert_eq!(write(3, 0, 0, 0, 3, Some(stack_word)), -1);
                assert_eq!(get(WORLD), expected);
                drop(player);
                Ok(())
            })();
            let shutdown = server.shutdown();
            drop(registration);
            outcome.and(shutdown)?;
            if !reopen {
                let level = Compression::Gzip
                    .decode(&fs::read(world.join("level.dat"))?, 2 * 1024 * 1024)?;
                let level = nbt::read_file(&level, Limits::default()).map_err(io::Error::other)?;
                let Some(Tag::Compound(data)) = level.get("Data") else {
                    panic!("missing level.dat Data");
                };
                assert_eq!(
                    data.get("BukkitValues"),
                    Some(&Tag::Compound(expected.clone()))
                );
                let chunk = RegionFile::open(&world, POSITION.into())?
                    .read_chunk(POSITION)?
                    .unwrap();
                assert_eq!(
                    chunk.into_nbt().get("ChunkBukkitValues"),
                    Some(&Tag::Compound(expected.clone()))
                );
                let profile = rustolia::player_data::PlayerStore::open_disposable(&world)?
                    .load(uuid)?
                    .unwrap();
                assert_eq!(
                    profile.as_nbt().get("BukkitValues"),
                    Some(&Tag::Compound(expected.clone()))
                );
                let mobs = Compression::Gzip
                    .decode(&fs::read(world.join("rustolia.mobs.dat"))?, 2 * 1024 * 1024)?;
                let mobs = nbt::read_file(&mobs, Limits::default()).map_err(io::Error::other)?;
                for key in ["Entities", "ArmorStands", "Boats"] {
                    let Some(Tag::List(entities)) = mobs.get(key) else {
                        panic!("missing {key}");
                    };
                    assert!(
                        entities
                            .iter()
                            .any(|tag| matches!(tag, Tag::Compound(entity)
                        if entity.get("BukkitValues") == Some(&Tag::Compound(expected.clone()))))
                    );
                }
            }
        }
        Ok(())
    })();
    result.and(fs::remove_dir_all(world))
}

#[test]
fn tile_abi_rejects_inactive_calls_and_payload_bounds() {
    use crate::{rustolia_plugin_api_tile_read as read, rustolia_plugin_api_tile_write as write};
    let _serial = LIVE_API_TEST.lock().unwrap();
    extern "C" fn word(_: i32, _: i32, _: i64) {
        VISITS.with_borrow_mut(|visits| visits.push(1));
    }
    extern "C" fn input(_: i32) -> i64 {
        VISITS.with_borrow_mut(|visits| visits.push(1));
        0
    }
    VISITS.with_borrow_mut(Vec::clear);
    assert_eq!(read(0, 40, 85, 40, 1, None), -1);
    assert_eq!(read(0, 40, 85, 40, 1, Some(word)), -1);
    assert_eq!(write(0, 40, 85, 40, 1, 0, 2, None), -1);
    assert_eq!(write(0, 40, 85, 40, 1, 0, 2, Some(input)), -1);
    for length in [
        i32::MIN,
        0,
        1,
        super::persistent_data::LIMIT as i32 + 1,
        i32::MAX,
    ] {
        assert_eq!(write(0, 40, 85, 40, 1, 0, length, Some(input)), -1);
    }
    assert!(VISITS.take().is_empty());
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn placed_tile_data_and_sign_packet_survive_tcp_session_and_anvil_reopen() -> std::io::Result<()> {
    use crate::{
        plugins::rustolia_plugin_api_block_set as place, rustolia_plugin_api_tile_read as read,
        rustolia_plugin_api_tile_write as write,
    };
    use rustolia::{
        chunk::{Sign, StorageGrid},
        chunk_wire::ChunkIds,
        nbt::{self, Compound, Limits, Tag},
        play::{LocalServer, PlaySettings},
        protocol_game::PacketReader,
        region::ChunkPos,
        storage::RegionFile,
    };
    use std::{fs, io};

    const SIGN: [i32; 3] = [41, 84, 40];
    const CHEST: [i32; 3] = [42, 84, 40];
    const BARREL: [i32; 3] = [43, 84, 40];
    const HANGING: [i32; 3] = [44, 84, 40];
    const COLUMN: ChunkPos = ChunkPos::new(2, 2);
    const PDC: &str = "PublicBukkitValues";
    thread_local! {
        static READBACK: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    }
    extern "C" fn visit(_: i64, _: i64) {}
    extern "C" fn word(length: i32, offset: i32, word: i64) {
        READBACK.with_borrow_mut(|bytes| {
            assert_eq!(bytes.len(), offset as usize);
            bytes.extend_from_slice(&word.to_be_bytes()[..(length - offset).min(8) as usize]);
        });
    }
    fn decode(bytes: &[u8]) -> Compound {
        let Tag::Compound(data) = nbt::read_network(bytes, Limits::default()).unwrap() else {
            panic!("expected tile compound");
        };
        data
    }
    fn get([x, y, z]: [i32; 3], id: i32) -> Compound {
        READBACK.with_borrow_mut(Vec::clear);
        let length = read(0, x, y, z, id, Some(word));
        let bytes = READBACK.take();
        assert!(length >= 2, "tile read returned {length} at {x}, {y}, {z}");
        assert_eq!(length, bytes.len() as i32);
        decode(&bytes)
    }
    fn set([x, y, z]: [i32; 3], id: i32, mode: i32, fields: Compound) -> i32 {
        let payload = nbt::write_network(&Tag::Compound(fields)).unwrap();
        let length = payload.len() as i32;
        STACK_PAYLOAD.set(payload);
        write(0, x, y, z, id, mode, length, Some(stack_word))
    }

    let _serial = LIVE_API_TEST.lock().unwrap();
    let snapshot = std::env::var_os("RUSTOLIA_PLUGIN_REGISTRY")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(rustolia::registry::VANILLA_SNAPSHOT)
        });
    let registry = Arc::new(RegistrySnapshot::load(snapshot)?);
    let [sign, chest, barrel, hanging, stone] = [
        "minecraft:oak_sign",
        "minecraft:chest",
        "minecraft:barrel",
        "minecraft:oak_hanging_sign",
        "minecraft:stone",
    ]
    .map(|name| registry.default_block_state(name).unwrap() as i32);
    let data: Tag = Tag::Compound([("fixture:tile", Tag::Int(94))].into_iter().collect());
    let mut edited = Sign::default();
    edited.front.lines[0] = "front".into();
    edited.front.color = "blue".into();
    edited.front.glowing = true;
    edited.back.lines[1] = "reverse".into();
    edited.waxed = true;
    let mut shown = edited.update_tag()?;
    let Some(Tag::Compound(front)) = shown.get_mut("front_text") else {
        unreachable!();
    };
    let Some(Tag::List(messages)) = front.get_mut("messages") else {
        unreachable!();
    };
    messages[0] = Tag::Compound(
        [
            ("text", Tag::String("front".into())),
            ("color", Tag::String("gold".into())),
        ]
        .into_iter()
        .collect(),
    );
    messages[2] = Tag::Compound(
        [("sprite", Tag::String("minecraft:heart".into()))]
            .into_iter()
            .collect(),
    );
    let mut stored_sign = shown.clone();
    stored_sign.insert(PDC, data.clone());
    let item = Item::new("minecraft:diamond", 3)?;
    let mut inventory = Vec::new();
    let mut stack = Vec::new();
    rustolia::menu::write_stack(&mut stack, &registry, Some(&item))?;
    inventory.push(u8::try_from(stack.len()).unwrap());
    inventory.extend(stack);
    inventory.extend([1, 0].repeat(26));

    let root = std::env::temp_dir().join(format!("rustolia-tiles-{}", std::process::id()));
    fs::create_dir(&root)?;
    let result = (|| -> io::Result<()> {
        for reopen in [false, true] {
            let server = LocalServer::with_settings(
                &root,
                0,
                registry.clone(),
                PlaySettings {
                    threshold: -1,
                    ..PlaySettings::default()
                },
            )?;
            let registration = crate::live::register_server(
                &server,
                registry.clone(),
                visit,
                (&rustolia::config::ServerConfig::default()).into(),
                None,
            )
            .unwrap();
            let outcome = (|| -> io::Result<()> {
                let mut client = connect_live_fixture(server.address(), "TileFixture")?;
                loop {
                    let packet = client.receive()?;
                    if packet.id == 46 && packet.payload.starts_with(&[0, 0, 0, 2, 0, 0, 0, 2]) {
                        break;
                    }
                }
                assert_eq!(set(SIGN, sign, 0, stored_sign.clone()), -2);
                assert_eq!(
                    set(
                        CHEST,
                        chest,
                        -1,
                        [(PDC, data.clone())].into_iter().collect()
                    ),
                    -2
                );
                for [x, y, z] in [[30_000_000, 84, 40], [41, i32::MAX, 40], [41, 84, i32::MIN]] {
                    assert_eq!(read(0, x, y, z, sign, Some(word)), -1);
                    assert_eq!(write(0, x, y, z, sign, 0, 2, Some(stack_word)), -1);
                }
                let (send, receive) = mpsc::channel();
                let saved = stored_sign.clone();
                let data = data.clone();
                let inventory = inventory.clone();
                let scheduler = server.world_access().scheduler();
                scheduler
                    .schedule(COLUMN, 1, None, move |_, _| {
                        if !reopen {
                            for ([x, y, z], state) in [
                                (SIGN, sign),
                                (CHEST, chest),
                                (BARREL, barrel),
                                (HANGING, hanging),
                            ] {
                                assert_eq!(place(0, x, y, z, state), 1);
                            }
                            let [x, y, z] = SIGN;
                            for invalid in [vec![10, 3], vec![10, 0, 0], vec![1, 0]] {
                                let length = invalid.len() as i32;
                                STACK_PAYLOAD.set(invalid);
                                assert_eq!(
                                    write(0, x, y, z, sign, 0, length, Some(stack_word)),
                                    -1
                                );
                            }
                            assert_eq!(write(0, x, y, z, sign, 4, 2, Some(stack_word)), -1);
                            assert_eq!(read(0, x, y, z, i32::MAX, Some(word)), -1);
                            assert_eq!(
                                set(SIGN, sign, -1, [(PDC, Tag::Int(10))].into_iter().collect()),
                                -1
                            );
                            let mut invalid = saved.clone();
                            invalid.insert("front_text", Tag::Byte(1));
                            assert_eq!(set(SIGN, sign, 0, invalid), -1);
                            let mut invalid = saved.clone();
                            let Some(Tag::Compound(front)) = invalid.get_mut("front_text") else {
                                unreachable!();
                            };
                            let Some(Tag::List(lines)) = front.get_mut("messages") else {
                                unreachable!();
                            };
                            lines[0] = Tag::Compound([("text", Tag::Int(1))].into_iter().collect());
                            assert_eq!(set(SIGN, sign, 0, invalid), -1);
                            assert_eq!(
                                get(SIGN, sign).get(PDC),
                                Some(&Tag::Compound(Compound::new()))
                            );
                            assert_eq!(set(SIGN, sign, 0, saved.clone()), 1);
                            assert_eq!(set(HANGING, hanging, 1, saved.clone()), 1);
                            for (pos, id) in [(CHEST, chest), (BARREL, barrel)] {
                                let fields = [
                                    (PDC, data.clone()),
                                    ("inventory", Tag::ByteArray(inventory.clone())),
                                ]
                                .into_iter()
                                .collect();
                                assert_eq!(set(pos, id, 0, fields), 1);
                                assert_eq!(
                                    set(
                                        pos,
                                        id,
                                        -1,
                                        [(PDC, Tag::Compound(Compound::new()))]
                                            .into_iter()
                                            .collect()
                                    ),
                                    1
                                );
                                assert_eq!(
                                    set(pos, id, -1, [(PDC, data.clone())].into_iter().collect()),
                                    1
                                );
                            }
                            assert_eq!(place(0, 45, 84, 40, stone), 1);
                            assert_eq!(set([45, 84, 40], sign, 0, saved.clone()), 0);
                            assert_eq!(set([45, 84, 40], sign, 1, saved.clone()), 0);
                        }
                        assert_eq!(get(SIGN, sign), saved);
                        assert_eq!(get(HANGING, hanging), saved);
                        assert_eq!(get(CHEST, chest).get(PDC), Some(&data));
                        assert_eq!(get(BARREL, barrel).get(PDC), Some(&data));
                        send.send(()).unwrap();
                    })
                    .map_err(io::Error::other)?;
                receive
                    .recv_timeout(Duration::from_secs(5))
                    .map_err(io::Error::other)?;
                if !reopen {
                    let mut sign_packets = BTreeMap::new();
                    while sign_packets.len() < 2 {
                        let packet = client.receive()?;
                        if packet.id != rustolia::protocol::sign::BLOCK_ENTITY_DATA {
                            continue;
                        }
                        let mut body = PacketReader::new(&packet.payload, None)?;
                        let packed = i64::from_be_bytes(body.take(8)?.try_into().unwrap());
                        let pos = [
                            (packed >> 38) as i32,
                            ((packed << 52) >> 52) as i32,
                            ((packed << 26) >> 38) as i32,
                        ];
                        let kind = body.var_int()? as u32;
                        let expected_kind = match pos {
                            SIGN => "minecraft:sign",
                            HANGING => "minecraft:hanging_sign",
                            _ => continue,
                        };
                        let tag = decode(body.take(body.remaining())?);
                        if tag.get("is_waxed") == Some(&Tag::Byte(1)) {
                            assert_eq!(Some(kind), registry.block_entity_id(expected_kind));
                            assert_eq!(tag, shown);
                            sign_packets.insert(pos, kind);
                        }
                    }
                }
                Ok(())
            })();
            let shutdown = server.shutdown();
            drop(registration);
            outcome.and(shutdown)?;
            let chunk = RegionFile::open(&root, COLUMN.into())?
                .read_chunk(COLUMN)?
                .unwrap();
            for pos in [SIGN, HANGING, CHEST, BARREL] {
                let entity = chunk
                    .block_entities()
                    .map_err(io::Error::other)?
                    .iter()
                    .find_map(|entry| match entry {
                        Tag::Compound(root)
                            if ["x", "y", "z"]
                                .into_iter()
                                .zip(pos)
                                .all(|(key, v)| root.get(key) == Some(&Tag::Int(v))) =>
                        {
                            Some(root)
                        }
                        _ => None,
                    })
                    .expect("saved tile");
                assert_eq!(entity.get(PDC), Some(&data));
                if pos == SIGN || pos == HANGING {
                    for (key, value) in shown.iter() {
                        assert_eq!(entity.get(&key.to_string_lossy()), Some(value));
                    }
                }
            }
            for (pos, grid) in [
                (CHEST, StorageGrid::SINGLE_CHEST),
                (BARREL, StorageGrid::barrel(3)?),
            ] {
                let items = grid.read(&chunk, pos, &registry)?;
                assert_eq!(items[0].as_ref(), Some(&item));
                assert!(items[1..].iter().all(Option::is_none));
            }
        }
        Ok(())
    })();
    result.and(fs::remove_dir_all(root))
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn active_plugin_abi_queries_read_the_joining_players_owner() {
    let _serial = LIVE_API_TEST.lock().unwrap();
    use crate::plugins::{
        rustolia_plugin_api_block_at, rustolia_plugin_api_block_set as block_set,
        rustolia_plugin_api_block_state, rustolia_plugin_api_config_flags,
        rustolia_plugin_api_drop_item as drop_item, rustolia_plugin_api_highest_block_y as highest,
        rustolia_plugin_api_player_has_permission, rustolia_plugin_api_player_health,
        rustolia_plugin_api_player_send_message, rustolia_plugin_api_player_set_gamemode,
        rustolia_plugin_api_player_set_item as set_item,
        rustolia_plugin_api_player_set_vitals as set_vitals, rustolia_plugin_api_registry_id,
        rustolia_plugin_api_remove_entity as remove,
        rustolia_plugin_api_set_difficulty as difficulty,
        rustolia_plugin_api_spawn_entity as spawn,
    };
    use crate::rustolia_plugin_api_strike_lightning as strike;
    use crate::{
        rustolia_plugin_api_container_read as container_read,
        rustolia_plugin_api_container_write as container_write,
        rustolia_plugin_api_drop_stack as drop_stack, rustolia_plugin_api_menu_close as menu_close,
        rustolia_plugin_api_menu_open as menu_open,
        rustolia_plugin_api_player_set_stack as set_stack,
    };
    use crate::{
        rustolia_plugin_api_player_edit_effect as edit_effect,
        rustolia_plugin_api_player_edit_state as edit_state,
        rustolia_plugin_api_player_effects as read_effects,
        rustolia_plugin_api_player_set_velocity as set_velocity,
        rustolia_plugin_api_player_state as player_state,
        rustolia_plugin_api_player_swing as swing,
    };
    use crate::{
        rustolia_plugin_api_world_chunk_force as force,
        rustolia_plugin_api_world_chunk_loaded as loaded,
        rustolia_plugin_api_world_chunk_ticket as ticket,
        rustolia_plugin_api_world_chunk_ticket_rows as rows,
        rustolia_plugin_api_world_unload_check as unload_check,
    };
    use rustolia::menu;
    use rustolia::{
        chunk_wire::ChunkIds,
        play::{
            ControlReply, GameModeCause, LocalServer, PlaySettings, PlayerControl, PlayerEventKind,
            ViewerChange,
        },
        protocol::boss,
        protocol_game::{ClientboundGamePacket, ItemStack, PacketReader, PacketWriter},
        storage::RegionFile,
    };
    use std::fs;

    const STATE: &[u8] = b"minecraft:oak_log[axis=x]";
    const REGISTRY: &[u8] = b"minecraft:block";
    const ENTRY: &[u8] = b"minecraft:stone";
    const MESSAGE: &str = "Bridge says héllo";
    const ALLOWED: &str = "bridge.allow";
    const ITEM: &[u8] = b"diamond";
    const SLOT: i32 = 36;
    const EDIT: [i32; 3] = [42, 63, 40];
    const CHEST: [i32; 3] = [43, 85, 44];
    const SMALL_CONTAINERS: [(&str, i32, [i32; 3]); 3] = [
        ("minecraft:hopper", 5, [43, 87, 44]),
        ("minecraft:dispenser", 9, [45, 87, 44]),
        ("minecraft:dropper", 9, [47, 87, 44]),
    ];
    extern "C" fn container_word(_: i32, _: i32, _: i64) {}
    const SHEEP: &[u8] = b"minecraft:sheep";
    const UNSUPPORTED: &[u8] = b"minecraft:player";
    const SPAWN: [f64; 3] = [41.5, 66., 40.5];
    const BLAST_BLOCKS: [[i32; 3]; 3] = [[41, 90, 40], [42, 90, 40], [41, 89, 40]];
    extern "C" fn visit(_: i64, _: i64) {}
    extern "C" fn state_byte(offset: i32) -> i32 {
        i32::from(STATE[offset as usize])
    }
    extern "C" fn registry_byte(key: i32, offset: i32) -> i32 {
        i32::from([REGISTRY, ENTRY][key as usize][offset as usize])
    }
    extern "C" fn message_byte(offset: i32) -> i32 {
        i32::from(MESSAGE.as_bytes()[offset as usize])
    }
    extern "C" fn permission_byte(offset: i32) -> i32 {
        i32::from(ALLOWED.as_bytes()[offset as usize])
    }
    extern "C" fn invalid_utf8(_: i32) -> i32 {
        0xff
    }
    extern "C" fn item_byte(offset: i32) -> i32 {
        i32::from(ITEM[offset as usize])
    }
    extern "C" fn sheep_byte(offset: i32) -> i32 {
        i32::from(SHEEP[offset as usize])
    }
    extern "C" fn unsupported_byte(offset: i32) -> i32 {
        i32::from(UNSUPPORTED[offset as usize])
    }
    let spawn_sheep = |[x, y, z]: [f64; 3], yaw, pitch| {
        spawn(0, x, y, z, yaw, pitch, SHEEP.len() as i32, Some(sheep_byte))
    };

    let drop_diamond = |[x, y, z]: [f64; 3], count| {
        drop_item(0, x, y, z, 0, count, ITEM.len() as i32, Some(item_byte))
    };

    let snapshot = std::env::var_os("RUSTOLIA_PLUGIN_REGISTRY")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            let direct = std::path::PathBuf::from(rustolia::registry::VANILLA_SNAPSHOT);
            if direct.exists() {
                direct
            } else {
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../..")
                    .join(rustolia::registry::VANILLA_SNAPSHOT)
            }
        });
    let registry = Arc::new(RegistrySnapshot::load(&snapshot).unwrap());
    let malformed_patch = {
        let mut body = PacketWriter::new();
        body.put(&[1]).unwrap();
        body.var_int(registry.id("minecraft:item", "minecraft:diamond").unwrap() as i32)
            .unwrap();
        body.put(&[1, 0]).unwrap(); // One added component and no removals.
        body.var_int(
            registry
                .id("minecraft:data_component_type", "minecraft:custom_data")
                .unwrap() as i32,
        )
        .unwrap();
        body.put(&[1, 10]).unwrap(); // The NBT compound lacks its end tag.
        let body = body.finish();
        let mut payload = vec![body.len() as u8];
        payload.extend(body);
        payload
    };
    let loot_path = std::env::var_os("RUSTOLIA_PLUGIN_LOOT")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| snapshot.with_file_name("loot.json"));
    let loot = rustolia::loot::LootTables::load(loot_path).unwrap();
    let blast_drop_ids = ["minecraft:cobblestone", "minecraft:dirt"]
        .map(|name| registry.id("minecraft:item", name).unwrap());
    let state = registry
        .block_state_id("minecraft:oak_log", &[("axis", "x")])
        .unwrap();
    let ground = registry
        .default_block_state("minecraft:grass_block")
        .unwrap();
    let stone = registry.id("minecraft:block", "minecraft:stone").unwrap();
    let furnace = registry.default_block_state("minecraft:furnace").unwrap();
    let chest = registry.default_block_state("minecraft:chest").unwrap() as i32;
    let small_containers = SMALL_CONTAINERS.map(|(name, size, pos)| {
        (
            registry.default_block_state(name).unwrap() as i32,
            size,
            pos,
        )
    });
    let diamond = registry.id("minecraft:item", "minecraft:diamond").unwrap();
    let mut stored_component = rustolia::nbt::Compound::new();
    stored_component.insert("wave", rustolia::nbt::Tag::Int(87));
    let stored_component =
        rustolia::nbt::write_network(&rustolia::nbt::Tag::Compound(stored_component)).unwrap();
    let mut body = PacketWriter::new();
    body.var_int(2).unwrap();
    body.var_int(diamond as i32).unwrap();
    body.put(&[1, 0]).unwrap();
    body.var_int(
        registry
            .id("minecraft:data_component_type", "minecraft:custom_data")
            .unwrap() as i32,
    )
    .unwrap();
    body.var_int(stored_component.len() as i32).unwrap();
    body.put(&stored_component).unwrap();
    let body = body.finish();
    let small_payload = [&[body.len() as u8][..], &body].concat();
    let component_stack = menu::read_plugin_stacks(&small_payload, 1, &registry)
        .unwrap()
        .pop()
        .unwrap()
        .unwrap();
    let sheep = registry
        .id("minecraft:entity_type", "minecraft:sheep")
        .unwrap();
    let lightning = registry
        .id("minecraft:entity_type", "minecraft:lightning_bolt")
        .unwrap();
    let oxidized = registry
        .default_block_state("minecraft:oxidized_copper")
        .unwrap() as i32;
    let copper = registry
        .default_block_state("minecraft:copper_block")
        .unwrap() as i32;

    let item_entity = registry
        .id("minecraft:entity_type", "minecraft:item")
        .unwrap();
    let cave_air = registry.default_block_state("minecraft:cave_air").unwrap();
    let void_air = registry.default_block_state("minecraft:void_air").unwrap();
    let blast_materials = ["stone", "dirt", "bedrock"].map(|name| {
        registry
            .default_block_state(&format!("minecraft:{name}"))
            .unwrap() as i32
    });
    let air = registry.default_block_state("minecraft:air").unwrap() as i32;
    let blast = |power, blocks| explode(0, 41.5, 90.5, 40.5, power, 0, blocks);

    let (send, receive) = mpsc::channel();
    let (send_cause, receive_cause) = mpsc::channel();
    let permissions: rustolia::play::PlayerPermissions = Arc::new(|_, node| Some(node == ALLOWED));
    let veto_explosion = std::sync::atomic::AtomicBool::new(true);
    let settings = PlaySettings {
        threshold: -1,
        default_mode: rustolia::commands::GameMode::Survival,
        loot: Some(Arc::new(loot)),
        mob_death_events: Some(crate::live::mob_death::provider(mob_death_fixture_dispatch)),
        player_details: true,
        player_permissions: Some(permissions.clone()),
        controls: Some(Arc::new(move |_, control| {
            if let PlayerControl::GameMode { cause, .. } = control {
                let _ = send_cause.send(cause);
            }
            ControlReply::default()
        })),
        block_explode_events: Some(Arc::new(move |event| {
            assert_eq!(event.pos, BLAST_BLOCKS[0]);
            assert_eq!(event.prior, blast_materials[0] as u32);
            assert!(!event.origin_removed);
            assert!(!event.decay);
            assert!(event.blocks.contains(&BLAST_BLOCKS[0]));
            assert!(event.blocks.contains(&BLAST_BLOCKS[1]));
            assert!(!event.blocks.contains(&BLAST_BLOCKS[2]));
            if veto_explosion.swap(false, std::sync::atomic::Ordering::Relaxed) {
                None
            } else {
                Some((event.blocks, 1.))
            }
        })),
        player_events: Some(Arc::new(move |event| {
            if event.kind == PlayerEventKind::Join && event.name == "Bridge" {
                let handle = entities::player_handle(event.uuid);
                let queries = (
                    handle.map(|handle| handle.id),
                    rustolia_plugin_api_block_state(STATE.len() as i32, Some(state_byte)),
                    rustolia_plugin_api_block_at(0, 40, 63, 40),
                    rustolia_plugin_api_registry_id(
                        REGISTRY.len() as i32,
                        ENTRY.len() as i32,
                        Some(registry_byte),
                    ),
                    rustolia_plugin_api_player_health(event.id),
                );
                let id = event.id;
                let mut ids = [0; 2];
                let [px, py, pz] = SPAWN;
                assert_eq!(crate::test_nearby_players(0, SPAWN, 32. * 32., &mut ids), 1);
                assert_eq!(ids, [id, 0]);
                assert_eq!(
                    crate::test_nearby_players(0, [px + 1000., py, pz], 32. * 32., &mut []),
                    0
                );

                let length = malformed_patch.len() as i32;
                STACK_PAYLOAD.set(malformed_patch.clone());
                let [drop_x, drop_y, drop_z] = SPAWN;
                assert_eq!(set_stack(id, 0, length, Some(stack_word)), -1);
                assert_eq!(
                    drop_stack(0, drop_x, drop_y, drop_z, 0, length, Some(stack_word)),
                    -1
                );
                let oversized = super::menus::LIMIT as i32 + 1;
                assert_eq!(set_stack(id, 0, oversized, Some(stack_word)), -1);
                assert_eq!(
                    drop_stack(0, drop_x, drop_y, drop_z, 0, oversized, Some(stack_word)),
                    -1
                );
                let [x, y, z] = CHEST;
                assert_eq!(block_set(0, x, y, z, chest), 1);
                let write = |slot, length| {
                    container_write(0, x, y, z, chest, slot, -1, length, Some(stack_word))
                };
                assert_eq!(write(27, length), -1);
                assert_eq!(write(0, oversized), -1);
                assert_eq!(write(0, length), -1);
                assert_eq!(write(-1, i32::MAX), -1);
                STACK_PAYLOAD.set(vec![0; 54]);
                assert_eq!(write(-1, 54), -1);
                let mut body = PacketWriter::new();
                body.var_int(3).unwrap();
                body.var_int(diamond as i32).unwrap();
                body.put(&[0, 0]).unwrap();
                let body = body.finish();
                STACK_PAYLOAD.set([&[body.len() as u8][..], &body].concat());
                assert_eq!(write(0, body.len() as i32 + 1), 1);
                assert!(container_read(0, x, y, z, chest, Some(container_word)) > 27);
                for (state, size, [x, y, z]) in small_containers {
                    assert_eq!(block_set(0, x, y, z, state), 1);
                    assert_eq!(
                        container_read(0, x, y, z, state, Some(container_word)),
                        size
                    );
                    let write = |slot, length| {
                        container_write(0, x, y, z, state, slot, -1, length, Some(stack_word))
                    };
                    STACK_PAYLOAD.set(vec![0; 54]);
                    assert_eq!(write(-1, 2 * size - 2), -1);
                    assert_eq!(write(-1, 2 * size), -1);
                    STACK_PAYLOAD.set([1, 0].repeat(size as usize));
                    assert_eq!(write(-1, 2 * size), 1);
                    STACK_PAYLOAD.set(small_payload.clone());
                    let len = small_payload.len() as i32;
                    assert_eq!(write(size, len), -1);
                    assert_eq!(write(size - 1, len), 1);
                    assert!(container_read(0, x, y, z, state, Some(container_word)) > size);
                }
                STACK_PAYLOAD.with_borrow_mut(Vec::clear);
                let operations = [
                    rustolia_plugin_api_player_send_message(
                        id,
                        MESSAGE.len() as i32,
                        Some(message_byte),
                    ),
                    rustolia_plugin_api_player_has_permission(
                        id,
                        ALLOWED.len() as i32,
                        Some(permission_byte),
                    ),
                    rustolia_plugin_api_player_has_permission(id, 1, Some(permission_byte)),
                    rustolia_plugin_api_player_set_gamemode(id, 2),
                    rustolia_plugin_api_config_flags(),
                    rustolia_plugin_api_player_send_message(i32::MAX, 1, Some(message_byte)),
                    rustolia_plugin_api_player_has_permission(i32::MAX, 1, Some(permission_byte)),
                    rustolia_plugin_api_player_set_gamemode(i32::MAX, 0),
                    rustolia_plugin_api_player_send_message(id, 8193, Some(message_byte)),
                    rustolia_plugin_api_player_send_message(id, 1, Some(invalid_utf8)),
                    rustolia_plugin_api_player_send_message(id, 0, None),
                    rustolia_plugin_api_player_has_permission(id, 257, Some(permission_byte)),
                    rustolia_plugin_api_player_has_permission(id, 1, Some(invalid_utf8)),
                    rustolia_plugin_api_player_set_gamemode(id, 4),
                ];
                let [x, y, z] = EDIT;
                let writes = [
                    block_set(-1, x, y, z, state as i32),
                    block_set(0, x + 50_000, y, z, state as i32),
                    block_set(0, x, 320, z, state as i32),
                    block_set(0, x, y, z, i32::MAX),
                    block_set(0, x, y, z, furnace as i32),
                    block_set(0, x, y, z, state as i32),
                    block_set(0, x, y, z, state as i32),
                    rustolia_plugin_api_block_at(0, x, y, z),
                    set_item(id, SLOT, 1, 1, Some(invalid_utf8)),
                    set_item(id, SLOT, 1, 1, Some(item_byte)),
                    set_item(id, SLOT, 65, ITEM.len() as i32, Some(item_byte)),
                    set_item(i32::MAX, SLOT, 3, ITEM.len() as i32, Some(item_byte)),
                    set_item(id, SLOT, 3, ITEM.len() as i32, Some(item_byte)),
                    set_item(id, SLOT, 0, 0, None),
                ];
                let vitals = [
                    set_vitals(i32::MAX, 0, 14.),
                    set_vitals(id, 0, 0.),
                    set_vitals(id, 0, -1.),
                    set_vitals(id, 0, f64::NAN),
                    set_vitals(id, 0, 20. + f64::EPSILON * 20.),
                    set_vitals(id, 1, 1.5),
                    set_vitals(id, 2, f64::INFINITY),
                    set_vitals(id, 3, f64::MAX),
                    set_vitals(id, 0, 14.),
                    set_vitals(id, 2, 123.),
                    set_vitals(id, 1, 12.),
                    set_vitals(id, 2, 3.5),
                    set_vitals(id, 3, 1.25),
                ];
                assert_eq!(player_state(id, 0), 0);
                assert_eq!(player_state(id, 1), 0);
                assert_eq!(player_state(id, 4), 300);
                assert_eq!(player_state(id, 5), i64::from(0.1_f32.to_bits()));
                assert_eq!(player_state(id, 6), i64::from(0.2_f32.to_bits()));
                assert_eq!(player_state(id, 7), 0);
                assert_eq!(player_state(id, 8), 140);
                assert_eq!(player_state(id, 13), i64::MIN);
                for (field, value) in malformed_motion_edits() {
                    assert_eq!(edit_state(id, field, value), -1);
                }
                assert_invalid_velocity_and_swing(id);
                assert_eq!(
                    crate::rustolia_plugin_api_player_damage(id, f64::NAN, 0),
                    -1
                );
                assert_eq!(crate::rustolia_plugin_api_player_damage(id, 3., -1), -1);
                assert_eq!(
                    crate::rustolia_plugin_api_player_damage(i32::MAX, 3., 0),
                    -1
                );
                assert_eq!(edit_state(id, 4, 0), -1);
                assert_eq!(edit_state(id, 0, -1), -1);
                assert_eq!(edit_state(id, 1, 2), -1);
                assert_eq!(edit_state(id, 1, 1), -3);
                assert_eq!(edit_state(id, 0, 1), 1);
                assert_eq!(player_state(id, 0), 1);
                assert_eq!(edit_state(id, 1, 1), 1);
                assert_eq!(player_state(id, 1), 1);
                assert_eq!(edit_state(id, 0, 0), 1);
                assert_eq!(player_state(id, 0), 0);
                assert_eq!(player_state(id, 1), 0);
                assert_eq!(edit_state(id, 1, 1), -3);
                assert_eq!(edit_state(id, 2, -2), 1);
                assert_eq!(player_state(id, 2), -2);
                assert_eq!(edit_state(id, 3, i32::MIN), 1);
                assert_eq!(player_state(id, 3), i64::from(i32::MIN));
                assert_eq!(edit_state(id, 3, 410), 1);
                assert_eq!(player_state(id, 3), 410);
                let [x, y, z] = SPAWN;
                let spawn_failures = [
                    spawn(
                        0,
                        x,
                        y,
                        z,
                        0.,
                        0.,
                        UNSUPPORTED.len() as i32,
                        Some(unsupported_byte),
                    ),
                    spawn_sheep([x, 320., z], 0., 0.),
                    spawn_sheep([f64::NAN, y, z], 0., 0.),
                    spawn_sheep(SPAWN, f32::INFINITY, 0.),
                    spawn_sheep(SPAWN, 0., f32::NAN),
                    spawn_sheep([x + 50_000., y, z], 0., 0.),
                ];
                let spawned = spawn_sheep(SPAWN, 90., 15.);
                assert_eq!(crate::rustolia_plugin_api_mob_check_owner(0, spawned), 1);
                assert_eq!(
                    crate::rustolia_plugin_api_mob_set_health(0, spawned, f64::NAN),
                    -1
                );
                assert_eq!(
                    crate::rustolia_plugin_api_mob_set_health(0, spawned, 999.),
                    -1
                );
                assert_eq!(
                    crate::rustolia_plugin_api_mob_damage(0, spawned, f64::NAN, id),
                    -1
                );
                assert_eq!(
                    crate::rustolia_plugin_api_mob_damage(-1, spawned, 3., id),
                    -1
                );
                assert_eq!(
                    crate::rustolia_plugin_api_entity_views(0, spawned, Some(container_word), None),
                    1
                );
                assert_eq!(
                    crate::rustolia_plugin_api_edit_entity(0, spawned, 2, 1, None),
                    1
                );
                let [x, y, z] = EDIT;
                let negative_column =
                    (-63..=y).all(|h| block_set(0, x + 2, h, z, cave_air as i32) == 1);
                let empty_column =
                    (-64..=y).all(|h| block_set(0, x + 3, h, z, void_air as i32) == 1);
                let heights = [
                    i32::from(negative_column),
                    i32::from(empty_column),
                    highest(0, x + 1, z),
                    block_set(0, x + 1, y + 1, z, state as i32),
                    block_set(0, x + 1, y + 2, z, cave_air as i32),
                    highest(0, x + 1, z),
                    highest(0, x + 50_000, z),
                    highest(0, x + 2, z),
                    highest(0, x + 3, z),
                ];
                let [x, y, z] = SPAWN;
                let drops = [
                    drop_diamond([x, y, z], 0),
                    drop_diamond([x, y, z], 65),
                    drop_diamond([x, 320., z], 1),
                    drop_diamond([x, y, f64::NAN], 1),
                    drop_diamond([x + 50_000., y, z], 1),
                    drop_diamond([x, y, z], 1),
                ];
                let strikes = [
                    strike(0, x, y, z, 2),
                    strike(0, x, 320., z, 1),
                    strike(0, f64::INFINITY, y, z, 0),
                    strike(0, x + 50_000., y, z, 1),
                    block_set(0, x as i32, y as i32 - 1, z as i32, oxidized),
                    block_set(0, x as i32, y as i32 + 13, z as i32, oxidized),
                    strike(0, x, y, z, 1),
                    strike(0, x, y + 14., z, 0),
                ];
                assert_eq!(
                    menu_open(id, 1, 0, 5, 22, Some(menu_word), Some(menu_dispatch)),
                    -1
                );
                assert_eq!(menu_open(id, 1, 0, 9, 22, Some(menu_word), None), -1);
                assert_eq!(
                    menu_open(id, 1, 0, 9, 22, Some(menu_word), Some(menu_dispatch)),
                    1
                );
                assert_eq!(menu_close(id, 1), 1);
                let _ = send.send((
                    id,
                    queries,
                    operations,
                    writes,
                    spawn_failures,
                    spawned,
                    vitals,
                    heights,
                    drops,
                    strikes,
                ));
            }
        })),
        ..PlaySettings::default()
    };
    let world = std::env::temp_dir().join(format!("rustolia-bridge-test-{}", std::process::id()));
    fs::create_dir(&world).unwrap();
    let result = (|| -> std::io::Result<_> {
        let server = LocalServer::with_settings(&world, 0, registry.clone(), settings)?;
        assert!(server.game_rules().block_explosion_drop_decay);
        let config = rustolia::config::ServerConfig {
            cache_minecraft2_bukkit_entity_type_conversion: false,
            tile_entity_snapshot_creation: true,
            ..Default::default()
        };
        let registration = crate::live::register_server(
            &server,
            registry.clone(),
            visit,
            (&config).into(),
            Some(permissions),
        )
        .unwrap();
        let connect = |name| connect_live_fixture(server.address(), name);
        let join = (|| -> std::io::Result<_> {
            let [x, y, z] = CHEST;
            assert_eq!(container_read(0, x, y, z, chest, Some(container_word)), -2);
            assert_eq!(
                container_write(0, x, y, z, chest, 0, -1, 2, Some(stack_word)),
                -2
            );
            for (state, size, [x, y, z]) in small_containers {
                assert_eq!(container_read(0, x, y, z, state, Some(container_word)), -2);
                assert_eq!(
                    container_write(0, x, y, z, state, size - 1, -1, 2, Some(stack_word)),
                    -2
                );
            }
            let mut client = connect("Bridge")?;
            let outcome = receive
                .recv_timeout(Duration::from_secs(5))
                .map_err(std::io::Error::other)?;
            assert_eq!(set_velocity(outcome.0, 0.5, 0.75, -0.25), -2);
            assert_eq!(swing(outcome.0, 0), -2);
            assert_eq!(swing(outcome.0, 1), -2);
            for field in [0, 1, 2, 3, 5, 6, 7, 9, 10] {
                assert_eq!(edit_state(outcome.0, field, 0), -2);
                assert_eq!(edit_state(i32::MAX, field, 0), -1);
            }
            assert_eq!(
                menu_open(outcome.0, 1, 0, 9, 22, Some(menu_word), Some(menu_dispatch)),
                -2
            );
            assert_eq!(menu_close(outcome.0, 1), -2);
            let mut message =
                rustolia::nbt::write_network(&rustolia::nbt::Tag::String(MESSAGE.into()))
                    .map_err(std::io::Error::other)?;
            message.push(0);
            let [x, y, z] = EDIT;
            assert_eq!(block_set(0, x, y, z, state as i32), -2);
            assert_eq!(spawn_sheep(SPAWN, 0., 0.), -2);
            assert_eq!(highest(0, x, z), i32::MIN);
            assert_eq!(highest(0, i32::MAX, z), i32::MIN + 1);
            assert_eq!(outcome.7, [1, 1, 63, 1, 1, 64, i32::MIN, -64, -65]);
            assert_eq!(drop_diamond(SPAWN, 1), -2);
            assert_eq!(blast(4., 1), -2);
            assert_eq!(blast(-1., 1), -1);
            assert_eq!(blast(f32::NAN, 1), -1);
            assert_eq!(blast(f32::INFINITY, 1), -1);
            assert_eq!(blast(4., 2), -1);
            assert_eq!(explode(0, f64::INFINITY, 90., 40.5, 4., 0, 1), -1);
            assert_eq!(explode(0, 41.5, 320., 40.5, 4., 0, 1), -1);
            assert_eq!(&outcome.8[..5], &[-1, -1, -1, -1, -2]);
            let dropped = outcome.8[5];
            assert!(dropped > 0, "drop returned {dropped}");
            let [x, y, z] = SPAWN;
            assert_eq!(strike(0, x, y, z, 1), -2);
            assert_eq!(&outcome.9[..6], &[-1, -1, -1, -2, 1, 1]);
            let effect = outcome.9[6];
            let real = outcome.9[7];
            assert!(effect > 0 && real > 0 && effect != real);

            assert_eq!(difficulty(0, 3), -2);
            let (send_difficulty, receive_difficulty) = mpsc::channel();
            server
                .world_access()
                .scheduler()
                .schedule_global(1, None, move |_, _| {
                    let _ = send_difficulty.send([
                        difficulty(0, 4),
                        difficulty(1, 3),
                        difficulty(0, 3),
                        crate::rules::rustolia_live_difficulty(0),
                    ]);
                })
                .map_err(std::io::Error::other)?;
            assert_eq!(
                receive_difficulty
                    .recv_timeout(Duration::from_secs(5))
                    .map_err(std::io::Error::other)?,
                [-1, -1, 0, 3]
            );
            let spawned = outcome.5;
            assert!(spawned > 0, "spawn returned {spawned}");
            assert_eq!(remove(0, spawned), -2);
            assert_eq!(
                crate::rustolia_plugin_api_edit_entity(0, spawned, 2, 0, None),
                -2
            );
            assert_eq!(
                crate::rustolia_plugin_api_entity_views(0, -1, Some(container_word), None),
                -1
            );
            assert_eq!(
                crate::rustolia_plugin_api_entity_views(-1, 0, Some(container_word), None),
                -1
            );
            assert_eq!(remove(-1, spawned), -1);
            assert_eq!(remove(0, 0), -1);
            assert_eq!(outcome.6, [0, -1, -1, -1, -1, -1, -1, -1, 1, 1, 1, 1, 1]);
            let (mut delivered, mut changed_mode, mut changed_block) = (false, false, false);
            let (mut set, mut cleared) = (false, false);
            let (mut saw_spawn, mut saw_drop, mut changed_difficulty) = (false, false, false);
            let (mut saw_effect, mut saw_strike) = (false, false);
            let (mut saw_diamond, mut matched_vitals) = (false, 0);
            let (mut direct_saturation, mut preserved_saturation) = (false, false);
            let mut flight_flags = Vec::new();
            let (mut saw_negative_air, mut saw_over_max_air) = (false, false);
            let mut menu_id = None;
            let (mut menu_content, mut menu_closed) = (false, false);
            let mut bar = boss::Bar::new([42; 16], rustolia::nbt::Tag::String("Arena".into()));
            bar.color = boss::Color::Blue;
            bar.overlay = boss::Overlay::Notched10;
            bar.progress = 1.0;
            bar.fog = true;
            let add = bar.add_packet()?;
            bar.name = rustolia::nbt::Tag::String("Boss Phase 2".into());
            bar.progress = 0.5;
            bar.color = boss::Color::Red;
            bar.overlay = boss::Overlay::Progress;
            bar.darken = true;
            let boss_packets = [
                add,
                bar.name_packet()?,
                bar.progress_packet(),
                bar.style_packet(),
                bar.properties_packet(),
                boss::remove_packet(bar.id),
            ];
            let live = crate::plugins::live_access().unwrap();
            extern "C" fn visit_ticket(x: i32, z: i32, plugin: i32) {
                TICKET_ROWS.with_borrow_mut(|rows| rows.push((x, z, plugin)));
            }
            thread_local! {
                static TICKET_ROWS: RefCell<Vec<(i32, i32, i32)>> = const { RefCell::new(Vec::new()) };
            }
            const FAR: i32 = 80;
            assert_eq!(loaded(0, FAR, FAR), 0);
            assert_eq!(unload_check(0), -1);
            assert_eq!(force(0, FAR, FAR, 0), -1);
            assert_eq!(ticket(0, FAR, FAR, 0, 1), 1);
            assert_eq!(ticket(0, FAR, FAR, 0, 1), 0);
            assert_eq!(ticket(0, FAR, FAR, 0, 2), 1);
            assert_eq!(ticket(0, FAR, FAR, 0, 0), -1);
            assert_eq!(ticket(0, 1_875_000, FAR, 0, 2), -1);
            assert_eq!(ticket(0, FAR, -1_875_001, 0, 2), -1);
            assert_eq!(rows(0, FAR, FAR, 0, Some(visit_ticket)), 0);
            assert_eq!(TICKET_ROWS.take(), [(FAR, FAR, 1), (FAR, FAR, 2)]);
            wait_for_world_state(|| loaded(0, FAR, FAR) == 1)?;
            let force_on_global = |operation| -> std::io::Result<i32> {
                let (send, receive) = mpsc::channel();
                live.world
                    .scheduler()
                    .schedule_global(1, None, move |_, _| {
                        let _ = send.send(force(0, FAR, FAR, operation));
                    })
                    .map_err(std::io::Error::other)?;
                receive
                    .recv_timeout(Duration::from_secs(5))
                    .map_err(std::io::Error::other)
            };
            assert_eq!(force_on_global(2)?, 0);
            assert_eq!(ticket(0, FAR, FAR, 1, 1), 1);
            assert_eq!(ticket(0, FAR, FAR, 1, 1), 0);
            assert_eq!(ticket(0, 0, 0, 2, 2), 0);
            assert_eq!(rows(0, 0, 0, 1, Some(visit_ticket)), 0);
            assert!(TICKET_ROWS.take().is_empty());
            assert_eq!(force_on_global(0)?, 1);
            assert_eq!(loaded(0, FAR, FAR), 1);
            assert_eq!(force_on_global(1)?, 0);
            wait_for_world_state(|| loaded(0, FAR, FAR) == 0)?;

            for bytes in &boss_packets {
                let change = ViewerChange::boss_event(bytes).unwrap();
                assert!(live.players.send_view_change(outcome.0, &registry, change));
            }
            let score_packets: [(i32, u32, &[u8]); 5] = [
                (28, 111, b"\x03vip\x03\x01\x05Alice"),
                (24, 108, b"\x07sidebar\0\x08\0\x05Stats\0\0"),
                (25, 100, b"\x01\x07sidebar"),
                (26, 112, b"\x05Alice\x07sidebar\x2a\0\0"),
                (27, 80, b"\x05Alice\x01\x07sidebar"),
            ];
            for &(mode, _, body) in &score_packets {
                let change = ViewerChange::scoreboard(mode, body).unwrap();
                assert!(live.players.send_view_change(outcome.0, &registry, change));
            }
            let mut received_score_packets = 0;
            let mut received_boss_packets = 0;
            while !menu_closed
                || !delivered
                || !changed_mode
                || !changed_block
                || !cleared
                || !saw_spawn
                || !saw_drop
                || !saw_effect
                || !saw_strike
                || !saw_diamond
                || !changed_difficulty
                || matched_vitals < 2
                || flight_flags.len() < 3
                || !saw_negative_air
                || !saw_over_max_air
                || received_boss_packets < boss_packets.len()
                || received_score_packets < score_packets.len()
            {
                let packet = client.receive()?;
                if matches!(packet.id, 80 | 100 | 108 | 111 | 112) {
                    let (_, id, body) = score_packets[received_score_packets];
                    assert_eq!((packet.id, packet.payload.as_slice()), (id, body));
                    received_score_packets += 1;
                }
                if packet.id == boss::BOSS_EVENT {
                    assert_eq!(packet.payload, boss_packets[received_boss_packets]);
                    received_boss_packets += 1;
                }
                if packet.id == menu::OPEN_SCREEN {
                    let mut open = PacketReader::new(&packet.payload, None)?;
                    let id = open.var_int()?;
                    assert_eq!(
                        open.var_int()? as u32,
                        registry
                            .id("minecraft:menu", "minecraft:generic_9x1")
                            .unwrap()
                    );
                    assert_eq!(open.take(4)?, [8, 0, 1, b'X']);
                    open.finish()?;
                    menu_id = Some(id);
                }
                if let Some(id) = menu_id {
                    if packet.id == menu::SET_CONTENT {
                        let mut contents = PacketReader::new(&packet.payload, None)?;
                        if contents.var_int()? == id {
                            contents.var_int()?; // State ID.
                            assert_eq!(contents.var_int()?, 45);
                            assert_eq!(contents.take(9)?, [0; 9]);
                            menu_content = true;
                        }
                    }
                    if packet.id == menu::CLOSE_SCREEN {
                        assert!(menu_content);
                        assert_eq!(packet.payload, [id as u8]);
                        menu_closed = true;
                    }
                }
                delivered |= packet.id == 124 && packet.payload == message;
                changed_mode |= packet.id == 39 && packet.payload == [3, 64, 0, 0, 0];
                changed_difficulty |= packet.id == 10 && packet.payload == [3, 0];
                if packet.id == 65 && (packet.payload[0] & 6 != 0 || !flight_flags.is_empty()) {
                    flight_flags.push(packet.payload[0]);
                }
                if packet.id == 1 {
                    let mut add = PacketReader::new(&packet.payload, None)?;
                    let id = add.var_int()?;
                    if [spawned, dropped, effect, real].contains(&id) {
                        add.take(16)?; // UUID
                        let entity_type = add.var_int()? as u32;
                        if id == spawned {
                            assert_eq!(entity_type, sheep);
                            saw_spawn = true;
                        } else if id == dropped {
                            assert_eq!(entity_type, item_entity);
                            saw_drop = true;
                        } else {
                            assert_eq!(entity_type, lightning);
                            saw_effect |= id == effect;
                            saw_strike |= id == real;
                        }
                    }
                }
                if packet.id == rustolia::drops::SET_ENTITY_DATA {
                    let mut data = PacketReader::new(&packet.payload, None)?;
                    let id = data.var_int()?;
                    if id == outcome.0 && data.take(2)? == [1, 1] {
                        let air = data.var_int()?;
                        saw_negative_air |= air == i32::MIN;
                        saw_over_max_air |= air == 410;
                    }
                    if id == dropped {
                        assert_eq!(data.take(2)?, [8, 7]); // DATA_ITEM, ITEM_STACK
                        assert_eq!(data.var_int()?, 1);
                        assert_eq!(data.var_int()? as u32, diamond);
                        saw_diamond = true;
                    }
                }
                if packet.id == 106 {
                    let mut health = PacketReader::new(&packet.payload, None)?;
                    let value = f32::from_be_bytes(health.take(4)?.try_into().unwrap());
                    let food = health.var_int()?;
                    let saturation = f32::from_be_bytes(health.take(4)?.try_into().unwrap());
                    health.finish()?;
                    direct_saturation |= (value, food, saturation) == (14., 20, 123.);
                    preserved_saturation |= (value, food, saturation) == (14., 12, 123.);
                    // Saturation and exhaustion each send this health payload.
                    matched_vitals += usize::from((value, food, saturation) == (14., 12, 3.5));
                }
                if matches!(packet.id, 8 | 110) {
                    match ClientboundGamePacket::decode(packet.id as i32, &packet.payload)? {
                        ClientboundGamePacket::BlockUpdate(update) if update.pos == EDIT => {
                            assert_eq!(update.state_id, state);
                            changed_block = true;
                        }
                        ClientboundGamePacket::SetPlayerInventory(update)
                            if update.slot == SLOT =>
                        {
                            match update.contents {
                                ItemStack::Present(stack) if !set => {
                                    assert_eq!((stack.item_id, stack.count), (diamond, 3));
                                    set = true;
                                }
                                ItemStack::Empty if set => cleared = true,
                                stack => panic!("unexpected inventory packet {stack:?}"),
                            }
                        }
                        _ => {}
                    }
                }
            }
            assert_eq!(flight_flags, [4, 6, 0]);
            assert_eq!(player_state(outcome.0, 0), 0);
            assert_eq!(player_state(outcome.0, 1), 0);
            assert!(player_state(outcome.0, 2) <= 0);
            assert_eq!(player_state(outcome.0, 3), 410);
            assert!(direct_saturation && preserved_saturation);
            verify_non_chest_menu_packets(&live, &mut client, outcome.0, CHEST)?;
            verify_spawned_entity_abi_packets(&live.world, &registry, &mut client, spawned, SPAWN)?;
            verify_mob_death_callback_over_tcp(
                &live.world,
                &registry,
                &mut client,
                spawned,
                SPAWN,
            )?;
            let (send_blast, receive_blast) = mpsc::channel();
            live.world
                .scheduler()
                .schedule(
                    ChunkPos::new(BLAST_BLOCKS[0][0] >> 4, BLAST_BLOCKS[0][2] >> 4),
                    1,
                    None,
                    move |_, _| {
                        for ([x, y, z], material) in BLAST_BLOCKS.into_iter().zip(blast_materials) {
                            assert_eq!(block_set(0, x, y, z, material), 1);
                        }
                        let read = || {
                            BLAST_BLOCKS.map(|[x, y, z]| rustolia_plugin_api_block_at(0, x, y, z))
                        };
                        let keep = blast(4., 0);
                        let kept = read();
                        let cancelled = blast(4., 1);
                        let after_veto = read();
                        let destroy = blast(4., 1);
                        let destroyed = read();
                        let off_region = explode(0, 50_041.5, 90.5, 40.5, 4., 0, 1);
                        let _ = send_blast.send((
                            keep, kept, cancelled, after_veto, destroy, destroyed, off_region,
                        ));
                    },
                )
                .map_err(std::io::Error::other)?;
            assert_eq!(
                receive_blast
                    .recv_timeout(Duration::from_secs(5))
                    .map_err(std::io::Error::other)?,
                (
                    1,
                    blast_materials,
                    0,
                    blast_materials,
                    1,
                    [air, air, blast_materials[2]],
                    -2
                )
            );
            let mut blast_drops = [0; 2];
            let mut blast_packets = 0;
            while blast_drops != [1, 1] || blast_packets < 2 {
                let packet = client.receive()?;
                if packet.id == 36 && packet.payload.starts_with(&41.5_f64.to_be_bytes()) {
                    blast_packets += 1;
                }
                if packet.id == rustolia::drops::SET_ENTITY_DATA {
                    let mut data = PacketReader::new(&packet.payload, None)?;
                    data.var_int()?;
                    if data.take(2)? == [8, 7] {
                        let count = data.var_int()?;
                        let id = data.var_int()? as u32;
                        if let Some(index) = blast_drop_ids.iter().position(|&item| item == id) {
                            blast_drops[index] += count;
                            assert_eq!(blast_drops[index], 1);
                        }
                    }
                }
            }
            assert_eq!(blast_packets, 2);
            let (send_removed, receive_removed) = mpsc::channel();
            live.world
                .scheduler()
                .schedule(
                    ChunkPos::new(SPAWN[0] as i32 >> 4, SPAWN[2] as i32 >> 4),
                    1,
                    None,
                    move |_, _| {
                        let details = crate::plugins::live_access()
                            .unwrap()
                            .players
                            .details(outcome.0)
                            .unwrap();
                        let _ = send_removed.send((
                            remove(0, spawned),
                            remove(0, spawned),
                            details.vitals,
                            rustolia_plugin_api_block_at(0, x as i32, y as i32 - 1, z as i32),
                            rustolia_plugin_api_block_at(0, x as i32, y as i32 + 13, z as i32),
                        ));
                    },
                )
                .map_err(std::io::Error::other)?;
            let (removed, absent, vitals, effect_copper, strike_copper) = receive_removed
                .recv_timeout(Duration::from_secs(5))
                .map_err(std::io::Error::other)?;
            assert_eq!((removed, absent), (1, 0));
            assert_eq!((effect_copper, strike_copper), (oxidized, copper));
            assert_eq!(
                (
                    vitals.health,
                    vitals.food,
                    vitals.saturation,
                    vitals.exhaustion
                ),
                (14., 12, 3.5, 1.25)
            );
            loop {
                let packet = client.receive()?;
                if packet.id == rustolia::drops::REMOVE_ENTITIES {
                    let mut removed = PacketReader::new(&packet.payload, None)?;
                    let count = removed.var_int()?;
                    let mut found = false;
                    for _ in 0..count {
                        found |= removed.var_int()? == spawned;
                    }
                    removed.finish()?;
                    if found {
                        break;
                    }
                }
            }
            let mut viewer = connect("Viewer")?;
            loop {
                let packet = viewer.receive()?;
                if packet.id == 1
                    && PacketReader::new(&packet.payload, None)?.var_int()? == outcome.0
                {
                    break;
                }
            }
            let id = outcome.0;
            let edit_on_owner = |field, value| -> std::io::Result<()> {
                let (send, receive) = mpsc::channel();
                live.world
                    .scheduler()
                    .schedule(
                        ChunkPos::new(SPAWN[0] as i32 >> 4, SPAWN[2] as i32 >> 4),
                        1,
                        None,
                        move |_, _| {
                            let _ = send.send(edit_state(id, field, value));
                        },
                    )
                    .map_err(std::io::Error::other)?;
                assert_eq!(receive.recv_timeout(Duration::from_secs(5)).unwrap(), 1);
                Ok(())
            };
            for (ticks, burning) in [(119, true), (0, false)] {
                edit_on_owner(2, ticks)?;
                loop {
                    let packet = viewer.receive()?;
                    if packet.id == rustolia::drops::SET_ENTITY_DATA {
                        let mut data = PacketReader::new(&packet.payload, None)?;
                        if data.var_int()? == id
                            && data.take(2)? == [0, 0]
                            && (data.take(1)?[0] & 1 != 0) == burning
                        {
                            break;
                        }
                    }
                }
            }
            for (field, api_speed, expected) in
                [(5, 0.4_f32, [0.2_f32, 0.1]), (6, 0.3, [0.2, 0.15])]
            {
                edit_on_owner(field, api_speed.to_bits() as i32)?;
                loop {
                    let packet = client.receive()?;
                    if packet.id == 65 {
                        let speeds = &packet.payload[1..];
                        if speeds == expected.map(f32::to_be_bytes).concat() {
                            break;
                        }
                    }
                }
            }
            let movement = registry
                .id("minecraft:attribute", "minecraft:movement_speed")
                .unwrap();
            loop {
                let packet = client.receive()?;
                if packet.id == rustolia::armor::UPDATE_ATTRIBUTES {
                    let mut data = PacketReader::new(&packet.payload, None)?;
                    if data.var_int()? == id
                        && data.var_int()? == 1
                        && data.var_int()? as u32 == movement
                    {
                        assert_eq!(data.take(8)?, f64::from(0.15_f32).to_be_bytes());
                        break;
                    }
                }
            }
            // Each write must reach both clients, even when freeze ticks
            // are reduced by the next owner tick before a viewer samples them.
            for (field, value, field_type, expected) in [
                (7, 140, [7, 1], 140),
                (7, 20, [7, 1], 20),
                (9, 1, [0, 0], 0x40),
                (10, 1, [0, 0], 0x60),
                (9, 0, [0, 0], 0x20),
                (10, 0, [0, 0], 0),
            ] {
                edit_on_owner(field, value)?;
                for connection in [&mut client, &mut viewer] {
                    loop {
                        let packet = connection.receive()?;
                        if packet.id != rustolia::drops::SET_ENTITY_DATA {
                            continue;
                        }
                        let mut data = PacketReader::new(&packet.payload, None)?;
                        if data.var_int()? != id || data.take(2)? != field_type {
                            continue;
                        }
                        let value = if field_type[0] == 7 {
                            data.var_int()?
                        } else {
                            i32::from(data.take(1)?[0] & 0x60)
                        };
                        if value == expected {
                            break;
                        }
                    }
                }
            }
            let [speed, night_vision, glowing] = ["speed", "night_vision", "glowing"].map(|name| {
                registry
                    .id("minecraft:mob_effect", &format!("minecraft:{name}"))
                    .unwrap() as i32
            });
            thread_local! {
                static EFFECTS: std::cell::RefCell<Vec<(i32, i32, i32)>> = const {
                    std::cell::RefCell::new(Vec::new())
                };
            }
            extern "C" fn visit_effect(kind: i32, duration: i32, packed: i32) {
                EFFECTS.with_borrow_mut(|entries| entries.push((kind, duration, packed)));
            }
            extern "C" fn default_override(_: i32, flags: i32) -> i32 {
                i32::from(flags & 4 != 0)
            }

            for (op, kind, duration, packed) in
                [(0, speed, 200, 0x601), (1, speed, 0, 0), (2, -1, 0, 0)]
            {
                assert_eq!(
                    edit_effect(id, op, kind, duration, packed, Some(default_override)),
                    -2
                );
            }
            let (send, receive) = mpsc::channel();
            live.world
                .scheduler()
                .schedule(
                    ChunkPos::new(SPAWN[0] as i32 >> 4, SPAWN[2] as i32 >> 4),
                    1,
                    None,
                    move |_, _| {
                        let edit = |op, kind, duration, packed| {
                            edit_effect(id, op, kind, duration, packed, Some(default_override))
                        };
                        let read = |kind| {
                            let status = read_effects(id, kind, Some(visit_effect));
                            (status, EFFECTS.with_borrow_mut(std::mem::take))
                        };
                        let initial = read(-1);
                        let malformed = [
                            read(i32::MAX).0,
                            edit(0, i32::MAX, 200, 0),
                            edit(0, speed, -2, 0),
                            edit(0, speed, 1, 0x800),
                            edit(1, speed, 1, 0),
                            edit(2, speed, 0, 0),
                        ];
                        let empty_clear = edit(2, -1, 0, 0);
                        let added = [
                            edit(0, speed, 200, 0x601),
                            edit(0, night_vision, -1, 0x500),
                            edit(0, glowing, 200, 0),
                        ];
                        let active = read(-1);
                        let flag = player_state(id, 11) & 0x40;
                        let removed = edit(1, speed, 0, 0);
                        let absent = read(speed);
                        let cleared = [edit(2, -1, 0, 0), edit(2, -1, 0, 0)];
                        let empty = read(-1);
                        let _ = send.send((
                            initial,
                            malformed,
                            empty_clear,
                            added,
                            active,
                            flag,
                            removed,
                            absent,
                            cleared,
                            empty,
                        ));
                    },
                )
                .map_err(std::io::Error::other)?;
            let (
                initial,
                malformed,
                empty_clear,
                added,
                active,
                flag,
                removed,
                absent,
                cleared,
                empty,
            ) = receive.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(malformed, [-1; 6]);
            assert_eq!(
                (initial, absent, empty),
                ((0, vec![]), (0, vec![]), (0, vec![]))
            );
            assert_eq!(
                (empty_clear, added, flag, removed, cleared),
                (0, [1; 3], 0x40, 1, [1, 0])
            );
            assert_eq!(
                active,
                (
                    0,
                    vec![
                        (speed, 200, 0x601),
                        (night_vision, -1, 0x500),
                        (glowing, 200, 0)
                    ]
                )
            );

            for (packet_id, kind, fields) in [
                (
                    rustolia::effects::UPDATE_MOB_EFFECT,
                    speed,
                    Some((1, 200, 14)),
                ),
                (
                    rustolia::effects::UPDATE_MOB_EFFECT,
                    night_vision,
                    Some((0, -1, 13)),
                ),
                (
                    rustolia::effects::UPDATE_MOB_EFFECT,
                    glowing,
                    Some((0, 200, 8)),
                ),
                (rustolia::effects::REMOVE_MOB_EFFECT, speed, None),
                (rustolia::effects::REMOVE_MOB_EFFECT, night_vision, None),
                (rustolia::effects::REMOVE_MOB_EFFECT, glowing, None),
            ] {
                loop {
                    let packet = client.receive()?;
                    if !matches!(
                        packet.id,
                        rustolia::effects::UPDATE_MOB_EFFECT | rustolia::effects::REMOVE_MOB_EFFECT
                    ) {
                        continue;
                    }
                    assert_eq!(packet.id, packet_id);
                    let mut body = PacketReader::new(&packet.payload, None)?;
                    assert_eq!(body.var_int()?, id);
                    assert_eq!(body.var_int()?, kind);
                    if let Some((amplifier, duration, flags)) = fields {
                        assert_eq!(
                            (body.var_int()?, body.var_int()?, body.take(1)?[0]),
                            (amplifier, duration, flags)
                        );
                    }
                    body.finish()?;
                    break;
                }
            }
            // A single owner callback can clear more effects than the
            // number of slots in the connection's command mailbox.
            let bulk: Vec<_> = registry
                .entries("minecraft:mob_effect")
                .unwrap()
                .iter()
                .enumerate()
                .filter(|(_, name)| rustolia::effects::Kind::lookup(name).is_some())
                .take(20)
                .map(|(id, _)| id as i32)
                .collect();
            let (send, receive) = mpsc::channel();
            live.world
                .scheduler()
                .schedule(
                    ChunkPos::new(SPAWN[0] as i32 >> 4, SPAWN[2] as i32 >> 4),
                    1,
                    None,
                    move |_, _| {
                        let additions: Vec<_> = bulk
                            .iter()
                            .map(|&kind| edit_effect(id, 0, kind, 200, 0, Some(default_override)))
                            .collect();
                        let cleared = edit_effect(id, 2, -1, 0, 0, Some(default_override));
                        let status = read_effects(id, -1, Some(visit_effect));
                        let empty = EFFECTS.with_borrow_mut(std::mem::take).is_empty();
                        let _ = send.send((additions, cleared, status, empty));
                    },
                )
                .map_err(std::io::Error::other)?;
            assert_eq!(
                receive.recv_timeout(Duration::from_secs(5)).unwrap(),
                (vec![1; 20], 1, 0, true)
            );
            let expected_velocity = [0.5, 0.75, -0.25];
            let (send, receive) = mpsc::channel();
            let players = live.players.clone();
            live.world
                .scheduler()
                .schedule(
                    ChunkPos::new(SPAWN[0] as i32 >> 4, SPAWN[2] as i32 >> 4),
                    1,
                    None,
                    move |_, _| {
                        let prior = players.plugin_player_velocity(id);
                        let [x, y, z] = expected_velocity;
                        let status = set_velocity(id, x, y, z);
                        let next = players.plugin_player_velocity(id);
                        let _ = send.send((prior, status, next, swing(id, 1)));
                    },
                )
                .map_err(std::io::Error::other)?;
            assert_eq!(
                receive.recv_timeout(Duration::from_secs(5)).unwrap(),
                (Some([0.; 3]), 1, Some(expected_velocity), 1)
            );
            for connection in [&mut client, &mut viewer] {
                let mut saw_velocity = false;
                loop {
                    let packet = connection.receive()?;
                    if !matches!(packet.id, rustolia::drops::SET_ENTITY_MOTION | 123) {
                        continue;
                    }
                    let mut body = PacketReader::new(&packet.payload, None)?;
                    if body.var_int()? != id {
                        continue;
                    }
                    if packet.id == 123 {
                        assert!(saw_velocity);
                        assert_eq!(
                            [body.var_int()?, body.var_int()?, body.var_int()?],
                            [1, 1, 6]
                        );
                        body.finish()?;
                        break;
                    }
                    let mut motion =
                        rustolia::network_core::PacketReader::new(body.take(body.remaining())?);
                    let decoded = rustolia::network_core::LpVec3::read(&mut motion)
                        .map_err(std::io::Error::other)?
                        .to_array();
                    for (actual, expected) in decoded.into_iter().zip(expected_velocity) {
                        assert!((actual - expected).abs() <= 1. / 32766.);
                    }
                    assert_eq!(motion.remaining(), 0);
                    saw_velocity = true;
                }
            }
            Ok(outcome)
        })();
        let shutdown = server.shutdown();
        drop(registration);
        shutdown?;
        if join.is_ok() {
            let pos = ChunkPos::new(EDIT[0] >> 4, EDIT[2] >> 4);
            let stored = RegionFile::open(&world, pos.into())?
                .read_chunk(pos)?
                .unwrap();
            assert_eq!(
                registry.block_id(stored.block(EDIT[0], EDIT[1], EDIT[2]).unwrap()),
                Some(state)
            );
            let slots =
                rustolia::chunk::StorageGrid::SINGLE_CHEST.read(&stored, CHEST, &registry)?;
            assert_eq!(slots[0], Some(Item::new("minecraft:diamond", 3)?));
            assert!(slots[1..].iter().all(Option::is_none));
            for (index, (_, size, pos)) in small_containers.into_iter().enumerate() {
                let slots: Vec<_> = match index {
                    0 => stored
                        .hopper(pos[0], pos[1], pos[2], &registry)?
                        .slots
                        .into(),
                    1 => rustolia::chunk::StorageGrid::DISPENSER.read(&stored, pos, &registry)?,
                    _ => rustolia::chunk::StorageGrid::DROPPER.read(&stored, pos, &registry)?,
                };
                assert_eq!(slots.len(), size as usize);
                assert!(slots[..slots.len() - 1].iter().all(Option::is_none));
                assert_eq!(slots.last(), Some(&Some(component_stack.clone())));
            }
            assert_eq!(
                BLAST_BLOCKS.map(|[x, y, z]| registry.block_id(stored.block(x, y, z).unwrap())),
                [
                    Some(air as u32),
                    Some(air as u32),
                    Some(blast_materials[2] as u32)
                ]
            );
        }
        join
    })();
    fs::remove_dir_all(&world).unwrap();
    let (id, queries, operations, writes, spawn_failures, ..) = result.unwrap();
    assert_eq!(spawn_failures, [-1, -1, -1, -1, -1, -2]);
    assert_eq!(
        queries,
        (Some(id), state as i32, ground as i32, stone as i32, 20.0)
    );
    assert_eq!(
        operations,
        [1, 1, 0, 1, 2, 0, -1, 0, -1, -1, -1, -1, -1, -1]
    );
    assert_eq!(
        writes,
        [-1, -2, -1, -1, -1, 1, 0, state as i32, -1, -1, -1, 0, 1, 1]
    );
    assert_eq!(receive_cause.try_recv().unwrap(), GameModeCause::Plugin);
    assert!(rustolia_plugin_api_player_health(id).is_nan());
    assert_eq!(player_state(id, 4), i64::MIN);
    assert_eq!(edit_state(id, 2, 0), -1);
}

fn verify_non_chest_menu_packets(
    live: &crate::live::LiveAccess,
    client: &mut rustolia::protocol::Connection<std::net::TcpStream>,
    player: i32,
    [x, _, z]: [i32; 3],
) -> std::io::Result<()> {
    use crate::{
        commands::{rustolia_command_read, rustolia_command_write},
        rustolia_plugin_api_menu_close as close, rustolia_plugin_api_menu_open as open,
    };
    use rustolia::{
        menu,
        protocol_game::{ItemStack, PacketReader, PacketWriter, WireCodec},
    };
    use std::{io, sync::mpsc, time::Duration};

    static DRAGS: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());
    extern "C" fn dispatch(_: i32, action: i32, length: i32) -> i32 {
        match action {
            3000 | 3003 => 1,
            3001 | 3002 => i32::from(rustolia_command_write(1 << 56, 1) == 0),
            3004 => {
                let mut bytes = Vec::new();
                for offset in (0..length).step_by(8) {
                    let word = rustolia_command_read(offset).to_be_bytes();
                    bytes.extend_from_slice(&word[..(length - offset).min(8) as usize]);
                }
                let mut drags = DRAGS.lock().unwrap();
                drags.push(bytes);
                // Veto the first drag. Approve the second with an empty cursor.
                if drags.len() == 1 {
                    i32::from(rustolia_command_write(0, 1) == 0)
                } else {
                    i32::from(
                        rustolia_command_write(i64::from_be_bytes([1, 1, 0, 0, 0, 0, 0, 0]), 3)
                            == 0,
                    )
                }
            }
            _ => 0,
        }
    }

    fn content(
        client: &mut rustolia::protocol::Connection<std::net::TcpStream>,
        id: i32,
        size: i32,
    ) -> io::Result<(i32, Vec<ItemStack>, ItemStack)> {
        loop {
            let packet = client.receive()?;
            if packet.id != menu::SET_CONTENT {
                continue;
            }
            let mut reader = PacketReader::new(&packet.payload, None)?;
            if reader.var_int()? != id {
                continue;
            }
            let state = reader.var_int()?;
            assert_eq!(reader.var_int()?, size + 36);
            let items = (0..size + 36)
                .map(|_| ItemStack::read(&mut reader))
                .collect::<io::Result<Vec<_>>>()?;
            let cursor = ItemStack::read(&mut reader)?;
            reader.finish()?;
            return Ok((state, items, cursor));
        }
    }

    let schedule = |action: fn(i32) -> i32| -> io::Result<()> {
        let (send, receive) = mpsc::channel();
        live.world
            .scheduler()
            .schedule(ChunkPos::new(x >> 4, z >> 4), 1, None, move |_, _| {
                let _ = send.send(action(player));
            })
            .map_err(io::Error::other)?;
        assert_eq!(
            receive
                .recv_timeout(Duration::from_secs(5))
                .map_err(io::Error::other)?,
            1
        );
        Ok(())
    };
    let diamond = live
        .registry
        .id("minecraft:item", "minecraft:diamond")
        .unwrap();
    let counts = |stack: &ItemStack| match stack {
        ItemStack::Empty => 0,
        ItemStack::Present(value) => {
            assert_eq!(value.item_id, diamond);
            value.count
        }
    };
    let click =
        |client: &mut rustolia::protocol::Connection<_>, id, state, slot: i16, button, mode| {
            let mut body = PacketWriter::new();
            body.var_int(id)?;
            body.var_int(state)?;
            body.put(&slot.to_be_bytes())?;
            body.put(&[button, mode, 0, 0])?;
            client.send(menu::CONTAINER_CLICK, &body.finish())
        };
    fn open_fixture(player: i32, kind: i32, size: i32) -> i32 {
        open(
            player,
            kind + 1,
            kind,
            size,
            STACK_PAYLOAD.with_borrow(|payload| payload.len() as i32),
            Some(stack_word),
            Some(dispatch),
        )
    }
    for (kind, size, type_id) in [(1, 5, 16), (2, 9, 6)] {
        let mut payload = rustolia::nbt::write_network(&rustolia::nbt::Tag::String("Small".into()))
            .map_err(io::Error::other)?;
        let mut stack = vec![];
        menu::write_stack(&mut stack, &live.registry, Some(&Item::new("diamond", 3)?))?;
        payload.push(stack.len() as u8);
        payload.extend(stack);
        payload.extend([1, 0].repeat(size as usize - 1));

        let (send, receive) = mpsc::channel();
        live.world
            .scheduler()
            .schedule(ChunkPos::new(x >> 4, z >> 4), 1, None, move |_, _| {
                STACK_PAYLOAD.set(std::mem::take(&mut payload));
                let result = open_fixture(player, kind, size);
                STACK_PAYLOAD.with_borrow_mut(Vec::clear);
                let _ = send.send(result);
            })
            .map_err(io::Error::other)?;
        assert_eq!(
            receive
                .recv_timeout(Duration::from_secs(5))
                .map_err(io::Error::other)?,
            1
        );
        let id = loop {
            let packet = client.receive()?;
            if packet.id == menu::OPEN_SCREEN {
                let mut reader = PacketReader::new(&packet.payload, None)?;
                let id = reader.var_int()?;
                assert_eq!(reader.var_int()?, type_id);
                break id;
            }
        };
        let (_, slots, cursor) = content(client, id, size)?;
        assert_eq!((counts(&slots[0]), counts(&cursor)), (3, 0));
        click(client, id, 32767, 0, 0, 0)?;
        let (state, slots, cursor) = content(client, id, size)?;
        assert_eq!((counts(&slots[0]), counts(&cursor)), (0, 3));
        if kind == 1 {
            let bottom = size as usize + 25;
            DRAGS.lock().unwrap().clear();
            let mut state = state;
            for mode in [0, 4] {
                click(client, id, state, -999, mode, 5)?;
                click(client, id, state, 1, mode + 1, 5)?;
                click(client, id, state, bottom as i16, mode + 1, 5)?;
                click(client, id, state, -999, mode + 2, 5)?;
                let (next, slots, cursor) = content(client, id, size)?;
                state = next;
                let expected = if mode == 0 { (0, 0, 3) } else { (1, 1, 0) };
                assert_eq!(
                    (counts(&slots[1]), counts(&slots[bottom]), counts(&cursor)),
                    expected
                );
            }
            let records = std::mem::take(&mut *DRAGS.lock().unwrap());
            assert_eq!(records.len(), 2);
            for (mode, bytes) in records.into_iter().enumerate() {
                let mut expected = (kind + 1).to_be_bytes().to_vec();
                expected.push(mode as u8);
                for count in [3, 1] {
                    menu::write_stack(
                        &mut expected,
                        &live.registry,
                        Some(&Item::new("diamond", count)?),
                    )?;
                }
                expected.push(2);
                for slot in [1, bottom] {
                    expected.push(slot as u8);
                    menu::write_stack(
                        &mut expected,
                        &live.registry,
                        Some(&Item::new("diamond", 1)?),
                    )?;
                }
                assert_eq!(bytes, expected);
            }
            schedule(|id| close(id, 2))?;
        } else {
            click(client, id, 32767, 0, 0, 0)?;
            let (_, slots, cursor) = content(client, id, size)?;
            assert_eq!((counts(&slots[0]), counts(&cursor)), (3, 0));
            schedule(|id| close(id, 3))?;
        }
        loop {
            let packet = client.receive()?;
            if packet.id == menu::CLOSE_SCREEN {
                assert_eq!(packet.payload, [id as u8]);
                break;
            }
        }
    }
    Ok(())
}

thread_local! {
    static DEATH_REPLY: RefCell<Option<(i32, Vec<u8>)>> = const { RefCell::new(None) };
}

extern "C" fn mob_death_fixture_dispatch(sender: i32, action: i32, length: i32) -> i32 {
    use crate::commands::{MOB_DEATH_ACTION, rustolia_command_read, rustolia_command_write};

    if sender != -1 || action != MOB_DEATH_ACTION || length < 36 {
        return 0;
    }
    let id = (rustolia_command_read(0) >> 32) as i32;
    let Some((expected, reply)) = DEATH_REPLY.take() else {
        return 0;
    };
    if id != expected {
        return 0;
    }
    for slice in reply.chunks(8) {
        let mut word = [0; 8];
        word[..slice.len()].copy_from_slice(slice);
        if rustolia_command_write(i64::from_be_bytes(word), slice.len() as i32) != 0 {
            return 0;
        }
    }
    1
}

fn verify_mob_death_callback_over_tcp(
    world: &rustolia::play::WorldAccess,
    registry: &RegistrySnapshot,
    client: &mut rustolia::protocol::Connection<std::net::TcpStream>,
    mob: i32,
    [x, y, z]: [f64; 3],
) -> std::io::Result<()> {
    use crate::{
        rustolia_plugin_api_mob_damage as damage, rustolia_plugin_api_mob_set_health as health,
    };
    use rustolia::protocol_game::{PacketReader, PacketWriter};
    use std::{io, sync::mpsc, time::Duration};

    let mut sword = Item::new("minecraft:diamond_sword", 1)?;
    sword.set_damage(12)?;
    let mut stack = PacketWriter::new();
    stack.var_int(1)?;
    stack.var_int(registry.id("minecraft:item", &sword.id).unwrap() as i32)?;
    stack.put(&[1, 0])?;
    stack.var_int(
        registry
            .id("minecraft:data_component_type", "minecraft:damage")
            .unwrap() as i32,
    )?;
    stack.put(&[1, 12])?;
    let stack = stack.finish();
    let mut replacement = vec![2, 0, 0, 0, 17, 0, 1, stack.len() as u8];
    replacement.extend(stack);
    let target = ChunkPos::new((x as i32 >> 4) + 1, z as i32 >> 4);
    let live = world.clone();
    let (send, receive) = mpsc::channel();
    world
        .scheduler()
        .schedule(target, 1, None, move |_, _| {
            let rewards = |kind| {
                live.plugin_entities(0)
                    .into_iter()
                    .filter(|view| {
                        let [drop_x, drop_y, drop_z] = view.pose.pos;
                        (drop_x - f64::from(target.x * 16) - 1.5).abs() < 2.
                            && (drop_y - y).abs() < 6.
                            && (drop_z - z).abs() < 2.
                    })
                    .filter(|view| view.kind == kind)
                    .map(|view| view.id)
                    .collect::<std::collections::BTreeSet<_>>()
            };
            let items = rewards("minecraft:item");
            let orbs = rewards("minecraft:experience_orb");
            DEATH_REPLY.set(Some((mob, [&[1][..], &4.25_f64.to_be_bytes()].concat())));
            assert_eq!(damage(0, mob, 50., 0), 1);
            assert!(DEATH_REPLY.with_borrow(Option::is_none));
            assert_eq!(live.plugin_entities(mob)[0].health, Some(4.25));
            assert_eq!(rewards("minecraft:item"), items);
            assert_eq!(rewards("minecraft:experience_orb"), orbs);
            DEATH_REPLY.set(Some((mob, std::mem::take(&mut replacement))));
            assert_eq!(health(0, mob, 0.), 1);
            assert!(DEATH_REPLY.with_borrow(Option::is_none));
            assert!(live.plugin_entities(mob).is_empty());
            let added = rewards("minecraft:item");
            let drop = *added.difference(&items).next().unwrap();
            assert_eq!(live.plugin_entities(drop)[0].item.as_ref(), Some(&sword));
            let spawned = rewards("minecraft:experience_orb");
            let orb = *spawned.difference(&orbs).next().unwrap();
            let _ = send.send(orb);
        })
        .map_err(io::Error::other)?;
    let orb = receive
        .recv_timeout(Duration::from_secs(5))
        .map_err(io::Error::other)?;
    loop {
        let packet = client.receive()?;
        if packet.id == rustolia::drops::SET_ENTITY_DATA {
            let mut data = PacketReader::new(&packet.payload, None)?;
            if data.var_int()? == orb {
                assert_eq!(data.take(4)?, [8, 1, 17, 0xff]);
                return Ok(());
            }
        }
    }
}

fn verify_spawned_entity_abi_packets(
    world: &rustolia::play::WorldAccess,
    registry: &RegistrySnapshot,
    client: &mut rustolia::protocol::Connection<std::net::TcpStream>,
    mob: i32,
    [x, y, z]: [f64; 3],
) -> std::io::Result<()> {
    use crate::{
        rustolia_plugin_api_entity_check_owner as owner,
        rustolia_plugin_api_mob_equipment_read as read,
        rustolia_plugin_api_mob_equipment_write as write,
        rustolia_plugin_api_teleport_entity as teleport,
        rustolia_plugin_api_world_chunk_loaded as loaded,
    };
    use rustolia::{
        menu,
        protocol_game::{PacketReader, PacketWriter},
    };
    use std::{io, sync::mpsc, time::Duration};

    thread_local! {
        static EQUIPMENT_BYTES: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    }
    extern "C" fn equipment_bytes(length: i32, offset: i32, word: i64) {
        let count = (length - offset).min(8) as usize;
        EQUIPMENT_BYTES.with_borrow_mut(|bytes| {
            if offset == 0 {
                bytes.clear();
            }
            bytes.extend_from_slice(&word.to_be_bytes()[..count]);
        });
    }

    let source = ChunkPos::new(x as i32 >> 4, z as i32 >> 4);
    let target = ChunkPos::new(source.x + 1, source.z);
    let dest_x = f64::from(target.x * 16) + 1.5;
    assert_eq!(loaded(0, source.x, source.z), 1);
    assert_eq!(loaded(0, target.x, target.z), 1);
    assert_eq!(loaded(0, 1000, 1000), 0);
    assert_eq!(loaded(-1, source.x, source.z), -1);
    assert_eq!(owner(0, mob), -2);
    assert_eq!(teleport(0, mob, x, y, z, 0., 0.), -2);
    assert_eq!(read(0, mob, 0, Some(equipment_bytes)), -2);
    STACK_PAYLOAD.with_borrow_mut(|bytes| *bytes = vec![1, 0]);
    assert_eq!(write(0, mob, 0, 2, Some(stack_word)), -2);

    let mut sword = Item::new("minecraft:diamond_sword", 1)?;
    sword.set_damage(12)?;
    let mut expected = Vec::new();
    menu::write_stack(&mut expected, registry, Some(&sword))?;
    let mut body = PacketWriter::new();
    body.var_int(1)?; // count
    body.var_int(registry.id("minecraft:item", &sword.id).unwrap() as i32)?;
    body.put(&[1, 0])?; // one added component, zero removals
    body.var_int(
        registry
            .id("minecraft:data_component_type", "minecraft:damage")
            .unwrap() as i32,
    )?;
    body.put(&[1, 12])?; // delimited damage component
    let body = body.finish();
    let mut payload = vec![body.len() as u8];
    payload.extend(body);

    let (send, receive) = mpsc::channel();
    let edit_world = world.clone();
    world
        .scheduler()
        .schedule(source, 1, None, move |_, _| {
            let view = || edit_world.plugin_entities(mob).pop().unwrap();
            let before = view();
            let [px, py, pz] = before.pose.pos;
            extern "C" fn entity_id(_: i32, offset: i32, word: i64) {
                if offset == 0 {
                    EQUIPMENT_BYTES
                        .with_borrow_mut(|bytes| bytes.extend_from_slice(&word.to_be_bytes()[..4]));
                }
            }
            let check_views = |count: i32| {
                EQUIPMENT_BYTES.with_borrow_mut(|bytes| {
                    assert!(count > 0);
                    assert_eq!(bytes.len(), count as usize * 4);
                    assert!(
                        bytes
                            .chunks_exact(4)
                            .any(|entry| entry == mob.to_be_bytes())
                    );
                    bytes.clear();
                });
            };
            check_views(crate::rustolia_plugin_api_entity_views_in_chunk(
                0,
                source.x,
                source.z,
                Some(entity_id),
                None,
            ));
            check_views(crate::rustolia_plugin_api_entity_views_in_box(
                0,
                px - 0.1,
                py - 0.1,
                pz - 0.1,
                px + 0.1,
                py + 0.1,
                pz + 0.1,
                Some(entity_id),
                None,
            ));
            extern "C" fn entity_row(bytes: *const u8, length: i32) {
                let valid = !bytes.is_null() && length >= 145;
                EQUIPMENT_BYTES.with_borrow_mut(|rows| rows.push(u8::from(valid)));
            }
            let count = crate::rustolia_plugin_api_entity_views(0, mob, None, Some(entity_row));
            EQUIPMENT_BYTES.with_borrow_mut(|rows| {
                assert_eq!(count, 1);
                assert_eq!(rows.as_slice(), &[1]);
                rows.clear();
            });
            let count = crate::rustolia_plugin_api_entity_views_in_chunk(
                0,
                source.x,
                source.z,
                None,
                Some(entity_row),
            );
            EQUIPMENT_BYTES.with_borrow_mut(|rows| {
                assert!(count > 0);
                assert_eq!(rows.len(), count as usize);
                assert!(rows.iter().all(|&valid| valid == 1));
                rows.clear();
            });
            let count = crate::rustolia_plugin_api_entity_views_in_box(
                0,
                px - 0.1,
                py - 0.1,
                pz - 0.1,
                px + 0.1,
                py + 0.1,
                pz + 0.1,
                None,
                Some(entity_row),
            );
            EQUIPMENT_BYTES.with_borrow_mut(|rows| {
                assert!(count > 0);
                assert_eq!(rows.len(), count as usize);
                assert!(rows.iter().all(|&valid| valid == 1));
                rows.clear();
            });
            assert_eq!(owner(0, mob), 1);
            assert_eq!(teleport(0, mob, x, y, z, f32::NAN, 0.), -1);
            assert_eq!(teleport(0, mob, f64::INFINITY, y, z, 0., 0.), -1);
            assert_eq!(teleport(0, mob, 16000.5, y, 16000.5, 0., 0.), 0);
            assert_eq!(teleport(0, i32::MAX, x, y, z, 0., 0.), 0);
            assert_eq!(view().pose.pos, before.pose.pos);
            for slot in [-1, 6, 7] {
                assert_eq!(read(0, mob, slot, Some(equipment_bytes)), -1);
                assert_eq!(write(0, mob, slot, 2, Some(stack_word)), -1);
            }
            assert_eq!(read(0, mob, 0, None), -1);
            assert_eq!(write(0, mob, 0, 2, None), -1);
            assert_eq!(write(0, mob, 0, 1, Some(stack_word)), -1);
            assert_eq!(
                write(0, mob, 0, super::menus::LIMIT as i32 + 1, Some(stack_word)),
                -1
            );
            STACK_PAYLOAD.with_borrow_mut(|bytes| bytes.clone_from(&payload));
            assert_eq!(write(0, mob, 0, payload.len() as i32, Some(stack_word)), 1);
            assert_eq!(teleport(0, mob, x, y, z, 90., 15.), 1);
            assert_eq!(teleport(0, mob, dest_x, y, z, 45., 10.), 1);
            let after = view();
            assert_eq!(after.uuid, before.uuid);
            assert_eq!(after.health, before.health);
            assert_eq!(after.flags, before.flags);
            assert_eq!(after.pose.pos, [dest_x, y, z]);
            assert_eq!(after.pose.rotation, [45., 10.]);
            assert!(read(0, mob, 0, Some(equipment_bytes)) > 0);
            let _ = send.send(EQUIPMENT_BYTES.with_borrow(Clone::clone));
        })
        .map_err(io::Error::other)?;
    assert_eq!(
        receive
            .recv_timeout(Duration::from_secs(5))
            .map_err(io::Error::other)?,
        expected
    );

    let mut equipped = false;
    let mut moved = false;
    while !equipped || !moved {
        let packet = client.receive()?;
        if packet.id == 104 || packet.id == rustolia::drops::ENTITY_POSITION_SYNC {
            let mut data = PacketReader::new(&packet.payload, None)?;
            if data.var_int()? != mob {
                continue;
            }
            if packet.id == 104 {
                let equipment = [&[0], expected.as_slice()].concat();
                equipped |= data.take(equipment.len())? == equipment;
            } else {
                assert_eq!(data.take(1)?, [0]); // PositionPath.Linear
                let update_x = f64::from_be_bytes(data.take(8)?.try_into().unwrap());
                moved |= (update_x - dest_x).abs() < 0.5;
            }
        }
    }

    let (send, receive) = mpsc::channel();
    world
        .scheduler()
        .schedule(target, 1, None, move |_, _| {
            STACK_PAYLOAD.with_borrow_mut(|bytes| *bytes = vec![1, 0]);
            assert_eq!(write(0, mob, 0, 2, Some(stack_word)), 1);
            assert_eq!(read(0, mob, 0, Some(equipment_bytes)), 1);
            let _ = send.send(EQUIPMENT_BYTES.with_borrow(Clone::clone));
        })
        .map_err(io::Error::other)?;
    assert_eq!(
        receive
            .recv_timeout(Duration::from_secs(5))
            .map_err(io::Error::other)?,
        [0]
    );
    loop {
        let packet = client.receive()?;
        if packet.id == 104 {
            let mut data = PacketReader::new(&packet.payload, None)?;
            if data.var_int()? == mob && data.take(2)? == [0, 0] {
                return Ok(());
            }
        }
    }
}

#[test]
#[ignore = "requires the Canvas registry and terrain snapshots"]
fn mounted_world_api_uses_the_destination_owner() -> std::io::Result<()> {
    use crate::live::dimensions::rustolia_live_world_set_spawn as set_spawn;
    use crate::plugins::{
        rustolia_plugin_api_block_set as set, rustolia_plugin_api_drop_item as drop_item,
        rustolia_plugin_api_highest_block_y as highest,
        rustolia_plugin_api_set_difficulty as difficulty,
    };
    use crate::rustolia_plugin_api_strike_lightning as strike;
    use crate::{
        rustolia_plugin_api_world_chunk_force as force, rustolia_plugin_api_world_unload as unload,
        rustolia_plugin_api_world_unload_check as unload_check,
    };
    use rustolia::play::WorldUnloadResult;
    use rustolia::player_data::{PlayerData, PlayerPose, PlayerStore};
    use rustolia::protocol::{Connection, Profile};
    use std::net::TcpStream;
    use std::sync::atomic::{AtomicI32, Ordering};

    use rustolia::{
        level::BuiltinDimension::{End, Nether},
        play::{DedicatedWorld, LocalServer, PlaySettings},
        properties::ServerProperties,
    };
    use std::{env, fs, path::PathBuf};

    struct RestoreDirectory(PathBuf);
    impl Drop for RestoreDirectory {
        fn drop(&mut self) {
            env::set_current_dir(&self.0).unwrap();
        }
    }

    const POSITION: i32 = 104;
    extern "C" fn visit(_: i64, _: i64) {}
    extern "C" fn item_byte(offset: i32) -> i32 {
        i32::from(b"diamond"[offset as usize])
    }
    static NETHER: AtomicI32 = AtomicI32::new(-1);
    static END: AtomicI32 = AtomicI32::new(-1);
    extern "C" fn complete(token: i64, code: i32) {
        let result = if token == 1 { &NETHER } else { &END };
        if !scheduling::owns_global() || result.swap(code, Ordering::AcqRel) != -1 {
            result.store(-2, Ordering::Release);
        }
    }
    let _serial = LIVE_API_TEST.lock().unwrap();
    let _directory = RestoreDirectory(env::current_dir()?);
    let snapshot = env::var_os("RUSTOLIA_PLUGIN_REGISTRY")
        .map(fs::canonicalize)
        .transpose()?;
    // The dedicated terrain loader uses workspace-relative snapshot paths.
    env::set_current_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))?;
    let registry = Arc::new(RegistrySnapshot::load(
        snapshot.unwrap_or_else(|| rustolia::registry::VANILLA_SNAPSHOT.into()),
    )?);
    let stone = registry.default_block_state("minecraft:stone").unwrap() as i32;
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = env::temp_dir().join(format!(
        "rustolia-mounted-abi-{}-{nonce}",
        std::process::id()
    ));
    fs::create_dir(&root)?;
    let result = (|| -> std::io::Result<()> {
        let properties = ServerProperties::from_bytes(
            b"server-port=0\nonline-mode=false\nwhite-list=false\nlevel-seed=-123456789\n\
              generate-structures=false\nview-distance=2\nsimulation-distance=2\n",
        )?;
        let server = LocalServer::with_properties(
            DedicatedWorld::resolve(&root, &properties)?,
            registry.clone(),
            PlaySettings {
                threshold: -1,
                ..PlaySettings::default()
            },
        )?;
        let registration = crate::live::register_server(
            &server,
            registry.clone(),
            visit,
            (&rustolia::config::ServerConfig::default()).into(),
            None,
        )
        .unwrap();
        let checks = (|| -> std::io::Result<([PlayerLocation; 2], [u8; 16])> {
            let x = POSITION;
            let z = POSITION;
            let y = 200;
            let pos = ChunkPos::new(x >> 4, z >> 4);
            let drop_at = move |dimension| {
                drop_item(
                    dimension,
                    f64::from(x) + 0.5,
                    f64::from(y + 1),
                    f64::from(z) + 0.5,
                    0,
                    1,
                    7,
                    Some(item_byte),
                )
            };
            let strike_at = move |dimension| {
                strike(
                    dimension,
                    f64::from(x) + 0.5,
                    f64::from(y + 1),
                    f64::from(z) + 0.5,
                    1,
                )
            };
            for (dimension, level) in [(1, Nether), (2, End)] {
                assert_eq!(highest(dimension, x, z), i32::MIN);
                assert_eq!(set(dimension, x, y, z, stone), -2);
                assert_eq!(drop_at(dimension), -2);
                assert_eq!(strike_at(dimension), -2);
                assert_eq!(difficulty(dimension, 3), -2);
                server.world_command(&format!(
                    "execute in {} run forceload add {x} {z}",
                    level.id()
                ))?;
                let world = server.dimension_access(level).unwrap();
                let (send, receive) = mpsc::channel();
                world
                    .scheduler()
                    .schedule(pos, 1, Some(1), move |task, _| {
                        let other = if dimension == 1 { 2 } else { 1 };
                        let before = highest(dimension, x, z);
                        if before == i32::MIN + 1 {
                            return;
                        }
                        let edited = set(dimension, x, y, z, stone);
                        if edited == -1 {
                            return;
                        }
                        task.cancel();
                        let _ = send.send((
                            before,
                            edited,
                            highest(dimension, x, z),
                            drop_at(dimension),
                            strike_at(dimension),
                            highest(other, x, z),
                            difficulty(dimension, 3),
                        ));
                    })
                    .map_err(std::io::Error::other)?;
                let (before, edited, after, item, bolt, wrong_world, wrong_global) = receive
                    .recv_timeout(Duration::from_secs(20))
                    .map_err(std::io::Error::other)?;
                assert!((-1..y).contains(&before), "{level:?} height {before}");
                assert_eq!((edited, after), (1, y));
                assert!(item > 0 && bolt > 0);
                assert_eq!(wrong_world, i32::MIN);
                assert_eq!(wrong_global, -2);
            }
            let overworld = server.world_access();
            let nether = server.dimension_access(Nether).unwrap();
            let end = server.dimension_access(End).unwrap();
            let expected_nether = PlayerLocation {
                pos: [-12.5, 64., 80.5],
                rotation: [37., -21.5],
            };
            let expected_end = PlayerLocation {
                pos: [80.5, 72., -12.5],
                rotation: [-180., 90.],
            };
            assert_eq!(set_spawn(1, -13, 64, 80, 37., -21.5), Default::default());
            let original = [
                overworld.world_spawn(),
                nether.world_spawn(),
                end.world_spawn(),
            ];
            let (send, receive) = mpsc::channel();
            overworld
                .scheduler()
                .schedule_global(1, None, move |_, _| {
                    let _ = send.send((
                        [
                            difficulty(-1, 1),
                            difficulty(3, 1),
                            difficulty(1, 3),
                            difficulty(2, 1),
                            crate::rules::rustolia_live_difficulty(0),
                            crate::rules::rustolia_live_difficulty(1),
                            crate::rules::rustolia_live_difficulty(2),
                            crate::rules::rustolia_live_difficulty(3),
                        ],
                        [
                            set_spawn(-1, 0, 64, 0, 0., 0.),
                            set_spawn(3, 0, 64, 0, 0., 0.),
                            set_spawn(1, i32::MAX, 64, 0, 0., 0.),
                            set_spawn(1, 0, 512, 0, 0., 0.),
                            set_spawn(2, 0, 64, 0, f32::NAN, 0.),
                            set_spawn(2, 0, 64, 0, 0., f32::INFINITY),
                        ],
                        [
                            set_spawn(1, -13, 64, 80, 37., -21.5),
                            set_spawn(2, 80, 72, -13, 540., 100.),
                        ],
                    ));
                })
                .map_err(std::io::Error::other)?;
            let (difficulty_results, invalid, previous) = receive
                .recv_timeout(Duration::from_secs(5))
                .map_err(std::io::Error::other)?;
            assert_eq!(difficulty_results, [-1, -1, 0, 0, 1, 3, 1, -1]);
            server.world_command("execute in minecraft:the_end run difficulty peaceful")?;
            assert_eq!(
                [0, 1, 2].map(|dimension| crate::rules::rustolia_live_difficulty(dimension)),
                [1, 3, 0],
            );
            assert!(
                invalid
                    .into_iter()
                    .all(|result| result == Default::default())
            );
            for (result, before) in previous.into_iter().zip(&original[1..]) {
                let before = before.unwrap();
                assert_eq!(result.accepted, 1);
                assert_eq!(result.pos, before.pos.map(|value| value.floor() as i32));
                assert_eq!(result.rotation, before.rotation);
            }
            assert_eq!(
                [
                    overworld.world_spawn(),
                    nether.world_spawn(),
                    end.world_spawn()
                ],
                [original[0], Some(expected_nether), Some(expected_end)]
            );
            let global = |op: fn() -> i32| -> std::io::Result<i32> {
                let (send, receive) = mpsc::channel();
                overworld
                    .scheduler()
                    .schedule_global(1, None, move |_, _| {
                        let _ = send.send(op());
                    })
                    .map_err(std::io::Error::other)?;
                receive
                    .recv_timeout(Duration::from_secs(5))
                    .map_err(std::io::Error::other)
            };
            assert_eq!(unload(2, 1, 2, Some(complete)), -1);
            assert_eq!(
                global(|| unload(0, 1, 1, Some(complete)))?,
                WorldUnloadResult::IsOverworld as i32
            );
            assert_eq!(global(|| unload(2, 2, 2, Some(complete)))?, -1);
            assert_eq!(global(|| unload(3, 1, 2, Some(complete)))?, -1);
            assert_eq!(global(|| force(2, 12, 12, 2))?, 0);
            assert_eq!(global(|| force(2, 1_875_000, 12, 2))?, -1);
            assert_eq!(global(|| force(2, 12, 12, -1))?, -1);

            let profile = Profile::offline("MountedABI")?;
            let mut data = PlayerData::new_creative(
                &profile.name,
                profile.id,
                PlayerPose {
                    pos: [104.5, 126., 104.5],
                    ..Default::default()
                },
            )?;
            data.set_dimension(Nether);
            PlayerStore::open_disposable(root.join("world"))?.save(&data)?;
            let socket = TcpStream::connect(("127.0.0.1", server.address().port()))?;
            socket.set_read_timeout(Some(Duration::from_secs(30)))?;
            let mut player = Connection::new(socket);
            let mut handshake = b"\x89\x06\x09localhost".to_vec();
            handshake.extend(server.address().port().to_be_bytes());
            handshake.push(2);
            player.send(0, &handshake)?;
            let mut hello = vec![profile.name.len() as u8];
            hello.extend(profile.name.as_bytes());
            hello.extend(profile.id);
            player.send(0, &hello)?;
            let receive_packet = |player: &mut Connection<TcpStream>, phase| {
                player
                    .receive()
                    .map_err(|error| std::io::Error::other(format!("{phase}: {error}")))
            };
            assert_eq!(receive_packet(&mut player, "Nether login")?.id, 2);
            player.send(3, &[])?;
            loop {
                let packet = receive_packet(&mut player, "Nether configuration offer")?;
                if packet.id == 15 {
                    break;
                }
                assert_ne!(
                    packet.id, 2,
                    "Nether configuration disconnected: {:?}",
                    packet.payload
                );
            }
            assert_eq!(
                global(|| unload(1, 1, 1, Some(complete)))?,
                WorldUnloadResult::PlayersJoining as i32
            );
            player.send(7, &[0])?;
            loop {
                let packet = receive_packet(&mut player, "Nether configuration finish")?;
                if packet.id == 3 {
                    break;
                }
                assert_ne!(
                    packet.id, 2,
                    "Nether configuration disconnected: {:?}",
                    packet.payload
                );
            }
            player.send(3, &[])?;
            let teleport = loop {
                let packet = receive_packet(&mut player, "Nether initial position")?;
                if packet.id == 73 {
                    break packet.payload;
                }
            };
            let (id_and_position, velocity_and_rotation) = teleport.split_at(1 + 3 * 8);
            let rotation = &velocity_and_rotation[3 * 8..3 * 8 + 2 * 4];
            player.send(0, &[id_and_position, rotation].concat())?;
            player.send(44, &[])?;
            let mut occupied = -1;
            wait_for_world_state(|| {
                occupied = global(|| unload_check(1)).unwrap_or(-1);
                occupied == WorldUnloadResult::PlayersPresent as i32
            })?;
            assert_eq!(global(|| unload(1, 1, 1, Some(complete)))?, occupied);

            // Hold the End's global owner across the first request so the
            // second call deterministically observes the unload in flight.
            let (entered, enter) = mpsc::channel();
            let (release, released) = mpsc::channel();
            end.scheduler()
                .schedule_global(1, None, move |_, _| {
                    let _ = entered.send(());
                    let _ = released.recv_timeout(Duration::from_secs(20));
                })
                .map_err(std::io::Error::other)?;
            enter
                .recv_timeout(Duration::from_secs(5))
                .map_err(std::io::Error::other)?;
            let started = global(|| unload(2, 1, 2, Some(complete)));
            let second = global(|| unload(2, 1, 2, Some(complete)));
            let _ = release.send(());
            assert_eq!(started?, WorldUnloadResult::Success as i32);
            assert_eq!(second?, WorldUnloadResult::AlreadyUnloading as i32);
            wait_for_world_state(|| END.load(Ordering::Acquire) != -1)?;
            assert_eq!(
                END.load(Ordering::Acquire),
                WorldUnloadResult::Success as i32
            );
            assert_eq!(crate::live::dimensions::rustolia_live_world_mask(), 0b011);
            assert!(end.scheduler().is_stopped());
            assert!(server.dimension_access(End).is_none());
            let dimension = rustolia::level::dimension_path(root.join("world"), End.id())?;
            let mut region = rustolia::storage::RegionFile::open(
                dimension.join("region"),
                rustolia::storage::RegionPos::from(pos),
            )?;
            let saved_chunk = region
                .read_chunk(pos)?
                .expect("edited End column was saved");
            assert_eq!(
                saved_chunk.block(x, y, z).unwrap().name().to_string_lossy(),
                "minecraft:stone"
            );

            assert_eq!(
                global(|| unload(2, 1, 2, Some(complete)))?,
                WorldUnloadResult::Unknown as i32
            );
            drop(player);
            wait_for_world_state(|| {
                global(|| unload_check(1))
                    .is_ok_and(|result| result == WorldUnloadResult::Success as i32)
            })?;
            assert_eq!(
                global(|| unload(1, 0, 1, Some(complete)))?,
                WorldUnloadResult::Success as i32
            );
            wait_for_world_state(|| NETHER.load(Ordering::Acquire) != -1)?;
            assert_eq!(
                NETHER.load(Ordering::Acquire),
                WorldUnloadResult::Success as i32
            );
            assert_eq!(crate::live::dimensions::rustolia_live_world_mask(), 0b001);
            server.check_health()?;
            Ok(([original[1].unwrap(), expected_end], end.uid().unwrap()))
        })();
        let shutdown = server.shutdown();
        drop(registration);
        shutdown?;
        let (expected, end_uid) = checks?;
        let reopened = LocalServer::with_properties(
            DedicatedWorld::resolve(&root, &properties)?,
            registry,
            PlaySettings::default(),
        )?;
        let saved =
            [Nether, End].map(|level| reopened.dimension_access(level).unwrap().world_spawn());
        assert_eq!(
            reopened
                .dimension_access(End)
                .unwrap()
                .is_chunk_force_loaded(ChunkPos::new(12, 12)),
            Some(true)
        );
        assert_eq!(reopened.dimension_access(End).unwrap().uid(), Some(end_uid));
        reopened.shutdown()?;
        assert_eq!(saved, expected.map(Some));
        Ok(())
    })();
    let cleanup = fs::remove_dir_all(root);
    result.and(cleanup)
}

#[test]
fn both_event_families_dispatch_in_priority_order_and_release_listener_locks() {
    use bukkit::{Cancellable, EventHandler, EventPayload, EventPriority, RegisteredListener};
    use events::Origin;

    let bus = Arc::new(events::Events::default());
    let paper_order = Arc::new(Mutex::new(Vec::new()));
    let bukkit_order = Arc::new(Mutex::new(Vec::new()));

    for priority in EventPriority::ALL.into_iter().rev() {
        let options = EventHandler {
            priority,
            ignore_cancelled: priority == EventPriority::Low,
        };
        let order = Arc::clone(&paper_order);
        let bus_ref = Arc::downgrade(&bus);
        bus.register_paper::<paper::server::AsyncTabCompleteEvent>(options, move |context, _| {
            order.lock().unwrap().push(priority);
            if priority == EventPriority::Lowest {
                context.set_cancelled(true).unwrap();
                bus_ref
                    .upgrade()
                    .unwrap()
                    .register_paper::<paper::server::AsyncTabCompleteEvent>(
                        EventHandler::default(),
                        |_, _| panic!("new registration ran in this dispatch"),
                    )
                    .unwrap();
            }
        })
        .unwrap();
        let order = Arc::clone(&bukkit_order);
        bus.bukkit
            .register(
                bukkit::server::BroadcastMessageEvent::KIND,
                RegisteredListener::typed(
                    bukkit::Listener(bukkit::Handle(priority.slot() as u64)),
                    bukkit::Handle(1),
                    options,
                    move |event: &mut bukkit::server::BroadcastMessageEvent| {
                        order.lock().unwrap().push(priority);
                        if priority == EventPriority::Lowest {
                            event.set_cancelled(true);
                        }
                        Ok(())
                    },
                ),
            )
            .unwrap();
    }
    let event = paper::Event::new(
        paper::server::AsyncTabCompleteEvent::new(
            paper::Handle::new(1),
            "/say".into(),
            true,
            None,
            Vec::new(),
        ),
        paper::DispatchThread::Other,
    )
    .unwrap();
    let report = bus.dispatch_paper(Origin::OffTick, &event).unwrap();
    assert_eq!(
        (report.invoked, report.skipped_cancelled, report.panicked),
        (5, 1, 0)
    );
    assert!(!report.allowed);

    let mut event =
        bukkit::server::BroadcastMessageEvent::with_async(true, "Hello".into(), Default::default());
    let closed = events::Events::for_session(u64::MAX);
    assert!(matches!(
        closed.dispatch_bukkit(Origin::OffTick, &mut event, |_| true),
        Err(events::DispatchError::ClosedSession)
    ));
    let report = bus
        .dispatch_bukkit(Origin::OffTick, &mut event, |_| true)
        .unwrap();
    assert_eq!(
        (report.invoked, report.skipped, report.failures.len()),
        (5, 1, 0)
    );
    assert!(report.cancelled);
    let expected = EventPriority::ALL
        .into_iter()
        .filter(|&priority| priority != EventPriority::Low)
        .collect::<Vec<_>>();
    assert_eq!(*paper_order.lock().unwrap(), expected);
    assert_eq!(*bukkit_order.lock().unwrap(), expected);
    assert!(matches!(
        bus.dispatch_bukkit(Origin::Global, &mut event, |_| true),
        Err(events::DispatchError::WrongOwner)
    ));
}

#[test]
fn runtime_state_resolution_and_typed_registry_lookup() {
    let registry = registry_fixture();
    let id = blocks::resolve_state(&registry, "oak_log[axis=x]").unwrap();
    assert_eq!(id, 1);
    assert_eq!(blocks::resolve_state(&registry, "oak_log"), Some(2));
    for invalid in [
        "oak_log[axis=q]",
        "oak_log[extra=x]",
        "oak_log[axis=x,axis=y]",
        "air[",
        "missing",
    ] {
        assert_eq!(blocks::resolve_state(&registry, invalid), None, "{invalid}");
    }
    let projected = blocks::describe_state(id, registry.block_state(id).unwrap()).unwrap();
    assert_eq!(projected.data.properties["axis"], "x");
    assert_eq!(projected.paper.properties, projected.data.properties);
    assert_eq!(
        projected.craft.unwrap().get_as_string(false),
        "minecraft:oak_log[axis=x]"
    );
    assert_eq!(
        projected.bukkit.unwrap().as_string(false),
        "minecraft:oak_log[axis=x]"
    );
    let at = CraftBlock::at(0, [-1, 64, 0]);
    assert_eq!(
        at.relative(Direction::West, 1).unwrap().position,
        [-2, 64, 0]
    );
    let block = RegistryKey::<()>::new("block".parse().unwrap());
    let item = RegistryKey::<()>::new("item".parse().unwrap());
    let key = block.parse_key("oak_log").unwrap();
    assert_eq!(
        commands::runtime_registry_id(&registry, &block, &key),
        Some(1)
    );
    assert_eq!(commands::runtime_registry_id(&registry, &item, &key), None);
    assert_eq!(registry.block_states().len(), 35_321);
    for (id, state) in registry.block_states().iter().enumerate().skip(4) {
        let spec = format!("{}[variant={}]", state.name, state.properties[0].1);
        assert_eq!(blocks::resolve_state(&registry, &spec), Some(id as u32));
    }
}

#[test]
fn player_snapshot_projects_through_all_three_entity_contracts_and_inventory() {
    let handle = entities::PlayerHandle { id: 15, session: 6 };
    let mut item = Item::new("minecraft:iron_pickaxe", 1).unwrap();
    item.set_damage(7).unwrap();
    let snapshot = entities::PlayerProjection {
        handle,
        dimension: 0,
        owner: 3,
        state: PlayerControlState {
            dimension: rustolia::level::BuiltinDimension::Overworld,
            location: PlayerLocation {
                pos: [4., 70., 5.],
                rotation: [0., 0.],
            },
            grounded: true,
            eye_height: 1.62,
            mode: rustolia::properties::GameMode::Survival,
            flying: false,
            input: 0,
            flags: 0,
            stance: 0,
            air: 300,
            frozen: 0,
        },
        details: PlayerDetails {
            max_health: 20.,
            vitals: rustolia::player_data::Vitals {
                health: 17.5,
                ..Default::default()
            },
            inventory: Arc::new(std::array::from_fn(|slot| {
                (slot == 5).then(|| item.clone())
            })),
            experience: Default::default(),
            selected: 5,
            xp_delay: 0,
            sleep_ticks: 0,
        },
    };
    assert_eq!(snapshot.craft_health().unwrap(), 17.5);
    assert_eq!(
        snapshot.paper_health().unwrap(),
        rustolia::craftbukkit_entity_nz::Value::Double(17.5)
    );
    assert_eq!(snapshot.bukkit_id().unwrap(), 15);
    let stack = snapshot.main_hand().unwrap().unwrap();
    assert_eq!(stack.bukkit.material().key().as_str(), item.id);
    assert_eq!(stack.craft.amount(), 1);
    assert_eq!(stack.snapshot.damage(), 7);
    assert_eq!(
        stack.craft.component("minecraft:damage"),
        Some(&rustolia::craftbukkit_inventory::ComponentValue::Int(7))
    );
    assert_eq!(stack.bukkit.components()["minecraft:damage"], "7");
    assert!(snapshot.inventory_slot(0).unwrap().is_none());
    assert!(snapshot.inventory_slot(41).is_none());
    assert!(entities::player(handle).is_none());
    assert!(entities::EnderInventory::capture(handle).is_none());
}

#[test]
fn native_region_scheduler_checks_plugin_and_runs_on_the_real_owner() {
    let chunk = ChunkPos::new(-2, 9);
    let world = Scheduler::new(4, TickRate::new(200.0).unwrap());
    let runtime = world
        .start(
            NonZeroUsize::new(2).unwrap(),
            NonZeroUsize::new(16).unwrap(),
            |_, _, _| {},
            |_, _| {},
        )
        .unwrap();
    let live = runtime.handle();
    live.load(chunk).unwrap();
    assert!(!live.owns(chunk));
    let plugin = Plugin::new("Schedule");
    assert!(matches!(
        scheduling::schedule_on(&live, chunk, &plugin, 0, None, |_, _| {}),
        Err(ScheduleError::InvalidDelay)
    ));
    plugin.set_enabled(false);
    assert!(matches!(
        scheduling::schedule_on(&live, chunk, &plugin, 1, None, |_, _| {}),
        Err(ScheduleError::PluginDisabled)
    ));
    plugin.set_enabled(true);
    let (send, recv) = mpsc::channel();
    let owner = live.clone();
    scheduling::schedule_on(&live, chunk, &plugin, 1, None, move |_, tick| {
        send.send((owner.owns(chunk), owner.owns(ChunkPos::new(96, 96)), tick))
            .unwrap();
        owner.request_stop();
    })
    .unwrap();
    assert!(matches!(
        recv.recv_timeout(Duration::from_secs(5)).unwrap(),
        (true, false, 1..)
    ));
    runtime.join().unwrap();
    assert!(scheduling::legacy_scheduler_guard().is_err());
    assert_eq!(scheduling::chunk_at(-16.01, 144.0), Some(chunk));
}

#[test]
fn commands_and_services_use_their_host_adapters() {
    let mut bridge = commands::CommandBridge::new(BuildContext(1));
    let mut command = Command::new("custom", |_: &Command, call: &mut CommandCall<'_>| {
        call.sender.send_message(&call.args.join(" "));
        Ok(true)
    });
    command.set_aliases(vec!["alias".into()]);
    assert!(
        bridge
            .register_bukkit("test", command, CommandHandle(42))
            .unwrap()
    );
    assert_eq!(
        bridge.paper.view("test:alias").unwrap().bukkit,
        Some(CommandHandle(42))
    );
    let mut sender = BufferedCommandSender::default();
    assert!(
        bridge
            .bukkit
            .dispatch(&mut sender, &mut (), "alias one two")
            .unwrap()
    );
    assert!(sender.buffer().contains("one two"));
    bridge
        .brigadier
        .insert_vanilla(Commands::literal("typed").executes(|_| Ok::<_, CommandSyntaxError>(3)))
        .unwrap();
    assert!(bridge.brigadier.labels().any(|label| label == "typed"));

    struct Permissions(BTreeMap<String, Permission>);
    impl PermissionRegistry for Permissions {
        fn get_permission(&self, name: &str) -> Option<&Permission> {
            self.0.get(name)
        }
        fn default_permissions(&self, _: bool) -> Vec<&Permission> {
            Vec::new()
        }
    }
    let registry = Permissions(BTreeMap::new());
    let mut principal = PermissibleBase::new(false);
    principal.add_attachment("Test", "test.use", true);
    principal.recalculate_permissions(&registry);
    assert!(services::permission(&principal, &registry, "test.use"));
    assert!(!services::permission(&principal, &registry, "test.admin"));

    let profile = services::profile(Some(42), Some("Test".into())).unwrap();
    assert_eq!(profile.craft.unique_id(), Some(42));
    assert_eq!(profile.paper.id(), Some(42_u128.to_be_bytes()));
    assert_eq!(profile.bukkit.name(), Some("Test"));
    assert_eq!(
        services::scoreboard_criteria(&Criteria::create("health")).internal_name(),
        "health"
    );

    let mut data = services::PersistentData::default();
    let key = "test:points".parse().unwrap();
    data.set(&key, 42i32);
    let mut restored = services::PersistentData::default();
    restored.restore(&data.serialize().unwrap()).unwrap();
    assert_eq!(restored.get::<i32>(&key).unwrap(), Some(42));
    let snapshot = restored.paper_snapshot().unwrap();
    let key = rustolia::paper_api_surfaces::Key::parse("test:points").unwrap();
    assert_eq!(
        PersistentDataContainerView::new(&snapshot).tag(&key),
        Some(&Tag::Int(42))
    );

    let mut canvas = CraftMapCanvas::default();
    let red = Rgba::rgb(255, 0, 0);
    assert!(services::render_map_pixel(&mut canvas, 1, 2, red));
    assert_eq!(canvas.pixel(1, 2), MapPalette::match_color(&red) as u8);
    assert!(!services::render_map_pixel(&mut canvas, -1, 2, red));
}

fn registry_fixture() -> RegistrySnapshot {
    // Version 7 is the smallest accepted fixture. The native decoder still
    // validates the table, state, metadata, and configuration sections.
    fn text(bytes: &mut Vec<u8>, value: &str) {
        bytes.extend((value.len() as u16).to_be_bytes());
        bytes.extend(value.as_bytes());
    }
    fn packet_text(bytes: &mut Vec<u8>, value: &str) {
        bytes.push(value.len() as u8);
        bytes.extend(value.as_bytes());
    }
    fn packet(bytes: &mut Vec<u8>, id: u32, payload: &[u8]) {
        bytes.extend(id.to_be_bytes());
        bytes.extend((payload.len() as u32).to_be_bytes());
        bytes.extend(payload);
    }

    let mut bytes = b"RREG".to_vec();
    for value in [7, 777, rustolia::chunk::DATA_VERSION as u32, 37] {
        bytes.extend(value.to_be_bytes());
    }
    let tables: [(&str, &[&str]); 7] = [
        (
            "minecraft:block",
            &["minecraft:air", "minecraft:oak_log", "test:bulk"],
        ),
        ("minecraft:fluid", &["minecraft:empty"]),
        ("minecraft:item", &["minecraft:air", "minecraft:diamond"]),
        ("minecraft:dimension", &["minecraft:overworld"]),
        ("minecraft:dimension_type", &["minecraft:overworld"]),
        ("minecraft:worldgen/biome", &["minecraft:plains"]),
        (
            "minecraft:data_component_type",
            &["minecraft:custom_data", "minecraft:repair_cost"],
        ),
    ];
    let empty_registries = (0..30)
        .map(|index| format!("test:registry_{index}"))
        .collect::<Vec<_>>();
    for (name, entries) in tables
        .into_iter()
        .chain(empty_registries.iter().map(|key| (key.as_str(), &[][..])))
    {
        text(&mut bytes, name);
        bytes.extend((entries.len() as u32).to_be_bytes());
        for entry in entries {
            text(&mut bytes, entry);
        }
    }
    bytes.extend(35_321u32.to_be_bytes());
    text(&mut bytes, "minecraft:air");
    bytes.extend([1, 0]);
    for (axis, is_default) in [("x", 0), ("y", 1), ("z", 0)] {
        text(&mut bytes, "minecraft:oak_log");
        bytes.extend([is_default, 1]);
        text(&mut bytes, "axis");
        text(&mut bytes, axis);
    }
    for variant in 0..35_317 {
        text(&mut bytes, "test:bulk");
        bytes.extend([u8::from(variant == 0), 1]);
        text(&mut bytes, "variant");
        text(&mut bytes, &variant.to_string());
    }
    bytes.extend(1u32.to_be_bytes());
    text(&mut bytes, "minecraft:empty");
    bytes.extend([1, 0]);

    for value in [1u32, 0, 1] {
        // One empty shape and one light face.
        bytes.extend(value.to_be_bytes());
    }
    bytes.push(0);
    bytes.extend(35_321u32.to_be_bytes());
    for id in 0..35_321 {
        bytes.extend(u32::from(id == 0).to_be_bytes());
        bytes.extend([0; 41]); // Fluid, light, shape, supports and physical factors.
    }
    bytes.extend(2u32.to_be_bytes());
    bytes.extend(u32::MAX.to_be_bytes());
    bytes.extend(u32::MAX.to_be_bytes());
    for _ in 0..2 {
        bytes.extend([64, 0, 0, 0, 0, 1, 255]);
        bytes.extend(u32::MAX.to_be_bytes());
        bytes.push(0); // No crafting remainder.
    }
    bytes.extend([0, 0]); // Neither item is a mining tool.

    bytes.extend(35u32.to_be_bytes());
    let mut packs = vec![1];
    packet_text(&mut packs, "minecraft:vanilla");
    packet(&mut bytes, 13, &packs);
    packet(&mut bytes, 15, &[0]);
    for (table, entry) in [tables[4], tables[5]] {
        let mut payload = Vec::new();
        packet_text(&mut payload, table);
        payload.push(1);
        packet_text(&mut payload, entry[0]);
        payload.extend([1, 10, 0]); // Empty network NBT compound.
        packet(&mut bytes, 7, &payload);
    }
    for table in empty_registries {
        let mut payload = Vec::new();
        packet_text(&mut payload, &table);
        payload.push(0);
        packet(&mut bytes, 7, &payload);
    }
    let mut tags = vec![2];
    for table in ["minecraft:block", "minecraft:item"] {
        packet_text(&mut tags, table);
        tags.push(0);
    }
    packet(&mut bytes, 14, &tags);
    let checksum = bytes.iter().fold(u32::MAX, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| {
            (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1))
        })
    });
    bytes.extend((!checksum).to_be_bytes());
    RegistrySnapshot::from_bytes(&bytes).unwrap()
}

#[test]
fn conversation_routes_input_through_bukkit_prompt_state() {
    use rustolia::bukkit_api_systems::conversations::{
        Conversable, ConversationContext, ConversationFactory, PromptTransition, StringPrompt,
    };

    struct Participant(Arc<Mutex<Vec<String>>>);
    impl Conversable for Participant {
        fn send_raw_message(&mut self, message: &str) {
            self.0.lock().unwrap().push(message.to_owned());
        }
    }

    let messages = Arc::new(Mutex::new(Vec::new()));
    let prompt = StringPrompt {
        message: "Name?".into(),
        accept: |context: &mut ConversationContext, input: Option<&str>| {
            context.set_session_data("name", input.unwrap().to_owned());
            PromptTransition::End
        },
    };
    let mut conversation = ConversationFactory::new("Test")
        .with_first_prompt(Some(std::rc::Rc::new(prompt)))
        .build(Box::new(Participant(messages.clone())));
    assert!(conversation.begin(Duration::ZERO));
    services::conversation_input(&mut conversation, "Alex", Duration::from_secs(1));
    assert_eq!(
        conversation
            .context()
            .get_session_data::<String>("name")
            .map(String::as_str),
        Some("Alex")
    );
    assert!(
        messages
            .lock()
            .unwrap()
            .iter()
            .any(|message| message.contains("Name?"))
    );
}

#[test]
fn lifecycle_dispatches_load_enable_and_reverse_shutdown_on_the_launcher_thread() {
    use rustolia::paper_plugin_lifecycle::{
        dependency::LoadingStrategy,
        host::{
            BootstrapHandle, EntryContext, LibraryStore, LoaderHandle, PluginHandle, PluginHost,
            ProviderContext,
        },
        metadata::EnablePhase,
        storage::Entrypoint,
    };

    #[derive(Default)]
    struct Launcher(Vec<(String, &'static str)>);

    impl PluginHost for Launcher {
        type Error = &'static str;

        fn prepare_loader(
            &mut self,
            context: &ProviderContext<'_>,
            _: &mut LibraryStore,
        ) -> Result<LoaderHandle, Self::Error> {
            Ok(LoaderHandle(context.id.0 + 1))
        }

        fn create_bootstrap(
            &mut self,
            _: LoaderHandle,
            _: &EntryContext<'_>,
        ) -> Result<BootstrapHandle, Self::Error> {
            Err("unexpected bootstrapper")
        }

        fn bootstrap(
            &mut self,
            _: BootstrapHandle,
            _: &EntryContext<'_>,
        ) -> Result<(), Self::Error> {
            Err("unexpected bootstrap")
        }

        fn create_plugin(
            &mut self,
            loader: LoaderHandle,
            _: Option<BootstrapHandle>,
            context: &EntryContext<'_>,
        ) -> Result<PluginHandle, Self::Error> {
            self.0
                .push((context.provider.meta.name().into(), "construct"));
            Ok(PluginHandle(loader.0))
        }

        fn on_load(
            &mut self,
            _: PluginHandle,
            context: &EntryContext<'_>,
        ) -> Result<(), Self::Error> {
            self.0.push((context.provider.meta.name().into(), "load"));
            Ok(())
        }

        fn set_enabled(
            &mut self,
            _: PluginHandle,
            enabled: bool,
            context: &EntryContext<'_>,
        ) -> Result<(), Self::Error> {
            self.0.push((
                context.provider.meta.name().into(),
                if enabled { "enable" } else { "disable" },
            ));
            Ok(())
        }

        fn close_loader(&mut self, _: LoaderHandle) -> Result<(), Self::Error> {
            Ok(())
        }
    }

    let mut host = Launcher::default();
    let mut lifecycle = lifecycle::Lifecycle::new("plugins", LoadingStrategy::Legacy);
    for yaml in [CONSUMER, PROVIDER] {
        let manifest = lifecycle::Manifest::read(None, Some(yaml)).unwrap();
        lifecycle
            .register(
                format!("{}.jar", manifest.metadata().name()).into(),
                manifest,
            )
            .unwrap();
    }
    assert!(
        lifecycle
            .enter(Entrypoint::Bootstrapper, &mut host)
            .unwrap()
            .failures
            .is_empty()
    );
    assert!(
        lifecycle
            .enter(Entrypoint::Plugin, &mut host)
            .unwrap()
            .failures
            .is_empty()
    );
    assert!(
        lifecycle
            .enable(EnablePhase::PostWorld, &mut host)
            .is_empty()
    );
    assert!(lifecycle.shutdown(&mut host, true).is_empty());
    let actual = host
        .0
        .iter()
        .map(|(name, operation)| (name.as_str(), *operation))
        .collect::<Vec<_>>();
    assert_eq!(
        actual,
        [
            ("Base", "construct"),
            ("Addon", "construct"),
            ("Base", "load"),
            ("Addon", "load"),
            ("Base", "enable"),
            ("Addon", "enable"),
            ("Addon", "disable"),
            ("Base", "disable"),
        ]
    );
}

#[test]
fn admission_abi_rejects_inactive_sessions() {
    let _serial = LIVE_API_TEST.lock().unwrap();
    use crate::{
        rustolia_plugin_api_admission_control as control,
        rustolia_plugin_api_admission_edit as edit,
        rustolia_plugin_api_admission_entries as entries,
    };
    // Never invoke the reader or visitor after failing the session check.
    assert_eq!(control(0, 0), -1);
    assert_eq!(edit(0, 1, 5, Some(admission_word)), -1);
    assert_eq!(entries(-1, Some(admission_visit)), -1);
}

#[test]
fn admission_abi_rejects_invalid_arguments() {
    use crate::{
        rustolia_plugin_api_admission_control as control,
        rustolia_plugin_api_admission_edit as edit,
        rustolia_plugin_api_admission_entries as entries,
    };
    assert_eq!(control(6, 0), -1);
    assert_eq!(control(2, 2), -1);
    assert_eq!(edit(0, 1, 5, None), -1);
    assert_eq!(edit(0, 1, -1, Some(admission_word)), -1);
    assert_eq!(edit(4, 3, 5, Some(admission_word)), -1);
    assert_eq!(edit(4, 2, i32::MAX, Some(admission_word)), -1);
    assert_eq!(entries(3, Some(admission_visit)), -1);
    assert_eq!(entries(-1, None), -1);
}

thread_local! {
    static ADMISSION_REQUEST: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static ADMISSION_ROWS: RefCell<Vec<Vec<u8>>> = const { RefCell::new(Vec::new()) };
}

extern "C" fn admission_word(offset: i32) -> i64 {
    ADMISSION_REQUEST.with_borrow(|request| {
        let mut word = [0; 8];
        if let Some(bytes) = request.get(offset as usize..) {
            let count = bytes.len().min(8);
            word[..count].copy_from_slice(&bytes[..count]);
        }
        i64::from_be_bytes(word)
    })
}

extern "C" fn admission_visit(length: i32, offset: i32, word: i64) {
    ADMISSION_ROWS.with_borrow_mut(|rows| {
        if offset == 0 {
            rows.push(Vec::with_capacity(length as usize));
        }
        let count = (length - offset).min(8) as usize;
        rows.last_mut()
            .unwrap()
            .extend(&word.to_be_bytes()[..count]);
    });
}

#[test]
#[ignore = "requires the Canvas registry and terrain snapshots"]
fn admission_abi_persists_and_controls_tcp_logins() -> std::io::Result<()> {
    use crate::{
        rustolia_plugin_api_admission_control as control,
        rustolia_plugin_api_admission_edit as edit,
        rustolia_plugin_api_admission_entries as entries,
    };
    use rustolia::{
        play::{DedicatedWorld, LocalServer, PlaySettings},
        properties::ServerProperties,
        protocol::{Connection, Profile},
    };
    use std::{env, fs, net::TcpStream, path::PathBuf};

    struct RestoreDirectory(PathBuf);
    impl Drop for RestoreDirectory {
        fn drop(&mut self) {
            env::set_current_dir(&self.0).unwrap();
        }
    }
    extern "C" fn task(_: i64, _: i64) {}
    fn text(row: &mut Vec<u8>, value: &str) {
        row.extend((value.len() as i32).to_be_bytes());
        row.extend(value.as_bytes());
    }
    fn identity(id: Option<[u8; 16]>, target: &str) -> Vec<u8> {
        let mut row = vec![u8::from(id.is_some())];
        row.extend(id.into_iter().flatten());
        text(&mut row, target);
        row
    }
    fn call(op: i32, kind: i32, row: &[u8]) -> i32 {
        ADMISSION_REQUEST.with_borrow_mut(|request| {
            request.clear();
            request.extend(row);
        });
        edit(op, kind, row.len() as i32, Some(admission_word))
    }
    fn rows(kind: i32) -> Vec<Vec<u8>> {
        ADMISSION_ROWS.with_borrow_mut(Vec::clear);
        assert_eq!(entries(kind, Some(admission_visit)), 0);
        ADMISSION_ROWS.with_borrow_mut(std::mem::take)
    }

    let _serial = LIVE_API_TEST.lock().unwrap();
    let _directory = RestoreDirectory(env::current_dir()?);
    let snapshot = env::var_os("RUSTOLIA_PLUGIN_REGISTRY")
        .map(fs::canonicalize)
        .transpose()?;
    env::set_current_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))?;
    let registry = Arc::new(RegistrySnapshot::load(
        snapshot.unwrap_or_else(|| rustolia::registry::VANILLA_SNAPSHOT.into()),
    )?);
    let root = env::temp_dir().join(format!("rustolia-admission-abi-{}", std::process::id()));
    fs::create_dir(&root)?;
    let result = (|| -> std::io::Result<()> {
        let properties = ServerProperties::from_bytes(
            b"server-ip=127.0.0.1\nserver-port=0\nonline-mode=false\nwhite-list=false\nlevel-seed=-123456789\n\
              generate-structures=false\nview-distance=2\nsimulation-distance=2\n",
        )?;
        properties.store(root.join("server.properties"))?;
        let server = LocalServer::with_properties(
            DedicatedWorld::resolve(&root, &properties)?,
            registry.clone(),
            PlaySettings {
                threshold: -1,
                ..Default::default()
            },
        )?;
        let registration = crate::live::register_server(
            &server,
            registry,
            task,
            (&rustolia::config::ServerConfig::default()).into(),
            None,
        )
        .unwrap();
        let name = "AdmissionProbe";
        let connect = |denial: Option<&str>| -> std::io::Result<()> {
            let socket = TcpStream::connect(server.address())?;
            socket.set_read_timeout(Some(Duration::from_secs(5)))?;
            let mut client = Connection::new(socket);
            let mut handshake = b"\x89\x06\x09localhost".to_vec();
            handshake.extend(server.address().port().to_be_bytes());
            handshake.push(2);
            client.send(0, &handshake)?;
            let mut hello = vec![name.len() as u8];
            hello.extend(name.as_bytes());
            hello.extend([0; 16]);
            client.send(0, &hello)?;
            assert_eq!(client.receive()?.id, 2);
            client.send(3, &[])?;
            let packet = client.receive()?;
            if let Some(denial) = denial {
                assert_eq!(packet.id, 2);
                assert!(String::from_utf8_lossy(&packet.payload).contains(denial));
            } else {
                assert_eq!(packet.id, 1); // The brand packet is sent only after admission.
                assert!(String::from_utf8_lossy(&packet.payload).contains("Rustolia"));
                let mut socket = client.into_inner();
                socket.shutdown(std::net::Shutdown::Write)?;
                std::io::copy(&mut socket, &mut std::io::sink())?;
            }
            Ok(())
        };
        let id = Profile::offline(name)?.id;
        let player = identity(Some(id), name);
        let ip = identity(None, "127.0.0.1");
        assert_eq!(control(0, 0), 1);
        assert_eq!(control(1, 0), 0);
        assert_eq!(control(3, 0), 0);
        assert_eq!(control(4, 1), 0);
        assert_eq!(control(3, 0), 1);
        assert_eq!(control(2, 1), 0);
        assert_eq!(control(1, 0), 1);
        assert!(fs::read_to_string(root.join("server.properties"))?.contains("white-list=true"));
        connect(Some("You are not whitelisted"))?;
        let invalid = identity(Some(id), &"a".repeat(32_768));
        assert_eq!(call(1, 1, &invalid), -1);
        assert_eq!(call(1, 1, &identity(None, name)), -1);
        assert_eq!(call(1, 1, &player), 0);
        assert_eq!(call(0, 1, &player), 1);
        assert_eq!(rows(-1), vec![player.clone()]);
        assert!(fs::read_to_string(root.join("whitelist.json"))?.contains(name));
        assert_eq!(control(5, 0), 0);
        connect(None)?;
        for (kind, target, file) in [
            (0, &player, "banned-players.json"),
            (2, &ip, "banned-ips.json"),
        ] {
            let mut ban = target.clone();
            ban.extend(1_234_i64.to_be_bytes());
            ban.extend(4_102_444_800_987_i64.to_be_bytes());
            text(&mut ban, "Admission probe reason");
            text(&mut ban, "Admission probe source");
            assert_eq!(call(4, kind, &ban), 0);
            assert_eq!(call(3, kind, target), 1);
            assert_eq!(rows(if kind == 0 { 1 } else { kind }), vec![ban.clone()]);
            assert!(fs::read_to_string(root.join(file))?.contains("Admission probe reason"));
            server.reload_admission()?;
            assert_eq!(call(3, kind, target), 1);
            assert_eq!(rows(kind), vec![ban]);
            connect(Some("Admission probe reason"))?;
            assert_eq!(call(5, kind, target), 0);
            assert_eq!(call(3, kind, target), 0);
            assert!(rows(kind).is_empty());
            assert_eq!(fs::read_to_string(root.join(file))?, "[]");
            connect(None)?;
        }
        assert_eq!(call(2, 1, &player), 0);
        assert!(rows(-1).is_empty());
        connect(Some("You are not whitelisted"))?;
        assert_eq!(control(2, 0), 0);
        connect(None)?;
        drop(registration);
        assert_eq!(control(0, 0), -1);
        server.shutdown()
    })();
    fs::remove_dir_all(&root)?;
    result
}

#[test]
fn biome_cooldown_and_inventory_abis_reject_invalid_and_inactive_calls() {
    use crate::{
        rustolia_plugin_api_biome as biome, rustolia_plugin_api_player_cooldown as cooldown,
        rustolia_plugin_api_player_update_inventory as update,
    };

    extern "C" fn group(offset: i32) -> i32 {
        i32::from(b"probe:shared"[offset as usize])
    }
    extern "C" fn malformed(_: i32) -> i32 {
        256
    }
    extern "C" fn decide(_: i32) -> i32 {
        -2
    }

    let _serial = LIVE_API_TEST.lock().unwrap();
    assert_eq!(biome(0, 40, 64, 40, -1), -1);
    assert_eq!(biome(0, 40, 64, 40, -2), -1);
    assert_eq!(cooldown(1, -1, 12, Some(group), None), -1);
    assert_eq!(cooldown(1, 12, 12, Some(group), Some(decide)), -1);
    assert_eq!(cooldown(1, -1, 12, None, None), -1);
    assert_eq!(cooldown(1, -1, 1, Some(malformed), None), -1);
    assert_eq!(cooldown(1, -1, 32768, Some(group), None), -1);
    assert_eq!(update(1), -1);
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn live_biomes_item_cooldowns_and_inventory_refresh_over_tcp() -> std::io::Result<()> {
    use crate::{
        plugins::rustolia_plugin_api_player_set_item as set_item,
        rustolia_plugin_api_biome as biome, rustolia_plugin_api_player_cooldown as cooldown,
        rustolia_plugin_api_player_update_inventory as update,
    };
    use rustolia::{
        consumption::chorus::COOLDOWN,
        menu,
        play::{LocalServer, PlaySettings, PlayerEventKind},
        protocol::Connection,
        protocol_game::{ItemStack, PacketReader, PacketWriter, WireCodec},
        storage::RegionFile,
    };
    use std::{fs, io, net::TcpStream};

    const GROUP: &str = "probe:shared";
    const SHORT: &str = "probe:short";
    const POSITION: ChunkPos = ChunkPos::new(2, 2);
    extern "C" fn group(offset: i32) -> i32 {
        i32::from(GROUP.as_bytes()[offset as usize])
    }
    extern "C" fn short(offset: i32) -> i32 {
        i32::from(SHORT.as_bytes()[offset as usize])
    }
    extern "C" fn cancel(_: i32) -> i32 {
        -1
    }
    extern "C" fn shorten(ticks: i32) -> i32 {
        ticks - 25
    }
    extern "C" fn keep(ticks: i32) -> i32 {
        ticks
    }
    extern "C" fn item(offset: i32) -> i32 {
        i32::from(b"diamond"[offset as usize])
    }
    extern "C" fn visit(_: i64, _: i64) {}

    fn remaining(id: i32) -> i32 {
        cooldown(id, -1, GROUP.len() as i32, Some(group), None)
    }

    fn receive_content(
        client: &mut Connection<TcpStream>,
        accept: impl Fn(&[ItemStack], &ItemStack) -> bool,
    ) -> io::Result<i32> {
        loop {
            let packet = client.receive()?;
            if packet.id != menu::SET_CONTENT {
                continue;
            }
            let mut body = PacketReader::new(&packet.payload, None)?;
            assert_eq!(body.var_int()?, 0);
            let state = body.var_int()?;
            assert_eq!(body.var_int()?, 46);
            let slots = (0..46)
                .map(|_| ItemStack::read(&mut body))
                .collect::<io::Result<Vec<_>>>()?;
            let cursor = ItemStack::read(&mut body)?;
            body.finish()?;
            if accept(&slots, &cursor) {
                return Ok(state);
            }
        }
    }

    fn receive_cooldown(client: &mut Connection<TcpStream>, group: &str) -> io::Result<i32> {
        loop {
            let packet = client.receive()?;
            if packet.id != COOLDOWN {
                continue;
            }
            let mut body = PacketReader::new(&packet.payload, None)?;
            let key = body.string(32767)?;
            let ticks = body.var_int()?;
            body.finish()?;
            if key == group {
                return Ok(ticks);
            }
        }
    }

    let _serial = LIVE_API_TEST.lock().unwrap();
    let path = std::env::var_os("RUSTOLIA_PLUGIN_REGISTRY")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(rustolia::registry::VANILLA_SNAPSHOT)
        });
    let registry = Arc::new(RegistrySnapshot::load(path)?);
    let biome_id = |name| registry.id("minecraft:worldgen/biome", name).unwrap() as i32;
    let (plains, badlands) = (biome_id("minecraft:plains"), biome_id("minecraft:badlands"));
    let diamond = registry.id("minecraft:item", "minecraft:diamond").unwrap();
    let count = |stack: &ItemStack| match stack {
        ItemStack::Present(stack) if stack.item_id == diamond => stack.count,
        _ => 0,
    };
    let root =
        std::env::temp_dir().join(format!("rustolia-live-biome-items-{}", std::process::id()));
    fs::create_dir(&root)?;
    let result = (|| -> io::Result<()> {
        for reopen in [false, true] {
            let (send, receive) = mpsc::channel();
            let server = LocalServer::with_settings(
                &root,
                0,
                registry.clone(),
                PlaySettings {
                    threshold: -1,
                    player_details: true,
                    player_events: Some(Arc::new(move |event| {
                        if event.kind == PlayerEventKind::Join {
                            send.send(event.id).unwrap();
                        }
                    })),
                    ..PlaySettings::default()
                },
            )?;
            let registration = crate::live::register_server(
                &server,
                registry.clone(),
                visit,
                (&rustolia::config::ServerConfig::default()).into(),
                None,
            )
            .unwrap();
            let outcome = (|| -> io::Result<()> {
                let mut client = connect_live_fixture(server.address(), "BiomeItems")?;
                let id = receive
                    .recv_timeout(Duration::from_secs(5))
                    .map_err(io::Error::other)?;
                let scheduler = server.world_access().scheduler();
                let on_owner = |step: Box<dyn Fn() + Send>| -> io::Result<()> {
                    let (send, receive) = mpsc::channel();
                    scheduler
                        .schedule(POSITION, 1, None, move |_, _| {
                            step();
                            let _ = send.send(());
                        })
                        .map_err(io::Error::other)?;
                    receive
                        .recv_timeout(Duration::from_secs(5))
                        .map_err(io::Error::other)
                };
                assert_eq!(biome(0, 40, 64, 40, -1), -2);
                assert_eq!(biome(0, 40, 64, 40, plains), -2);
                assert_eq!(remaining(id), -2);
                assert_eq!(
                    cooldown(id, 120, GROUP.len() as i32, Some(group), Some(keep)),
                    -2
                );
                assert_eq!(update(id), -2);
                on_owner(Box::new(move || {
                    assert_eq!(
                        biome(0, 40, 64, 40, -1),
                        if reopen { badlands } else { plains }
                    );
                    assert_eq!(biome(0, 44, 64, 40, -1), plains);
                    assert_eq!(biome(0, 40, 68, 40, -1), plains);
                    assert_eq!(biome(0, 40, 64, 44, -1), plains);
                    assert_eq!(biome(0, 4096, 64, 40, -1), -2);
                    assert_eq!(biome(0, 40, 64, 40, i32::MAX), -1);
                    if !reopen {
                        assert_eq!(biome(0, 40, 64, 40, badlands), badlands);
                    }
                    assert_eq!(biome(0, 43, 67, 43, -1), badlands);
                    assert_eq!(remaining(id), 0);
                }))?;
                if reopen {
                    return Ok(());
                }
                on_owner(Box::new(move || {
                    assert_eq!(
                        cooldown(id, -2, GROUP.len() as i32, Some(group), Some(keep)),
                        -1
                    );
                    assert_eq!(
                        cooldown(id, 125, GROUP.len() as i32, Some(group), Some(cancel)),
                        1
                    );
                    assert_eq!(remaining(id), 0);
                    assert_eq!(
                        cooldown(id, 125, GROUP.len() as i32, Some(group), Some(shorten)),
                        1
                    );
                    assert_eq!(remaining(id), 100);
                    assert_eq!(
                        cooldown(id, 3, SHORT.len() as i32, Some(short), Some(keep)),
                        1
                    );
                }))?;
                assert_eq!(receive_cooldown(&mut client, GROUP)?, 0);
                assert_eq!(receive_cooldown(&mut client, GROUP)?, 100);
                assert_eq!(receive_cooldown(&mut client, SHORT)?, 3);
                assert_eq!(receive_cooldown(&mut client, SHORT)?, 0);
                on_owner(Box::new(move || {
                    assert!((1..100).contains(&remaining(id)));
                    assert_eq!(cooldown(id, -1, SHORT.len() as i32, Some(short), None), 0);
                    assert_eq!(
                        cooldown(id, 0, GROUP.len() as i32, Some(group), Some(keep)),
                        1
                    );
                    assert_eq!(remaining(id), 0);
                    assert_eq!(set_item(id, 7, 5, 7, Some(item)), 1);
                    assert_eq!(set_item(id, 8, 2, 7, Some(item)), 1);
                    assert_eq!(update(id), 1);
                }))?;
                assert_eq!(receive_cooldown(&mut client, GROUP)?, 0);
                receive_content(&mut client, |slots, cursor| {
                    count(&slots[43]) == 5 && count(&slots[44]) == 2 && count(cursor) == 0
                })?;
                let mut click = PacketWriter::new();
                click.var_int(0)?;
                click.var_int(32767)?; // Force a correction after picking up the stack.
                click.put(&44i16.to_be_bytes())?;
                click.put(&[0, 0, 0, 0])?;
                client.send(menu::CONTAINER_CLICK, &click.finish())?;
                let picked = |slots: &[ItemStack], cursor: &ItemStack| {
                    count(&slots[43]) == 5
                        && matches!(slots[44], ItemStack::Empty)
                        && count(cursor) == 2
                };
                let state = receive_content(&mut client, picked)?;
                on_owner(Box::new(move || assert_eq!(update(id), 1)))?;
                assert_eq!(receive_content(&mut client, picked)?, (state + 1) & 32767);
                Ok(())
            })();
            let shutdown = server.shutdown();
            drop(registration);
            outcome.and(shutdown)?;
            if !reopen {
                let column = RegionFile::open(&root, POSITION.into())?
                    .read_chunk(POSITION)?
                    .expect("biome edit saved a previously unmodified column");
                assert_eq!(*column.biome(43, 67, 43).unwrap(), "minecraft:badlands");
            }
        }
        Ok(())
    })();
    result.and(fs::remove_dir_all(root))
}

#[test]
fn advancement_and_async_chunk_abis_reject_inactive_sessions() {
    let _serial = LIVE_API_TEST.lock().unwrap();
    extern "C" fn read(_: i32) -> i32 {
        i32::from(b'x')
    }
    extern "C" fn invalid(_: i32, _: i32) -> i32 {
        -1
    }
    extern "C" fn visit(_: i32, _: i32, _: i64) {}
    extern "C" fn complete(_: i64, _: i32) {}
    use crate::*;
    assert_eq!(
        rustolia_plugin_api_advancement_definition(0, None, Some(visit)),
        -1
    );
    assert_eq!(
        rustolia_plugin_api_advancement_definition(1, None, Some(visit)),
        -1
    );
    assert_eq!(
        rustolia_plugin_api_advancement_progress(1, 1, Some(read), Some(visit)),
        -1
    );
    assert_eq!(
        rustolia_plugin_api_advancement_change(1, 1, 1, 1, Some(invalid)),
        -1
    );
    assert_eq!(rustolia_plugin_api_world_chunk_generated(0, 0, 0), -1);
    assert_eq!(
        rustolia_plugin_api_world_chunk_async(0, 0, 0, 0, 1, Some(complete)),
        -1
    );
    assert_eq!(
        rustolia_plugin_api_world_chunk_async(0, 0, 0, 4, 1, Some(complete)),
        -1
    );
    assert_eq!(
        rustolia_plugin_api_world_chunk_async(0, 0, 0, 0, 0, Some(complete)),
        -1
    );
}

#[test]
#[ignore = "requires the pinned Canvas registry and advancement snapshots"]
fn live_advancement_progress_and_async_chunks_over_tcp() -> std::io::Result<()> {
    use crate::{
        api_bridge::advancements as api, rustolia_plugin_api_world_chunk_async as load,
        rustolia_plugin_api_world_chunk_generated as generated,
    };
    use rustolia::{
        advancements::Advancements,
        play::{AdvancementDecision, LocalServer, PlaySettings, PlayerEventKind},
        protocol::Connection,
        protocol_game::{PacketReader, WireCodec},
    };
    use std::{fs, io, net::TcpStream, path::PathBuf};

    const ROOT: &str = "minecraft:story/root";
    const CHILD: &str = "minecraft:story/mine_stone";
    const POS: ChunkPos = ChunkPos::new(-48, 65);
    const EMPTY: ChunkPos = ChunkPos::new(78, 92);
    static CHUNKS: Mutex<Option<mpsc::Sender<(i64, bool, bool)>>> = Mutex::new(None);
    extern "C" fn chunk_done(token: i64, loaded: i32) {
        let pos = if token == 2 { EMPTY } else { POS };
        if let Some(out) = CHUNKS.lock().unwrap().as_ref() {
            let _ = out.send((token, loaded == 1, scheduling::owns(0, pos)));
        }
    }
    thread_local! {
        static BYTES: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    }
    extern "C" fn collect(length: i32, at: i32, word: i64) {
        BYTES.with_borrow_mut(|bytes| {
            bytes.resize(length as usize, 0);
            let offset = at as usize;
            let count = (bytes.len() - offset).min(8);
            bytes[offset..offset + count].copy_from_slice(&word.to_be_bytes()[..count]);
        });
    }
    extern "C" fn visit(_: i64, _: i64) {}
    fn progress(id: i32, key: &str, done: bool) {
        assert_eq!(api::progress(id, key, collect), Some(9));
        BYTES.with_borrow(|bytes| {
            assert_eq!(bytes[0], u8::from(done));
            let time = i64::from_be_bytes(bytes[1..].try_into().unwrap());
            assert_eq!(time > 0, done);
        });
    }
    fn receive_change(
        client: &mut Connection<TcpStream>,
        tree: &Advancements,
        key: &str,
        awarded: bool,
    ) -> io::Result<()> {
        loop {
            let packet = client.receive()?;
            if packet.id != 133 {
                continue;
            }
            let mut body = PacketReader::new(&packet.payload, None)?;
            let _reset = bool::read(&mut body)?;
            for _ in 0..body.var_int()? {
                let before = body.remaining();
                let at = packet.payload.len() - before;
                let id = body.string(32767)?;
                let wire = tree.get(&id).unwrap().wire_definition();
                assert!(packet.payload[at..].starts_with(wire));
                body.take(wire.len() - (before - body.remaining()))?;
            }
            for _ in 0..body.var_int()? {
                let removed = body.string(32767)?;
                if removed == key && !awarded {
                    return Ok(());
                }
            }
            let mut matched = false;
            for _ in 0..body.var_int()? {
                let id = body.string(32767)?;
                for _ in 0..body.var_int()? {
                    let criterion = body.string(32767)?;
                    let granted = bool::read(&mut body)?;
                    if granted {
                        assert!(i64::read(&mut body)? > 0);
                    }
                    if id == key {
                        assert!(tree.get(key).unwrap().criteria.contains(&criterion));
                        matched |= granted == awarded;
                    }
                }
            }
            bool::read(&mut body)?;
            body.finish()?;
            if matched {
                return Ok(());
            }
        }
    }

    let _serial = LIVE_API_TEST.lock().unwrap();
    let registry_path = std::env::var_os("RUSTOLIA_PLUGIN_REGISTRY").map_or_else(
        || {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(rustolia::registry::VANILLA_SNAPSHOT)
        },
        PathBuf::from,
    );
    let advancement_path = std::env::var_os("RUSTOLIA_PLUGIN_ADVANCEMENTS").map_or_else(
        || registry_path.with_file_name("advancements.json"),
        PathBuf::from,
    );
    let registry = Arc::new(RegistrySnapshot::load(registry_path)?);
    let tree = Arc::new(Advancements::load(advancement_path, &registry)?);
    let dir = std::env::temp_dir().join(format!(
        "rustolia-live-advancement-chunks-{}",
        std::process::id()
    ));
    fs::create_dir(&dir)?;
    let outcome = (|| -> io::Result<()> {
        for login in 0..3 {
            let reopen = login != 0;
            let (send, joined) = mpsc::channel();
            let events = Arc::new(Mutex::new(Vec::new()));
            let recorded = events.clone();
            let server = LocalServer::with_settings(
                &dir,
                0,
                registry.clone(),
                PlaySettings {
                    threshold: -1,
                    advancements: Some(tree.clone()),
                    advancement_events: Some(Arc::new(move |id, key, criterion| {
                        if key != ROOT && key != CHILD {
                            return AdvancementDecision::Default;
                        }
                        assert!(
                            crate::plugins::live_access()
                                .unwrap()
                                .players
                                .owns_entity(id)
                        );
                        let mut events = recorded.lock().unwrap();
                        let cancel = key == CHILD && events.is_empty();
                        events.push((key.to_owned(), criterion.map(str::to_owned)));
                        if cancel {
                            AdvancementDecision::Cancel
                        } else {
                            AdvancementDecision::Default
                        }
                    })),
                    player_events: Some(Arc::new(move |event| {
                        if event.kind == PlayerEventKind::Join {
                            send.send((event.id, event.chunk)).unwrap();
                        }
                    })),
                    ..PlaySettings::default()
                },
            )?;
            let registration = crate::live::register_server(
                &server,
                registry.clone(),
                visit,
                (&rustolia::config::ServerConfig::default()).into(),
                None,
            )
            .unwrap();
            let checked = (|| -> io::Result<()> {
                let (chunk_send, chunk_receive) = mpsc::channel();
                *CHUNKS.lock().unwrap() = Some(chunk_send);
                let wait_chunk = |expected| -> io::Result<()> {
                    assert_eq!(
                        chunk_receive
                            .recv_timeout(Duration::from_secs(10))
                            .map_err(io::Error::other)?,
                        expected
                    );
                    Ok(())
                };
                assert_eq!(generated(0, POS.x, POS.z), i32::from(reopen));
                assert_eq!(generated(0, EMPTY.x, EMPTY.z), 0);
                assert_eq!(load(0, EMPTY.x, EMPTY.z, 0, 2, Some(chunk_done)), 1);
                wait_chunk((2, false, true))?;
                assert_eq!(
                    load(
                        0,
                        POS.x,
                        POS.z,
                        if reopen { 0 } else { 3 },
                        1,
                        Some(chunk_done)
                    ),
                    1
                );
                wait_chunk((1, true, true))?;
                assert_eq!(generated(0, POS.x, POS.z), 1);

                assert!(api::definitions(None, collect).unwrap() > 0);
                BYTES.with_borrow(|bytes| {
                    assert!(
                        std::str::from_utf8(bytes)
                            .unwrap()
                            .lines()
                            .any(|key| key == CHILD)
                    );
                });
                let length = api::definitions(Some(CHILD), collect).unwrap();
                BYTES.with_borrow(|bytes| {
                    assert_eq!(bytes.len(), length as usize);
                    let mut row = PacketReader::new(bytes, None).unwrap();
                    assert!(bool::read(&mut row).unwrap());
                    assert_eq!(row.var_int().unwrap(), 1);
                    assert_eq!(row.string(32767).unwrap(), "get_stone");
                    assert_eq!(
                        row.take(row.remaining()).unwrap(),
                        tree.get(CHILD).unwrap().wire_definition()
                    );
                });
                assert_eq!(api::definitions(Some("missing:test"), collect), None);

                let mut client = connect_live_fixture(server.address(), "AdvancementApi")?;
                let (id, chunk) = joined
                    .recv_timeout(Duration::from_secs(5))
                    .map_err(io::Error::other)?;
                assert_eq!(api::progress(id, CHILD, collect), Some(-2));
                assert_eq!(api::change(id, CHILD, "get_stone", true), Some(-2));
                let scheduler = server.world_access().scheduler();
                let on_owner = |step: fn(i32)| -> io::Result<()> {
                    let (send, recv) = mpsc::channel();
                    scheduler
                        .schedule(chunk, 1, None, move |_, _| {
                            step(id);
                            let _ = send.send(());
                        })
                        .map_err(io::Error::other)?;
                    recv.recv_timeout(Duration::from_secs(5))
                        .map_err(io::Error::other)
                };
                if login == 2 {
                    on_owner(|id| {
                        progress(id, ROOT, true);
                        progress(id, CHILD, false);
                    })?;
                    receive_change(&mut client, &tree, ROOT, true)?;
                    assert!(events.lock().unwrap().is_empty());
                } else if login == 1 {
                    on_owner(|id| {
                        progress(id, ROOT, true);
                        progress(id, CHILD, true);
                    })?;
                    receive_change(&mut client, &tree, CHILD, true)?;
                    on_owner(|id| {
                        assert_eq!(api::change(id, CHILD, "get_stone", false), Some(1));
                        assert_eq!(api::change(id, CHILD, "get_stone", false), Some(0));
                        progress(id, CHILD, false);
                    })?;
                    receive_change(&mut client, &tree, CHILD, false)?;
                    assert!(events.lock().unwrap().is_empty());
                } else {
                    on_owner(|id| {
                        progress(id, CHILD, false);
                        assert_eq!(api::change(id, CHILD, "missing", true), Some(0));
                        assert_eq!(api::change(id, CHILD, "get_stone", true), Some(0));
                        progress(id, CHILD, false);
                        assert_eq!(api::change(id, CHILD, "get_stone", true), Some(1));
                        assert_eq!(api::change(id, ROOT, "crafting_table", true), Some(1));
                        progress(id, CHILD, true);
                    })?;
                    receive_change(&mut client, &tree, CHILD, true)?;
                    let events = events.lock().unwrap();
                    let rows = events
                        .iter()
                        .map(|(key, criterion)| (key.as_str(), criterion.as_deref()))
                        .collect::<Vec<_>>();
                    assert_eq!(
                        rows,
                        [
                            (CHILD, Some("get_stone")),
                            (CHILD, Some("get_stone")),
                            (CHILD, None),
                            (ROOT, Some("crafting_table")),
                            (ROOT, None)
                        ]
                    );
                }
                Ok(())
            })();
            *CHUNKS.lock().unwrap() = None;
            let stopped = server.shutdown();
            drop(registration);
            checked.and(stopped)?;
        }
        Ok(())
    })();
    outcome.and(fs::remove_dir_all(dir))
}

#[test]
fn player_recipe_and_respawn_abi_rejects_invalid_and_inactive_calls() {
    use crate::{
        rustolia_plugin_api_player_recipe as recipe,
        rustolia_plugin_api_player_recipe_keys as keys,
        rustolia_plugin_api_player_respawn as respawn,
        rustolia_plugin_api_player_set_respawn as set,
    };
    extern "C" fn read(_: i32) -> i32 {
        i32::from(b'x')
    }
    extern "C" fn visit(_: i32, _: i32, _: i64) {
        panic!("Inactive calls cannot visit a snapshot");
    }
    let _serial = LIVE_API_TEST.lock().unwrap();
    assert_eq!(recipe(1, 0, 1, Some(read), None), -1);
    assert_eq!(recipe(1, 1, 1, Some(read), None), -1);
    assert_eq!(recipe(1, 2, 32768, Some(read), None), -1);
    assert_eq!(keys(1, Some(visit)), -1);
    assert_eq!(respawn(1, Some(visit)), -1);
    assert_eq!(set(1, -1, 0, 0, 0, 0., 0., 0), -1);
}

#[test]
#[ignore = "requires the pinned Canvas registry and crafting snapshots"]
fn live_player_recipe_and_respawn_storage_over_tcp() -> std::io::Result<()> {
    use super::player_storage as api;
    use crate::rustolia_plugin_api_player_set_respawn as set;
    use rustolia::{
        crafting::{RECIPE_BOOK_ADD, RECIPE_BOOK_REMOVE, RecipeBook, book_add, book_remove},
        play::{LocalServer, PlaySettings, PlayerEventKind},
        player_data::{PlayerStore, RespawnConfig},
    };
    use std::{fs, io, path::PathBuf};

    const KEEP: &str = "minecraft:oak_planks";
    const REMOVE: &str = "minecraft:map_cloning";
    const VETO: &str = "minecraft:birch_planks";
    const ROTATION: [f32; 2] = [-73.5, 26.5];
    const POSITION: [i32; 3] = [-3001, 82, 220];

    thread_local! {
        static BYTES: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    }
    extern "C" fn collect(length: i32, offset: i32, word: i64) {
        BYTES.with_borrow_mut(|bytes| {
            bytes.resize(length as usize, 0);
            let offset = offset as usize;
            let count = (length as usize - offset).min(8);
            bytes[offset..offset + count].copy_from_slice(&word.to_be_bytes()[..count]);
        });
    }
    extern "C" fn visit(_: i64, _: i64) {}

    fn check_spawn(id: i32, present: bool) {
        assert_eq!(
            api::respawn(id, collect),
            Some(if present { 22 } else { 0 })
        );
        if present {
            let mut expected = vec![0];
            for coordinate in POSITION {
                expected.extend(coordinate.to_be_bytes());
            }
            for angle in ROTATION {
                expected.extend(angle.to_be_bytes());
            }
            expected.push(1);
            BYTES.with_borrow(|bytes| assert_eq!(*bytes, expected));
        }
    }

    let _serial = LIVE_API_TEST.lock().unwrap();
    let registry_file = std::env::var_os("RUSTOLIA_PLUGIN_REGISTRY").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/registry/vanilla.bin"),
        PathBuf::from,
    );
    let registry = Arc::new(RegistrySnapshot::load(&registry_file)?);
    let crafting_file = std::env::var_os("RUSTOLIA_PLUGIN_CRAFTING").map_or_else(
        || registry_file.with_file_name("crafting.json"),
        PathBuf::from,
    );
    let book = Arc::new(RecipeBook::load(crafting_file, &registry)?);
    let path = std::env::temp_dir().join(format!(
        "rustolia-player-recipe-respawn-{}",
        std::process::id()
    ));
    fs::create_dir(&path)?;
    let checked = (|| -> io::Result<()> {
        for phase in 0..3 {
            let (send, joined) = mpsc::channel();
            let server = LocalServer::with_settings(
                &path,
                0,
                registry.clone(),
                PlaySettings {
                    threshold: -1,
                    recipes: Some(book.clone()),
                    disable_criterion_trigger: true,
                    player_events: Some(Arc::new(move |event| {
                        if event.kind == PlayerEventKind::Join {
                            send.send(event).unwrap();
                        }
                    })),
                    ..PlaySettings::default()
                },
            )?;
            let registration = crate::live::register_server(
                &server,
                registry.clone(),
                visit,
                (&rustolia::config::ServerConfig::default()).into(),
                None,
            )
            .unwrap();
            let session = (|| -> io::Result<_> {
                let mut client = connect_live_fixture(server.address(), "PlayerStorage")?;
                let player = joined
                    .recv_timeout(Duration::from_secs(5))
                    .map_err(io::Error::other)?;
                let id = player.id;
                assert_eq!(api::recipe(id, 0, KEEP, |_| unreachable!()), Some(-2));
                assert_eq!(api::recipe(id, 1, KEEP, |_| unreachable!()), Some(-2));
                assert_eq!(api::recipe(id, 2, KEEP, |_| unreachable!()), Some(-2));
                assert_eq!(api::recipe_keys(id, collect), Some(-2));
                assert_eq!(api::respawn(id, collect), Some(-2));
                assert_eq!(set(id, -1, 0, 0, 0, 0., 0., 0), -2);
                let (send, done) = mpsc::channel();
                server
                    .world_access()
                    .scheduler()
                    .schedule(player.chunk, 1, None, move |_, _| {
                        let has = |key| api::recipe(id, 0, key, |_| unreachable!()) == Some(1);
                        let [x, y, z] = POSITION;
                        let [yaw, pitch] = ROTATION;
                        assert_eq!(has(KEEP), phase != 0);
                        assert!(!has(REMOVE) && !has(VETO));
                        check_spawn(id, phase == 1);
                        match phase {
                            0 => {
                                assert_eq!(
                                    api::recipe(id, 1, VETO, |_| {
                                        assert!(!has(VETO));
                                        -1
                                    }),
                                    Some(0)
                                );
                                assert_eq!(
                                    api::recipe(id, 1, KEEP, |_| {
                                        assert!(!has(KEEP));
                                        assert_eq!(
                                            api::recipe(id, 1, KEEP, |_| unreachable!()),
                                            Some(0)
                                        );
                                        1
                                    }),
                                    Some(1)
                                );
                                assert_eq!(api::recipe(id, 1, KEEP, |_| unreachable!()), Some(0));
                                assert_eq!(api::recipe(id, 1, REMOVE, |_| 0), Some(1));
                                assert!(has(REMOVE));
                                assert_eq!(api::recipe(id, 2, REMOVE, |_| unreachable!()), Some(1));
                                assert_eq!(api::recipe(id, 2, REMOVE, |_| unreachable!()), Some(0));
                                assert_eq!(set(id, 2, x, y, z, yaw, pitch, 1), -1);
                                assert_eq!(set(id, 0, x, y, z, f32::NAN, pitch, 1), -1);
                                check_spawn(id, false);
                                assert_eq!(set(id, 0, x, y, z, yaw, pitch, 1), 1);
                                check_spawn(id, true);
                            }
                            1 => {
                                assert_eq!(set(id, -1, 0, 0, 0, 0., 0., 0), 1);
                                check_spawn(id, false);
                            }
                            _ => {}
                        }
                        assert_eq!(api::recipe_keys(id, collect), Some(KEEP.len() as i32 + 1));
                        BYTES.with_borrow(|bytes| {
                            assert_eq!(bytes.as_slice(), b"minecraft:oak_planks\n")
                        });
                        send.send(()).unwrap();
                    })
                    .map_err(io::Error::other)?;
                done.recv_timeout(Duration::from_secs(5))
                    .map_err(io::Error::other)?;
                if phase == 0 {
                    let keep = book.displays_for(KEEP);
                    let remove = book.displays_for(REMOVE);
                    assert_eq!((keep.len(), remove.len()), (1, 8));
                    let mut keep_seen = false;
                    let mut remove_seen = false;
                    loop {
                        let packet = client.receive()?;
                        match packet.id {
                            RECIPE_BOOK_ADD => {
                                assert_eq!(packet.payload.last(), Some(&0));
                                let count = packet.payload[0];
                                let ids = if count == 9 {
                                    keep.iter().chain(remove).collect::<Vec<_>>()
                                } else if count == 8 {
                                    remove.iter().collect::<Vec<_>>()
                                } else {
                                    assert_eq!(count, 1);
                                    keep.iter().collect::<Vec<_>>()
                                };
                                // The decision changes the notification bit of each display.
                                let mut expected = vec![count];
                                for display in ids {
                                    let mut row = book_add(&[(display, true)], false);
                                    row.pop();
                                    *row.last_mut().unwrap() =
                                        if display.recipe == KEEP { 3 } else { 2 };
                                    expected.extend_from_slice(&row[1..]);
                                }
                                expected.push(0);
                                assert_eq!(packet.payload, expected);
                                if count != 8 {
                                    assert!(!keep_seen);
                                    keep_seen = true;
                                }
                                if count != 1 {
                                    assert!(!remove_seen);
                                    remove_seen = true;
                                }
                            }
                            RECIPE_BOOK_REMOVE => {
                                assert!(keep_seen && remove_seen);
                                assert_eq!(
                                    packet.payload,
                                    book_remove(&remove.iter().collect::<Vec<_>>())
                                );
                                break;
                            }
                            _ => {}
                        }
                    }
                }
                Ok(player.uuid)
            })();
            let shutdown = server.shutdown();
            drop(registration);
            let uuid = session?;
            shutdown?;
            let data = PlayerStore::open_disposable(&path)?.load(uuid)?.unwrap();
            assert_eq!(
                data.respawn_config()?,
                (phase == 0).then(|| RespawnConfig {
                    dimension: "minecraft:overworld".into(),
                    pos: POSITION,
                    rotation: ROTATION,
                    forced: true,
                })
            );
        }
        Ok(())
    })();
    fs::remove_dir_all(path)?;
    checked
}

fn explode(dimension: i32, x: f64, y: f64, z: f64, power: f32, fire: i32, blocks: i32) -> i32 {
    crate::rustolia_plugin_api_create_explosion(dimension, x, y, z, power, fire, blocks, 0, 0, 0, 0, 0, 0, 0)
}
