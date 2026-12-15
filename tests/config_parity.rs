//! Compare every effective YAML field and rejection stage with the patched
//! Canvas ConfigurationProvider, Validator, TimeSpan and WorldConfig.onLoad.
use rustolia::config::CanvasConfig;
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::process::Command;

const SERVER: &str = r#"
# Original formatting and unknown settings are left on disk by Rust.
server-mod-name: "Test_Server🗺"
missing: true
region-scheduler:
  default-tick-rate: 31.25
  guard-severity: LoG
  overloaded-log-millis: 5000000000
  affinity-scheduler:
    run-tasks-buffer-millis: 0.125
    tick-region-affinity: [0, 2, 7]
    enable-affinity-scheduler-cpu-affinity: true
    unregistered: true
chunk-system:
  fluid-post-processing-algorithm: filtered
networking:
  player-info-send-interval: 1
purpur-containers:
  barrel-rows: 6
logs:
  enable-log-cleaner: true
  cleaner-time-span: "1 month"
autosave:
  autosave-frequency: "30 Seconds"
"#;

const WORLDS: &str = r#"
region-bars:
  tps-bar-format: "Players # <players> 🐟"
blocks:
  spawner:
    min-spawn-delay: 4
    max-spawn-delay: 10
    spawn-count: 7
entities:
  entity-collision-mode: only_pushable_players_large
  projectiles:
    load-chunks: [arrow, minecraft:trident]
    max-projectile-chunk-loads-per-tick: -1
  fast-orbs: true
sleeping:
  sleeping-players-percent: "100"
"#;

const PATCH: &str = r#"
blocks:
  spawner:
    min-spawn-delay: 5
    removed-option: 0
entities:
  entity-collision-mode: NO_COLLISIONS
  projectiles:
    load-chunks:
    - minecraft:snowball
  fast-orbs: false
previous-key: ignored
"#;

const CASES: &[(&str, &str, &str, &str)] = &[
    ("missing", "", "", ""),
    ("empty", "", "", ""),
    ("comments", "# foo\n", "# bar\n", "# patch\n"),
    ("comments_one", "# only", "", ""),
    ("comments_world", "", "# world\n", ""),
    ("blank_newline", "\n", "", ""),
    ("spaces_only", "   ", "", ""),
    ("empty_map", "{}", "{}", "{}"),
    ("bad_brand", "server-mod-name: Test Server", "", ""),
    ("blank_brand", "server-mod-name: ''", "", ""),
    ("comment_patch", "", "", "# Test comment\n\n"),
    ("server", SERVER, "", ""),
    (
        "affinity_ok",
        "region-scheduler: {affinity-scheduler: {tick-region-affinity: [0, 2, 7]}}",
        "",
        "",
    ),
    (
        "case_enum",
        "region-scheduler: {guard-severity: LoG}",
        "",
        "",
    ),
    ("spaces", "  \n", "  \n", "  \n"),
    ("patch", SERVER, WORLDS, PATCH),
    (
        "list",
        "",
        WORLDS,
        "entities: {projectiles: {load-chunks: []}}",
    ),
    (
        "unknown_id",
        "",
        "",
        "entities: {projectiles: {load-chunks: [mod:missing]}}",
    ),
    (
        "invalid_id",
        "",
        "",
        "entities: {projectiles: {load-chunks: [Invalid]}}",
    ),
    (
        "base_repaired",
        "",
        "blocks: {spawner: {max-spawn-delay: 5}}",
        "blocks: {spawner: {min-spawn-delay: 5}}",
    ),
    (
        "bad_order",
        "",
        WORLDS,
        "blocks: {spawner: {min-spawn-delay: 11}}",
    ),
    (
        "invalid_base",
        "",
        "blocks: {spawner: {spawn-range: -1}}",
        "blocks: {spawner: {spawn-range: 1}}",
    ),
    (
        "invalid_patch",
        "",
        "",
        "blocks: {spawner: {spawn-count: -1}}",
    ),
    ("non_map_patch", "", "", "[redstone]"),
    ("non_map_base", "[region-scheduler]", "", ""),
    (
        "bad_section",
        "networking: disabled",
        "entities: [test]",
        "",
    ),
    ("bad_patch_section", "", WORLDS, "blocks: failure"),
    (
        "timespan",
        "autosave: {autosave-frequency: 2 weeks}",
        "",
        "",
    ),
    ("time_zero", "autosave: {autosave-frequency: 0ns}", "", ""),
    (
        "time_overflow",
        "autosave: {autosave-frequency: 9223372036854775808ns}",
        "",
        "",
    ),
    ("cleaner_off", "logs: {cleaner-time-span: unknown}", "", ""),
    (
        "cleaner_on",
        "logs: {enable-log-cleaner: true, cleaner-time-span: unknown}",
        "",
        "",
    ),
    (
        "affinity",
        "region-scheduler: {affinity-scheduler: {tick-region-affinity: [0, -1]}}",
        "",
        "",
    ),
    (
        "threshold",
        "region-scheduler: {affinity-scheduler: {steal-threshold-millis: -1}}",
        "",
        "",
    ),
    (
        "buffer",
        "region-scheduler: {affinity-scheduler: {run-tasks-buffer-millis: -0.1}}",
        "",
        "",
    ),
    (
        "overload",
        "region-scheduler: {overloaded-log-millis: 0}",
        "",
        "",
    ),
    ("tick", "region-scheduler: {default-tick-rate: 0}", "", ""),
    (
        "bad_enum",
        "region-scheduler: {guard-severity: none}",
        "",
        "",
    ),
    (
        "bad_bool",
        "networking: {filter-velocity-packet: sometimes}",
        "",
        "",
    ),
    (
        "bad_integer",
        "networking: {player-info-send-interval: many}",
        "",
        "",
    ),
    (
        "networking",
        "networking: {player-info-send-interval: -1}",
        "",
        "",
    ),
    ("barrel_low", "purpur-containers: {barrel-rows: 0}", "", ""),
    ("barrel_high", "purpur-containers: {barrel-rows: 7}", "", ""),
    (
        "bad_velocity",
        "",
        "entities: {item-entities: {item-entity-velocity-on-death-factor: -1.0}}",
        "",
    ),
    (
        "scalar_types",
        "networking: {filter-velocity-packet: yes, player-info-send-interval: '100'}",
        "sleeping: {sleeping-players-percent: 55, sleep-skipping-night: false}",
        "",
    ),
    (
        "duplicate",
        "server-mod-name: One\nserver-mod-name: Two\n",
        "",
        "",
    ),
];

