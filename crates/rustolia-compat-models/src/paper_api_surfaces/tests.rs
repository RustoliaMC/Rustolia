use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

fn key(id: &str) -> Key {
    Key::parse(id).unwrap()
}

fn record<T: Send + 'static>(log: &Arc<Mutex<Vec<T>>>, value: T) -> impl FnOnce() + Send + 'static {
    let log = log.clone();
    move || log.lock().unwrap().push(value)
}

#[test]
fn positions_use_bukkit_floor_and_block_centers() {
    use math::{Axis, BlockPosition, FinePosition, Position, block_coordinate};

    let fine = FinePosition::new(-0.01, -64.0, 31.999);
    assert_eq!(fine.to_block(), BlockPosition::new(-1, -64, 31));
    assert_eq!(fine.to_block().chunk(), (-1, 1));
    assert_eq!(fine.to_center(), FinePosition::new(-0.5, -63.5, 31.5));
    let location = fine.to_location(key("overworld"));
    assert_eq!(BlockPosition::from_location(&location), fine.to_block());
    assert_eq!(FinePosition::from_location(&location), fine);
    assert_eq!(
        BlockPosition::new(i32::MAX, 0, 0).offset_axis(Axis::X, 1).x,
        i32::MIN
    );
    assert_eq!(block_coordinate(f64::INFINITY), i32::MAX);
    assert_eq!(block_coordinate(f64::NEG_INFINITY), i32::MAX);
    assert_eq!(block_coordinate(f64::NAN), 0);
    assert_eq!(block_coordinate(-f64::NAN), -1);
    assert!(!FinePosition::new(f64::NAN, 0.0, 0.0).is_finite());
    assert_ne!(FinePosition::new(-0.0, 0.0, 0.0), math::FINE_ZERO);
}

#[test]
fn paper_rotation_stores_raw_values_and_location_can_normalize_them() {
    use math::{Angle, Rotation, Rotations};
    assert_eq!(Rotation::new(540.0, -370.0).yaw, 540.0);
    assert_eq!(
        Rotation::new(540.0, -370.0).normalized(),
        Rotation::new(-180.0, -90.0)
    );
    assert_eq!(
        Rotation::new(-181.0, 91.0).normalized(),
        Rotation::new(179.0, 90.0)
    );
    assert!(
        Rotation::new(f32::INFINITY, f32::NAN)
            .normalized()
            .pitch
            .is_nan()
    );
    assert!(Angle::absolute(f32::INFINITY).is_err());
    assert!(Angle::relative(420.0).unwrap().is_relative());
    assert_eq!(
        Rotations::ZERO
            .add(1.0, 2.0, 3.0)
            .with_y(7.0)
            .subtract(1.0, 1.0, 1.0),
        Rotations::of_degrees(0.0, 6.0, 2.0)
    );
}

#[test]
fn global_scheduler_validates_ticks_and_cancels_by_plugin_identity() {
    use threadedregions::scheduler::*;

    let driver = TickDriver::default();
    let scheduler = driver.global_scheduler();
    let plugin = Plugin::new("same");
    let other = Plugin::new("same");
    assert_eq!(
        scheduler.run_delayed(&plugin, |_| {}, 0).unwrap_err(),
        ScheduleError::InvalidDelay
    );
    assert_eq!(
        scheduler
            .run_at_fixed_rate(&plugin, |_| {}, 1, -1)
            .unwrap_err(),
        ScheduleError::InvalidPeriod
    );
    let canceled = scheduler
        .run(&plugin, |_| panic!("canceled task executed"))
        .unwrap();
    let ran = scheduler
        .run_delayed(
            &other,
            |task| {
                assert_eq!(task.execution_state(), ExecutionState::Running);
                assert_eq!(task.cancel(), CancelledState::Running);
            },
            2,
        )
        .unwrap();
    scheduler.cancel_tasks(&plugin);
    driver.tick_global().unwrap();
    assert_eq!(canceled.cancel(), CancelledState::CancelledAlready);
    assert_eq!(ran.execution_state(), ExecutionState::Idle);
    driver.tick_global().unwrap();
    assert_eq!(ran.cancel(), CancelledState::AlreadyExecuted);
    plugin.set_enabled(false);
    assert_eq!(
        scheduler.run(&plugin, |_| {}).unwrap_err(),
        ScheduleError::PluginDisabled
    );
}

