use super::{
    configuration::{
        GLOBAL_CONFIG_FILE, TrackingCategory, WORLD_CONFIG_FILE, WORLD_DEFAULTS_FILE, WorldContext,
    },
    constraints::{Constraint, clamp},
    mapping::{ConfigurationPart, MergeMap, SpigotWorldSettings},
    migrations::{self, ServerProperties},
    serializers::{
        Component, Identifier, MapOptions, NbtPath, Registries, RegistryKind, ServerboundPacket,
        decode_table, engine_mode, enum_value,
    },
    spigot::{
        ByteBudget, Color, CommandHost, LimitStream, QueuedCommand, RestartCommand, SpigotCommand,
    },
    tree::ConfigurationLoader,
    types::{
        BooleanOrDefault, DateTimeFormatterOrDefault, DespawnRange, DespawnShape, DoubleOr,
        Duration, DurationOrDisabled, FallbackContext, FallbackKind, FallbackValue, IntOr,
    },
    *,
};
use std::{
    io::{self, Read},
    path::PathBuf,
};

fn yaml(source: &str) -> Node {
    ConfigurationLoader::default().parse(source).unwrap()
}

fn world_context() -> WorldContext {
    WorldContext {
        directory: PathBuf::from("world"),
        key: "minecraft:overworld".parse().unwrap(),
        spigot: SpigotWorldSettings {
            arrow_despawn_rate: 800,
            ..SpigotWorldSettings::default()
        },
    }
}

#[test]
fn paper_duration_units_narrowing_and_invalid_input() {
    for (input, seconds) in [
        ("20s", 20),
        ("5m", 300),
        ("1h", 3600),
        ("2d", 172800),
        (" 1 . 5 m ", 90),
        ("20S", 20),
        ("2M", 2),
        ("-0.1m", -6),
        ("1.2.3h", 0),
        ("x5x2s", 52),
        ("99999999999d", i64::from(i32::MAX)),
    ] {
        let duration = Duration::of(input).unwrap();
        assert_eq!(duration.value(), input);
        assert_eq!(duration.seconds(), seconds, "{input}");
        assert_eq!(duration.ticks(), seconds * 20);
    }
    assert!(Duration::of("  ").is_err());
    assert!(
        DurationOrDisabled::parse(&"DISABLED".into())
            .unwrap()
            .0
            .is_none()
    );
    assert!(DurationOrDisabled::parse(&20.into()).is_err());
}

#[test]
fn sentinel_and_number_serialization() {
    assert_eq!(
        IntOr::<false>::parse(&"DeFaUlT".into(), false)
            .unwrap()
            .or(22),
        22
    );
    assert_eq!(
        IntOr::<true>::parse(&"disabled".into(), false)
            .unwrap()
            .to_node(),
        "disabled".into()
    );
    assert!(IntOr::<true>::parse(&"default".into(), false).is_err());
    assert!(IntOr::<false>::parse(&"1.5".into(), false).is_err());
    assert!(IntOr::<false>::parse(&"2147483648".into(), false).is_err());
    assert_eq!(
        IntOr::<false>::parse(&Node::Float(1.9), false).unwrap().0,
        Some(1)
    );
    assert_eq!(
        IntOr::<false>::parse(&Node::Integer(4_294_967_297), false)
            .unwrap()
            .0,
        Some(1)
    );
    assert!(
        DoubleOr::<false>::parse(&"-1.1".into(), true)
            .unwrap()
            .0
            .is_none()
    );
    assert!(
        DoubleOr::<true>::parse(&"disabled".into(), false)
            .unwrap()
            .0
            .is_none()
    );
    assert_eq!(
        DoubleOr::<false>::parse(&".5".into(), false).unwrap().0,
        Some(0.5)
    );
    assert!(DoubleOr::<false>::parse(&"1e2".into(), false).is_err());
    assert!(BooleanOrDefault::parse(&"TrUe".into()).unwrap().or(false));
    assert_eq!(
        BooleanOrDefault::parse(&Node::Bool(false))
            .unwrap()
            .to_node(),
        "false".into()
    );
    assert!(BooleanOrDefault::parse(&"yes".into()).is_err());
}

