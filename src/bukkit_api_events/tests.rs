use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use super::block::*;
use super::enchantment::*;
use super::entity::*;
use super::inventory::*;
use super::player::*;
use super::server::*;
use super::world::*;
use super::*;

const PLUGIN: Handle = Handle(1);
const PLAYER: Handle = Handle(2);
const WORLD: Handle = Handle(3);
const LISTENER: Listener = Listener(Handle(4));

fn location(x: f64) -> Location {
    Location {
        world: WORLD,
        position: [x, 64.0, 0.0],
        yaw: 0.0,
        pitch: 0.0,
    }
}

fn block() -> Block {
    Block {
        world: WORLD,
        position: [0, 64, 0],
    }
}

fn item(material: &str, count: i32) -> ItemStack {
    ItemStack {
        material: material.into(),
        count,
        components: vec![],
    }
}

fn entity() -> EntitySnapshot {
    EntitySnapshot {
        handle: Handle(6),
        entity_type: "minecraft:sheep".into(),
        location: location(0.0),
    }
}

fn view() -> InventoryView {
    InventoryView {
        handle: Handle(7),
        top: Handle(8),
        bottom: Handle(9),
        player: PLAYER,
        viewers: vec![PLAYER],
        cursor: Some(item("minecraft:stone", 1)),
        slots: BTreeMap::from([
            (
                10,
                ViewSlot {
                    inventory: Handle(9),
                    local_slot: 1,
                    item: None,
                },
            ),
            (
                11,
                ViewSlot {
                    inventory: Handle(8),
                    local_slot: 1,
                    item: None,
                },
            ),
        ]),
    }
}

fn options(priority: EventPriority, ignore_cancelled: bool) -> EventHandler {
    EventHandler {
        priority,
        ignore_cancelled,
    }
}

