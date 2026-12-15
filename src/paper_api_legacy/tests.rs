use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

use super::{
    Location, Uuid,
    aikar_util::{Counter, JsonUtil, JsonValue, LoadingIntMap, LoadingMap, MruMapCache},
    client::*,
    goals::*,
    materials::*,
    names::{KeyError, NamespacedKey, NamespacedTag},
    particle::*,
    profile::*,
    services::{LootRefillState, QueuedChangesMapLong2Object, RelootPolicy},
    spigot::*,
    timings::*,
    vanilla_goals,
};

#[test]
fn goal_keys_validate_resource_names_and_include_the_bukkit_class() {
    let wolf = GoalKey::parse("org.bukkit.entity.Wolf", "test:look/around").unwrap();
    assert_ne!(
        wolf,
        GoalKey::parse("org.bukkit.entity.Mob", "test:look/around").unwrap()
    );
    assert_eq!(wolf.key().to_string(), "test:look/around");
    assert_eq!(
        GoalKey::parse("Wolf", "Test:look"),
        Err(GoalKeyError::Key(KeyError::Namespace))
    );
    assert_eq!(
        GoalKey::parse("Wolf", "test:"),
        Err(GoalKeyError::Key(KeyError::Value))
    );
    assert_eq!(
        GoalKey::parse("Wolf", &"a".repeat(32_768)),
        Err(GoalKeyError::Key(KeyError::Length))
    );
    assert_eq!(
        GoalKey::parse("Wolf[]", "test:look"),
        Err(GoalKeyError::EntityClass)
    );
    let wolf_beg = vanilla_goals::WOLF_BEG;
    assert_eq!(wolf_beg.entity_class(), "org.bukkit.entity.Wolf");
    assert_eq!(wolf_beg.key().to_string(), "minecraft:wolf_beg");
    assert_eq!(vanilla_goals::ALL.len(), 193);
    assert_eq!(
        NamespacedTag::for_plugin("MyPlugin", "A/B")
            .unwrap()
            .to_string(),
        "#myplugin:a/b"
    );
    assert!(NamespacedTag::new("x", &"a".repeat(252)).is_ok());
    assert_eq!(
        NamespacedTag::new("x", &"a".repeat(253)),
        Err(KeyError::Length)
    );
}

struct TestGoal {
    key: GoalKey,
    flags: GoalTypes,
    activate: Rc<Cell<bool>>,
    interruptible: bool,
    log: Rc<RefCell<Vec<String>>>,
}

impl TestGoal {
    fn new(name: &str, flags: GoalTypes, active: bool, log: &Rc<RefCell<Vec<String>>>) -> Self {
        Self {
            key: GoalKey::parse("Mob", name).unwrap(),
            flags,
            activate: Rc::new(Cell::new(active)),
            interruptible: true,
            log: Rc::clone(log),
        }
    }
    fn log(&self, action: &str) {
        self.log
            .borrow_mut()
            .push(format!("{} {action}", self.key.key()));
    }
}

impl Goal for TestGoal {
    fn key(&self) -> &GoalKey {
        &self.key
    }
    fn types(&self) -> GoalTypes {
        self.flags
    }
    fn should_activate(&mut self) -> bool {
        self.activate.get()
    }
    fn start(&mut self) {
        self.log("start");
    }
    fn stop(&mut self) {
        self.log("stop");
    }
    fn tick(&mut self) {
        self.log("tick");
    }
    fn is_interruptible(&self) -> bool {
        self.interruptible
    }
}

#[test]
fn mob_goals_preempt_only_for_strict_priority_and_tick_in_selector_order() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut mob = MobGoals::default();
    mob.add_goal(
        5,
        TestGoal::new("test:first", GoalTypes::MOVE | GoalTypes::LOOK, true, &log),
    );
    mob.add_goal(5, TestGoal::new("test:equal", GoalTypes::MOVE, true, &log));
    let high = TestGoal::new("test:high", GoalTypes::LOOK, false, &log);
    let activate = Rc::clone(&high.activate);
    let high_id = mob.add_goal(4, high);
    mob.add_goal(
        1,
        TestGoal::new(
            "test:target",
            GoalTypes::TARGET | GoalTypes::LOOK,
            true,
            &log,
        ),
    );
    mob.tick();
    assert_eq!(
        &*log.borrow(),
        &[
            "test:target start",
            "test:target tick",
            "test:first start",
            "test:first tick"
        ]
    );
    log.borrow_mut().clear();
    activate.set(true);
    mob.tick();
    assert_eq!(
        &*log.borrow(),
        &[
            "test:target tick",
            "test:first stop",
            "test:high start",
            "test:high tick"
        ]
    );
    assert_eq!(mob.get_running_goals_of_type(GoalType::Look).count(), 1);
    assert_eq!(mob.get_running_goals_of_type(GoalType::Target).count(), 1);
    assert!(mob.remove_goal(high_id));
    assert_eq!(mob.remove_goals_of_type(GoalType::Move), 2);
}

