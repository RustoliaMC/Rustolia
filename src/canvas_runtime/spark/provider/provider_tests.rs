use super::*;
use crate::canvas_runtime::configuration::{YamlEntry, YamlMapping, YamlValue};
use crate::canvas_runtime::threadedregions::profiler::RegionPinner;
use serde_json::json;
use std::cell::RefCell;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::{fs, thread};

#[derive(Debug, PartialEq, Eq)]
enum LookupError {
    MissingPlugin(MissingLoaderPlugin),
    Reflection,
}

impl From<MissingLoaderPlugin> for LookupError {
    fn from(error: MissingLoaderPlugin) -> Self {
        Self::MissingPlugin(error)
    }
}

#[derive(Default)]
struct LookupHost {
    calls: RefCell<Vec<(&'static str, usize)>>,
}

impl ClassSourceHost for LookupHost {
    type Class = String;
    type Loader = usize;
    type Error = LookupError;

    fn find_class(&self, name: &str) -> Result<Option<Self::Class>, Self::Error> {
        Ok((name != "missing").then(|| name.to_owned()))
    }

    fn class_loader(&self, class: &Self::Class) -> Option<Self::Loader> {
        match class.as_str() {
            "child" => Some(0),
            "bukkit" => Some(1),
            "unloaded-paper" => Some(3),
            "error" => Some(4),
            "jar" | "directory" => Some(5),
            _ => None,
        }
    }

    fn parent_loader(&self, loader: &Self::Loader) -> Option<Self::Loader> {
        self.calls.borrow_mut().push(("parent", *loader));
        match loader {
            0 => Some(2),
            1 | 3 => Some(2),
            _ => None,
        }
    }

    fn bukkit_plugin(&self, loader: &Self::Loader) -> Result<Option<Option<&str>>, Self::Error> {
        self.calls.borrow_mut().push(("bukkit", *loader));
        match loader {
            1 => Ok(Some(Some("Bukkit Name"))),
            4 => Err(LookupError::Reflection),
            6 => Ok(Some(None)),
            _ => Ok(None),
        }
    }

    fn paper_plugin(&self, loader: &Self::Loader) -> Result<Option<Option<&str>>, Self::Error> {
        self.calls.borrow_mut().push(("paper", *loader));
        match loader {
            1 | 2 => Ok(Some(Some("Paper Name"))),
            3 => Ok(Some(None)),
            _ => Ok(None),
        }
    }

