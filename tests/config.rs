use rustolia::config::{
    CanvasConfig, EntityCollisionMode, FluidPostProcessingMode, GuardSeverity, ServerConfig,
    WorldConfig,
};
use serde_json::Value;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

fn leaves(value: &Value) -> usize {
    match value {
        Value::Object(fields) => fields.values().map(leaves).sum(),
        _ => 1,
    }
}

#[test]
fn defaults_are_complete_and_survive_export() {
    let config = CanvasConfig::from_yaml("", "").unwrap();
    assert_eq!(*config.server, ServerConfig::default());
    assert_eq!(*config.worlds, WorldConfig::default());
    assert_eq!(leaves(&serde_json::to_value(&*config.server).unwrap()), 63);
    assert_eq!(leaves(&serde_json::to_value(&*config.worlds).unwrap()), 73);
    assert_eq!(config.server.server_mod_name, "Canvas");
    assert_eq!(
        config.server.region_scheduler.guard_severity,
        GuardSeverity::Throw
    );
    assert_eq!(config.server.region_scheduler.default_tick_rate, 20.0);
    assert_eq!(
        config
            .server
            .region_scheduler
            .affinity_scheduler
            .run_tasks_buffer_millis,
        0.08
    );
    assert_eq!(config.worlds.blocks.spawner.max_spawn_delay, 800);
    assert!(
        config
            .worlds
            .region_bars
            .tps_bar_format
            .contains("<players>")
    );
    let server = config.server.normalized_yaml().unwrap();
    let worlds = config.worlds.normalized_yaml().unwrap();
    let reread = CanvasConfig::from_yaml(&server, &worlds).unwrap();
    assert_eq!(*config.server, *reread.server);
    assert_eq!(*config.worlds, *reread.worlds);
    assert_eq!(*config.with_patch("# patch\n").unwrap(), *config.worlds);
}

#[test]
fn retain_source_and_normalize_only_effective_fields() {
    let server = "\u{feff}# hello\r\nserver-mod-name: 'Test🌴'\r\n\
                  chunk-system: {fluid-post-processing-algorithm: filtered, removed: 123}\r\n\
                  region-scheduler: {guard-severity: log, default-tick-rate: '22.75'}\r\n\
                  networking: broken\r\nold: {something: else}\r\n";
    let worlds = r#"
entities:
  entity-collision-mode: only_pushable_players_small
  fast-orbs: yes
sleeping:
  sleeping-players-percent: "010"
  sleep-not-possible: "true"
  sleep-skipping-night: "first\nredstone: {disable-signals: true}"
"#;
    let config = CanvasConfig::from_yaml(server, worlds).unwrap();
    assert_eq!(config.server.original_yaml(), server);
    assert_eq!(config.worlds.original_yaml(), worlds);
    assert_eq!(
        config.server.ignored_paths(),
        ["chunk-system.removed", "old"]
    );
    assert_eq!(config.server.networking.player_info_send_interval, 600);
    assert_eq!(
        config.server.region_scheduler.guard_severity,
        GuardSeverity::Log
    );
    assert_eq!(
        config.server.chunk_system.fluid_post_processing_algorithm,
        FluidPostProcessingMode::Filtered
    );
    assert_eq!(config.server.region_scheduler.default_tick_rate, 22.75);
    assert_eq!(
        config.worlds.entities.entity_collision_mode,
        EntityCollisionMode::OnlyPushablePlayersSmall
    );
    assert!(config.worlds.entities.fast_orbs);
    let exported = config.server.normalized_yaml().unwrap();
    assert!(!exported.contains("removed:"));
    let reread =
        CanvasConfig::from_yaml(&exported, &config.worlds.normalized_yaml().unwrap()).unwrap();
    assert_eq!(*reread.server, *config.server);
    assert_eq!(*reread.worlds, *config.worlds);
    assert!(!reread.worlds.redstone.disable_signals);
}

#[test]
fn patches_are_independent_and_replace_whole_lists() {
    let config = CanvasConfig::from_yaml(
        "",
        r#"
entities:
  projectiles:
    load-chunks: [arrow, minecraft:snowball]
    max-projectile-chunk-loads-per-tick: -1
  fast-orbs: true
blocks:
  spawner:
    min-spawn-delay: 10
    max-spawn-delay: 15
"#,
    )
    .unwrap();
    let patch = r#"
entities:
  projectiles:
    load-chunks: [mod:custom/projectile]
    old: true
blocks:
  spawner:
    min-spawn-delay: 15
unrecognized: 1
"#;
    let sky = config.with_patch(patch).unwrap();
    let ocean = config
        .with_patch("entities: {projectiles: {load-chunks: []}}")
        .unwrap();
    assert_eq!(sky.original_yaml(), patch);
    assert_eq!(
        sky.ignored_paths(),
        ["entities.projectiles.old", "unrecognized"]
    );
    assert_eq!(
        sky.entities.projectiles.load_chunks,
        ["mod:custom/projectile"]
    );
    assert_eq!(
        sky.entities.projectiles.max_projectile_chunk_loads_per_tick,
        -1
    );
    assert!(sky.entities.fast_orbs);
    assert_eq!(sky.blocks.spawner.min_spawn_delay, 15);
    assert!(ocean.entities.projectiles.load_chunks.is_empty());
    assert_eq!(ocean.blocks.spawner.min_spawn_delay, 10);
    assert_eq!(config.worlds.entities.projectiles.load_chunks.len(), 2);
    let exported = CanvasConfig::from_yaml("", &sky.normalized_yaml().unwrap()).unwrap();
    assert_eq!(*exported.worlds, *sky);
}