#[test]
fn catalog_covers_all_127_inventory_paths() {
    let mut paths = BTreeSet::new();
    let mut packages = 0;
    let mut contracts = 0;
    let mut enums = 0;
    let mut events = 0;
    let mut fingerprint = 0xcbf2_9ce4_8422_2325_u64;
    for source in UNMAPPED_SOURCES {
        let path = source.java_path;
        assert!(paths.insert(path), "{path}");
        for byte in path.bytes().chain(*b"\n") {
            fingerprint = (fingerprint ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
        match source.kind {
            SourceKind::Event(kind) => {
                events += 1;
                assert_eq!(kind.descriptor().java_path, path);
            }
            SourceKind::Package => {
                packages += 1;
                assert!(path.ends_with("/package-info.java"));
            }
            SourceKind::Contract => contracts += 1,
            SourceKind::Enum => enums += 1,
        }
    }
    assert_eq!(paths.len(), 127);
    assert_eq!((events, packages, contracts, enums), (108, 13, 2, 4));
    // FNV-1a of the ordered unmapped paths in the implementation inventory.
    assert_eq!(fingerprint, 0x6ae3_e50b_bc31_2fb0);
}

#[test]
fn descriptor_graph_has_consistent_parents_and_handlers() {
    let mut paths = BTreeSet::new();
    for descriptor in EVENT_DESCRIPTORS {
        assert!(paths.insert(descriptor.java_path));
        assert_eq!(descriptor, descriptor.kind.descriptor());
        assert_eq!(
            descriptor.java_path.rsplit('/').next().unwrap(),
            format!("{}.java", descriptor.name)
        );

        let mut path = BTreeSet::from([descriptor.kind]);
        let mut ancestor = descriptor.parent;
        while let Some(kind) = ancestor {
            assert!(path.insert(kind), "{descriptor:?}");
            ancestor = kind.descriptor().parent;
        }
        assert!(path.contains(&EventKind::Event));

        if let Some(owner) = descriptor.handler_owner {
            assert!(path.contains(&owner));
            assert_eq!(owner.descriptor().handler_owner, Some(owner));
        } else {
            assert!(descriptor.abstract_event);
        }
        if let Some(parent) = descriptor.parent
            && parent.descriptor().cancellation != Cancellation::None
        {
            assert_ne!(descriptor.cancellation, Cancellation::None);
        }
    }
    assert_eq!(
        EventKind::BlockBreakEvent.descriptor().handler_owner,
        Some(EventKind::BlockExpEvent)
    );
    assert_eq!(
        EventKind::SheepDyeWoolEvent.descriptor().handler_owner,
        Some(EventKind::EntityDyeEvent)
    );
    assert_eq!(
        EventKind::PrepareAnvilEvent.descriptor().handler_owner,
        Some(EventKind::PrepareInventoryResultEvent)
    );
    assert_eq!(
        EventKind::PlayerTeleportEvent.descriptor().handler_owner,
        Some(EventKind::PlayerTeleportEvent)
    );
}

#[test]
fn pinned_enum_orders_and_aliases() {
    macro_rules! names {
        ($ty:ident, $expected:literal) => {
            assert!(
                <$ty>::ALL
                    .iter()
                    .map(|v| v.java_name())
                    .eq($expected.split_whitespace())
            );
        };
    }
    names!(
        DamageCause,
        "KILL WORLD_BORDER CONTACT ENTITY_ATTACK ENTITY_SWEEP_ATTACK PROJECTILE SUFFOCATION FALL FIRE FIRE_TICK MELTING LAVA DROWNING BLOCK_EXPLOSION ENTITY_EXPLOSION VOID LIGHTNING SUICIDE STARVATION POISON MAGIC WITHER FALLING_BLOCK THORNS DRAGON_BREATH FLY_INTO_WALL HOT_FLOOR CAMPFIRE CRAMMING DRYOUT FREEZE SONIC_BOOM CUSTOM"
    );
    names!(
        DamageModifier,
        "BASE INVULNERABILITY_REDUCTION FREEZING HARD_HAT BLOCKING ARMOR RESISTANCE MAGIC ABSORPTION"
    );
    names!(
        SpawnReason,
        "NATURAL JOCKEY CHUNK_GEN SPAWNER TRIAL_SPAWNER EGG SPAWNER_EGG LIGHTNING BUILD_SNOWMAN BUILD_IRONGOLEM BUILD_COPPERGOLEM BUILD_WITHER VILLAGE_DEFENSE VILLAGE_INVASION BREEDING SLIME_SPLIT REINFORCEMENTS NETHER_PORTAL DISPENSE_EGG INFECTION CURED OCELOT_BABY SILVERFISH_BLOCK MOUNT TRAP ENDER_PEARL SHOULDER_ENTITY DROWNED SHEARED EXPLOSION RAID PATROL BEEHIVE PIGLIN_ZOMBIFIED SPELL FROZEN METAMORPHOSIS DUPLICATION COMMAND ENCHANTMENT OMINOUS_ITEM_SPAWNER BUCKET POTION_EFFECT REANIMATE REHYDRATION CUSTOM DEFAULT"
    );
    names!(
        TeleportCause,
        "ENDER_PEARL COMMAND PLUGIN NETHER_PORTAL END_PORTAL SPECTATE END_GATEWAY CONSUMABLE_EFFECT DISMOUNT EXIT_BED UNKNOWN"
    );
    names!(
        ClickType,
        "LEFT SHIFT_LEFT RIGHT SHIFT_RIGHT WINDOW_BORDER_LEFT WINDOW_BORDER_RIGHT MIDDLE NUMBER_KEY DOUBLE_CLICK DROP CONTROL_DROP CREATIVE SWAP_OFFHAND UNKNOWN"
    );
    names!(
        InventoryAction,
        "NOTHING PICKUP_ALL PICKUP_SOME PICKUP_HALF PICKUP_ONE PLACE_ALL PLACE_SOME PLACE_ONE SWAP_WITH_CURSOR DROP_ALL_CURSOR DROP_ONE_CURSOR DROP_ALL_SLOT DROP_ONE_SLOT MOVE_TO_OTHER_INVENTORY HOTBAR_MOVE_AND_READD HOTBAR_SWAP CLONE_STACK COLLECT_TO_CURSOR UNKNOWN PICKUP_FROM_BUNDLE PICKUP_ALL_INTO_BUNDLE PICKUP_SOME_INTO_BUNDLE PLACE_FROM_BUNDLE PLACE_ALL_INTO_BUNDLE PLACE_SOME_INTO_BUNDLE"
    );
    names!(
        SlotType,
        "RESULT CRAFTING ARMOR CONTAINER QUICKBAR OUTSIDE FUEL"
    );
    assert_eq!(
        EventPriority::ALL.map(EventPriority::slot),
        [0, 1, 2, 3, 4, 5]
    );
    assert_eq!(
        EventHandler::default(),
        options(EventPriority::Normal, false)
    );
    assert_eq!(
        EventResult::ALL.map(EventResult::java_name),
        ["DENY", "DEFAULT", "ALLOW"]
    );
    assert_eq!(
        EventPriority::ALL.map(EventPriority::java_name),
        ["LOWEST", "LOW", "NORMAL", "HIGH", "HIGHEST", "MONITOR"]
    );
    #[allow(deprecated)]
    {
        assert_eq!(TeleportCause::CHORUS_FRUIT, TeleportCause::ConsumableEffect);
        assert_eq!(KickCause::KICK_COMMAND, KickCause::Kicked);
    }
}

#[test]
fn dispatch_orders_priorities_and_checks_current_cancellation() {
    let registry = HandlerRegistry::default();
    let list = registry.handler_list(EventKind::PlayerMoveEvent).unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    for (registration, priority, ignoring) in [
        (5, EventPriority::Monitor, true),
        (3, EventPriority::Normal, false),
        (1, EventPriority::Low, true),
        (4, EventPriority::High, true),
        (6, EventPriority::Highest, false),
        (0, EventPriority::Lowest, false),
        (2, EventPriority::Low, false),
    ] {
        let seen = Arc::clone(&seen);
        list.register(RegisteredListener::typed::<PlayerMoveEvent>(
            LISTENER,
            PLUGIN,
            options(priority, ignoring),
            move |event| {
                seen.lock().unwrap().push(registration);
                match registration {
                    0 => event.set_cancelled(true),
                    3 => event.set_cancelled(false),
                    4 => event.set_to(location(7.0)),
                    _ => {}
                }
                Ok(())
            },
        ))
        .unwrap();
    }
    registry.bake_all();
    assert!(Arc::ptr_eq(&list.bake(), &list.registered_listeners()));
    let mut event = PlayerMoveEvent::new(PLAYER, location(0.0), location(1.0));
    let report = registry.dispatch(&mut event, DispatchThread::Tick).unwrap();
    assert_eq!(*seen.lock().unwrap(), [0, 2, 3, 4, 6, 5]);
    assert_eq!(
        (report.invoked, report.skipped, report.failures.len()),
        (6, 1, 0)
    );
    assert!(report.is_allowed());
    assert_eq!(event.to(), Some(location(7.0)));
}

#[test]
fn reentrant_registration_and_panics_preserve_the_active_snapshot() {
    let registry = HandlerRegistry::default();
    let list = registry.handler_list(EventKind::WorldUnloadEvent).unwrap();
    let seen = Arc::new(Mutex::new(vec![]));
    let tail = RegisteredListener::typed::<WorldUnloadEvent>(
        LISTENER,
        PLUGIN,
        options(EventPriority::High, false),
        {
            let seen = Arc::clone(&seen);
            move |event| {
                seen.lock().unwrap().push("original");
                event.set_cancelled(true);
                Ok(())
            }
        },
    );
    let added = RegisteredListener::typed::<WorldUnloadEvent>(
        Listener(Handle(99)),
        Handle(10),
        options(EventPriority::Monitor, false),
        {
            let seen = Arc::clone(&seen);
            move |_| {
                seen.lock().unwrap().push("new");
                Ok(())
            }
        },
    );
    list.register(Arc::clone(&tail)).unwrap();
    assert_eq!(
        list.register(Arc::clone(&tail)),
        Err(RegisterError::AlreadyRegistered)
    );
    list.register(RegisteredListener::typed::<WorldUnloadEvent>(
        Listener(Handle(100)),
        PLUGIN,
        options(EventPriority::Lowest, false),
        {
            let list = Arc::downgrade(&list);
            move |_| {
                let list = list.upgrade().unwrap();
                if list.unregister(&tail) {
                    list.register(Arc::clone(&added)).unwrap();
                }
                panic!("listener panicked");
            }
        },
    ))
    .unwrap();

    let first = registry
        .dispatch(&mut WorldUnloadEvent::new(WORLD), DispatchThread::Tick)
        .unwrap();
    assert_eq!(*seen.lock().unwrap(), ["original"]);
    assert!(first.cancelled);
    assert_eq!(first.failures[0].error.to_string(), "listener panicked");

    let second = registry
        .dispatch(&mut WorldUnloadEvent::new(WORLD), DispatchThread::Tick)
        .unwrap();
    assert_eq!(*seen.lock().unwrap(), ["original", "new"]);
    assert!(!second.cancelled);
    assert_eq!(second.failures.len(), 1);
    assert_eq!(registry.registered_listeners(PLUGIN).len(), 1);
    assert_eq!(registry.unregister_plugin(PLUGIN), 1);
    assert_eq!(registry.unregister_listener(Listener(Handle(99))), 1);
    assert!(!list.has_listeners());
}

#[test]
fn nested_dispatch_sees_the_updated_listener_list() {
    let list = Arc::new(HandlerList::default());
    let next = RegisteredListener::typed::<WorldUnloadEvent>(
        LISTENER,
        PLUGIN,
        EventHandler::default(),
        |event| {
            event.set_cancelled(true);
            Ok(())
        },
    );
    list.register(RegisteredListener::typed::<WorldUnloadEvent>(
        LISTENER,
        PLUGIN,
        EventHandler::default(),
        {
            let list = Arc::downgrade(&list);
            move |event| {
                let list = list.upgrade().unwrap();
                list.unregister_listener(LISTENER);
                list.register(Arc::clone(&next)).unwrap();
                let nested = list.dispatch(event);
                assert_eq!((nested.invoked, nested.cancelled), (1, true));
                Ok(())
            }
        },
    ))
    .unwrap();

    let report = list.dispatch(&mut WorldUnloadEvent::new(WORLD));
    assert_eq!(
        (report.invoked, report.cancelled, report.failures.len()),
        (1, true, 0)
    );
}

#[test]
fn dispatch_checks_async_defaults_and_plugin_enabled_state() {
    let registry = HandlerRegistry::default();
    let mut sync = BroadcastMessageEvent::new("sync".into(), BTreeSet::new());
    let mut asynchronous = BroadcastMessageEvent::with_async(true, "async".into(), BTreeSet::new());
    assert_eq!(sync.event_name(), "BroadcastMessageEvent");
    assert!(!sync.is_asynchronous());
    assert!(asynchronous.is_asynchronous());
    // Canvas short-circuits empty lists even on the opposite thread.
    assert_eq!(
        registry
            .dispatch(&mut sync, DispatchThread::Other)
            .unwrap()
            .invoked,
        0
    );
    assert_eq!(
        registry
            .dispatch(&mut asynchronous, DispatchThread::Tick)
            .unwrap()
            .invoked,
        0
    );
    registry
        .register(
            EventKind::BroadcastMessageEvent,
            RegisteredListener::typed::<BroadcastMessageEvent>(
                LISTENER,
                PLUGIN,
                EventHandler::default(),
                |event| {
                    event.set_message("changed".into());
                    Ok(())
                },
            ),
        )
        .unwrap();
    assert_eq!(
        registry
            .dispatch(&mut sync, DispatchThread::Other)
            .unwrap_err(),
        DispatchError::SynchronousOffTickThread
    );
    assert_eq!(
        registry
            .dispatch(&mut asynchronous, DispatchThread::Tick)
            .unwrap_err(),
        DispatchError::AsynchronousOnTickThread
    );
    assert!(
        registry
            .dispatch(&mut sync, DispatchThread::OtherDuringShutdown)
            .is_ok()
    );

    let report = registry
        .dispatch_enabled(&mut asynchronous, DispatchThread::Other, |_| false)
        .unwrap();
    assert_eq!((report.invoked, report.skipped), (0, 1));
    assert_eq!(asynchronous.message(), &Component::from("async"));
    registry
        .dispatch(&mut asynchronous, DispatchThread::Other)
        .unwrap();
    assert_eq!(asynchronous.message(), &Component::from("changed"));

    let prelogin =
        AsyncPlayerPreLoginEvent::new("name".into(), "127.0.0.1".parse().unwrap(), None, false);
    assert!(prelogin.is_asynchronous());
    assert!(!PlayerPreLoginEvent::new("name".into(), prelogin.address(), None).is_asynchronous());
    assert!(!PluginEnableEvent::new(DispatchThread::Tick, PLUGIN).is_asynchronous());
    assert!(PluginEnableEvent::new(DispatchThread::Other, PLUGIN).is_asynchronous());
    assert!(
        AsyncPlayerChatPreviewEvent::new(true, PLAYER, "async".into(), BTreeSet::new())
            .is_asynchronous()
    );
    assert!(
        !AsyncPlayerChatPreviewEvent::new(false, PLAYER, "sync".into(), BTreeSet::new())
            .is_asynchronous()
    );
}

#[test]
fn player_interaction_uses_two_independent_results() {
    let mut event =
        PlayerInteractEvent::new(PLAYER, Action::RightClickAir, None, None, BlockFace::Up);
    assert!(event.is_cancelled());
    assert_eq!(event.use_item_in_hand(), EventResult::Default);
    event.set_use_item_in_hand(EventResult::Allow);
    event.set_cancelled(false);
    assert_eq!(event.use_interacted_block(), EventResult::Default);
    assert_eq!(event.use_item_in_hand(), EventResult::Allow);
    event.set_cancelled(true);
    assert_eq!(event.use_item_in_hand(), EventResult::Deny);
    event.set_use_interacted_block(EventResult::Allow);
    assert!(!event.is_cancelled());
    assert_eq!(event.use_item_in_hand(), EventResult::Deny);
    event.set_cancelled(false);
    assert_eq!(event.use_item_in_hand(), EventResult::Default);
    assert_eq!(event.use_interacted_block(), EventResult::Allow);

    let mut command = PlayerCommandPreprocessEvent::new(PLAYER, "/help".into(), BTreeSet::new());
    assert_eq!(
        command.set_message(String::new()),
        Err(PayloadError::EmptyCommand)
    );
    command.set_message("/list".into()).unwrap();
    command.set_player(Handle(52));
    assert_eq!((command.message(), command.player()), ("/list", Handle(52)));

    let mut chat = AsyncPlayerChatEvent::new(false, PLAYER, "hello".into(), BTreeSet::new());
    assert_eq!(chat.format(), "<%1$s> %2$s");
    chat.set_format("[%1$8.5S] %2$s %<s %5% %n".into()).unwrap();
    let accepted = chat.format().to_owned();
    for invalid in ["%", "%3$s", "%0$s", "%d", "%<s", "%--1s", "%1$.s", "%5n"] {
        assert_eq!(
            chat.set_format(invalid.into()),
            Err(PayloadError::InvalidChatFormat),
            "{invalid}"
        );
        assert_eq!(chat.format(), accepted);
    }
}

#[test]
fn shared_handler_lists_project_the_same_mutable_payload() {
    let registry = HandlerRegistry::default();
    let click_list = registry
        .handler_list(EventKind::InventoryClickEvent)
        .unwrap();
    assert!(Arc::ptr_eq(
        &click_list,
        &registry
            .handler_list(EventKind::InventoryCreativeEvent)
            .unwrap()
    ));
    let registration = RegisteredListener::typed_with_event_kind::<InventoryClickEvent>(
        LISTENER,
        PLUGIN,
        EventHandler::default(),
        |event, kind| {
            assert_eq!(kind, EventKind::InventoryCreativeEvent);
            assert_eq!(event.slot(), 1);
            assert_eq!(event.cursor().unwrap().material, "minecraft:diamond");
            event.set_result(EventResult::Deny);
            event.set_cursor(None);
            event
                .set_current_item(Some(item("minecraft:gold_ingot", 4)))
                .unwrap();
            Ok(())
        },
    );
    assert_eq!(
        registry.register(EventKind::InventoryDragEvent, Arc::clone(&registration)),
        Err(RegisterError::WrongHandlerList)
    );
    registry
        .register(EventKind::InventoryClickEvent, registration)
        .unwrap();

    let mut event = InventoryCreativeEvent::new(
        view(),
        SlotType::Container,
        10,
        Some(item("minecraft:diamond", 1)),
    );
    let report = registry.dispatch(&mut event, DispatchThread::Tick).unwrap();
    assert!(report.cancelled);
    assert_eq!(report.failures.len(), 0);
    assert!(event.cursor().is_none());
    assert_eq!(
        event.view().cursor.as_ref().unwrap().material,
        "minecraft:stone"
    );
    assert_eq!(event.current_item().unwrap().count, 4);
    assert_eq!(event.clicked_inventory(), Some(Handle(9)));
    event.set_cancelled(false);
    assert_eq!(event.result(), EventResult::Allow);

    let result_listener = RegisteredListener::typed::<PrepareInventoryResultEvent>(
        LISTENER,
        PLUGIN,
        EventHandler::default(),
        |event| {
            event.set_result(Some(item("minecraft:book", 2)));
            Ok(())
        },
    );
    registry
        .register(EventKind::PrepareInventoryResultEvent, result_listener)
        .unwrap();
    let mut anvil = PrepareAnvilEvent::new(view(), None);
    assert_eq!(
        registry
            .dispatch(&mut anvil, DispatchThread::Tick)
            .unwrap()
            .invoked,
        1
    );
    assert_eq!(anvil.result().unwrap().count, 2);
}

#[test]
fn inventory_and_enchantment_payloads_preserve_slots_and_validate_mutations() {
    let mut drag = InventoryDragEvent::new(
        view(),
        None,
        item("minecraft:stone", 2),
        true,
        BTreeMap::from([
            (10, item("minecraft:stone", 1)),
            (11, item("minecraft:stone", 1)),
        ]),
    );
    assert_eq!(drag.drag_type(), DragType::Single);
    assert_eq!(drag.raw_slots().collect::<Vec<_>>(), [10, 11]);
    assert_eq!(drag.inventory_slots(), &BTreeSet::from([1]));
    assert_eq!(drag.result(), EventResult::Default);
    drag.set_cancelled(true);
    assert_eq!(drag.result(), EventResult::Deny);
    drag.set_cursor(Some(item("minecraft:stone", 2)));
    assert_eq!(drag.old_cursor().count, 2);
    assert_eq!(drag.cursor().unwrap().count, 2);

    let mut furnace = FurnaceBurnEvent::new(block(), item("minecraft:coal", 1), 80);
    furnace.set_burn_time(100_000);
    furnace.set_consume_fuel(false);
    assert_eq!(furnace.burn_time(), i32::from(i16::MAX));
    assert!(!furnace.will_consume_fuel());
    let mut sizes = InventorySizes::default();
    assert_eq!(sizes.default_size(InventoryType::EnderChest), 27);
    assert!(!InventoryType::Shelf.metadata().creatable);
    sizes.set_default_size(InventoryType::EnderChest, 54);
    assert_eq!(sizes.default_size(InventoryType::EnderChest), 54);

    let mut enchant = EnchantItemEvent::new(
        PLAYER,
        view(),
        block(),
        item("minecraft:book", 1),
        4,
        BTreeMap::new(),
        "minecraft:sharpness".into(),
        1,
        0,
    );
    assert_eq!(
        enchant.set_exp_level_cost(0),
        Err(PayloadError::InvalidEnchantCost)
    );
    enchant.set_exp_level_cost(2).unwrap();
    enchant
        .enchants_to_add_mut()
        .insert("minecraft:sharpness".into(), 3);
    assert_eq!(enchant.exp_level_cost(), 2);
    assert_eq!(enchant.enchants_to_add()["minecraft:sharpness"], 3);
}

#[test]
fn block_mutations_preserve_material_and_redstone_bounds() {
    let mut redstone = BlockRedstoneEvent::new(block(), 0, 1);
    redstone.set_new_current(15).unwrap();
    assert_eq!(
        redstone.set_new_current(16),
        Err(PayloadError::InvalidRedstoneCurrent)
    );
    assert_eq!(redstone.new_current(), 15);
    let mut flowing = BlockData {
        material: "minecraft:water".into(),
        properties: BTreeMap::new(),
    };
    let mut fluid = FluidLevelChangeEvent::new(block(), flowing.clone());
    flowing.properties.insert("level".into(), "7".into());
    fluid.set_new_data(flowing.clone()).unwrap();
    assert_eq!(fluid.new_data(), &flowing);
    flowing.material = "minecraft:lava".into();
    assert_eq!(
        fluid.set_new_data(flowing),
        Err(PayloadError::FluidMaterialChanged)
    );
    assert_eq!(fluid.new_data().material, "minecraft:water");
    assert_eq!(
        BlockFromToEvent::new(block(), BlockFace::East)
            .to_block()
            .position,
        [1, 64, 0]
    );
}

#[test]
fn damage_scaling_preserves_originals_and_parent_edits() {
    let mut damage = EntityDamageEvent::with_modifiers(
        entity(),
        DamageCause::Contact,
        DamageSource::generic(),
        BTreeMap::from([(DamageModifier::Base, 10.0), (DamageModifier::Armor, -2.0)]),
        BTreeMap::from([
            (DamageModifier::Base, DamageFunction::new(|_| -0.0)),
            (
                DamageModifier::Armor,
                DamageFunction::new(|damage| -damage * 0.2),
            ),
        ]),
    )
    .unwrap();
    damage
        .set_modifier_damage(DamageModifier::Armor, -3.0)
        .unwrap();
    assert_eq!(
        damage.set_modifier_damage(DamageModifier::Magic, -1.0),
        Err(PayloadError::InapplicableDamageModifier)
    );
    let mut event = EntityDamageByBlockEvent::new(damage, Some(block()), None);
    let registry = HandlerRegistry::default();
    registry
        .register(
            EventKind::EntityDamageEvent,
            RegisteredListener::typed::<EntityDamageEvent>(
                LISTENER,
                PLUGIN,
                EventHandler::default(),
                |event| {
                    event.set_damage(20.0);
                    event.set_cancelled(true);
                    Ok(())
                },
            ),
        )
        .unwrap();
    let report = registry.dispatch(&mut event, DispatchThread::Tick).unwrap();
    assert!(report.cancelled);
    assert_eq!(event.original_damage(DamageModifier::Armor), -2.0);
    assert_eq!(event.modifier_damage(DamageModifier::Armor), -5.0);
    assert_eq!(event.final_damage(), 15.0);
    assert_eq!(event.event_name(), "EntityDamageByBlockEvent");
}

#[test]
fn world_and_server_payloads_keep_order_and_apply_edits() {
    let bounds = BoundingBox {
        min: [0.0; 3],
        max: [16.0; 3],
    };
    let mut structure = AsyncStructureGenerateEvent::new(
        WORLD,
        true,
        StructureGenerateCause::WorldGeneration,
        Handle(1),
        bounds,
        0,
        0,
    );
    structure.set_block_transformer("a:first".into(), Handle(10));
    structure.set_block_transformer("a:second".into(), Handle(11));
    structure.set_block_transformer("a:first".into(), Handle(12));
    assert_eq!(
        structure.block_transformers(),
        &[
            ("a:first".into(), Handle(12)),
            ("a:second".into(), Handle(11))
        ]
    );
    structure.remove_block_transformer("a:first");
    assert_eq!(structure.block_transformer("a:first"), None);
    assert!(structure.is_asynchronous());
    assert!(AsyncStructureSpawnEvent::new(WORLD, Handle(1), bounds, 0, 0).is_asynchronous());

    let mut chunk = ChunkUnloadEvent::new(Chunk {
        world: WORLD,
        x: 0,
        z: 0,
    });
    assert!(chunk.is_save_chunk());
    assert!(chunk.cancellable().is_none());
    chunk.set_save_chunk(false);
    assert!(!chunk.is_save_chunk());

    let mut command =
        RemoteServerCommandEvent::new(DispatchThread::Tick, Handle(12), "list".into());
    command.set_command("help".into());
    command.set_cancelled(true);
    assert_eq!(command.command(), "help");
    assert!(command.is_cancelled());
    assert_eq!(command.event_name(), "RemoteServerCommandEvent");
    let mut ping = ServerListPingEvent::with_players(
        "localhost".into(),
        "127.0.0.1:25565".parse().unwrap(),
        "initial".into(),
        vec![PLAYER, Handle(2)],
        20,
    );
    ping.set_motd("edited".into());
    ping.players_mut().unwrap().remove(0);
    ping.set_max_players(10);
    assert_eq!(ping.motd(), &Component::from("edited"));
    assert_eq!((ping.num_players(), ping.max_players()), (1, 10));
    assert!(ping.is_asynchronous());
}

#[test]
fn independent_events_dispatch_concurrently() {
    use std::sync::Barrier;

    let registry = HandlerRegistry::default();
    let entered = Arc::new(Barrier::new(2));
    registry
        .register(
            EventKind::PlayerMoveEvent,
            RegisteredListener::typed::<PlayerMoveEvent>(
                LISTENER,
                PLUGIN,
                EventHandler::default(),
                move |event| {
                    entered.wait();
                    event.set_cancelled(event.player() == PLAYER);
                    Ok(())
                },
            ),
        )
        .unwrap();
    std::thread::scope(|scope| {
        let first = scope.spawn(|| {
            let mut event = PlayerMoveEvent::new(PLAYER, location(1.0), location(2.0));
            registry.dispatch(&mut event, DispatchThread::Tick).unwrap()
        });
        let second = scope.spawn(|| {
            let mut event = PlayerMoveEvent::new(Handle(40), location(2.0), location(3.0));
            registry.dispatch(&mut event, DispatchThread::Tick).unwrap()
        });
        assert!(first.join().unwrap().cancelled);
        assert!(second.join().unwrap().is_allowed());
    });
}

#[test]
fn panic_payload_cleanup_cannot_abort_the_dispatch() {
    struct PanicOnDrop;
    impl Drop for PanicOnDrop {
        fn drop(&mut self) {
            panic!("panic payload destructor");
        }
    }

    let list = HandlerList::new();
    list.register(RegisteredListener::typed::<WorldUnloadEvent>(
        LISTENER,
        PLUGIN,
        options(EventPriority::Low, false),
        |_| std::panic::panic_any(PanicOnDrop),
    ))
    .unwrap();
    list.register(RegisteredListener::typed::<WorldUnloadEvent>(
        LISTENER,
        PLUGIN,
        options(EventPriority::High, false),
        |event| {
            event.set_cancelled(true);
            Ok(())
        },
    ))
    .unwrap();

    let report = list.dispatch(&mut WorldUnloadEvent::new(WORLD));
    assert_eq!(
        report.failures[0].error.to_string(),
        "listener panic payload panicked during drop"
    );
    assert_eq!(report.invoked, 1);
    assert!(report.cancelled);
}