    fn code_source(&self, class: &Self::Class) -> Result<Option<&Path>, Self::Error> {
        self.calls.borrow_mut().push(("code source", 0));
        Ok(match class.as_str() {
            "jar" | "bukkit" => Some(Path::new("/plugins/archive name.jar")),
            "directory" => Some(Path::new("/plugins/classes")),
            _ => None,
        })
    }
}

#[test]
fn class_source_walks_parents_and_checks_bukkit_before_paper() {
    let host = LookupHost::default();
    let provider = FoliaClassSourceLookup;
    assert_eq!(provider.identify(ClassLoader::Other), None);
    assert_eq!(
        provider.identify(ClassLoader::BukkitPlugin {
            plugin_name: "Bukkit Name"
        }),
        Some("Bukkit Name")
    );
    assert_eq!(
        provider.identify(ClassLoader::PaperPlugin {
            plugin_name: "Paper Name"
        }),
        Some("Paper Name")
    );
    assert_eq!(
        provider.identify_class(&host, "child"),
        Ok(Some("Paper Name"))
    );
    assert_eq!(
        host.calls.take(),
        [
            ("bukkit", 0),
            ("paper", 0),
            ("parent", 0),
            ("bukkit", 2),
            ("paper", 2)
        ]
    );
    assert_eq!(
        provider.identify_class_or_jar(&host, "bukkit"),
        Ok(Some("Bukkit Name"))
    );
    assert_eq!(host.calls.take(), [("bukkit", 1)]);
}

#[test]
fn class_source_distinguishes_unknown_classes_unloaded_plugins_and_jar_sources() {
    let host = LookupHost::default();
    let provider = FoliaClassSourceLookup;
    assert_eq!(provider.identify_class_or_jar(&host, "missing"), Ok(None));
    assert_eq!(provider.identify_class(&host, "bootstrap"), Ok(None));
    assert!(host.calls.take().is_empty());
    assert_eq!(
        provider.identify_class_or_jar(&host, "unloaded-paper"),
        Err(LookupError::MissingPlugin(MissingLoaderPlugin::Paper))
    );
    assert_eq!(host.calls.take(), [("bukkit", 3), ("paper", 3)]);
    assert_eq!(
        provider.identify_loader(&host, &6),
        Err(LookupError::MissingPlugin(MissingLoaderPlugin::Bukkit))
    );
    assert_eq!(
        provider.identify_class_or_jar(&host, "error"),
        Err(LookupError::Reflection)
    );
    assert_eq!(host.calls.take(), [("bukkit", 6), ("bukkit", 4)]);
    assert_eq!(provider.identify_class(&host, "jar"), Ok(None));
    assert_eq!(
        provider.identify_class_or_jar(&host, "jar"),
        Ok(Some("archive name"))
    );
    assert_eq!(provider.identify_class_or_jar(&host, "directory"), Ok(None));
    assert_eq!(provider.identify_class_or_jar(&host, "bootstrap"), Ok(None));
}

struct PingHost(Vec<(String, i32)>);

impl PlayerPingHost for PingHost {
    fn online_players(&self) -> impl IntoIterator<Item = (String, i32)> {
        self.0.clone()
    }
}

#[test]
fn player_pings_preserve_names_values_and_online_iteration_order() {
    let input = [
        ("Zed".into(), -1),
        ("Alice".into(), i32::MAX),
        ("alice".into(), 0),
    ];
    let provider = FoliaPlayerPingProvider;
    assert_eq!(
        &*provider.poll_online(&PingHost(input.to_vec())).unwrap(),
        &input
    );
    let map = provider.poll(input).unwrap();
    assert_eq!(map.len(), 3);
    assert_eq!(map["Alice"], i32::MAX);
    assert_eq!(map["alice"], 0);
    assert_eq!(map["Zed"], -1);
    assert!(provider.poll_online(&PingHost(vec![])).unwrap().is_empty());
    assert_eq!(
        provider.poll_online(&PingHost(vec![("Zed".into(), 1), ("Zed".into(), 2)])),
        Err("duplicate online player Zed".into())
    );
}

#[test]
fn config_registers_exact_files_and_adds_untrimmed_system_property_paths() {
    use ConfigParser::*;
    let provider = FoliaServerConfigProvider::from_system_properties(|name| {
        match name {
            "spark.serverconfigs.extra" => Some("extra.json, extra.yml,,"),
            "spark.serverconfigs.hiddenpaths" => Some("auth.token,suffix.,,"),
            _ => None,
        }
        .map(str::to_owned)
    });
    assert_eq!(
        provider.files(),
        [
            ("server.properties", Properties),
            ("bukkit.yml", Yaml),
            ("spigot.yml", Yaml),
            ("paper.yml", Yaml),
            ("canvas/", CanvasSplit),
            ("paper/", PaperSplit),
            ("purpur.yml", Yaml),
            ("pufferfish.yml", Yaml),
            ("extra.json", Yaml),
            (" extra.yml", Yaml),
        ]
        .map(|(name, parser)| (name.to_owned(), parser))
    );
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("extra.json"),
        r#"{"auth":{"token":"secret","mode":"yes"},"suffix":"secret"}"#,
    )
    .unwrap();
    fs::write(dir.path().join(" extra.yml"), "one: 1").unwrap();
    let metadata = provider.get(dir.path(), &[], |_, _| unreachable!());
    assert_eq!(metadata["extra.json"], json!({"auth": {"mode": "yes"}}));
    assert_eq!(metadata[" extra.yml"], json!({"one": 1}));
}