#[test]
fn global_fixed_rate_cancellation_stops_future_runs() {
    use threadedregions::scheduler::*;

    let driver = TickDriver::default();
    let log = Arc::new(Mutex::new(Vec::new()));
    let task = driver
        .global_scheduler()
        .run_at_fixed_rate(
            &Plugin::new("plugin"),
            {
                let log = log.clone();
                move |task| {
                    let mut log = log.lock().unwrap();
                    log.push(task.execution_state());
                    if log.len() == 2 {
                        assert_eq!(task.cancel(), CancelledState::NextRunsCancelled);
                        assert_eq!(task.execution_state(), ExecutionState::CancelledRunning);
                        assert_eq!(task.cancel(), CancelledState::NextRunsCancelledAlready);
                    }
                }
            },
            2,
            3,
        )
        .unwrap();
    for _ in 0..4 {
        driver.tick_global().unwrap();
    }
    assert_eq!(*log.lock().unwrap(), [ExecutionState::Running]);
    assert_eq!(task.execution_state(), ExecutionState::Idle);
    driver.tick_global().unwrap();
    assert_eq!(task.execution_state(), ExecutionState::Cancelled);
    for _ in 0..4 {
        driver.tick_global().unwrap();
    }
    assert_eq!(
        *log.lock().unwrap(),
        [ExecutionState::Running, ExecutionState::Running]
    );
}

#[test]
fn region_tasks_follow_chunk_owners_and_drain_raw_work_first() {
    use threadedregions::scheduler::*;

    let mut driver = TickDriver::default();
    let scheduler = driver.region_scheduler();
    let plugin = Plugin::new("plugin");
    let log = Arc::new(Mutex::new(Vec::new()));
    let chunk = ChunkTarget {
        world: key("overworld"),
        x: -1,
        z: 8,
    };
    let same_coords_other_world = ChunkTarget {
        world: key("the_nether"),
        ..chunk.clone()
    };
    driver.set_chunk_owner(chunk.clone(), Some(RegionId(1)));
    driver.set_chunk_owner(same_coords_other_world.clone(), Some(RegionId(1)));
    assert_eq!(
        scheduler
            .run_delayed(&plugin, chunk.clone(), |_| {}, 0)
            .unwrap_err(),
        ScheduleError::InvalidDelay
    );
    let timed = record(&log, "timed");
    let mut timed = Some(timed);
    scheduler
        .run_delayed(
            &plugin,
            chunk.clone(),
            move |_| {
                timed.take().unwrap()();
            },
            2,
        )
        .unwrap();
    scheduler
        .execute(
            &plugin,
            same_coords_other_world,
            record(&log, "other world"),
        )
        .unwrap();
    driver.tick_region(RegionId(2)).unwrap();
    assert!(log.lock().unwrap().is_empty());
    driver.tick_region(RegionId(1)).unwrap();
    assert_eq!(*log.lock().unwrap(), ["other world"]);
    driver.set_chunk_owner(chunk.clone(), Some(RegionId(2)));
    scheduler
        .execute(&plugin, chunk, record(&log, "raw"))
        .unwrap();
    driver.tick_region(RegionId(1)).unwrap();
    assert_eq!(*log.lock().unwrap(), ["other world"]);
    driver.tick_region(RegionId(2)).unwrap();
    assert_eq!(*log.lock().unwrap(), ["other world", "raw", "timed"]);
    assert!(driver.pending_chunks().is_empty());
}

#[test]
fn independent_regions_can_tick_on_different_threads() {
    use threadedregions::scheduler::*;

    let mut driver = TickDriver::default();
    let scheduler = driver.region_scheduler();
    let plugin = Plugin::new("plugin");
    let (arrived, arrivals) = mpsc::channel();
    let mut release = Vec::new();
    for id in 1..=2 {
        let chunk = ChunkTarget {
            world: key("overworld"),
            x: id as i32,
            z: 0,
        };
        driver.set_chunk_owner(chunk.clone(), Some(RegionId(id)));
        let arrived = arrived.clone();
        let (send, wait) = mpsc::channel();
        release.push(send);
        scheduler
            .execute(&plugin, chunk, move || {
                arrived.send((id, thread::current().id())).unwrap();
                let _ = wait.recv_timeout(Duration::from_secs(3));
            })
            .unwrap();
    }
    thread::scope(|scope| {
        let first = scope.spawn(|| driver.tick_region(RegionId(1)).unwrap());
        let second = scope.spawn(|| driver.tick_region(RegionId(2)).unwrap());
        let a = arrivals.recv_timeout(Duration::from_secs(2)).unwrap();
        let b = arrivals.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_ne!(a.0, b.0);
        assert_ne!(a.1, b.1);
        assert_eq!(
            driver.tick_region(RegionId(1)),
            Err(AffinityError::AlreadyTicking)
        );
        for release in release {
            release.send(()).unwrap();
        }
        first.join().unwrap();
        second.join().unwrap();
    });
}

