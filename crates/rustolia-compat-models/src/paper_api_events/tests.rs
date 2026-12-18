use std::collections::{BTreeSet, HashSet};
use std::sync::{Arc, Mutex};

use super::{
    block::*,
    brigadier::*,
    connection::{configuration::*, *},
    entity::*,
    inventory::*,
    packet::*,
    player::*,
    profile::*,
    server::*,
    world::*,
    *,
};

fn handle(id: u64) -> Handle {
    Handle::new(id)
}

fn location(world: u64, x: f64) -> Location {
    Location {
        world: handle(world),
        position: [x, 64.0, -0.25],
        yaw: 0.0,
        pitch: 0.0,
    }
}

fn quantity(value: i32) -> Quantity {
    value.try_into().unwrap()
}

fn item(material: &str) -> ItemStack {
    ItemStack {
        material: material.into(),
        count: 1,
        components: Vec::new(),
    }
}

fn register_type<P: Payload>(bus: &EventBus, seen: &mut HashSet<EventKind>) {
    assert!(seen.insert(P::KIND));
    let before = bus.listener_count(P::KIND);
    let registration = bus.register::<P>(Priority::Normal, false, |_, _| {});
    if let Some(before) = before {
        let registration = registration.unwrap();
        assert_eq!(bus.listener_count(P::KIND), Some(before + 1));
        assert!(bus.unregister(&registration));
        assert_eq!(bus.listener_count(P::KIND), Some(before));
        assert!(!bus.unregister(&registration));
    } else {
        assert_eq!(P::KIND.descriptor().form, EventForm::Abstract);
        assert!(matches!(registration, Err(EventError::NoHandlerList)));
    }
}