#[test]
fn mob_goals_noninterruptible_flagless_and_disabled_controls() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut mob = MobGoals::default();
    let mut fixed = TestGoal::new("test:fixed", GoalTypes::MOVE, true, &log);
    fixed.interruptible = false;
    mob.add_goal(50, fixed);
    mob.add_goal(-1, TestGoal::new("test:fast", GoalTypes::MOVE, true, &log));
    let no_flag = TestGoal::new("test:flagless", GoalTypes::NONE, true, &log);
    let key = no_flag.key.clone();
    mob.add_goal(i32::MAX, no_flag);
    mob.add_goal(
        i32::MAX,
        TestGoal::new("test:look", GoalTypes::LOOK, true, &log),
    );
    mob.tick();
    assert!(mob.has_goal(&key));
    assert_eq!(
        mob.get_running_goals_of_type(GoalType::UnknownBehavior)
            .count(),
        1
    );
    assert_eq!(
        mob.get_running_goals_without(GoalType::UnknownBehavior)
            .count(),
        1
    );
    assert_eq!(
        mob.get_all_goals_without(GoalType::UnknownBehavior).count(),
        3
    );
    assert_eq!(mob.get_running_goals_of_type(GoalType::Look).count(), 0);
    mob.set_control_flag(false, GoalType::Move, false);
    mob.tick();
    assert_eq!(mob.get_running_goals_of_type(GoalType::Move).count(), 0);
    assert_eq!(mob.remove_by_key(&key), 1);
}

#[derive(Default)]
struct TestWorld {
    dispatches: Vec<(i32, Option<Vec<u8>>, RandomizationType)>,
}

impl ParticleWorld<u8, u8> for TestWorld {
    fn players(&self, world: &u8) -> Vec<(u8, [f64; 3])> {
        if *world == 0 {
            vec![(1, [3., 0., 4.]), (2, [4., 4., 4.]), (3, [0., 2., 0.])]
        } else {
            Vec::new()
        }
    }
    fn spawn_particle(&mut self, request: ParticleRequest<'_, u8, u8>) {
        self.dispatches.push((
            request.count,
            request.receivers.map(<[_]>::to_vec),
            request.randomization,
        ));
    }
}

#[test]
fn particle_builder_defaults_receivers_and_bounds() {
    let mut world = TestWorld::default();
    let mut builder = ParticleBuilder::new(Particle::FLAME);
    assert_eq!(builder.count(), 1);
    assert_eq!(builder.offset(), [0.; 3]);
    assert_eq!(builder.speed(), [1.; 3]);
    assert!(builder.force());
    assert!(matches!(
        builder.spawn(&mut world),
        Err(ParticleError::MissingLocation)
    ));
    builder.set_location(Location::new(0, [0.; 3]));
    assert!(builder.has_receivers(&world));
    builder
        .select_receivers(&world, ReceiverRange::Sphere(5))
        .unwrap();
    assert_eq!(builder.receivers(), Some(&[1, 3][..]));
    builder
        .select_receivers(
            &world,
            ReceiverRange::Cylinder {
                horizontal: 5,
                vertical: 1,
            },
        )
        .unwrap();
    assert_eq!(builder.receivers(), Some(&[1][..]));
    builder
        .select_receivers(&world, ReceiverRange::Box([5; 3]))
        .unwrap();
    assert_eq!(builder.receivers(), Some(&[1, 2, 3][..]));
    assert!(matches!(
        builder.select_receivers(&world, ReceiverRange::Sphere(-1)),
        Err(ParticleError::Radius)
    ));
    assert!(matches!(builder.set_count(-1), Err(ParticleError::Count)));
    assert!(matches!(
        builder.set_offset([f64::MAX, 0., 0.]),
        Err(ParticleError::Offset)
    ));
    builder.set_offset([-0.1, 0.2, 0.3]).unwrap();
    builder
        .set_count(0)
        .unwrap()
        .set_extra(0.5)
        .unwrap()
        .set_randomization_type(RandomizationType::AlternativeWithSpeed);
    let mut cloned = builder.clone();
    cloned.receivers_mut().unwrap().clear();
    assert!(!cloned.has_receivers(&world));
    assert!(builder.has_receivers(&world));
    assert_eq!(builder.speed(), [0.5; 3]);
    cloned.spawn(&mut world).unwrap();
    builder.all_players().spawn(&mut world).unwrap();
    assert_eq!(
        world.dispatches,
        [
            (0, Some(vec![]), RandomizationType::AlternativeWithSpeed),
            (0, None, RandomizationType::AlternativeWithSpeed)
        ]
    );
}