#[test]
fn fallback_and_date_format() {
    let arrow = FallbackValue::parse(FallbackKind::ArrowDespawnRate, &(-1).into()).unwrap();
    let context = FallbackContext {
        arrow_despawn_rate: Some(900),
        autosave_period: Some(6000),
    };
    assert_eq!(arrow.value(context).unwrap(), 900);
    assert_eq!(arrow.to_node(), "default".into());
    assert!(arrow.value(FallbackContext::default()).is_err());
    let autosave = FallbackValue::parse(FallbackKind::AutosavePeriod, &"20".into()).unwrap();
    assert_eq!(autosave.value(context).unwrap(), 20);
    assert_eq!(autosave.to_node(), "20".into());
    assert!(FallbackValue::parse(FallbackKind::AutosavePeriod, &Node::Float(20.0)).is_err());
    assert_eq!(
        DateTimeFormatterOrDefault::parse(&"yyyy-MM-dd'T'HH:mm[:ss]".into())
            .unwrap()
            .pattern(),
        Some("yyyy-MM-dd'T'HH:mm[:ss]")
    );
    assert!(DateTimeFormatterOrDefault::parse(&"foo".into()).is_err());
    assert!(DateTimeFormatterOrDefault::parse(&"HH:mm '".into()).is_err());
    assert_eq!(
        DateTimeFormatterOrDefault::parse(&"default".into())
            .unwrap()
            .pattern(),
        None
    );
}

#[test]
fn constraint_errors_and_restricted_merge() {
    assert_eq!(
        Constraint::Min(4.0)
            .validate(Some(3.0))
            .unwrap_err()
            .message,
        "3 is less than the min 4"
    );
    assert_eq!(
        Constraint::Max(4.0)
            .validate(Some(5.25))
            .unwrap_err()
            .message,
        "5.25 is greater than the max 4"
    );
    assert_eq!(
        Constraint::Positive
            .validate(Some(0.0))
            .unwrap_err()
            .message,
        "0 should be positive"
    );
    assert!(Constraint::Min(4.0).validate(None).is_ok());
    assert_eq!(clamp(32.0, 0.0, 20.0).unwrap(), 20.0);
    assert!(clamp(32.0, 20.0, 0.0).is_err());
    assert!(clamp(f64::NAN, 0.0, 20.0).is_err());
    let (mapped, rejected) = MergeMap::default()
        .process(
            Some(
                [
                    ("built-in".to_owned(), 0.into()),
                    ("untouched".to_owned(), 3.into()),
                ]
                .into(),
            ),
            Some(
                [
                    ("built-in".to_owned(), 1.into()),
                    ("unknown".to_owned(), 2.into()),
                ]
                .into(),
            ),
        )
        .unwrap();
    assert_eq!(rejected, ["unknown"]);
    assert_eq!(
        mapped.unwrap().into_values().collect::<Vec<_>>(),
        [1.into(), 3.into()]
    );
}