#[test]
fn canvas_location_cancellation_matches_the_pinned_state_transition() {
    use threadedregions::scheduler::*;

    let mut driver = TickDriver::default();
    let chunk = ChunkTarget {
        world: key("overworld"),
        x: 0,
        z: 0,
    };
    driver.set_chunk_owner(chunk.clone(), Some(RegionId(3)));
    let (send, receive) = mpsc::channel();
    let task = driver
        .region_scheduler()
        .run_at_fixed_rate(
            &Plugin::new("plugin"),
            chunk,
            move |task| {
                send.send(task.cancel()).unwrap();
            },
            1,
            1,
        )
        .unwrap();
    driver.tick_region(RegionId(3)).unwrap();
    driver.tick_region(RegionId(3)).unwrap();
    assert_eq!(receive.try_recv(), Ok(CancelledState::NextRunsCancelled));
    assert!(receive.try_recv().is_err());
    assert_eq!(task.execution_state(), ExecutionState::CancelledRunning);
    assert!(task.is_cancelled());
}

#[test]
fn entity_tasks_follow_migration_and_retire_on_the_current_owner() {
    use threadedregions::scheduler::*;

    let mut driver = TickDriver::default();
    let id = EntityId(42);
    let scheduler = driver.set_entity_owner(id, Some(RegionId(1))).unwrap();
    let plugin = Plugin::new("plugin");
    let log = Arc::new(Mutex::new(Vec::new()));
    assert!(matches!(
        scheduler.run_delayed(&plugin, |_| {}, None, 0),
        Err(ScheduleError::InvalidDelay)
    ));
    assert!(
        scheduler
            .execute(&plugin, record(&log, "execute"), None, -3)
            .unwrap()
    );
    let delayed = scheduler
        .run_delayed(&plugin, |_| {}, Some(Box::new(record(&log, "retired"))), 4)
        .unwrap()
        .unwrap();
    driver.tick_region(RegionId(1)).unwrap();
    assert_eq!(*log.lock().unwrap(), ["execute"]);
    driver.set_entity_owner(id, None).unwrap();
    for _ in 0..5 {
        driver.tick_region(RegionId(1)).unwrap();
    }
    driver.set_entity_owner(id, Some(RegionId(2))).unwrap();
    assert_eq!(
        driver.retire_entity(RegionId(1), id),
        Err(AffinityError::WrongRegion)
    );
    driver.tick_region(RegionId(2)).unwrap();
    assert_eq!(delayed.execution_state(), ExecutionState::Idle);
    driver.retire_entity(RegionId(2), id).unwrap();
    assert_eq!(delayed.execution_state(), ExecutionState::Cancelled);
    assert_eq!(*log.lock().unwrap(), ["execute", "retired"]);
    assert!(scheduler.run(&plugin, |_| {}, None).unwrap().is_none());
    assert!(!scheduler.execute(&plugin, || {}, None, 1).unwrap());
}

#[test]
fn retiring_an_entity_from_its_own_callback_cancels_the_rest_of_the_batch() {
    use threadedregions::scheduler::*;

    let mut driver = TickDriver::default();
    let scheduler = driver
        .set_entity_owner(EntityId(5), Some(RegionId(1)))
        .unwrap();
    let plugin = Plugin::new("plugin");
    let retiring = scheduler.clone();
    let repeating = scheduler
        .run_at_fixed_rate(
            &plugin,
            move |_| retiring.retire_on_owner().unwrap(),
            None,
            1,
            1,
        )
        .unwrap()
        .unwrap();
    let log = Arc::new(Mutex::new(Vec::new()));
    let other = scheduler
        .run(
            &plugin,
            |_| panic!("retired task executed"),
            Some(Box::new(record(&log, "retired"))),
        )
        .unwrap()
        .unwrap();
    driver.tick_region(RegionId(1)).unwrap();
    assert_eq!(repeating.execution_state(), ExecutionState::Cancelled);
    assert_eq!(other.execution_state(), ExecutionState::Cancelled);
    assert_eq!(*log.lock().unwrap(), ["retired"]);
}