#[test]
fn all_inventory_sources_and_payload_types() {
    let bus = EventBus::new();
    let mut seen = HashSet::new();
    macro_rules! register {
        ($($ty:ty),+ $(,)?) => { $(register_type::<$ty>(&bus, &mut seen);)+ }
    }
    register!(
        TNTPrimeEvent,
        AsyncPlayerSendCommandsEvent,
        AsyncPlayerSendSuggestionsEvent,
        CommandRegisteredEvent,
        EnderDragonFireballHitEvent,
        EnderDragonFlameEvent,
        EnderDragonShootFireballEvent,
        EntityAddToWorldEvent,
        EntityJumpEvent,
        EntityKnockbackByEntityEvent,
        EntityPathfindEvent,
        EntityRemoveFromWorldEvent,
        EntityTeleportEndGatewayEvent,
        EntityZapEvent,
        ExperienceOrbMergeEvent,
        PlayerNaturallySpawnCreaturesEvent,
        PreSpawnerSpawnEvent,
        SlimeChangeDirectionEvent,
        SlimePathfindEvent,
        SlimeSwimEvent,
        SlimeTargetLivingEntityEvent,
        SlimeWanderEvent,
        PrepareGrindstoneEvent,
        PrepareResultEvent,
        IllegalPacketEvent,
        PlayerArmorChangeEvent,
        PlayerClientOptionsChangeEvent,
        PlayerConnectionCloseEvent,
        PlayerHandshakeEvent,
        PlayerJumpEvent,
        PlayerPostRespawnEvent,
        PlayerReadyArrowEvent,
        PlayerTeleportEndGatewayEvent,
        PlayerUseUnknownEntityEvent,
        FillProfileEvent,
        LookupProfileEvent,
        PreFillProfileEvent,
        PreLookupProfileEvent,
        ProfileWhitelistVerifyEvent,
        AsyncTabCompleteEvent,
        GS4QueryEvent,
        PaperServerListPingEvent,
        ServerExceptionEvent,
        ServerTickEndEvent,
        ServerTickStartEvent,
        WhitelistToggleEvent,
        BellRevealRaiderEvent,
        BlockBreakProgressUpdateEvent,
        BlockLockCheckEvent,
        PlayerConnectionValidateLoginEvent,
        AsyncPlayerConnectionConfigureEvent,
        PlayerCodeOfConductSendEvent,
        PlayerConnectionReconfigureEvent,
        EntityAttemptSmashAttackEvent,
        EntityDamageItemEvent,
        EntityEquipmentChangedEvent,
        EntityKnockbackEvent,
        EntityLandEvent,
        EntityLoadCrossbowEvent,
        EntityLungeEvent,
        EntityMoveEvent,
        EntityPortalReadyEvent,
        EntityPushedByEntityAttackEvent,
        FishHookStateChangeEvent,
        SulfurCubeSwallowItemEvent,
        TameableDeathMessageEvent,
        ItemCraftedEvent,
        ClientTickEndEvent,
        PlayerChunkLoadEvent,
        PlayerChunkUnloadEvent,
        AbstractChatEvent,
        AbstractRespawnEvent,
        AsyncChatCommandDecorateEvent,
        AsyncPlayerSpawnLocationEvent,
        CartographyItemEvent,
        ChatEvent,
        PlayerAdvancementCriterionRevokeEvent,
        PlayerAdvancementRevokeEvent,
        PlayerArmSwingEvent,
        PlayerCustomClickEvent,
        PlayerFailMoveEvent,
        PlayerItemGroupCooldownEvent,
        PlayerLoomPatternSelectEvent,
        PlayerOpenSignEvent,
        PlayerPurchaseEvent,
        PlayerServerFullCheckEvent,
        PlayerSignCommandPreprocessEvent,
        PlayerStonecutterRecipeSelectEvent,
        PlayerToggleEntityAgeLockEvent,
        PlayerTrackEntityEvent,
        PlayerUntrackEntityEvent,
        AsyncServerDataFixerRemoveBlockEntityEvent,
        ServerResourcesReloadedEvent,
        WhitelistStateUpdateEvent,
        WorldGameRuleChangeEvent,
        AsyncChatEvent,
        AsyncChatDecorateEvent,
        PlayerInventorySlotChangeEvent,
        PlayerDeepSleepEvent,
        PlayerStopUsingItemEvent,
        PlayerPickItemEvent,
        PlayerNameEntityEvent,
        EntityInsideBlockEvent,
        PreCreatureSpawnEvent,
        PhantomPreSpawnEvent,
        BlockPreDispenseEvent,
        BeaconActivatedEvent,
        PlayerPickupExperienceEvent,
        PlayerPickBlockEvent,
        PlayerPickEntityEvent,
        PlayerItemCooldownEvent,
        EntityTeleportEvent,
        PlayerTeleportEvent,
        PlayerAnimationEvent,
        PlayerCommandPreprocessEvent,
        InventoryClickEvent,
        PrepareInventoryResultEvent,
        ServerListPingEvent,
        PaperPlayerCustomClickEvent,
    );
    assert_eq!(seen, EventKind::ALL.iter().copied().collect());
    assert_eq!(SOURCES.len(), 105);
    assert_eq!(
        SOURCES
            .iter()
            .map(|source| source.java_path)
            .collect::<HashSet<_>>()
            .len(),
        105
    );
    assert_eq!(
        SOURCES
            .iter()
            .filter(|source| source.java_path.contains("/io/papermc/"))
            .count(),
        57
    );
    assert_eq!(
        SOURCES
            .iter()
            .filter(|source| source.java_path.contains("/com/destroystokyo/"))
            .count(),
        48
    );

    let mut categories = [0; 3];
    for source in SOURCES {
        match source.kind {
            SourceKind::Event(kind) => {
                categories[0] += 1;
                let descriptor = kind.descriptor();
                assert_eq!(
                    source.java_path,
                    format!(
                        "paper-api/src/main/java/{}.java",
                        descriptor.java_class.replace('.', "/")
                    )
                );
                assert_eq!(
                    descriptor.superclasses.last(),
                    Some(&"org.bukkit.event.Event")
                );
                if let Some(owner) = descriptor.handler_list {
                    assert!(
                        owner == descriptor.java_class || descriptor.superclasses.contains(&owner)
                    );
                    assert_eq!(bus.listener_count(kind), Some(0));
                }
            }
            SourceKind::Package => {
                categories[1] += 1;
                assert!(source.java_path.ends_with("/package-info.java"));
            }
            SourceKind::Executor => {
                categories[2] += 1;
                assert!(source.java_path.contains("/event/executor/"));
            }
        }
    }
    assert_eq!(categories, [95, 8, 2]);
}