#[test]
fn scalar_serializers() {
    assert_eq!(
        engine_mode(&3.into()).unwrap().description(),
        "obfuscate layer"
    );
    assert!(engine_mode(&"3".into()).is_err());
    assert!(engine_mode(&0.into()).is_err());
    assert_eq!(
        enum_value("safe-regen", &["SAFE_REGEN"]).unwrap(),
        "SAFE_REGEN"
    );
    assert_eq!(
        enum_value("saferegen", &["SAFE_REGEN"]).unwrap(),
        "SAFE_REGEN"
    );
    assert!("Capital:stone".parse::<Identifier>().is_err());
    assert!("..:stone".parse::<Identifier>().is_err());
    assert_eq!(
        ":stone".parse::<Identifier>().unwrap().to_string(),
        "minecraft:stone"
    );
    assert_eq!(
        ServerboundPacket::parse("place_recipe").unwrap().class_name,
        "net.minecraft.network.protocol.game.ServerboundPlaceRecipePacket"
    );
    assert_eq!(
        ServerboundPacket::parse("attack").unwrap().id(),
        "minecraft:attack"
    );
    assert!(ServerboundPacket::parse("minecraft:level_chunk_with_light").is_err());
    assert_eq!(super::packet_ids::SERVERBOUND.len(), 78);
    for value in [
        "Pos",
        "foo[-1].bar",
        "{a:1}.foo[]",
        "items[{id:'minecraft:stone'}].tag",
        "\"with space\".other",
    ] {
        assert_eq!(value.parse::<NbtPath>().unwrap().as_str(), value);
    }
    assert_eq!("foo trailing".parse::<NbtPath>().unwrap().as_str(), "foo");
    for input in ["foo[*]", "foo..bar", "foo[{id}]", "foo[2147483648]"] {
        assert!(input.parse::<NbtPath>().is_err(), "{input}");
    }
    assert_eq!(
        Component::from_legacy("&cHi &lBob&r!").0,
        "<red>Hi <bold>Bob</bold></red>!"
    );
}

#[test]
fn map_and_table_serializers() {
    let input = yaml("recipe: 42\nunknown: nope\n");
    let options = MapOptions {
        write_key_back: true,
        ..MapOptions::default()
    };
    let key = |key: &str| Ok(format!("minecraft:{key}"));
    let integer = |node: &Node| {
        node.as_i32()
            .map(Node::from)
            .ok_or_else(|| ConfigError::new("Bad integer"))
    };
    let decoded = options.decode(&input, key, integer).unwrap();
    assert_eq!(decoded.warnings.len(), 1);
    let mut node = input.clone();
    options.write(&mut node, decoded);
    assert!(node.get(&["recipe"]).is_none());
    assert!(node.get(&["unknown"]).is_some());
    assert_eq!(node.get(&["minecraft:recipe"]), Some(&42.into()));
    assert!(
        MapOptions {
            throw_exceptions: true,
            ..options
        }
        .decode(&input, key, integer)
        .is_err()
    );
    let table = yaml("villager:\n  sensor: 40\n  bad: text\n");
    let result = decode_table(&table, key, |key| Ok(key.to_owned()), integer).unwrap();
    assert_eq!(result.warnings[0].path, ["villager", "bad"]);
    assert_eq!(
        result
            .entries
            .get("minecraft:villager")
            .unwrap()
            .get(&["sensor"]),
        Some(&40.into())
    );
}

#[test]
fn despawn_range_shapes_and_errors() {
    let range = DespawnRange::parse(&yaml("horizontal: 10\nvertical: 5")).unwrap();
    let range = range.resolve(32, "monster").unwrap();
    assert!(!range.should_despawn(DespawnShape::Cylinder, 100.0, 25.0, 0.0, 5.0));
    assert!(range.should_despawn(DespawnShape::Ellipsoid, 100.0, 25.0, 0.0, 5.0));
    assert!(DespawnRange::parse(&yaml("vertical: 5")).is_err());
    assert_eq!(
        DespawnRange::parse(&0.into())
            .unwrap()
            .resolve(32, "monster")
            .unwrap_err()
            .message,
        "Vertical limit must be greater than 0 for monster"
    );
}