#[test]
fn async_scheduler_uses_wall_time_and_cancels_running_repeats() {
    use threadedregions::scheduler::*;

    let scheduler = AsyncScheduler::default();
    let plugin = Plugin::new("plugin");
    assert_eq!(
        scheduler
            .run_delayed(&plugin, |_| {}, -1, TimeUnit::Seconds)
            .unwrap_err(),
        ScheduleError::InvalidDelay
    );
    assert_eq!(
        scheduler
            .run_at_fixed_rate(&plugin, |_| {}, 0, 0, TimeUnit::Seconds)
            .unwrap_err(),
        ScheduleError::InvalidPeriod
    );
    let delayed = scheduler
        .run_delayed(
            &plugin,
            |_| panic!("delayed task executed"),
            1,
            TimeUnit::Days,
        )
        .unwrap();
    let (entered, started) = mpsc::channel();
    let (release, unblock) = mpsc::channel();
    let running = scheduler
        .run_at_fixed_rate(
            &plugin,
            move |task| {
                entered
                    .send((thread::current().id(), task.execution_state()))
                    .unwrap();
                unblock.recv_timeout(Duration::from_secs(3)).unwrap();
            },
            0,
            1,
            TimeUnit::Milliseconds,
        )
        .unwrap();
    let (worker, state) = started.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_ne!(worker, thread::current().id());
    assert_eq!(state, ExecutionState::Running);
    scheduler.cancel_tasks(&plugin);
    assert_eq!(delayed.execution_state(), ExecutionState::Cancelled);
    assert_eq!(running.execution_state(), ExecutionState::CancelledRunning);
    release.send(()).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while running.execution_state() == ExecutionState::CancelledRunning
        && std::time::Instant::now() < deadline
    {
        thread::yield_now();
    }
    assert_eq!(running.execution_state(), ExecutionState::Cancelled);
}

#[test]
fn dialogs_validate_the_mc_26_3_api_values() {
    use dialog::*;

    assert!(is_valid_variable_name("clé_١"));
    assert!(is_valid_variable_name(""));
    assert!(!is_valid_variable_name("key-dash"));
    assert!(!is_valid_variable_name("𝑓"));
    assert_eq!(
        TextDialogInput::new("🙂", 1),
        Err(DialogError::InvalidInitial)
    );
    assert!(TextDialogInput::new("🙂", 2).is_ok());
    assert_eq!(
        MultilineOptions::new(Some(0), None),
        Err(DialogError::InvalidMaxLines)
    );
    assert_eq!(
        MultilineOptions::new(None, Some(513)),
        Err(DialogError::InvalidHeight)
    );
    assert_eq!(
        SingleOptionDialogInput::new(Vec::new()),
        Err(DialogError::MissingOptions)
    );
    let selected = OptionEntry {
        id: "one".into(),
        display: None,
        initial: true,
    };
    assert_eq!(
        SingleOptionDialogInput::new(vec![selected.clone(), selected]),
        Err(DialogError::MultipleInitialOptions)
    );
    assert_eq!(
        NumberRangeDialogInput::new(-1.0, 1.0).with_initial(Some(2.0)),
        Err(DialogError::InvalidInitial)
    );
    assert_eq!(
        NumberRangeDialogInput::new(-1.0, 1.0).with_step(Some(f32::INFINITY)),
        Err(DialogError::InvalidStep)
    );
    assert_eq!(
        ActionButton::new("button").with_width(1025),
        Err(DialogError::InvalidWidth)
    );
    assert_eq!(
        ServerLinksType::new(None, 0, 150),
        Err(DialogError::InvalidColumns)
    );
    let mut base = DialogBase::<Key>::new("title");
    assert_eq!(
        base.set_behavior(true, DialogAfterAction::None),
        Err(DialogError::PauseRequiresAfterAction)
    );
    base.set_behavior(false, DialogAfterAction::None).unwrap();
    base.inputs.push(
        DialogInput::new(
            "message",
            "Message",
            InputKind::Text(TextDialogInput::default()),
        )
        .unwrap(),
    );
    let dialog = Dialog::create(base, DialogType::notice());
    assert_eq!(dialog.base.inputs[0].key(), "message");
    assert!(dialog.key().is_none());
}

#[test]
fn dialog_templates_expand_and_custom_click_responses_are_typed() {
    use dialog::*;
    use persistence::Tag;

    assert_eq!(
        DialogAction::command_template("/say literal"),
        Err(DialogError::InvalidTemplate)
    );
    assert_eq!(
        DialogAction::command_template("/say $(bad-key)"),
        Err(DialogError::InvalidTemplate)
    );
    let inputs = BTreeMap::from([
        (
            "name".into(),
            SubmittedValue {
                text: "Steve".into(),
                tag: Tag::String("Steve".into()),
            },
        ),
        (
            "enabled".into(),
            SubmittedValue {
                text: "yes".into(),
                tag: Tag::Byte(1),
            },
        ),
    ]);
    assert_eq!(
        DialogAction::command_template("/say $(name):$(enabled)$(missing)")
            .unwrap()
            .resolve(&inputs)
            .unwrap(),
        ClickEvent::RunCommand("/say Steve:yes".into())
    );
    let click = DialogAction::custom_click(
        key("example:dialog"),
        Some(BTreeMap::from([
            ("enabled".into(), Tag::Byte(0)),
            ("value".into(), Tag::Int(42)),
        ])),
    );
    let ClickEvent::Custom {
        payload: Some(Tag::Compound(payload)),
        ..
    } = click.resolve(&inputs).unwrap()
    else {
        panic!("expected a custom compound payload");
    };
    let response = DialogResponseView::new(payload);
    assert_eq!(response.text("name"), Some("Steve"));
    assert_eq!(response.boolean("enabled"), Some(true));
    assert_eq!(response.float("value"), Some(42.0));
    assert_eq!(response.text("enabled"), None);
    assert_eq!(response.boolean("missing"), None);
}