#[test]
fn particle_color_helpers_match_payload_types_and_clear_dust() {
    let mut builder = ParticleBuilder::<u8, u8>::new(Particle::DUST);
    let color = Color::packed(0x0012_3456);
    builder.set_location(Location::new(0, [0.; 3]));
    assert!(matches!(builder.request(), Err(ParticleError::MissingData)));
    assert!(matches!(
        builder.color_with_value(Some(color), 4.1),
        Err(ParticleError::DustSize)
    ));
    builder.color(Some(color)).unwrap();
    assert!(matches!(
        builder.data(),
        Some(ParticleData::Dust {
            color: Color(0xff12_3456),
            size: 1.0
        })
    ));
    assert!(builder.request().is_ok());
    builder.set_particle(Particle::DUST_COLOR_TRANSITION);
    assert!(matches!(builder.request(), Err(ParticleError::DataType)));
    builder
        .color_transition(color, Color::argb(0, 5, 6, 7), 4.)
        .unwrap();
    assert!(builder.request().is_ok());
    builder.color(None).unwrap();
    assert!(builder.data().is_none());
    builder
        .set_particle(Particle::INSTANT_EFFECT)
        .color_with_value(Some(color), 0.75)
        .unwrap();
    assert!(matches!(
        builder.data(),
        Some(ParticleData::Spell { power: 0.75, .. })
    ));
    builder
        .set_particle(Particle::ENTITY_EFFECT)
        .color(Some(color))
        .unwrap();
    assert!(matches!(builder.data(), Some(ParticleData::Color(_))));
}

fn strings(values: &[&str]) -> BTreeSet<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}

#[derive(Default)]
struct TestMaterials {
    names: BTreeSet<String>,
    tags: BTreeMap<(TagRegistry, NamespacedKey), BTreeSet<String>>,
}

impl MaterialRegistry for TestMaterials {
    fn materials(&self) -> &BTreeSet<String> {
        &self.names
    }
    fn resolve_tag(&self, registry: TagRegistry, key: &NamespacedKey) -> Option<&BTreeSet<String>> {
        self.tags.get(&(registry, key.clone()))
    }
}

#[test]
fn material_add_not_and_contains_follow_global_predicate_rules() {
    let all = [
        "OAK_LOG",
        "BIRCH_LOG",
        "OAK_PLANKS",
        "LEGACY_LOG",
        "LEGACY_WOOD",
    ];
    let mut tag = MaterialSetTag::new("test:wood".parse().unwrap(), ["LEGACY_LOG".to_owned()]);
    tag.contains(all, "LOG")
        .unwrap()
        .starts_with(all, "OAK_")
        .unwrap();
    assert_eq!(
        tag.values(),
        &strings(&["OAK_LOG", "BIRCH_LOG", "OAK_PLANKS", "LEGACY_LOG"])
    );
    tag.not_ends_with("LOG").unwrap();
    assert!(tag.is_tagged("LEGACY_LOG"));
    tag.not(["LEGACY_LOG"]).unwrap();
    assert_eq!(tag.values(), &strings(&["OAK_PLANKS"]));
    tag.lock();
    assert!(matches!(
        tag.add(["BIRCH_LOG".to_owned()]),
        Err(TagError::Locked)
    ));
    assert!(matches!(tag.not(["OAK_PLANKS"]), Err(TagError::Locked)));
    let mut from_filter = MaterialSetTag::from_filter("test:all".parse().unwrap(), all, |_| true);
    assert!(from_filter.is_tagged("LEGACY_WOOD"));
    assert!(from_filter.ensure_size(3).is_ok());
    from_filter.not_tag(&tag).unwrap();
    assert!(!from_filter.is_tagged("OAK_PLANKS"));
}