#[test]
fn versioned_world_migrations_keep_future_versions_and_split_maps() {
    let mut tree = yaml(
        "_version: 28\nfixes:\n  tnt-entity-height-nerf: 0\n  falling-block-height-nerf: -4\nenvironment:\n  nether-ceiling-void-damage-height: 0\nentities:\n  spawning:\n    filter-nbt-data-from-spawn-eggs-and-related: false\nmaps:\n  item-frame-cursor-update-interval: 2147483647\n",
    );
    let report = migrations::migrate_world(&mut tree).unwrap();
    assert_eq!(report.applied, [29, 30]);
    assert_eq!(tree.get(&["_version"]), Some(&30.into()));
    assert_eq!(
        tree.get(&["fixes", "tnt-entity-height-nerf"]),
        Some(&"disabled".into())
    );
    assert_eq!(
        tree.get(&["fixes", "falling-block-height-nerf"]),
        Some(&(-4).into())
    );
    assert_eq!(
        tree.get(&[
            "entities",
            "spawning",
            "filter-bad-tile-entity-nbt-from-falling-blocks"
        ]),
        Some(&Node::Bool(false))
    );
    for key in [
        "item-frame-map-update-interval",
        "item-frame-map-cursor-update-interval",
    ] {
        assert_eq!(tree.get(&["maps", key]), Some(&i32::MAX.into()));
    }
    let original = tree.clone();
    assert!(
        migrations::migrate_world(&mut tree)
            .unwrap()
            .applied
            .is_empty()
    );
    assert_eq!(tree, original);
    tree.set(&["_version"], i32::MAX.into());
    assert!(migrations::migrate_world(&mut tree).unwrap().newer_version);
    tree.set(&["_version"], Node::Integer(i64::MAX));
    assert!(migrations::migrate_world(&mut tree).is_err());
}

#[test]
fn global_migrations_properties_and_historical_packet_ids() {
    let mut root = yaml(
        "_version: 28\nlogging:\n  log-player-ip-addresses: false\npacket-limiter:\n  overrides:\n    ServerboundPlaceRecipePacket: 1\n    Unknown: 2\n",
    );
    let mut properties = [("allow-nether".to_owned(), "FALSE".to_owned())].into();
    let mut standalone = root.clone();
    migrations::global_v29(&mut standalone, &mut properties);
    assert_eq!(properties.remove("log-ips").as_deref(), Some("false"));
    let report = migrations::migrate_global(&mut root, &mut properties).unwrap();
    assert_eq!(report.applied, [29, 30, 31]);
    assert!(properties.is_empty());
    assert!(root.get(&["logging"]).is_none());
    assert_eq!(
        root.get(&["misc", "enable-nether"]),
        Some(&Node::Bool(false))
    );
    assert_eq!(
        root.get(&["packet-limiter", "overrides", "minecraft:place_recipe"]),
        Some(&1.into())
    );
    assert_eq!(
        root.get(&["packet-limiter", "overrides", "Unknown"]),
        Some(&2.into())
    );
    let mut source = yaml("misc: {}");
    assert!(
        migrations::migrate_global(&mut source, &mut properties)
            .unwrap()
            .applied
            .is_empty()
    );
    assert_eq!(source.get(&["_version"]), Some(&31.into()));
}