#[test]
fn connection_cookies_are_fifo_per_key_and_complete_on_disconnect() {
    use connection::*;

    let addresses = Addresses {
        address: "127.0.0.1:25565".parse().unwrap(),
        client_address: "192.0.2.1:1234".parse().unwrap(),
        virtual_host: Some("192.0.2.2:25565".parse().unwrap()),
        ha_proxy_address: None,
    };
    let mut conn = Connection::new(addresses, true, Some("untested"), 73);
    let cookie = key("example:cookie");
    let first = conn.retrieve_cookie(cookie.clone()).unwrap();
    let second = conn.retrieve_cookie(cookie.clone()).unwrap();
    assert_eq!(conn.unsafe_profile(), Some(&"untested"));
    assert_eq!(conn.authenticated_profile(), None);
    assert_eq!(conn.client_address(), addresses.client_address);
    assert!(conn.is_transferred());
    conn.authenticate("verified").unwrap();
    assert_eq!(
        conn.begin_configuration(),
        Err(ConnectionError::PendingCookies)
    );
    assert_eq!(
        conn.receive_cookie(&key("other"), None),
        Err(ConnectionError::UnexpectedCookie)
    );
    conn.receive_cookie(&cookie, Some(vec![4])).unwrap();
    assert_eq!(first.result(), Some(Ok(Some(vec![4]))));
    assert_eq!(second.result(), None);
    conn.receive_cookie(&cookie, None).unwrap();
    assert_eq!(second.result(), Some(Ok(None)));
    conn.begin_configuration().unwrap();
    let mut config = conn.configuration().unwrap();
    assert_eq!(config.audience(), &73);
    assert_eq!(config.profile(), &"verified");
    config.complete_reconfiguration().unwrap();
    assert_eq!(config.client_option(ClientOption::LOCALE), "en_us");
    assert_eq!(
        config.store_cookie(cookie.clone(), &vec![0; MAX_COOKIE_BYTES + 1]),
        Err(ConnectionError::InvalidCookie)
    );
    config.clear_chat().unwrap();
    conn.enter_play().unwrap();
    conn.begin_reconfiguration().unwrap();
    let mut config = conn.configuration().unwrap();
    config.complete_reconfiguration().unwrap();
    config.complete_reconfiguration().unwrap();
    assert_eq!(conn.phase(), ConnectionPhase::Configuration);
    conn.enter_play().unwrap();
    assert_eq!(conn.phase(), ConnectionPhase::Play);
    let pending = conn.retrieve_cookie(cookie.clone()).unwrap();
    conn.disconnect("closed".into());
    assert_eq!(pending.result(), Some(Err(ConnectionError::Closed)));
    assert!(!conn.is_connected());
    assert_eq!(
        conn.drain_outbound()
            .filter(|packet| packet == &Outbound::CompleteReconfiguration)
            .count(),
        1
    );
}

fn pack(name: &str) -> datapack::DiscoveredDatapack {
    datapack::DiscoveredDatapack {
        name: name.into(),
        title: "title".into(),
        description: "description".into(),
        required: false,
        compatibility: datapack::Compatibility::Compatible,
        source: datapack::DatapackSource::Server,
        required_features: BTreeSet::new(),
    }
}

#[test]
fn datapack_snapshots_preserve_selection_order_and_canvas_refuses_toggles() {
    use datapack::*;

    let mut manager = DatapackManager::new(
        [pack("one"), pack("two"), pack("off")],
        ["two".into(), "one".into()],
    );
    let selected: Vec<_> = manager
        .enabled_packs()
        .map(|pack| pack.discovered.name.as_str())
        .collect();
    assert_eq!(selected, ["two", "one"]);
    let disabled = manager.get_pack("off").unwrap();
    assert!(!disabled.is_enabled());
    assert_eq!(
        disabled.set_enabled(true),
        Err(UnsupportedInRegionThreading)
    );
    assert_eq!(
        disabled.compute_display_name().style.color,
        Some(text::TextColor::Red)
    );
    assert_eq!(
        manager
            .get_pack("one")
            .unwrap()
            .compute_display_name()
            .style
            .color,
        Some(text::TextColor::Green)
    );

    struct Repository;
    impl DatapackRepository for Repository {
        type Error = ();
        fn reload(&mut self) -> Result<(Vec<DiscoveredDatapack>, Vec<String>), Self::Error> {
            Ok((vec![pack("new")], vec!["new".into()]))
        }
    }
    manager.refresh_packs(&mut Repository).unwrap();
    assert!(manager.get_pack("one").is_none());
    assert!(manager.get_pack("new").unwrap().is_enabled());
}