#[test]
fn material_tags_resolve_live_registry_tags_and_report_bad_inputs() {
    let mut registry = TestMaterials::default();
    assert!(matches!(
        MaterialTags::ARROWS.resolve(&registry),
        Err(TagError::MissingVanillaTag {
            registry: TagRegistry::Item,
            ..
        })
    ));
    registry.tags.insert(
        (TagRegistry::Item, "arrows".parse().unwrap()),
        strings(&["ARROW", "SPECTRAL_ARROW"]),
    );
    let arrow_tag = MaterialTags::ARROWS.resolve(&registry).unwrap();
    assert!(arrow_tag.is_locked());
    assert_eq!(arrow_tag.key().to_string(), "paper:arrows_settag");
    assert!(arrow_tag.is_tagged("SPECTRAL_ARROW"));
    assert!(matches!(
        MaterialTags::TORCH.resolve(&registry),
        Err(TagError::MissingMaterial(_))
    ));
    assert!(matches!(
        MaterialTags::BUCKETS.resolve(&registry),
        Err(TagError::Size {
            expected: 12,
            actual: 0
        })
    ));
    registry.names = strings(&[
        "TORCH",
        "WALL_TORCH",
        "REDSTONE_TORCH",
        "REDSTONE_WALL_TORCH",
        "SOUL_TORCH",
        "SOUL_WALL_TORCH",
        "COPPER_TORCH",
        "COPPER_WALL_TORCH",
    ]);
    assert_eq!(
        MaterialTags::TORCHES.resolve(&registry).unwrap().values(),
        &registry.names
    );
    assert_eq!(MaterialTags::ALL.len(), 98);
}

#[derive(Default)]
struct TestProfiles {
    online: bool,
    by_name: Option<PlayerProfile>,
    fetched: Option<PlayerProfile>,
    fetches: Vec<Uuid>,
    saved: Vec<PlayerProfile>,
}

impl ProfileResolver for TestProfiles {
    fn online_mode(&self) -> bool {
        self.online
    }
    fn offline_id(&self, _name: &str) -> Uuid {
        [9; 16]
    }
    fn filled_by_name(&self, _name: &str) -> Option<PlayerProfile> {
        self.by_name.clone()
    }
    fn filled_by_id(&self, _id: Uuid) -> Option<PlayerProfile> {
        None
    }
    fn identity_by_name(&mut self, _name: &str) -> Option<PlayerProfile> {
        None
    }
    fn identity_by_id(&mut self, _id: Uuid) -> Option<PlayerProfile> {
        None
    }
    fn fetch_signed(&mut self, id: Uuid) -> Option<PlayerProfile> {
        self.fetches.push(id);
        self.fetched.clone()
    }
    fn cache_filled(&mut self, profile: PlayerProfile) {
        self.saved.push(profile);
    }
}

#[test]
fn profile_property_replacement_utf16_limits_and_head_contents() {
    assert_eq!(
        ProfileProperty::new("🟩".repeat(33), "", None),
        Err(ProfileError::PropertyName)
    );
    assert_eq!(
        ProfileProperty::new("x", "a".repeat(32768), None),
        Err(ProfileError::PropertyValue)
    );
    assert_eq!(
        ProfileProperty::new("x", "", Some("a".repeat(1025))),
        Err(ProfileError::Signature)
    );
    let mut profile = PlayerProfile::new(Some([1; 16]), Some("Example".into())).unwrap();
    assert!(matches!(profile.player_head(), PlayerHead::Id(_)));
    let unsigned = ProfileProperty::new("textures", "one", None).unwrap();
    profile.set_property(unsigned.clone()).unwrap();
    profile
        .set_property(ProfileProperty::new("textures", "two", Some("signature".into())).unwrap())
        .unwrap();
    assert_eq!(profile.properties().len(), 1);
    assert!(profile.textures().unwrap().is_signed());
    assert!(matches!(profile.player_head(), PlayerHead::Profile(_)));
    assert!(profile.remove_properties([&unsigned]));
    assert!(!profile.has_textures());
    assert_eq!(
        profile.set_name(Some("invalid name".into())),
        Err(ProfileError::InvalidName)
    );
    assert_eq!(profile.name(), Some("Example"));
}