#[test]
#[should_panic(expected = "duplicate server config file bukkit.yml")]
fn config_rejects_duplicate_file_registration() {
    FoliaServerConfigProvider::new(["bukkit.yml".into()], []);
}

#[test]
fn config_redacts_all_canvas_hidden_paths_and_keeps_unmatched_values() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("server.properties"),
        "server-ip=hidden\nmotd=hidden\nresource-pack=hidden\nrcon.password=hidden\n\
rcon.ip=hidden\nlevel-seed=hidden\nrcon.port=25575\nresource-pack-id=keep\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("spigot.yml"),
        "database: {user: private}
settings:
  bungeecord-addresses: [private]
  velocity-support: {secret: private, enabled: true}
proxies:
  velocity: {secret: private, online-mode: true}
world-settings:
  default: {seed-ore: 123, feature-seeds: {ore: 123}, seed: 42}
  nether: {seed-lava: 123, feature-seeds: [123], other: kept}
  scalar-world: kept
feature-seeds: [123]
seed-diamond: 123
nested: {seed-diamond: 456}
seed: 789
",
    )
    .unwrap();
    let result = FoliaServerConfigProvider::default().get(dir.path(), &[], |_, _| unreachable!());
    assert_eq!(
        result["server.properties"],
        json!({"rcon.port": 25575, "resource-pack-id": "keep"})
    );
    assert_eq!(
        result["spigot.yml"],
        json!({
            "settings": {"velocity-support": {"enabled": true}},
            "proxies": {"velocity": {"online-mode": true}},
            "world-settings": {"default": {"seed": 42}, "nether": {"other": "kept"}, "scalar-world": "kept"},
            "nested": {"seed-diamond": 456},
            "seed": 789,
        })
    );
}

#[test]
fn config_filter_matches_escaped_dot_prefix_and_empty_path_without_descending_lists() {
    let string = |key| YamlEntry::new(key, YamlValue::String("kept".into()));
    let mapping = |key, entries| YamlEntry::new(key, YamlValue::Mapping(YamlMapping(entries)));
    let mut source = YamlMapping(vec![
        string(""),
        mapping(
            "a.b",
            vec![string("key-a"), string("key-b"), string("other")],
        ),
        mapping("a", vec![mapping("b", vec![string("key-a")])]),
        YamlEntry::new(
            "list",
            YamlValue::Sequence(vec![YamlValue::Mapping(YamlMapping(vec![string(
                "password",
            )]))]),
        ),
    ]);
    FoliaServerConfigProvider::new(
        [],
        [String::new(), "a<dot>b.key-*.".into(), "list.*".into()],
    )
    .filter(&mut source);
    assert_eq!(source.0[0], mapping("a.b", vec![string("other")]));
    assert_eq!(
        source.0[1],
        mapping("a", vec![mapping("b", vec![string("key-a")])])
    );
    assert_eq!(source.0.len(), 3);
    assert!(source.to_yaml().contains("password"));
}

#[test]
fn config_properties_use_java_escapes_continuations_and_scalar_coercion() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("server.properties"),
        concat!(
            " # comment\r\n! comment\r",
            "open : true\nclosed=false\nnegative=-1\nplus=+1\nuppercase=TRUE\n",
            "leading=0003\nmax=9223372036854775807\noverflow=9223372036854775808\n",
            "key\\ with\\:separators = first\\\r\n  #second\n",
            "unicode=é\\uD83D\\uDE00\ncontrols=\\t\\f\\r\\n\n",
            "dup=old\ndup=new\nno-value\ndangling=end\\",
        ),
    )
    .unwrap();
    let result = FoliaServerConfigProvider::default().get(dir.path(), &[], |_, _| unreachable!());
    assert_eq!(
        result["server.properties"],
        json!({
            "open": true, "closed": false, "negative": "-1", "plus": "+1", "uppercase": "TRUE",
            "leading": 3, "max": i64::MAX, "overflow": "9223372036854775808",
            "key with:separators": "first#second", "unicode": "é😀", "controls": "\t\u{c}\r\n",
            "dup": "new", "no-value": "", "dangling": "end",
        })
    );
}