#[test]
fn datapack_registrar_attributes_discovery_to_the_selected_plugin() {
    use datapack::*;

    struct Discovery;
    impl PackDiscovery for Discovery {
        type Candidate = ();
        fn detect(&mut self, location: PackLocation<'_>) -> std::io::Result<Option<()>> {
            Ok(matches!(location, PackLocation::Uri(_)).then_some(()))
        }
        fn read_metadata(
            &mut self,
            _candidate: (),
            name: &str,
            config: &Configurer,
        ) -> std::io::Result<Option<DiscoveredDatapack>> {
            assert!(config.fixed_position);
            assert_eq!(config.position, Position::Bottom);
            Ok(Some(pack(name)))
        }
    }
    let mut registrar = DatapackRegistrar::default();
    let uri = PackLocation::Uri("file:///packs/sample");
    assert!(matches!(
        registrar.discover_pack(&mut Discovery, uri, "sample"),
        Err(DiscoveryError::OutsideLifecycle)
    ));
    registrar.set_owner(Some("owner".into()));
    let discovered = registrar
        .discover_for(&mut Discovery, "other", uri, "sample", |config| {
            config
                .title("custom")
                .auto_enable_on_server_start(true)
                .position(true, Position::Bottom);
        })
        .unwrap()
        .unwrap();
    assert_eq!(discovered.name, "other/sample");
    assert_eq!(discovered.title, "custom".into());
    assert_eq!(discovered.source, DatapackSource::Plugin);
    assert!(discovered.required);
    assert!(registrar.remove_discovered_pack("other/sample"));
    assert!(!registrar.has_pack_discovered("other/sample"));
}

#[test]
fn moon_phase_changes_at_24000_ticks_and_wraps_after_eight_days() {
    use world::MoonPhase;

    for (index, phase) in MoonPhase::ORDERED.into_iter().enumerate() {
        let time = index as i64 * MoonPhase::TICKS_PER_DAY;
        assert_eq!(MoonPhase::from_full_time(time), Some(phase));
        assert_eq!(MoonPhase::from_full_time(time + 23_999), Some(phase));
        assert_eq!(MoonPhase::from_full_time(time + 192_000), Some(phase));
    }
    assert_eq!(MoonPhase::from_full_time(-1), Some(MoonPhase::FullMoon));
    assert_eq!(MoonPhase::from_full_time(-24_000), None);
}

#[test]
fn potion_mix_copies_stacks_and_keeps_recipe_predicates() {
    use potion::*;

    let mut result = vec![4];
    let input =
        PotionMix::create_predicate_choice(|stack: &Vec<i32>| stack.contains(&1), || vec![99]);
    let ingredient = RecipeChoice::Exact(vec![vec![2]]);
    let mix = PotionMix::new(key("example:mix"), &result, &input, &ingredient);
    result[0] = 5;
    let mut copy = mix.result();
    copy.push(6);
    assert_eq!(mix.result(), vec![4]);
    assert!(mix.matches(&vec![1, 3], &vec![2]));
    assert!(!mix.matches(&vec![3], &vec![2]));
    assert_eq!(mix.input().representative(), Some(&vec![99]));
    assert_eq!(mix.key(), &key("example:mix"));
    assert_eq!(SuspiciousEffectEntry::new(key("poison"), 120).duration, 120);
}

#[test]
fn teleport_flags_preserve_velocity_axes_and_canvas_uses_unflagged_async_transitions() {
    use entity::*;

    let flags = TeleportFlags::from_flags([
        TeleportFlag::Relative(Relative::VelocityX),
        TeleportFlag::Relative(Relative::VelocityZ),
        TeleportFlag::Relative(Relative::YAW),
        TeleportFlag::Relative(Relative::PITCH),
        TeleportFlag::EntityState(EntityState::RetainPassengers),
        TeleportFlag::EntityState(EntityState::RetainVehicle),
        TeleportFlag::EntityState(EntityState::RetainOpenInventory),
    ]);
    assert_eq!(flags.bits(), (1 << 5) | (1 << 7) | (1 << 8));
    assert_eq!(TeleportFlags::canvas_async().bits(), 0);
    let motion = flags.apply_velocity(
        [1.0, 7.0, 0.0],
        [0.0, 5.0, 0.0],
        math::Rotation::new(90.0, 0.0),
        math::Rotation::default(),
    );
    assert!(motion[0].abs() < 1e-12);
    assert_eq!([motion[1], motion[2]], [5.0, -1.0]);
}