#[test]
fn legacy_config_split_and_conversion() {
    let mut registries = Registries::default();
    registries.replace(
        RegistryKind::Item,
        ["minecraft:cobblestone".parse().unwrap()],
    );
    let legacy = yaml(
        "config-version: 10\nsettings:\n  save-player-data: false\n  log-named-entity-deaths: false\n  play-in-use-item-spam-threshold: 42\n  bungee-online-mode: false\n  spam-limiter:\n    tab-spam-increment: 10\n  packet-limiter:\n    limits:\n      all: {interval: 7, max-packet-rate: 500}\n      PacketPlayInAutoRecipe: {interval: 4, max-packet-rate: 5}\nworld-settings:\n  default:\n    use-chunk-inhabited-timer: false\n    nether-ceiling-void-damage: true\n    use-faster-eigencraft-redstone: true\n    alt-item-despawn-rate:\n      items: {COBBLESTONE: 300, OLD_NAME: 150}\n    spawn-limits: {water-animals: 12}\n    game-mechanics: {disable-pillager-patrols: true}\n    map-item-frame-cursor-update-interval: 12\n  mine:\n    allow-vehicle-collisions: false\n",
    );
    let result = migrations::split_legacy(legacy, Node::map(), &registries, |name| {
        (name == "OLD_NAME").then(|| "renamed".to_owned())
    })
    .unwrap();
    assert_eq!(
        result.spigot.get(&["players", "disable-saving"]),
        Some(&Node::Bool(true))
    );
    assert_eq!(
        result
            .global
            .get(&["spam-limiter", "incoming-packet-threshold"]),
        Some(&42.into())
    );
    assert_eq!(
        result.global.get(&["spam-limiter", "tab-spam-increment"]),
        Some(&2.into())
    );
    assert_eq!(result.global.get(&["_version"]), Some(&28.into()));
    assert_eq!(
        result
            .world_defaults
            .get(&["chunks", "fixed-chunk-inhabited-time"]),
        Some(&0.into())
    );
    assert_eq!(
        result
            .world_defaults
            .get(&["environment", "nether-ceiling-void-damage-height"]),
        Some(&128.into())
    );
    assert_eq!(
        result
            .world_defaults
            .get(&["misc", "redstone-implementation"]),
        Some(&"EIGENCRAFT".into())
    );
    assert_eq!(
        result
            .world_defaults
            .get(&["entities", "spawning", "spawn-limits", "water_creature"]),
        Some(&12.into())
    );
    assert_eq!(
        result.world_defaults.get(&[
            "entities",
            "spawning",
            "alt-item-despawn-rate",
            "items",
            "renamed"
        ]),
        Some(&150.into())
    );
    assert_eq!(
        result
            .world_defaults
            .get(&["entities", "behavior", "pillager-patrols", "disable"]),
        Some(&Node::Bool(true))
    );
    assert_eq!(
        result.worlds["mine"].get(&["collisions", "allow-vehicle-collisions"]),
        Some(&Node::Bool(false))
    );
}

#[test]
fn global_defaults_post_processing_and_property_commit() {
    let runtime = PaperConfigurations::new("config", Registries::default());
    let default = GlobalConfiguration::default();
    assert_eq!(
        default.setting(&["chunk-loading-basic", "player-max-chunk-send-rate"]),
        Some(&Node::Float(75.0))
    );
    assert!(default.packet_limit(None).unwrap().enabled());
    assert_eq!(
        default
            .packet_limit(Some("minecraft:place_recipe"))
            .unwrap()
            .max_packet_rate,
        5.0
    );
    assert_eq!(default.runtime_settings().region_scheduler, "AFFINITY");
    assert_eq!(default.max_player_auto_save_per_tick(), 20);
    let mut properties: ServerProperties = [("allow-nether".to_owned(), "true".to_owned())].into();
    let invalid = yaml("_version: 30\nmisc:\n  region-file-cache-size: 2\n");
    assert_eq!(
        runtime
            .read_global(Some(invalid), &mut properties, None)
            .unwrap_err()
            .to_string(),
        "misc.region-file-cache-size: 2 is less than the min 4"
    );
    assert!(properties.contains_key("allow-nether"));
    let source = yaml(
        "_version: 30\nproxies:\n  velocity:\n    enabled: true\nmisc:\n  chat-threads:\n    chat-executor-core-size: 8\n    chat-executor-max-size: 4\nplayer-auto-save:\n  rate: 110\n",
    );
    let loaded = runtime
        .read_global(Some(source.clone()), &mut properties, Some("secret"))
        .unwrap();
    assert_eq!(loaded.configuration.runtime_settings().chat_max_threads, 8);
    assert_eq!(loaded.configuration.max_player_auto_save_per_tick(), 10);
    assert!(!properties.contains_key("allow-nether"));
    let proxy = PaperServerConfiguration {
        global: &loaded.configuration,
        server_online_mode: false,
        spigot_bungee: false,
    };
    assert!(proxy.is_proxy_online_mode() && proxy.is_proxy_enabled());
    assert_eq!(
        runtime
            .read_global(Some(source), &mut properties, None)
            .unwrap()
            .warnings
            .len(),
        1
    );
}