#[test]
fn config_split_layout_uses_actual_world_folders_and_replaces_duplicate_keys_before_reading() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let provider = FoliaServerConfigProvider::default();
    assert!(provider.get(root, &[], |_, _| unreachable!()).is_empty());
    fs::create_dir(root.join("config")).unwrap();
    assert_eq!(
        provider.get(root, &[], |_, _| unreachable!())["canvas/"],
        json!({})
    );
    for (path, text) in [
        ("config/canvas-server.yml", "value: canvas\nseed-root: 1"),
        ("config/canvas-worlds.yml", "value: canvas-defaults"),
        ("config/paper-global.yml", "value: paper"),
        ("config/paper-world-defaults.yml", "value: paper-defaults"),
        (
            "actual/level/canvas-patch.yml",
            "value: canvas-world\nfeature-seeds: [1]",
        ),
        (
            "actual/level/paper-world.yml",
            "value: paper-world\nseed-flowers: 2",
        ),
    ] {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let worlds = [
        ConfigWorld {
            name: "region".into(),
            folder: root.join("actual/level"),
        },
        ConfigWorld {
            name: "missing".into(),
            folder: "no-such-world".into(),
        },
    ];
    let result = provider.get(root, &worlds, |_, _| unreachable!());
    assert_eq!(
        result["canvas/"],
        json!({
            "canvas-server.yml": {"value": "canvas"},
            "world-defaults.yml": {"value": "canvas-defaults"},
            "region.yml": {"value": "canvas-world"},
        })
    );
    assert_eq!(
        result["paper/"],
        json!({
            "global.yml": {"value": "paper"},
            "world-defaults.yml": {"value": "paper-defaults"},
            "region.yml": {"value": "paper-world"},
        })
    );
    let worlds = [ConfigWorld {
        name: "canvas-server".into(),
        folder: "no-such-world".into(),
    }];
    let mut paths = Vec::new();
    let result = provider
        .poll(root, &worlds, |path, parser| {
            paths.push((path.to_owned(), parser));
            Ok(None)
        })
        .unwrap();
    assert!(
        !paths
            .iter()
            .any(|(path, _)| path.ends_with("config/canvas-server.yml"))
    );
    assert_eq!(
        result["canvas/"],
        ServerConfigValue::Split(Default::default())
    );
}

#[test]
fn config_skips_failed_files_and_entire_failed_groups_but_keeps_invalid_yaml_as_empty() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("server.properties"), "bad=\\u12gg").unwrap();
    fs::write(root.join("bukkit.yml"), "broken: [").unwrap();
    fs::write(
        root.join("purpur.yml"),
        "enabled: true\nlist: [null, {one: 1}]",
    )
    .unwrap();
    fs::create_dir_all(root.join("config/canvas-worlds.yml")).unwrap();
    fs::write(root.join("config/canvas-server.yml"), "enabled: true").unwrap();
    let mut errors = Vec::new();
    let result = FoliaServerConfigProvider::default().get(root, &[], |name, error| {
        errors.push((name.to_owned(), error.kind()));
    });
    assert_eq!(
        errors
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>(),
        ["server.properties", "canvas/"]
    );
    assert_eq!(errors[0].1, io::ErrorKind::InvalidData);
    assert_eq!(result["bukkit.yml"], json!({}));
    assert_eq!(
        result["purpur.yml"],
        json!({"enabled": true, "list": [null, {"one": 1}]})
    );
    assert_eq!(result["paper/"], json!({}));
    assert!(!result.contains_key("server.properties"));
    assert!(!result.contains_key("canvas/"));
}

#[derive(Debug, PartialEq, Eq)]
enum WorldCall {
    Queue(u64, i32, i32, bool),
    Resolve(u64, i32, i32, bool),
}