#[test]
fn build_info_applies_canvas_brand_compatibility_and_version_formatting() {
    use build_info::*;
    use util::JarManifests;

    let manifest = JarManifests::main_attributes(b"Manifest-Version: 1.0\r\nBuild-Number: 42\r\nGit-Commit: abcdef\r\nGit-Branch: feat\r\n ure\r\nBuild-Time: 2026-12-14T01:30:00.123456-02:00\r\n\r\nName: example").unwrap();
    let time = BuildTime::parse("2026-01-01T00:00:00Z").unwrap();
    let info = ServerBuildInfo::from_manifest(&manifest, time.clone()).unwrap();
    assert_eq!(info.brand_name, "Canvas");
    for brand in [BRAND_CANVAS_ID, BRAND_FOLIA_ID, BRAND_PAPER_ID] {
        assert!(info.is_brand_compatible(&key(brand)));
    }
    assert!(!info.is_brand_compatible(&key("other:brand")));
    assert_eq!(info.as_string(Representation::Simple), "26.3-42-abcdef");
    assert_eq!(
        info.as_string(Representation::Full),
        "26.3-42-feature@abcdef (2026-12-14T03:30:00Z)"
    );
    let dev = ServerBuildInfo::from_manifest(
        &BTreeMap::from([("Git-Branch".into(), "local".into())]),
        time,
    )
    .unwrap();
    assert_eq!(dev.as_string(Representation::Simple), "26.3-DEV-");
    assert_eq!(
        dev.as_string(Representation::Full),
        "26.3-DEV-local (2026-01-01T00:00:00Z)"
    );
    assert!(BuildTime::parse("2026-02-29T00:00:00Z").is_err());
}

#[test]
fn persistence_uses_typed_keys_and_nbt_modified_utf8() {
    use persistence::*;

    let typed = PersistentDataKey::of(key("test:value"), Primitive::<String>::new());
    let wrong = PersistentDataKey::of(typed.key.clone(), Primitive::<i32>::new());
    let mut data = Compound::new();
    set_value(&mut data, &typed, "\0🙂".into());
    let view = PersistentDataContainerView::new(&data);
    assert!(view.has_type(&typed));
    assert!(!view.has_type(&wrong));
    assert_eq!(view.get(&wrong), Err(Error::TypeMismatch));
    assert_eq!(view.get(&typed).unwrap(), Some("\0🙂".into()));
    let bytes = view.serialize_to_bytes().unwrap();
    assert_eq!(&bytes[..4], &[10, 0, 0, 8]);
    assert_eq!(
        &bytes[16..],
        &[0, 8, 0xc0, 0x80, 0xed, 0xa0, 0xbd, 0xed, 0xb9, 0x82, 0]
    );
    let mut target = BTreeMap::from([(typed.key.to_string(), Tag::Int(5))]);
    view.copy_to(&mut target, false);
    assert_eq!(target[&typed.key.to_string()], Tag::Int(5));
    view.copy_to(&mut target, true);
    assert_eq!(
        PersistentDataContainerView::new(&target).primitive_storage_type(&typed.key),
        Some(StorageType::String)
    );
}

#[test]
fn persistent_data_serializes_oversized_strings_with_vanilla_fallback() {
    use persistence::*;
    let data = BTreeMap::from([(String::from("a:b"), Tag::String("X".repeat(65_536)))]);
    let bytes = PersistentDataContainerView::new(&data)
        .serialize_to_bytes()
        .unwrap();
    assert_eq!(bytes, [10, 0, 0, 8, 0, 3, b'a', b':', b'b', 0, 0, 0]);
}

#[test]
fn tags_keep_order_and_validate_post_flatten_values_before_updating() {
    use tag::*;

    let tag = key("example:tag");
    let value = key("example:value");
    let mut pre = PreFlattenTagRegistrar::new(key("block"), BTreeMap::new());
    let optional = TagEntry::tag(tag.clone(), false);
    assert_eq!(
        pre.add_to_tag(tag.clone(), [optional.clone()]),
        Err(TagError::OutsideLifecycle)
    );
    pre.set_owner(Some("plugin".into()));
    let required = TagEntry::value_entry(value.clone(), true);
    pre.set_tag(tag.clone(), [optional.clone()]).unwrap();
    pre.add_to_tag(tag.clone(), [required.clone()]).unwrap();
    assert_eq!(pre.get_tag(&tag).unwrap(), [optional, required]);

    let mut post = PostFlattenTagRegistrar::new(
        key("block"),
        BTreeMap::new(),
        BTreeSet::from([value.clone()]),
    );
    post.set_tag(tag.clone(), [value.clone()]).unwrap();
    assert_eq!(
        post.set_tag(tag.clone(), [key("example:missing")]),
        Err(TagError::MissingValue(key("example:missing")))
    );
    assert_eq!(post.get_tag(&tag).unwrap(), &[value]);
}