#[test]
fn world_defaults_sparse_override_and_seed_generation() {
    let mut registries = Registries::default();
    registries.replace(
        RegistryKind::Feature,
        [
            "minecraft:ore".parse().unwrap(),
            "minecraft:lake".parse().unwrap(),
        ],
    );
    let runtime = PaperConfigurations::new("config", registries);
    let source = yaml(
        "feature-seeds:\n  generate-random-seeds-for-all: true\nchunks:\n  delay-chunk-unloads-by: 5m\n",
    );
    let defaults = runtime
        .read_world_defaults(Some(source), SpigotWorldSettings::default())
        .unwrap();
    assert!(defaults.configuration.is_default());
    assert_eq!(
        WorldConfiguration::default()
            .chunk_unload_delay_ticks()
            .unwrap(),
        200
    );
    assert_eq!(
        defaults.configuration.chunk_unload_delay_ticks().unwrap(),
        6000
    );
    assert!(
        defaults
            .configuration
            .despawn_range("water_ambient", true)
            .is_some()
    );
    let world = yaml(
        "chunks:\n  prevent-moving-into-unloaded-chunks: false\nentities:\n  tracking-range-y:\n    monster: 20\nfeature-seeds:\n  features:\n    ore: 741\n",
    );
    let loaded = runtime
        .read_world(Some(world), &defaults.document, &world_context(), || Ok(42))
        .unwrap();
    assert_eq!(
        loaded.configuration.feature_seed(&"ore".parse().unwrap()),
        741
    );
    assert_eq!(
        loaded.configuration.feature_seed(&"lake".parse().unwrap()),
        42
    );
    assert!(!loaded.configuration.is_default());
    assert_eq!(loaded.configuration.arrow_despawn_rate(false).unwrap(), 800);
    assert_eq!(loaded.configuration.autosave_period(6000).unwrap(), 6000);
    assert_eq!(
        loaded
            .configuration
            .tracking_range_y(TrackingCategory::Monster, 32),
        20
    );
    assert_eq!(
        loaded
            .configuration
            .tracking_range_y(TrackingCategory::EnderDragon, 32),
        -1
    );
    assert_eq!(
        loaded
            .document
            .get(&["chunks", "prevent-moving-into-unloaded-chunks"]),
        Some(&Node::Bool(false))
    );
    assert_eq!(
        loaded
            .configuration
            .setting(&["chunks", "prevent-moving-into-unloaded-chunks"]),
        Some(&Node::Bool(true))
    );
    assert!(
        loaded
            .document
            .get(&["chunks", "delay-chunk-unloads-by"])
            .is_none()
    );
}

#[test]
fn yaml_disk_load_and_reload() {
    let dir = tempfile::tempdir().unwrap();
    let mut context = world_context();
    context.directory = dir.path().join("world");
    let configs = PaperConfigurations::new(dir.path().join("config"), Registries::default());
    let mut properties = ServerProperties::new();
    let loaded = configs
        .reload(
            &mut properties,
            None,
            SpigotWorldSettings::default(),
            &[context.clone()],
        )
        .unwrap();
    assert!(loaded.global.first_start);
    assert!(loaded.worlds[0].first_start);
    for file in [GLOBAL_CONFIG_FILE, WORLD_DEFAULTS_FILE] {
        assert!(dir.path().join("config").join(file).is_file());
    }
    let path = context.directory.join(WORLD_CONFIG_FILE);
    assert!(path.is_file());
    std::fs::write(
        &path,
        "_version: 30\nmaps:\n  item-frame-map-update-interval: disabled\n",
    )
    .unwrap();
    let loaded = configs
        .reload(
            &mut properties,
            None,
            SpigotWorldSettings::default(),
            &[context],
        )
        .unwrap();
    assert!(!loaded.global.first_start);
    assert_eq!(
        loaded.worlds[0]
            .document
            .get(&["maps", "item-frame-map-update-interval"]),
        Some(&"disabled".into())
    );
    let encoded = ConfigurationLoader::default()
        .emit(&loaded.defaults.document)
        .unwrap();
    assert_eq!(yaml(&encoded), loaded.defaults.document);
}