#[test]
fn dispatch_orders_priorities_and_rechecks_cancellation() {
    let bus = EventBus::new();
    let calls = Arc::new(Mutex::new(Vec::new()));
    for (priority, ignore_cancelled, label) in [
        (Priority::Monitor, false, "monitor"),
        (Priority::Highest, true, "highest"),
        (Priority::Normal, false, "normal-1"),
        (Priority::Low, true, "skipped low"),
        (Priority::High, true, "high"),
        (Priority::Lowest, false, "lowest"),
        (Priority::Normal, true, "normal-2"),
    ] {
        let calls = calls.clone();
        bus.register::<PreCreatureSpawnEvent>(
            priority,
            ignore_cancelled,
            move |context, payload| {
                calls.lock().unwrap().push(label);
                if label == "lowest" {
                    context.set_cancelled(true).unwrap();
                    payload.set_abort_spawn(true);
                } else if label == "normal-1" {
                    assert!(context.is_cancelled());
                    context.set_cancelled(false).unwrap();
                }
            },
        )
        .unwrap();
    }

    let event = Event::new(
        PreCreatureSpawnEvent::new(location(1, 0.0), "minecraft:pig".into(), "NATURAL".into()),
        DispatchThread::Tick,
    )
    .unwrap();
    let outcome = bus.dispatch(&event, DispatchThread::Tick).unwrap();
    assert_eq!(
        *calls.lock().unwrap(),
        [
            "lowest", "normal-1", "normal-2", "high", "highest", "monitor"
        ]
    );
    assert_eq!(
        outcome,
        DispatchReport {
            invoked: 6,
            skipped_cancelled: 1,
            panicked: 0,
            allowed: true
        }
    );
    assert!(event.payload().abort_spawn());
}

#[test]
fn shared_lists_project_parent_edits_and_skip_sibling_executors() {
    let bus = EventBus::new();
    bus.register::<PreCreatureSpawnEvent>(Priority::Low, false, |context, spawn| {
        assert_eq!(context.descriptor().kind, EventKind::PreSpawnerSpawnEvent);
        assert_eq!(spawn.reason(), "SPAWNER");
        spawn.set_abort_spawn(true);
        context.set_cancelled(true).unwrap();
    })
    .unwrap();
    bus.register::<PhantomPreSpawnEvent>(Priority::Normal, false, |_, _| unreachable!())
        .unwrap();
    bus.register::<PreSpawnerSpawnEvent>(Priority::High, false, |context, spawn| {
        assert!(context.is_cancelled());
        assert!(spawn.base().abort_spawn());
        assert_eq!(*spawn.spawner_location(), location(1, 5.0));
    })
    .unwrap();
    let event = Event::new(
        PreSpawnerSpawnEvent::new(
            location(1, 4.0),
            "minecraft:zombie".into(),
            location(1, 5.0),
        ),
        DispatchThread::Tick,
    )
    .unwrap();
    assert_eq!(bus.listener_count(EventKind::PhantomPreSpawnEvent), Some(3));
    assert_eq!(
        bus.dispatch(&event, DispatchThread::Tick).unwrap(),
        DispatchReport {
            invoked: 2,
            skipped_cancelled: 0,
            panicked: 0,
            allowed: false
        }
    );
}

#[test]
fn chat_flags_and_edits_are_instance_specific() {
    let bus = EventBus::new();
    let signed = SignedMessage {
        identity: [1; 16],
        timestamp_millis: 1,
        salt: 2,
        signature: None,
        message: "unmodified".into(),
        unsigned_content: None,
    };
    let chat = AbstractChatEvent::new(
        handle(1),
        BTreeSet::from([handle(2)]),
        handle(3),
        "unmodified".into(),
        "unmodified".into(),
        signed,
    );
    assert!(matches!(
        Event::with_async_flag(chat.clone(), true),
        Err(EventError::AbstractEvent)
    ));
    assert!(matches!(
        bus.register::<AbstractChatEvent>(Priority::Normal, false, |_, _| {}),
        Err(EventError::NoHandlerList)
    ));
    bus.register::<ChatEvent>(Priority::Lowest, false, |_, _| unreachable!())
        .unwrap();
    bus.register::<AsyncChatEvent>(Priority::Normal, false, |context, chat| {
        assert!(context.is_asynchronous());
        let chat = chat.base();
        chat.remove_viewer(handle(2));
        chat.add_viewer(handle(4));
        chat.set_message("moderated".into());
        chat.set_renderer(handle(5));
        context.set_cancelled(true).unwrap();
    })
    .unwrap();

    let event = Event::with_async_flag(AsyncChatEvent::new(chat.clone()), true).unwrap();
    assert_eq!(
        bus.dispatch(&event, DispatchThread::Tick),
        Err(EventError::AsyncOnTickThread)
    );
    assert!(!bus.dispatch(&event, DispatchThread::Other).unwrap().allowed);
    let edited = event.payload().base();
    assert_eq!(edited.message(), "moderated".into());
    assert_eq!(*edited.original_message(), "unmodified".into());
    assert_eq!(edited.signed_message().message, "unmodified");
    assert_eq!(edited.viewers(), BTreeSet::from([handle(4)]));
    assert_eq!(edited.renderer(), handle(5));

    let sync_event = Event::with_async_flag(AsyncChatEvent::new(chat), false).unwrap();
    assert!(!sync_event.context().is_asynchronous());
    assert_eq!(
        bus.dispatch(&sync_event, DispatchThread::Other),
        Err(EventError::SyncOffTickThread)
    );
}