#[test]
fn transforming_list_cursor_preserves_backing_order_and_mutation() {
    use util::TransformingRandomAccessList;

    let mut backing = vec![1, 2, 3];
    let mut list =
        TransformingRandomAccessList::new(&mut backing, |value| value * 10, |value| value / 10);
    let mut cursor = list.list_iterator(1).unwrap();
    assert_eq!(cursor.previous(), Some(10));
    assert_eq!(cursor.set(40), Some(10));
    assert_eq!(cursor.next(), Some(40));
    cursor.add(50).unwrap();
    assert_eq!(cursor.next(), Some(20));
    assert_eq!(cursor.remove(), Some(20));
    assert_eq!(list.iter().collect::<Vec<_>>(), [40, 50, 30]);
    assert_eq!(backing, [4, 5, 3]);
}

#[test]
fn async_run_now_finishes_and_dropping_the_scheduler_cancels_timers() {
    use threadedregions::scheduler::*;

    let scheduler = AsyncScheduler::default();
    let plugin = Plugin::new("plugin");
    let (send, receive) = mpsc::channel();
    let now = scheduler
        .run_now(&plugin, move |task| {
            send.send((task.execution_state(), task.cancel())).unwrap();
        })
        .unwrap();
    assert_eq!(
        receive.recv_timeout(Duration::from_secs(2)).unwrap(),
        (ExecutionState::Running, CancelledState::Running)
    );
    let deferred = scheduler
        .run_delayed(&plugin, |_| {}, i64::MAX, TimeUnit::Milliseconds)
        .unwrap();
    drop(scheduler);
    assert_eq!(deferred.cancel(), CancelledState::CancelledAlready);
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while now.execution_state() == ExecutionState::Running && std::time::Instant::now() < deadline {
        thread::yield_now();
    }
    assert_eq!(now.execution_state(), ExecutionState::Finished);
}

#[test]
fn tick_units_use_java_millisecond_truncation_then_floor_division() {
    use util::Tick;

    assert_eq!(Tick::DURATION, Duration::from_millis(50));
    assert_eq!(Tick::INSTANCE.from_duration_nanos(-1), Some(0));
    assert_eq!(Tick::INSTANCE.from_duration_nanos(-1_000_000), Some(-1));
    assert_eq!(Tick::INSTANCE.from_duration_nanos(-50_999_999), Some(-1));
    assert_eq!(Tick::INSTANCE.from_duration_nanos(-51_000_000), Some(-2));
    assert_eq!(Tick::INSTANCE.from_duration_nanos(Tick::of(i64::MAX)), None);
}

#[test]
fn region_drain_defers_work_submitted_by_another_thread_until_the_next_tick() {
    use threadedregions::scheduler::*;

    let mut driver = TickDriver::default();
    let scheduler = driver.region_scheduler();
    let plugin = Plugin::new("plugin");
    let chunk = ChunkTarget {
        world: key("overworld"),
        x: 2,
        z: 9,
    };
    driver.set_chunk_owner(chunk.clone(), Some(RegionId(5)));
    let (send_arrival, arrive) = mpsc::channel();
    let (release, hold) = mpsc::channel();
    scheduler
        .execute(&plugin, chunk.clone(), move || {
            send_arrival.send(()).unwrap();
            hold.recv_timeout(Duration::from_secs(3)).unwrap();
        })
        .unwrap();
    let (send_task, receive_task) = mpsc::channel();
    let task = thread::scope(|scope| {
        let tick = scope.spawn(|| driver.tick_region(RegionId(5)).unwrap());
        arrive.recv_timeout(Duration::from_secs(2)).unwrap();
        let task = scheduler
            .run(&plugin, chunk, move |_| send_task.send(()).unwrap())
            .unwrap();
        release.send(()).unwrap();
        tick.join().unwrap();
        task
    });
    assert_eq!(task.execution_state(), ExecutionState::Idle);
    assert!(receive_task.try_recv().is_err());
    driver.tick_region(RegionId(5)).unwrap();
    assert_eq!(receive_task.try_recv(), Ok(()));
    assert_eq!(task.execution_state(), ExecutionState::Finished);
}