#[test]
fn limit_stream_charges_requested_bytes_even_at_eof() {
    let mut stream = LimitStream::new(&[42][..], ByteBudget::new(4));
    assert_eq!(stream.read_byte().unwrap(), Some(42));
    assert_eq!(stream.read_byte().unwrap(), None);
    assert_eq!(
        stream.read(&mut [0; 3]).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
    assert_eq!(stream.budget().used(), 2);
    assert_eq!(stream.read_array(&mut [0]).unwrap(), 0);
    assert_eq!(stream.budget().used(), 4);
}

#[derive(Default)]
struct Host {
    permitted: bool,
    events: Vec<String>,
    queued: Vec<QueuedCommand>,
}

impl CommandHost for Host {
    fn has_permission(&mut self, _: &str) -> bool {
        self.permitted
    }
    fn send(&mut self, message: &str, color: Color) {
        self.events.push(format!("{color:?} {message}"));
    }
    fn broadcast(&mut self, message: &str, color: Color) {
        self.send(message, color);
    }
    fn enqueue(&mut self, command: QueuedCommand) {
        self.queued.push(command);
    }
    fn reload_spigot_global(&mut self) -> io::Result<()> {
        self.events.push("global".to_owned());
        Ok(())
    }
    fn reload_spigot_worlds(&mut self) -> io::Result<()> {
        self.events.push("worlds".to_owned());
        Ok(())
    }
    fn increment_reload_count(&mut self) {
        self.events.push("increment".to_owned());
    }
}

#[test]
fn spigot_command_permission_queue_and_restart_guard() {
    let mut host = Host::default();
    assert!(SpigotCommand::execute(&mut host, &["reload"]));
    assert!(host.queued.is_empty());
    host.permitted = true;
    assert!(!SpigotCommand::execute(&mut host, &["Reload"]));
    assert!(SpigotCommand::execute(&mut host, &["reload"]));
    assert!(RestartCommand::execute(&mut host));
    assert_eq!(
        host.queued,
        [QueuedCommand::ReloadSpigot, QueuedCommand::Restart]
    );
    host.queued[0].run(&mut host).unwrap();
    assert_eq!(
        host.events[2..],
        ["global", "worlds", "increment", "Green Reload complete."]
    );
    assert_eq!(
        host.queued[1].run(&mut host).unwrap_err().to_string(),
        "Unsupported in region threading"
    );
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("restart.sh");
    std::fs::write(&script, "#!/bin/sh\n").unwrap();
    let input = format!("{} --test", script.display());
    let hook = RestartCommand::shutdown_hook(&input, "Linux").unwrap();
    assert_eq!(hook.get_program(), "sh");
    assert_eq!(hook.get_args().last().unwrap(), "--test");
}

#[test]
fn vanilla_registry_snapshot_validates_values_and_holders() {
    let registries = Registries::default();
    for (kind, count) in [
        (RegistryKind::Block, 1286),
        (RegistryKind::Item, 1658),
        (RegistryKind::EntityType, 161),
        (RegistryKind::DataComponentType, 122),
        (RegistryKind::Feature, 240),
    ] {
        assert_eq!(registries.entries(kind).count(), count);
    }
    assert!(
        registries
            .resolve(RegistryKind::Block, "not_a_registered_block")
            .is_err()
    );
    assert_eq!(
        registries
            .resolve(RegistryKind::Item, "stone")
            .unwrap()
            .serialize(true),
        "stone"
    );
    let feature = super::serializers::RegistryHolder::parse(
        &registries,
        RegistryKind::Feature,
        "ore_diamond_large",
    )
    .unwrap();
    assert_eq!(feature.key.to_string(), "minecraft:ore_diamond_large");
}

#[test]
fn configurate_coercions_and_minimessage_serialization() {
    assert_eq!(Node::Float(-4.0).as_i32(), Some(4));
    assert_eq!(Node::Float(-4.5).as_i32(), None);
    assert_eq!(Node::from("0x10i").as_i32(), Some(16));
    assert_eq!(Node::from("0xffffffffui").as_i32(), Some(-1));
    assert_eq!(Node::from("#100l").as_i64(), Some(256));
    assert_eq!(Node::from("0b").as_i32(), None);
    assert_eq!(Node::from("0x1.8p2").as_f64(), Some(6.0));
    assert_eq!(Node::Float(0.0).as_bool(), Some(true));
    assert_eq!(Node::from("on").as_bool(), None);
    for (source, canonical) in [
        ("<RED>Hi</RED>", "<red>Hi"),
        ("<b>hi</b>", "<bold>hi"),
        ("<red>a</red><blue>b</blue>", "<red>a</red><blue>b"),
        ("<unknown>hi", "\\<unknown>hi"),
        ("<yellow>hi<reset>hi", "<yellow>hi</yellow>hi"),
    ] {
        assert_eq!(
            Component::parse(&source.into()).unwrap().as_minimessage(),
            canonical
        );
    }
    assert_eq!(Component::from_legacy("&cHello").0, "<red>Hello");
    assert_eq!(Component::from_legacy("§x§f§f§1§0§0§0X").0, "<#FF1000>X");
    assert!(DateTimeFormatterOrDefault::parse(&"BB".into()).is_err());
    assert!(DateTimeFormatterOrDefault::parse(&"ppH".into()).is_ok());
}

#[test]
fn legacy_setup_writes_split_files_and_preserves_original_backup() {
    let directory = tempfile::tempdir().unwrap();
    let legacy = directory.path().join("paper.yml");
    let spigot = directory.path().join("spigot.yml");
    let config_directory = directory.path().join("config");
    let world_folder = directory.path().join("worlds");
    let yaml = "config-version: 27\nsettings: {save-player-data: false}\nworld-settings:\n  default: {}\n  mines: {map-item-frame-cursor-limit: 14}\n";
    std::fs::write(&legacy, yaml).unwrap();
    let configs = PaperConfigurations::new(&config_directory, Registries::default());
    let converted = configs
        .setup_legacy(&legacy, &world_folder, &spigot, |_| None)
        .unwrap()
        .unwrap();
    assert!(!legacy.exists());
    assert_eq!(
        std::fs::read_to_string(config_directory.join("legacy-backup/paper.yml.old")).unwrap(),
        yaml
    );
    assert!(directory.path().join("paper.yml-README.txt").is_file());
    let loader = ConfigurationLoader::default();
    assert_eq!(
        loader
            .load(&config_directory.join(GLOBAL_CONFIG_FILE))
            .unwrap(),
        Some(converted.global)
    );
    assert_eq!(
        loader
            .load(&world_folder.join("mines").join(WORLD_CONFIG_FILE))
            .unwrap(),
        Some(converted.worlds["mines"].clone())
    );
    assert!(
        configs
            .setup_legacy(&legacy, &world_folder, &spigot, |_| None)
            .unwrap()
            .is_none()
    );
}

#[cfg(unix)]
#[test]
fn file_loading_preserves_symlinks_and_applies_read_only_defaults() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let directory = tempfile::tempdir().unwrap();
    let actual = directory.path().join("real.yml");
    let link = directory.path().join(GLOBAL_CONFIG_FILE);
    symlink("real.yml", &link).unwrap();
    let configs = PaperConfigurations::new(directory.path(), Registries::default());
    let mut properties = ServerProperties::new();
    configs.load_global(&mut properties, None).unwrap();
    assert!(link.is_symlink());
    assert!(actual.is_file());
    std::fs::write(&actual, "_version: 31\n").unwrap();
    std::fs::set_permissions(&actual, std::fs::Permissions::from_mode(0o444)).unwrap();
    let loaded = configs.load_global(&mut properties, None).unwrap();
    assert_eq!(loaded.warnings.len(), 1);
    assert_eq!(
        loaded.configuration.runtime_settings().region_scheduler,
        "AFFINITY"
    );
    assert_eq!(std::fs::read_to_string(actual).unwrap(), "_version: 31\n");
}