#[derive(Clone, Copy, Default)]
enum QueueMode {
    #[default]
    Inline,
    DeferredChunks,
    Drop,
    Reject,
}

#[derive(Default)]
struct TestWorld {
    calls: Mutex<Vec<WorldCall>>,
    pending: Mutex<Vec<RegionTask>>,
    mode: QueueMode,
}

thread_local! {
    static OWNS_REGION: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

impl TestWorld {
    fn run(&self, task: RegionTask) {
        let previous = OWNS_REGION.replace(true);
        task(self);
        OWNS_REGION.set(previous);
    }
}

impl RegionWorldView for TestWorld {
    fn snapshot(&self) -> RegionWorldInfo {
        assert!(OWNS_REGION.get());
        RegionWorldInfo {
            counts: Counts {
                players: 2,
                entities: 4,
                tile_entities: -1,
                chunks: 19,
            },
            chunk_positions: vec![(2, 0), (3, 0), (4, 0)],
            ticking_chunk_block_entities: vec![i32::MAX, 2],
        }
    }

    fn chunk_entities(&self, x: i32, _: i32) -> Vec<String> {
        assert!(OWNS_REGION.get());
        if x == 2 {
            vec!["pig".into(), "pig".into(), "cow".into()]
        } else {
            Vec::new()
        }
    }

    fn read_chunk_entities(&self, x: i32, z: i32) -> io::Result<Vec<String>> {
        if x == 4 {
            Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "entity enumeration failed",
            ))
        } else {
            Ok(self.chunk_entities(x, z))
        }
    }
}

impl WorldInfoHost for TestWorld {
    fn online_players(&self) -> i32 {
        5
    }

    fn worlds(&self) -> Vec<WorldInfo> {
        let rule = |name: &str, default: &str, value: &str| GameRule {
            name: name.into(),
            default: default.into(),
            value: value.into(),
        };
        vec![
            WorldInfo {
                id: 1,
                name: "the-world".into(),
                dimension: "minecraft:overworld".into(),
                entities: i32::MAX,
                chunks: 4,
                loaded_chunks: vec![(1, 0), (2, 0), (3, 0), (4, 0)],
                game_rules: vec![
                    rule("doWeatherCycle", "true", "false"),
                    rule("unset", "null", "null"),
                ],
            },
            WorldInfo {
                id: 2,
                name: "custom".into(),
                dimension: "mod:outer/sky".into(),
                entities: 2,
                chunks: 1,
                loaded_chunks: vec![(-1, -2)],
                game_rules: vec![
                    rule("doWeatherCycle", "false", "true"),
                    rule("late", "10", "6"),
                ],
            },
        ]
    }

    fn world_name(&self, world: u64) -> Option<String> {
        (world == 1).then(|| "the-world".to_owned())
    }

    fn enabled_packs(&self) -> Vec<DataPackInfo> {
        vec![
            DataPackInfo {
                name: "pack".into(),
                description: "nested text".into(),
                source: "WORLD_DIR".into(),
            },
            DataPackInfo {
                name: "vanilla".into(),
                description: "vanilla resources".into(),
                source: "BUILT_IN".into(),
            },
        ]
    }

    fn region_at(&self, world: u64, x: i32, z: i32) -> Option<(i64, Option<(i32, i32)>)> {
        self.calls
            .lock()
            .unwrap()
            .push(WorldCall::Resolve(world, x, z, OWNS_REGION.get()));
        match (world, x) {
            (1, 1 | 3) => Some((8, None)),
            (1, 2) => Some((8, Some((-2, 1)))),
            (2, _) => Some((8, Some((-1, -2)))),
            _ => None,
        }
    }