#[test]
fn move_edit_reports_world_block_and_orientation_changes() {
    let bus = EventBus::new();
    bus.register::<EntityMoveEvent>(Priority::Normal, false, |_, movement| {
        assert!(!movement.has_changed_position());
        assert!(!movement.has_changed_block());
        movement.set_to(location(2, -0.1));
        assert!(movement.has_changed_position());
        assert!(movement.has_changed_block());
        assert!(!movement.has_explicitly_changed_position());
        assert!(!movement.has_explicitly_changed_block());
        let mut destination = location(2, 0.1);
        destination.pitch = 30.0;
        movement.set_to(destination);
    })
    .unwrap();
    let event = Event::new(
        EntityMoveEvent::new(handle(1), location(1, -0.1), location(1, -0.1)),
        DispatchThread::Tick,
    )
    .unwrap();
    assert!(bus.dispatch(&event, DispatchThread::Tick).unwrap().allowed);
    assert_eq!(event.payload().to().block_position(), [0, 64, -1]);
    assert!(event.payload().has_explicitly_changed_position());
    assert!(event.payload().has_explicitly_changed_block());
    assert!(event.payload().has_changed_orientation());
}

#[test]
fn server_ping_keeps_parent_and_child_edits_in_one_response() {
    let bus = EventBus::new();
    let address = ConnectionAddress::Inet("127.0.0.1:25565".parse().unwrap());
    let client = StatusClient {
        socket_address: address,
        protocol_version: 999,
        virtual_host: None,
        is_legacy: false,
    };
    let ping = PaperServerListPingEvent::new(
        client,
        "original".into(),
        quantity(2),
        quantity(20),
        "26.3".into(),
        999,
        Some(vec![]),
        vec![
            OnlinePlayer {
                player: handle(1),
                id: [1; 16],
            },
            OnlinePlayer {
                player: handle(2),
                id: [2; 16],
            },
        ],
    );
    for (name, id) in [("one", [1; 16]), ("two", [2; 16])] {
        ping.add_listed_player(ListedPlayerInfo {
            name: name.into(),
            id,
        });
    }

    bus.register::<PaperServerListPingEvent>(Priority::Low, false, |_, ping| {
        assert_eq!(ping.base().icon(), None);
        assert!(ping.remove_online_player(handle(1)));
        assert_eq!(ping.base().visible_num_players(), Some(quantity(1)));
        ping.set_num_players(quantity(10));
        assert!(ping.remove_online_player(handle(2)));
        assert!(!ping.remove_online_player(handle(2)));
        assert!(ping.listed_players().is_empty());
        assert_eq!(ping.base().visible_num_players(), Some(quantity(10)));
        ping.set_version("custom version".into());
        ping.set_protocol_version(-1);
        ping.base().set_hide_players(true);
    })
    .unwrap();
    bus.register::<ServerListPingEvent>(Priority::High, false, |context, ping| {
        assert!(context.is_asynchronous());
        assert_eq!(ping.visible_num_players(), None);
        assert_eq!(ping.visible_max_players(), None);
        ping.set_motd("edited".into());
        ping.set_max_players(quantity(50));
        ping.set_server_icon(Some(vec![1]));
        context.set_cancelled(true).unwrap();
    })
    .unwrap();

    let event = Event::new(ping, DispatchThread::Other).unwrap();
    assert!(!bus.dispatch(&event, DispatchThread::Other).unwrap().allowed);
    assert_eq!(event.payload().version(), "custom version");
    assert_eq!(event.payload().protocol_version(), -1);
    assert_eq!(event.payload().base().motd(), "edited".into());
    assert_eq!(event.payload().base().max_players(), quantity(50));
    assert_eq!(event.payload().base().icon(), Some(vec![1]));
}