#[test]
fn profile_completes_from_cache_and_updates_a_copy_through_session_service() {
    let input = PlayerProfile::new(None, Some("user".into())).unwrap();
    let cached = PlayerProfile::new(Some([2; 16]), Some("User".into())).unwrap();
    let mut signed = cached.clone();
    signed
        .set_property(
            ProfileProperty::new("textures", "signed-data", Some("signature".into())).unwrap(),
        )
        .unwrap();
    let mut resolver = TestProfiles {
        online: true,
        by_name: Some(cached),
        fetched: Some(signed),
        ..TestProfiles::default()
    };
    let result = input.update(&mut resolver).unwrap();
    assert_eq!(input.id(), None);
    assert_eq!(result.id(), Some([2; 16]));
    assert_eq!(result.name(), Some("User"));
    assert!(result.has_textures());
    assert_eq!(resolver.fetches, [[2; 16]]);
    assert_eq!(resolver.saved, [result]);
    let mut offline = input.clone();
    assert!(offline.complete_with(true, false, &mut resolver).unwrap());
    assert_eq!(offline.id(), Some([9; 16]));
}

#[test]
fn skin_parts_mask_all_seven_flags_preserving_other_raw_bits() {
    let all = [
        SkinPart::Cape,
        SkinPart::Jacket,
        SkinPart::LeftSleeve,
        SkinPart::RightSleeve,
        SkinPart::LeftPantsLeg,
        SkinPart::RightPantsLeg,
        SkinPart::Hat,
    ];
    for raw in 0..=255 {
        let parts = PaperSkinParts::new(raw | 0x100);
        let mut other = parts.mutable_copy();
        for (index, part) in all.into_iter().enumerate() {
            let enabled = raw & (1 << index) != 0;
            assert_eq!(parts.enabled(part), enabled);
            other.set_enabled(part, !enabled);
        }
        assert_eq!(
            other.immutable_copy().raw(),
            (raw | 0x100) ^ PaperSkinParts::MASK
        );
    }
}

#[test]
fn client_options_are_typed_and_title_defaults_are_legacy_ticks() {
    let prefs = ClientOptions {
        skin_parts: PaperSkinParts::new(127),
        chat_colors_enabled: true,
        chat_visibility: ChatVisibility::System,
        locale: "en_us".into(),
        main_hand: MainHand::Right,
        view_distance: 12,
        text_filtering_enabled: false,
        allow_server_listings: true,
        particle_visibility: ParticleVisibility::Minimal,
    };
    assert_eq!(*prefs.get(VIEW_DISTANCE), 12_i32);
    assert!(*prefs.get(ALLOW_SERVER_LISTINGS));
    assert_eq!(prefs.get(LOCALE), "en_us");
    assert_eq!(
        prefs.get(CHAT_VISIBILITY).translation_key(),
        Some("options.chat.visibility.system")
    );
    assert_eq!(
        prefs.get(PARTICLE_VISIBILITY).translation_key(),
        "options.particles.minimal"
    );
    assert_eq!(
        ChatVisibility::by_name("unknown")
            .unwrap()
            .translation_key(),
        None
    );
    assert!(matches!(
        Title::<String>::builder().build(),
        Err(TitleError::MissingTitle)
    ));
    let title = Title::builder().title(vec!["Hello"]).build().unwrap();
    assert_eq!((title.fade_in, title.stay, title.fade_out), (20, 200, 20));
}

#[derive(Clone, Default)]
struct Audience {
    messages: Rc<RefCell<Vec<String>>>,
    done: Rc<Cell<usize>>,
}

impl TimingsAudience for Audience {
    fn send_message(&mut self, message: &str) {
        self.messages.borrow_mut().push(message.to_owned());
    }
    fn report_done(&mut self) {
        self.done.set(self.done.get() + 1);
    }
}