    fn queue_region_task(&self, world: u64, x: i32, z: i32, task: RegionTask) -> io::Result<()> {
        self.calls
            .lock()
            .unwrap()
            .push(WorldCall::Queue(world, x, z, OWNS_REGION.get()));
        match self.mode {
            QueueMode::Inline => self.run(task),
            QueueMode::DeferredChunks => self.pending.lock().unwrap().push(task),
            QueueMode::Drop => {}
            QueueMode::Reject => {
                return Err(io::Error::new(
                    io::ErrorKind::NotConnected,
                    "scheduler unavailable",
                ));
            }
        }
        Ok(())
    }
}

fn region_scope() -> ProfilingScope {
    ProfilingScope::Region(RegionPinner {
        from: (64, -32),
        to: (96, 0),
        world: 1,
    })
}

#[test]
fn world_counts_match_server_global_tick_and_region_scopes() {
    let host = Arc::new(TestWorld::default());
    let provider = FoliaWorldInfoProvider::new(host.clone());
    assert_eq!(
        provider.poll_counts(ProfilingScope::GlobalTick).unwrap(),
        Counts::default()
    );
    assert!(
        provider
            .poll_chunks(ProfilingScope::GlobalTick)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        provider.poll_counts(ProfilingScope::Server).unwrap(),
        Counts {
            players: 5,
            entities: i32::MIN + 1,
            tile_entities: 0,
            chunks: 5,
        }
    );
    assert!(host.calls.lock().unwrap().is_empty());
    assert_eq!(
        provider.poll_counts(region_scope()).unwrap(),
        Counts {
            players: 2,
            entities: 4,
            tile_entities: i32::MIN + 1,
            chunks: 19,
        }
    );
    assert_eq!(
        *host.calls.lock().unwrap(),
        [WorldCall::Queue(1, 5, -1, false)]
    );
}