fn snapshot(dir: &Path) -> Value {
    let Ok(config) = CanvasConfig::load(dir) else {
        return json!([]);
    };
    let mut values = vec![json!(*config.server), json!(*config.worlds)];
    if let Ok(world) = config.for_dimension(dir.join("config")) {
        values.push(json!(*world));
    }
    Value::Array(values)
}

fn compare(name: &str, path: &str, rust: &Value, java: &Value) {
    if let (Some(a), Some(b)) = (rust.as_object(), java.as_object()) {
        for key in a.keys().chain(b.keys().filter(|key| !a.contains_key(*key))) {
            assert!(
                a.contains_key(key) && b.contains_key(key),
                "{name} at {path}.{key}: Rust {:?}, Canvas {:?}",
                a.get(key),
                b.get(key)
            );
            compare(name, &format!("{path}.{key}"), &a[key], &b[key]);
        }
    } else if let (Some(a), Some(b)) = (rust.as_array(), java.as_array()) {
        assert_eq!(
            a.len(),
            b.len(),
            "{name} at {path}: lengths (Rust vs Canvas)"
        );
        for (index, (a, b)) in a.iter().zip(b).enumerate() {
            compare(name, &format!("{path}[{index}]"), a, b);
        }
    } else {
        assert_eq!(rust, java, "{name} at {path}: Rust vs Canvas");
    }
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn config_matches_canvas() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("config-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let mut fixtures = CASES.to_vec();
    let config = CanvasConfig::from_yaml(SERVER, WORLDS).unwrap();
    let server = config.server.normalized_yaml().unwrap();
    let worlds = config.worlds.normalized_yaml().unwrap();
    let patch = config.with_patch(PATCH).unwrap().normalized_yaml().unwrap();
    fixtures.push(("export", &server, &worlds, &patch));
    let mut rust = Vec::new();
    for (name, server, worlds, patch) in fixtures {
        let root = dir.join(name);
        let config_dir = root.join("config");
        fs::create_dir_all(&config_dir).unwrap();
        if name != "missing" {
            fs::write(config_dir.join("canvas-server.yml"), server).unwrap();
            fs::write(config_dir.join("canvas-worlds.yml"), worlds).unwrap();
            fs::write(config_dir.join("canvas-patch.yml"), patch).unwrap();
        }
        rust.push((name, snapshot(&root)));
    }
    let output = Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args([
        "--quiet",
        "--console=plain",
        "--no-configuration-cache",
        "-I",
        "parity/config/trace.gradle",
        ":canvas-server:rustoliaConfigTrace",
    ])
    .arg(format!("-PrustoliaTrace={}", dir.display()))
    .output()
    .expect("launch Gradle wrapper");
    assert!(
        output.status.success(),
        "Canvas configuration trace failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let results: Vec<_> = rust
        .into_iter()
        .map(|(name, rust)| {
            let bytes = fs::read(dir.join(name).join("result.json")).unwrap();
            (name, rust, serde_json::from_slice::<Value>(&bytes).unwrap())
        })
        .collect();
    fs::remove_dir_all(dir).unwrap();
    for (name, rust, java) in results {
        compare(name, "configs", &rust, &java);
    }
}