#[test]
fn timings_remain_inert_and_legacy_command_reports_deprecation() {
    let mut timings = Timings::default();
    timings.set_enabled(true);
    timings.set_verbose_enabled(true);
    assert!(!timings.is_enabled());
    assert!(timings.is_verbose_enabled());
    assert!(
        Timings::NULL_HANDLER
            .start_timing()
            .timing_handler()
            .is_none()
    );
    let handler = timings.of("Plugin", "## work", |warning| {
        assert!(warning.contains("deprecated"))
    });
    let cached = timings.of_with_group("Plugin", "## work", None);
    assert_eq!(handler.id(), cached.id());
    assert!(!handler.start_timing().is_enabled());
    assert_eq!(
        UnsafeTimingHandler(handler).start_timing(false).err(),
        Some(AsyncTimingError)
    );
    let mut audience = Audience::default();
    assert!(TimingsCommand::execute(false, &mut audience, &["on"]));
    assert!(audience.messages.borrow().is_empty());
    assert!(TimingsCommand::execute(true, &mut audience, &["on"]));
    assert_eq!(&*audience.messages.borrow(), &[DEPRECATION_MESSAGE]);
    assert_eq!(
        TimingsCommand::tab_complete(&["VERB"]),
        ["verbon", "verboff"]
    );
    let mut listener = TimingsReportListener::new(vec![Box::new(audience.clone())], None)
        .ok()
        .unwrap();
    listener.send_message("hello");
    listener.done(Some("https://example.org/report".into()));
    assert_eq!(listener.timings_url(), Some("https://example.org/report"));
    assert_eq!(audience.done.get(), 1);
}

#[test]
fn timing_windows_clamp_and_evict_without_integer_overflow() {
    let mut timings = Timings::default();
    assert_eq!(timings.history_length(), -1);
    timings.set_history_length(i32::MAX);
    assert_eq!(timings.history_interval(), 1_200);
    assert_eq!(timings.history_length(), 14_400);
    for started_seconds in 0..14 {
        timings.manager.push_history(TimingHistory {
            started_seconds,
            ..TimingHistory::default()
        });
    }
    assert_eq!(timings.manager.history().len(), 12);
    assert_eq!(timings.manager.history()[0].started_seconds, 2);
    timings.set_history_length(0);
    assert_eq!(timings.manager.history()[0].started_seconds, 13);
    timings.set_history_interval(i32::MAX);
    assert_eq!(timings.history_length(), i32::MAX);
    assert_eq!(timings.manager.history().len(), 1);
    timings.reset();
    timings
        .manager
        .full_server_tick()
        .start_timing(&mut timings);
    assert!(timings.manager.history().is_empty());
}

#[test]
fn timing_records_aggregate_nested_group_and_lag_data() {
    let mut timings = Timings::default();
    let root = timings
        .manager
        .handler(TimingIdentifier::new(None, "root"), None);
    let child = timings.of("Plugin", "child", |_| ());
    let mut recorder = TimingRecorder::new(false);
    recorder.register(&timings.manager);
    for (handler, time) in [(&root, 0), (&child, 10), (&child, 15)] {
        assert!(recorder.start(handler, time, true));
    }
    assert!(recorder.stop(&child, 20, true));
    assert!(recorder.stop(&child, 30, true));
    assert!(recorder.stop(&root, 40, true));
    recorder.process_tick(true);
    let entries: BTreeMap<_, _> = recorder.entries().map(|entry| (entry.id, entry)).collect();
    let data = &entries[&child.id()].data;
    assert_eq!(
        (
            data.count,
            data.total_nanos,
            data.lag_count,
            data.lag_total_nanos
        ),
        (1, 20, 1, 20)
    );
    assert_eq!(entries[&root.id()].children[&child.id()].total_nanos, 20);
    let plugin_total = timings.manager.plugin_group();
    assert_eq!(entries[&plugin_total.id()].data.total_nanos, 20);
    let mut frame = TimingHistory {
        entries: entries.into_values().collect(),
        ..TimingHistory::default()
    };
    frame.region_mut(1, [-1, 33]).entity_counts.insert(0, 5);
    assert!(frame.worlds[&1].contains_key(&[-32, 32]));
    assert!(
        matches!(frame.export().get("h"), Some(JsonValue::Array(entries)) if entries.len() == 4)
    );
}