#[test]
fn world_server_chunks_cache_known_centers_per_world_and_group_unknown_chunks() {
    let host = Arc::new(TestWorld::default());
    let provider = FoliaWorldInfoProvider::new(host.clone());
    let chunks = provider.poll_chunks(ProfilingScope::Server).unwrap();
    let coords = |group: &str| {
        chunks[group]
            .iter()
            .map(|chunk| {
                (
                    chunk.chunk.get_x(),
                    chunk.chunk.get_z(),
                    chunk.chunk.folia_region_id(),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        coords("Overworld [region=unknown]"),
        [(1, 0, -1), (4, 0, -1)]
    );
    assert_eq!(
        coords("Overworld region at -24, 24"),
        [(2, 0, 8), (3, 0, 8)]
    );
    assert_eq!(coords("Mod_outer_sky region at -8, -24"), [(-1, -2, 8)]);
    assert_eq!(
        chunks["Overworld region at -24, 24"][0]
            .entity_counts()
            .unwrap(),
        [("pig".into(), 2), ("cow".into(), 1)].into_iter().collect()
    );
    assert!(
        chunks["Overworld region at -24, 24"][1]
            .entity_counts()
            .unwrap()
            .is_empty()
    );
    assert!(host.calls.lock().unwrap().iter().all(|call| match call {
        WorldCall::Queue(_, _, _, owns) | WorldCall::Resolve(_, _, _, owns) => !owns,
    }));
}

#[test]
fn world_region_builds_chunks_on_owner_with_an_independent_center_lookup_per_chunk() {
    let host = Arc::new(TestWorld::default());
    let provider = FoliaWorldInfoProvider::new(host.clone());
    let groups = provider.poll_chunks(region_scope()).unwrap();
    assert_eq!(
        *host.calls.lock().unwrap(),
        [
            WorldCall::Queue(1, 5, -1, false),
            WorldCall::Resolve(1, 2, 0, true),
            WorldCall::Queue(1, 2, 0, true),
            WorldCall::Resolve(1, 3, 0, true),
            WorldCall::Queue(1, 3, 0, true),
            WorldCall::Resolve(1, 4, 0, true),
            WorldCall::Queue(1, 4, 0, true),
        ]
    );
    let chunks = &groups["the-world"];
    assert_eq!(
        chunks
            .iter()
            .map(|info| info.chunk.folia_region_id())
            .collect::<Vec<_>>(),
        [8, -1, -1]
    );
    assert_eq!(chunks[0].entity_counts().unwrap()["pig"], 2);
    assert!(chunks[1].entity_counts().unwrap().is_empty());
    for _ in 0..2 {
        let error = chunks[2].entity_counts().unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(
            error.to_string(),
            "Exception reading statistics for chunk 4, 0: entity enumeration failed"
        );
    }
    assert_eq!(FoliaChunkInfo::entity_type_name("Pig"), Some("Pig"));
    assert_eq!(FoliaChunkInfo::entity_type_name(None), None);
}

#[test]
fn world_chunk_counts_wait_for_region_tasks_and_cache_results() {
    let host = Arc::new(TestWorld {
        mode: QueueMode::DeferredChunks,
        ..Default::default()
    });
    let provider = FoliaWorldInfoProvider::new(host.clone());
    let groups = provider.poll_chunks(ProfilingScope::Server).unwrap();
    let tasks = std::mem::take(&mut *host.pending.lock().unwrap());
    assert_eq!(tasks.len(), 5);
    thread::scope(|scope| {
        scope.spawn(|| {
            for task in tasks {
                host.run(task);
            }
        });
        let chunk = &groups["Overworld region at -24, 24"][0];
        assert_eq!(
            chunk.entity_counts().unwrap(),
            chunk.entity_counts().unwrap()
        );
        assert_eq!(chunk.entity_counts().unwrap()["pig"], 2);
    });
}

#[test]
fn world_reports_scheduler_rejection_and_dropped_region_tasks() {
    let provider = FoliaWorldInfoProvider::new(Arc::new(TestWorld {
        mode: QueueMode::Reject,
        ..Default::default()
    }));
    assert_eq!(
        provider.poll_counts(region_scope()).unwrap_err().kind(),
        io::ErrorKind::NotConnected
    );
    assert_eq!(
        provider
            .poll_chunks(ProfilingScope::Server)
            .err()
            .unwrap()
            .kind(),
        io::ErrorKind::NotConnected
    );
    let provider = FoliaWorldInfoProvider::new(Arc::new(TestWorld {
        mode: QueueMode::Drop,
        ..Default::default()
    }));
    let error = provider.poll_counts(region_scope()).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
    assert!(
        error
            .to_string()
            .starts_with("Couldn't fetch localized world data")
    );
    assert_eq!(
        provider.poll_chunks(region_scope()).err().unwrap().kind(),
        io::ErrorKind::BrokenPipe
    );
    let chunks = provider.poll_chunks(ProfilingScope::Server).unwrap();
    let error = chunks["Mod_outer_sky region at -8, -24"][0]
        .entity_counts()
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
    assert!(
        error
            .to_string()
            .starts_with("Exception reading statistics for chunk -1, -2")
    );
}

#[test]
fn world_rules_take_defaults_only_from_first_world_and_packs_use_builder_content() {
    let provider = FoliaWorldInfoProvider::new(Arc::new(TestWorld::default()));
    let rules = provider.poll_game_rules();
    assert_eq!(rules.defaults.len(), 2);
    assert_eq!(rules.defaults["doWeatherCycle"], "true");
    assert_eq!(rules.defaults["unset"], "null");
    assert_eq!(rules.worlds["the-world"]["unset"], "null");
    assert_eq!(rules.worlds["the-world"]["doWeatherCycle"], "false");
    assert_eq!(rules.worlds["custom"]["doWeatherCycle"], "true");
    assert_eq!(rules.worlds["custom"]["late"], "6");
    let packs = provider.poll_data_packs();
    assert_eq!(
        packs,
        [
            DataPackInfo {
                name: "pack".into(),
                description: String::new(),
                source: "worlddir".into()
            },
            DataPackInfo {
                name: "vanilla".into(),
                description: String::new(),
                source: "builtin".into()
            },
        ]
    );
}