#[test]
fn armor_change_and_tick_events_are_observations() {
    let bus = EventBus::new();
    bus.register::<PlayerArmorChangeEvent>(Priority::Normal, true, |context, armor| {
        assert_eq!(context.set_cancelled(true), Err(EventError::NotCancellable));
        assert_eq!(armor.slot(), EquipmentSlot::Head);
        assert_eq!(armor.old_item().material, "minecraft:iron_helmet");
        assert_eq!(armor.new_item().material, "minecraft:copper_helmet");
    })
    .unwrap();
    bus.register::<ServerTickStartEvent>(Priority::Normal, false, |context, tick| {
        assert!(!context.is_asynchronous());
        assert_eq!(*tick.tick_number(), 42);
    })
    .unwrap();
    bus.register::<ServerTickEndEvent>(Priority::Normal, false, |context, tick| {
        assert!(!context.is_asynchronous());
        assert_eq!(*tick.tick_number(), 42);
        assert_eq!(*tick.tick_duration(), 51.0);
        assert!(tick.time_remaining_nanos() <= -1_000_000);
    })
    .unwrap();

    let old = item("minecraft:iron_helmet");
    let mut new = item("minecraft:copper_helmet");
    assert_eq!(
        ArmorSlot::from_material(&new.material),
        Some(ArmorSlot::Head)
    );
    let armor = Event::new(
        PlayerArmorChangeEvent::new(handle(1), ArmorSlot::Head, old, new.clone()),
        DispatchThread::Tick,
    )
    .unwrap();
    new.count = 3;
    let start = Event::new(ServerTickStartEvent::new(42), DispatchThread::Tick).unwrap();
    let end = Event::new(
        ServerTickEndEvent::new(42, 51.0, -1_000_000),
        DispatchThread::Tick,
    )
    .unwrap();
    for report in [
        bus.dispatch(&armor, DispatchThread::Tick),
        bus.dispatch(&start, DispatchThread::Tick),
        bus.dispatch(&end, DispatchThread::Tick),
    ] {
        assert_eq!(
            report.unwrap(),
            DispatchReport {
                invoked: 1,
                skipped_cancelled: 0,
                panicked: 0,
                allowed: true
            }
        );
    }
    assert_eq!(armor.payload().new_item().count, 1);
    assert_eq!(new.count, 3);
}

#[test]
fn inventory_result_and_validation_boundaries() {
    let bus = EventBus::new();
    bus.register::<InventoryClickEvent>(Priority::Normal, false, |context, inventory| {
        assert_eq!(context.inventory_result(), Some(EventResult::Default));
        context.set_inventory_result(EventResult::Deny).unwrap();
        assert!(context.is_cancelled());
        context.set_cancelled(false).unwrap();
        assert_eq!(context.inventory_result(), Some(EventResult::Allow));
        inventory.set_current_item(Some(item("minecraft:map")));
    })
    .unwrap();
    let click = InventoryClick {
        raw_slot: 2,
        slot: 2,
        slot_type: "RESULT".into(),
        click_type: "LEFT".into(),
        action: "PICKUP_ALL".into(),
        hotbar_button: None,
        clicked_inventory: Some(handle(2)),
    };
    let event = Event::new(
        CartographyItemEvent::new(InventoryClickEvent::new(
            handle(1),
            handle(2),
            handle(3),
            click,
            None,
            None,
        )),
        DispatchThread::Tick,
    )
    .unwrap();
    let outcome = bus.dispatch(&event, DispatchThread::Tick).unwrap();
    assert!(outcome.allowed);
    assert_eq!(outcome.panicked, 0);
    assert_eq!(
        event.payload().base().current_item(),
        Some(item("minecraft:map"))
    );

    assert!(Quantity::try_from(-1).is_err());
    assert!(BlockBreakProgress::try_from(1.01).is_err());
    assert!(BlockBreakProgress::try_from(f32::NAN).is_err());
    assert_eq!(BlockBreakProgress::try_from(1.0).unwrap().get(), 1.0);
    assert!(FallDistance::try_from(f64::NAN).is_err());
    assert!(FallDistance::try_from(f64::INFINITY).is_err());
    assert!(FallDistance::try_from(-0.1).is_err());
    assert!(SpawnRadius::try_from(-1).is_err());
    assert!(StringRange::new(8, 2).is_err());
    let slots = PickSlots::new(8, -1).unwrap();
    let pick = PlayerPickItemEvent::new(handle(4), item("minecraft:stone"), false, slots);
    assert!(pick.set_target_slot(9).is_err());
    assert!(pick.set_source_slot(36).is_err());
    assert_eq!(pick.slots(), slots);
    pick.set_source_slot(35).unwrap();
    assert_eq!(pick.slots().source(), Some(35));
}