#[test]
fn spigot_events_dispatch_in_priority_order_and_force_dismounts() {
    let mut handlers = SpigotEventHandlers::<u64, u64, String>::default();
    let highest = handlers.mount.register(EventPriority::Highest, |event| {
        assert!(event.is_cancelled());
        event.set_cancelled(false);
    });
    handlers
        .mount
        .register(EventPriority::Lowest, |event| event.set_cancelled(true));
    let mut mount = EntityMountEvent::new(1, 2);
    handlers.mount.dispatch(&mut mount);
    assert!(!mount.is_cancelled());
    assert!(handlers.mount.unregister(highest));
    handlers.mount.dispatch(&mut mount);
    assert!(mount.is_cancelled());
    handlers
        .dismount
        .register(EventPriority::Normal, |event| event.set_cancelled(true));
    let mut forced = EntityDismountEvent::with_cancellable(1, 2, false);
    handlers.dismount.dispatch(&mut forced);
    assert!(!forced.is_cancelled());
    let mut ordinary = EntityDismountEvent::new(1, 2);
    handlers.dismount.dispatch(&mut ordinary);
    assert!(ordinary.is_cancelled());
    let mut new_location = Location::new("other".to_owned(), [1., 2., 3.]);
    let mut spawn = PlayerSpawnLocationEvent::new(1, Location::new("world".to_owned(), [0.; 3]));
    spawn.set_spawn_location(&new_location);
    new_location.position[0] = 7.;
    assert_eq!(spawn.spawn_location().position, [1., 2., 3.]);
}

#[test]
fn spigot_config_migrates_legacy_values_and_timing_handler_keeps_identity() {
    let mut values = ConfigValues::from([
        ("config-version".into(), ConfigValue::Integer(3)),
        ("settings.bungeecord".into(), ConfigValue::Bool(true)),
        ("commands.tab-complete".into(), ConfigValue::Bool(false)),
        ("settings.sample-count".into(), ConfigValue::Integer(-4)),
        (
            "messages.restart".into(),
            ConfigValue::Text("&ARestarting\\nsoon".into()),
        ),
        (
            "replace-commands".into(),
            ConfigValue::Strings(vec!["summon".into()]),
        ),
    ]);
    let config = SpigotConfig::load(&mut values, |_| false);
    assert_eq!(values["config-version"], ConfigValue::Integer(13));
    assert!(!config.bungee);
    assert_eq!(config.tab_complete, -1);
    assert_eq!(config.player_sample, 0);
    assert_eq!(config.restart_message, "§aRestarting\nsoon");
    assert_eq!(config.replace_commands, strings(&["summon"]));
    assert_eq!(SpigotConfig::COMMANDS, &[("Spigot", "spigot")]);
    let mut manager = TimingsManager::default();
    let handler = CustomTimingsHandler::new("legacy", &mut manager, |nag| {
        assert!(nag.contains("Deprecated"))
    });
    handler.start_timing();
    handler.stop_timing();
    let other = CustomTimingsHandler::new("legacy", &mut manager, |_| ());
    assert_eq!(handler.handler().id(), other.handler().id());
    assert!(!handler.handler().is_enabled());
}

#[test]
fn utility_collections_and_refill_state_preserve_snapshots_and_order() {
    let mut counter = Counter::default();
    assert_eq!(counter.increment("x", 2), 2);
    assert_eq!(counter.decrement("x", 5), -3);
    let mut integers = LoadingIntMap::new(|id| (id >= 0).then_some(id + 1));
    *integers.get(2).unwrap() = 4;
    assert_eq!(integers.get(2), Some(&mut 4));
    assert!(integers.get(-1).is_none());
    assert!(!integers.values().contains_key(&-1));
    let mut loading = LoadingMap::with_capacity(2, |key: &u32| Some(key + 1));
    assert_eq!(loading.get(&8), Some(&9));
    let mut cache = MruMapCache::new(Default::default());
    cache.insert(1, std::sync::Arc::new(2));
    assert_eq!(*cache.get(&1).unwrap(), 2);
    cache.remove(&1);
    assert!(cache.get(&1).is_none());
    let obj = JsonUtil::create_object([
        JsonUtil::pair("b", JsonValue::Null),
        JsonUtil::pair("a", JsonValue::Integer(1)),
        JsonUtil::pair("b", JsonValue::Integer(2)),
    ]);
    assert_eq!(obj.entries()[0], JsonUtil::pair("b", JsonValue::Integer(2)));

    let mut maps = QueuedChangesMapLong2Object::default();
    let before = maps.visible();
    maps.queue_update(5, "value");
    assert_eq!(maps.updating().get(5), Some(&"value"));
    assert!(before.is_empty());
    assert!(maps.perform_updates());
    let snapshot = maps.visible();
    maps.queue_remove(5);
    assert!(maps.perform_updates());
    assert!(!maps.perform_updates());
    assert!(maps.visible().is_empty());
    assert_eq!(snapshot.get(5), Some(&"value"));

    let mut loot = LootRefillState::default();
    let player = [0; 16];
    assert!(!loot.set_has_player_looted(player, true, 1));
    assert!(loot.set_has_player_looted(player, true, 2));
    assert_eq!(loot.last_looted(player), Some(1));
    assert!(!loot.can_player_loot(player, RelootPolicy::AfterMillis(3), 4));
    assert!(loot.can_player_loot(player, RelootPolicy::AfterMillis(3), 5));
    loot.set_last_filled(10);
    assert_eq!(loot.set_next_refill(20), -1);
    assert!(loot.has_pending_refill());
    assert_eq!(loot.set_next_refill(i64::MIN), 20);
    assert!(!loot.has_pending_refill());
}