#[test]
fn validate_base_fields_before_dimension_invariants() {
    for key in [
        "min-spawn-delay",
        "max-spawn-delay",
        "spawn-count",
        "max-nearby-entities",
        "required-player-range",
        "spawn-range",
    ] {
        let yaml = format!("blocks:\n  spawner:\n    {key}: -1\n");
        let error = CanvasConfig::from_yaml("", &yaml).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidData);
        assert!(error.to_string().contains(key));
        assert!(CanvasConfig::default().with_patch(&yaml).is_err());
    }
    let config = CanvasConfig::from_yaml("", "blocks: {spawner: {max-spawn-delay: 1}}").unwrap();
    assert!(config.with_patch("").is_err());
    assert!(
        config
            .with_patch("blocks: {spawner: {min-spawn-delay: 0}}")
            .is_ok()
    );
    let config =
        CanvasConfig::from_yaml("", "entities: {projectiles: {load-chunks: [Invalid]}}").unwrap();
    assert!(config.with_patch("").is_err());
    assert!(
        config
            .with_patch("entities: {projectiles: {load-chunks: []}}")
            .is_ok()
    );
    let defaults = CanvasConfig::default();
    for invalid in [
        "[a, b]",
        "blocks: 7",
        "entities: {entity-collision-mode: all}",
        "entities: {item-entities: {item-entity-velocity-on-death-factor: -0.1}}",
        "entities: {projectiles: {load-chunks: [a:b:c]}}",
    ] {
        assert!(defaults.with_patch(invalid).is_err(), "{invalid}");
    }
}

#[test]
fn validate_server_fields_and_time_units() {
    for yaml in [
        "server-mod-name: 'two words'",
        "server-mod-name: ''",
        "region-scheduler: {default-tick-rate: 0}",
        "region-scheduler: {overloaded-log-millis: -1}",
        "region-scheduler: {affinity-scheduler: {tick-region-affinity: [0, -1]}}",
        "region-scheduler: {affinity-scheduler: {steal-threshold-millis: -1}}",
        "region-scheduler: {affinity-scheduler: {run-tasks-buffer-millis: -1}}",
        "networking: {player-info-send-interval: 0}",
        "purpur-containers: {barrel-rows: 7}",
        "logs: {enable-log-cleaner: true, cleaner-time-span: soon}",
        "autosave: {autosave-frequency: 1w}",
        "autosave: {autosave-frequency: -1d}",
        "autosave: {autosave-frequency: 0.5m}",
        "autosave: {autosave-frequency: 9223372036854775808s}",
        "server-mod-name: [bad",
        "# comment-only base\n",
    ] {
        let error = CanvasConfig::from_yaml(yaml, "").unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidData);
        assert!(error.to_string().contains("canvas-server.yml"), "{yaml}");
    }
    for time in [
        "0ns",
        "100 Micros",
        "1ms",
        "1 SECOND",
        "12min",
        "7hrs",
        "4 days",
    ] {
        let yaml = format!(
            "autosave: {{autosave-frequency: {time}}}\nlogs: {{enable-log-cleaner: true, cleaner-time-span: 2 years}}"
        );
        assert!(CanvasConfig::from_yaml(&yaml, "").is_ok(), "{time}");
    }
}

#[test]
fn reads_server_root_and_dimension_directories_without_writes() {
    let dir =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("config-load-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let dimension = dir.join("world");
    let config = CanvasConfig::load(&dir).unwrap();
    assert_eq!(*config.for_dimension(&dimension).unwrap(), *config.worlds);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    fs::create_dir(dir.join("config")).unwrap();
    fs::create_dir(&dimension).unwrap();
    let server = dir.join("config/canvas-server.yml");
    let worlds = dir.join("config/canvas-worlds.yml");
    let patch = dimension.join("canvas-patch.yml");
    fs::write(&server, "server-mod-name: Local").unwrap();
    fs::write(&worlds, "disable-snow-light-checks: true").unwrap();
    fs::write(&patch, "# sparse\ndisable-snow-light-checks: false").unwrap();
    let config = CanvasConfig::load(&dir).unwrap();
    let world = config.for_dimension(&dimension).unwrap();
    assert_eq!(config.server.server_mod_name, "Local");
    assert!(config.worlds.disable_snow_light_checks);
    assert!(!world.disable_snow_light_checks);
    assert_eq!(fs::read_to_string(&patch).unwrap(), world.original_yaml());
    assert_eq!(
        fs::read_to_string(&server).unwrap(),
        "server-mod-name: Local"
    );
    fs::write(&server, [0xff]).unwrap();
    assert_eq!(
        CanvasConfig::load(&dir).unwrap_err().kind(),
        ErrorKind::InvalidData
    );
    fs::remove_dir_all(dir).unwrap();
}