#[test]
fn dynamic_async_and_shutdown_dispatch_follow_bukkit_thread_checks() {
    let bus = EventBus::new();
    let reconfigure = || PlayerConnectionReconfigureEvent::new(handle(1));
    let sync_event = Event::new(reconfigure(), DispatchThread::Tick).unwrap();
    let async_event = Event::new(reconfigure(), DispatchThread::Other).unwrap();
    assert!(!sync_event.context().is_asynchronous());
    assert!(async_event.context().is_asynchronous());
    assert!(
        bus.dispatch(&sync_event, DispatchThread::Other)
            .unwrap()
            .allowed
    );
    assert!(
        bus.dispatch(&async_event, DispatchThread::Tick)
            .unwrap()
            .allowed
    );
    bus.register::<PlayerConnectionReconfigureEvent>(Priority::Normal, false, |_, _| {})
        .unwrap();
    assert_eq!(
        bus.dispatch(&sync_event, DispatchThread::Other),
        Err(EventError::SyncOffTickThread)
    );
    assert!(
        bus.dispatch(&sync_event, DispatchThread::OtherDuringShutdown)
            .unwrap()
            .allowed
    );
    assert!(
        bus.dispatch(&async_event, DispatchThread::Other)
            .unwrap()
            .allowed
    );
    assert_eq!(
        bus.dispatch(&async_event, DispatchThread::Tick),
        Err(EventError::AsyncOnTickThread)
    );
}

#[test]
fn callbacks_can_change_registrations_without_changing_the_active_snapshot() {
    let bus = Arc::new(EventBus::new());
    let calls = Arc::new(Mutex::new(Vec::new()));
    let later_listener = {
        let calls = calls.clone();
        bus.register::<ServerTickStartEvent>(Priority::High, false, move |_, _| {
            calls.lock().unwrap().push("old")
        })
        .unwrap()
    };
    let weak_bus = Arc::downgrade(&bus);
    let other_calls = calls.clone();
    bus.register::<ServerTickStartEvent>(Priority::Low, false, move |_, tick| {
        let bus = weak_bus.upgrade().unwrap();
        assert!(!bus.unregister(&later_listener) || *tick.tick_number() == 1);
        if *tick.tick_number() == 1 {
            let calls = other_calls.clone();
            bus.register::<ServerTickStartEvent>(Priority::High, false, move |_, _| {
                calls.lock().unwrap().push("new")
            })
            .unwrap();
        }
    })
    .unwrap();
    for tick in 1..=2 {
        let event = Event::new(ServerTickStartEvent::new(tick), DispatchThread::Tick).unwrap();
        assert_eq!(
            bus.dispatch(&event, DispatchThread::Tick).unwrap().invoked,
            2
        );
    }
    assert_eq!(*calls.lock().unwrap(), ["old", "new"]);
}

#[test]
fn a_panicking_callback_does_not_prevent_later_callbacks() {
    let bus = EventBus::new();
    bus.register::<EntityJumpEvent>(Priority::Low, false, |_, _| panic!("plugin panic"))
        .unwrap();
    bus.register::<EntityJumpEvent>(Priority::High, false, |context, _| {
        context.set_cancelled(true).unwrap()
    })
    .unwrap();
    let event = Event::new(EntityJumpEvent::new(handle(7)), DispatchThread::Tick).unwrap();
    assert_eq!(
        bus.dispatch(&event, DispatchThread::Tick).unwrap(),
        DispatchReport {
            invoked: 2,
            skipped_cancelled: 0,
            panicked: 1,
            allowed: false
        }
    );
}

#[test]
fn command_chat_decoration_has_its_own_list() {
    let bus = EventBus::new();
    bus.register::<AsyncChatDecorateEvent>(Priority::Normal, false, |_, _| unreachable!())
        .unwrap();
    bus.register::<AsyncChatCommandDecorateEvent>(Priority::Normal, false, |context, event| {
        assert!(context.is_asynchronous());
        let decoration = event.base();
        assert_eq!(decoration.player(), &None);
        assert_eq!(decoration.result(), *decoration.original_message());
        decoration.set_result("formatted".into());
    })
    .unwrap();
    let event = Event::new(
        AsyncChatCommandDecorateEvent::new(AsyncChatDecorateEvent::new(None, "message".into())),
        DispatchThread::Other,
    )
    .unwrap();
    let result = bus.dispatch(&event, DispatchThread::Other).unwrap();
    assert_eq!(result.invoked, 1);
    assert_eq!(result.panicked, 0);
    assert_eq!(event.payload().base().result(), "formatted".into());
}