#[test]
fn queued_map_reader_sees_complete_batches_in_insertion_order() {
    let mut map = QueuedChangesMapLong2Object::default();
    let reader = map.reader();
    map.queue_update(9, "first");
    map.queue_update(3, "second");
    map.queue_remove(9);
    map.queue_update(9, "replacement");
    assert!(reader.snapshot().is_empty());
    map.perform_updates();
    let snapshot = std::thread::spawn(move || reader.snapshot())
        .join()
        .unwrap();
    assert_eq!(
        snapshot.values().copied().collect::<Vec<_>>(),
        ["replacement", "second"]
    );
    assert_eq!(
        map.updating().values().copied().collect::<Vec<_>>(),
        ["second", "replacement"]
    );
}

#[test]
fn spark_command_delegates_arguments_only_when_profiler_is_enabled() {
    #[derive(Default)]
    struct Spark {
        enabled: bool,
        commands: Vec<Vec<String>>,
    }

    impl SparkProfiler<Audience> for Spark {
        fn enabled(&self) -> bool {
            self.enabled
        }

        fn execute(&mut self, _sender: &mut Audience, args: &[&str]) {
            self.commands
                .push(args.iter().map(|arg| (*arg).to_owned()).collect());
        }

        fn tab_complete(&self, _sender: &Audience, args: &[&str]) -> Vec<String> {
            args.iter().map(|arg| (*arg).to_owned()).collect()
        }

        fn tick_start(&mut self) {}
        fn tick_end(&mut self, _: f64) {}
    }

    let mut spark = Spark::default();
    let mut sender = Audience::default();
    assert!(SparkCommand::execute(
        &mut spark,
        &mut sender,
        &["profiler", "start"]
    ));
    assert_eq!(
        &*sender.messages.borrow(),
        &["The spark profiler is currently disabled."]
    );
    assert!(SparkCommand::tab_complete(&spark, &sender, &["profiler"]).is_empty());
    assert!(spark.commands.is_empty());
    spark.enabled = true;
    assert!(SparkCommand::execute(
        &mut spark,
        &mut sender,
        &["profiler", "start"]
    ));
    assert_eq!(spark.commands, [vec!["profiler", "start"]]);
    assert_eq!(
        SparkCommand::tab_complete(&spark, &sender, &["profiler"]),
        ["profiler"]
    );
}

#[test]
fn timed_executor_propagates_callback_errors_and_remains_inert() {
    let mut timings = Timings::default();
    let mut executor = TimedEventExecutor::new(
        &mut timings,
        "Plugin",
        "Example",
        "BlockPhysicsEvent",
        |listener: &mut usize, event: &mut usize| {
            *listener += 1;
            *event += 2;
            Err::<(), _>("callback failed")
        },
    );
    assert_eq!(
        executor.timing().identifier().name,
        "## Event: Example (BlockPhysicsEvent)"
    );
    let mut calls = 0;
    let mut payload = 0;
    assert_eq!(
        executor.execute(&mut calls, &mut payload),
        Err("callback failed")
    );
    assert_eq!((calls, payload), (1, 2));
    assert!(!executor.timing().is_enabled());
}
