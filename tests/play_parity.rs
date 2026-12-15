//! Verify local play across a restart and between two simultaneous socket peers.

use rustolia::play::{LocalServer, PlaySettings};
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

fn gradle(script: &str, task: &str, properties: &[String]) -> String {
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
        script,
        task,
    ])
    .args(properties)
    .output()
    .expect("start Gradle wrapper");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "Canvas {task} failed:\n{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    stdout.into_owned()
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn machine_fixture(world: &Path, visit: &str) {
    let stdout = gradle(
        "parity/copy/machines.gradle",
        ":canvas-server:rustoliaMachineFixture",
        &[
            format!("-PrustoliaWorld={}", world.display()),
            format!("-PrustoliaVisit={visit}"),
        ],
    );
    assert!(
        stdout.contains(&format!("TRACE machines {visit} 4 signs 3")),
        "{stdout}"
    );
}

fn machine_source(world: &Path) -> [Vec<u8>; 2] {
    let dimension = rustolia::level::dimension_path(world, "minecraft:overworld").unwrap();
    [world.join("level.dat"), dimension.join("region/r.0.0.mca")]
        .map(|path| std::fs::read(path).unwrap())
}

fn seed_flat(root: &Path) {
    use rustolia::region::ChunkPos;
    use rustolia::storage::{Compression, RegionPos, flat_chunk, write_new_chunks};

    std::fs::write(
        root.join("rustolia.flat"),
        b"Rustolia disposable flat world v1\n",
    )
    .unwrap();
    let chunks: Vec<_> = (0..5)
        .flat_map(|z| (0..5).map(move |x| flat_chunk(ChunkPos::new(x, z))))
        .collect();
    write_new_chunks(
        root,
        RegionPos { x: 0, z: 0 },
        &chunks,
        Compression::Deflate,
        0,
    )
    .unwrap();
}

fn seed_scoreboard(root: &Path) {
    seed_flat(root);
    let trace = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    gradle(
        "parity/level/scoreboard_packets.gradle",
        ":canvas-server:rustoliaScoreboardPackets",
        &[format!("-PrustoliaTrace={}", trace.path().display())],
    );
    let data = root.join("data/minecraft");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::copy(trace.path().join("seed.dat"), data.join("scoreboard.dat")).unwrap();
}

// Start with both targets one tick away. Disabling the cycle in the
// saved rules keeps the fixture dry throughout JVM startup and login.
fn seed_weather(root: &Path) {
    use rustolia::gamerules::SavedRules;
    use rustolia::nbt::{self, Compound, Tag};

    seed_flat(root);
    let mut rules = SavedRules::open_disposable(root).unwrap();
    rules.values.advance_time = false;
    rules.values.advance_weather = false;
    rules.save().unwrap();
    let fields = [
        ("clear_weather_time", Tag::Int(0)),
        ("rain_time", Tag::Int(1)),
        ("thunder_time", Tag::Int(1)),
        ("raining", Tag::Byte(0)),
        ("thundering", Tag::Byte(0)),
    ]
    .into_iter()
    .collect();
    let document: Compound = [
        ("DataVersion", Tag::Int(rustolia::chunk::DATA_VERSION)),
        ("data", Tag::Compound(fields)),
    ]
    .into_iter()
    .collect();
    let raw = nbt::write_file(&document).unwrap();
    std::fs::write(
        root.join("data/minecraft/weather.dat"),
        rustolia::storage::Compression::Gzip.encode(&raw).unwrap(),
    )
    .unwrap();
}

fn saved_map_checksums(root: &Path) -> [u32; 2] {
    use rustolia::nbt::{self, Tag};
    use rustolia::player_data::{PlayerData, player_path};

    let saved = |name: &str| {
        let path = root.join(format!("data/minecraft/maps/{name}.dat"));
        let bytes = rustolia::storage::Compression::Gzip
            .decode(&std::fs::read(path).unwrap(), 1 << 20)
            .unwrap();
        let mut file = nbt::read_file(&bytes, Default::default()).unwrap();
        assert_eq!(
            file.get("DataVersion"),
            Some(&Tag::Int(rustolia::chunk::DATA_VERSION))
        );
        let Some(Tag::Compound(data)) = file.remove("data") else {
            panic!("map {name} missing saved data");
        };
        data
    };
    assert_eq!(saved("last_id").get("map"), Some(&Tag::Int(1)));
    let uuid = rustolia::protocol::Profile::offline("RustoliaProbe")
        .unwrap()
        .id;
    let player = PlayerData::read(player_path(root, uuid), uuid).unwrap();
    assert_eq!(player.selected, 0);
    assert!((0..=40).all(|slot| slot == 8 || player.inventory(slot).unwrap().is_none()));
    let map = player.inventory(8).unwrap().as_ref().unwrap();
    assert_eq!((map.map_id(), map.count), (Some(1), 1));
    assert!(
        map.components()
            .get("minecraft:map_post_processing")
            .is_none()
    );
    std::array::from_fn(|id| {
        let data = saved(&id.to_string());
        let center = Tag::Int(64 * id as i32);
        assert_eq!(data.get("xCenter"), Some(&center));
        assert_eq!(data.get("zCenter"), Some(&center));
        assert_eq!(
            data.get("dimension"),
            Some(&Tag::String("minecraft:overworld".into()))
        );
        assert_eq!(
            data.get("scale").unwrap_or(&Tag::Byte(0)),
            &Tag::Byte(id as i8)
        );
        let Some(Tag::ByteArray(colors)) = data.get("colors") else {
            panic!("map {id} missing colors");
        };
        assert_eq!(colors.len(), 128 * 128);
        assert!(colors.iter().any(|&color| color != 0));
        let mut crc = flate2::Crc::new();
        crc.update(colors);
        crc.sum()
    })
}

fn check_map_packet(stdout: &str, checksum: u32) {
    // Canvas can route System.out through its timestamped logger.
    let reported = stdout.lines().find_map(|line| {
        line.split_once("TRACE map crc ")?
            .1
            .trim()
            .parse::<u32>()
            .ok()
    });
    assert_eq!(reported, Some(checksum), "{stdout}");
}

fn check_cartography(root: &Path, stdout: &str) {
    let maps = rustolia::maps::MapStore::open(root).unwrap();
    let mut source = maps.get(0).unwrap().unwrap().as_ref().clone();
    let locked = maps.get(1).unwrap().unwrap();
    let scaled = maps.get(2).unwrap().unwrap();
    assert!(maps.get(3).unwrap().is_none(), "unexpected map allocation");
    assert!(!source.locked && source.tracking && source.scale == 0);
    source.locked = true;
    assert!(source == *locked, "locking changed the original map data");
    let mut crc = flate2::Crc::new();
    crc.update(&locked.colors);
    check_map_packet(stdout, crc.sum());
    assert_eq!((scaled.x, scaled.z, scaled.scale), (64, 64, 1));
    assert!(!scaled.locked && scaled.tracking && scaled.colors.iter().all(|&color| color == 0));
}

fn check_cow_ages(root: &Path, visit: &str) {
    use rustolia::nbt::{self, Tag};

    let bytes = rustolia::storage::Compression::Gzip
        .decode(
            &std::fs::read(root.join("rustolia.mobs.dat")).unwrap(),
            1 << 20,
        )
        .unwrap();
    let data = nbt::read_file(&bytes, Default::default()).unwrap();
    let Some(Tag::List(cows)) = data.get("Entities") else {
        panic!("missing animal checkpoint");
    };
    let mut calves = 0;
    assert_eq!(cows.len(), 3);
    for entry in cows {
        let Tag::Compound(cow) = entry else {
            panic!("invalid cow")
        };
        assert!(matches!(cow.get("id"), Some(Tag::String(id)) if *id == "minecraft:cow"));
        assert_eq!(cow.get("InLove"), Some(&Tag::Int(0)));
        let (Some(&Tag::Int(age)), Some(&Tag::Int(forced))) =
            (cow.get("Age"), cow.get("ForcedAge"))
        else {
            panic!("missing cow ages");
        };
        if age < 0 {
            calves += 1;
            let locked = visit == "breedingSaved";
            assert_eq!(cow.get("AgeLocked"), Some(&Tag::Byte(locked.into())));
            assert!((-24000..0).contains(&age));
            if visit != "breeding" {
                // AgeableMob rounds the bonus down to whole seconds.
                assert!((2000..=2400).contains(&forced) && forced % 20 == 0);
                assert_eq!(cow.get("PersistenceRequired"), Some(&Tag::Byte(1)));
                if locked {
                    assert_eq!(age, -24000);
                }
            } else {
                assert_eq!(forced, 0);
            }
        } else {
            assert!((1..=6000).contains(&age), "parent breeding cooldown {age}");
            assert_eq!(forced, 0);
        }
    }
    assert_eq!(calves, 1);
}

static GRADLE: Mutex<()> = Mutex::new(());

#[test]
#[ignore = "requires the registry, terrain data and JDK 25"]
fn canvas_rejoins_saved_nether_and_end_worlds_with_independent_terrain() -> std::io::Result<()> {
    use rustolia::gamerules::{Rule, Value};
    use rustolia::level::BuiltinDimension::{End, Nether, Overworld};
    use rustolia::play::DedicatedWorld;
    use rustolia::player_data::{PlayerData, PlayerPose, PlayerStore};
    use rustolia::properties::ServerProperties;
    use rustolia::protocol::Profile;

    const POSE: [f64; 3] = [104.5, 150., 40.5];
    let _exclusive = GRADLE.lock().unwrap_or_else(|error| error.into_inner());
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let root = tempfile::tempdir()?;
    let properties = ServerProperties::from_bytes(
        b"server-port=0\nlevel-name=world\nonline-mode=false\nwhite-list=false\nlevel-seed=-123456789\n\
          generate-structures=false\nview-distance=2\nsimulation-distance=2\n",
    )?;
    let start = || {
        LocalServer::with_properties(
            DedicatedWorld::resolve(root.path(), &properties)?,
            registry.clone(),
            PlaySettings::default(),
        )
    };
    let profile = Profile::offline("RustoliaProbe")?;
    let path = root.path().join("world");
    let first = start()?;
    assert_eq!(first.dimensions(), [Overworld, Nether, End]);
    let [x, y, z] = first
        .world_access()
        .world_spawn()
        .unwrap()
        .pos
        .map(|coord| coord.floor() as i32);
    let compass = format!("{x},{y},{z}");
    first.check_health()?;
    first.shutdown()?;
    let store = PlayerStore::open_disposable(&path)?;
    for (dimension, case) in [(Nether, "Nether"), (End, "End")] {
        // Use the same column in both saved dimensions. The End view includes
        // the edge of the main island while keeping the dragon out of tracking range.
        let mut data = PlayerData::new_creative(
            &profile.name,
            profile.id,
            PlayerPose {
                pos: POSE,
                ..Default::default()
            },
        )?;
        data.set_dimension(dimension);
        data.set_portal_cooldown(300);
        store.save(&data)?;
        let server = start()?;
        assert!(server.dimension_access(dimension).is_some());
        // Natural spawns and ambient random ticks are independent of the saved dimension and terrain.
        let rules = server.game_rule_access_for(dimension).unwrap();
        let (ready, applied) = std::sync::mpsc::channel();
        server
            .world_access()
            .scheduler()
            .schedule_global(1, None, move |_, _| {
                let outcome = rules
                    .set(Rule::SpawnMobs, Value::Bool(false))
                    .and_then(|_| rules.set(Rule::RandomTickSpeed, Value::Int(0)));
                ready.send(outcome).unwrap();
            })
            .unwrap();
        assert!(
            applied
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
                .unwrap()
        );
        let visit = format!("mounted{case},{compass}");
        let stdout = gradle(
            "parity/play/trace.gradle",
            ":canvas-server:rustoliaLocalClient",
            &[
                format!("-PrustoliaPort={}", server.address().port()),
                format!("-PrustoliaVisit={visit}"),
            ],
        );
        assert!(
            stdout.contains(&format!("TRACE LocalClient {visit} verified 25 chunks")),
            "{stdout}"
        );
        server.check_health()?;
        server.save_all(true)?;
        server.shutdown()?;
        let saved = store.load(profile.id)?.unwrap();
        assert_eq!(saved.builtin_dimension()?, dimension);
        assert_eq!(saved.pose.pos, POSE);
        assert_eq!(saved.selected, 4);
    }
    Ok(())
}

fn visits(cases: &[(&str, &str)]) {
    // JVMs use one Gradle task directory and can generate a shared registry file.
    let _exclusive = GRADLE.lock().unwrap_or_else(|e| e.into_inner());
    if RegistrySnapshot::needs_export(VANILLA_SNAPSHOT).unwrap() {
        gradle(
            "parity/registry/dump.gradle",
            ":canvas-server:rustoliaRegistryDump",
            &[],
        );
    }
    let mut settings = PlaySettings::default();
    if matches!(
        cases[0].0,
        "bed"
            | "sleep"
            | "duel"
            | "duelFlush"
            | "duelShield"
            | "duelSword"
            | "thrownSurvival"
            | "pearl"
            | "xpBottle"
            | "splash"
            | "cloud"
    ) {
        settings.default_mode = rustolia::properties::GameMode::Survival;
    }
    if matches!(
        cases[0].0,
        "difficulty"
            | "teams"
            | "duel"
            | "duelFlush"
            | "duelShield"
            | "duelSword"
            | "thrownSurvival"
            | "thrownCreative"
            | "pearl"
            | "bossbar"
            | "worldSpawn"
            | "enchant"
            | "xp"
            | "effect"
            | "clear"
            | "give"
            | "trigger"
    ) {
        settings.operators = Some(Arc::new(rustolia::play::Operators::empty(2)));
    }
    if cases[0].0 == "regionbar" {
        settings.operators = Some(Arc::new(rustolia::play::Operators::empty(3)));
        settings.region_bars.tps_bar_format = "Players <players>".into();
        settings.region_bars.ram_bar_format = "Memory %percent%".into();
    }
    if cases[0].0 == "teams" {
        // Isolate scoreboard and death chat from the nearby player's
        // movement, damage and animation packets during the fall.
        settings.default_mode = rustolia::properties::GameMode::Survival;
        settings.visuals.dont_track_players_in_entity_tracking = true;
    }
    if cases[0].0 == "spawners" {
        // Both spawners are outside the activation radius. Preserve the
        // starting countdown while exercising Paper's extended delay tags.
        settings.spawner.required_player_range = 1;
        settings.spawner.min_spawn_delay = 40_000;
        settings.spawner.max_spawn_delay = 50_000;
    }
    if cases[0].0 == "redstoneDisabled" {
        settings.disable_signals = true;
    }
    if cases[0].0 == "barrel" {
        settings.purpur_containers.barrel_rows = 6;
    }
    if cases[0].0 == "chestLidOverride" {
        settings.chests_can_open_with_full_block_above = true;
    }
    if cases.first().unwrap().0 == "playerLatency" {
        settings.alternative_player_list_tick = true;
        settings.player_info_send_interval = 5;
    }
    if matches!(
        cases.first().unwrap().0,
        "harvest" | "enchantedMining" | "doors"
    ) {
        use rustolia::loot::{LootTables, VANILLA_LOOT};
        if !Path::new(VANILLA_LOOT).exists() {
            gradle(
                "parity/loot/trace.gradle",
                ":canvas-server:rustoliaLootDump",
                &[],
            );
        }
        settings.loot = Some(Arc::new(LootTables::load(VANILLA_LOOT).unwrap()));
    }
    if cases.first().unwrap().0 == "terrain" {
        settings.terrain_seed = Some(-123456789);
        for &(path, script, task) in rustolia::generation::LATEST_INPUTS {
            if !Path::new(path).exists() {
                gradle(script, task, &[]);
            }
        }
    }
    let registries = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap());
    if cases.first().unwrap().0 == "movementInputs" {
        settings.rate = rustolia::tick::TickRate::new(60.).unwrap();
    }
    if matches!(cases.first().unwrap().0, "armor" | "foodEffects") {
        use rustolia::armor::{Armor, VANILLA_ARMOR};
        if !Path::new(VANILLA_ARMOR).exists() {
            gradle(
                "parity/armor/trace.gradle",
                ":canvas-server:rustoliaArmorDump",
                &[],
            );
        }
        settings.armor = Some(Arc::new(Armor::load(VANILLA_ARMOR, &registries).unwrap()));
    }
    if matches!(cases[0].0, "buckets" | "cauldron") {
        use rustolia::targeting::{Targeting, VANILLA_TARGETS};
        if !Path::new(VANILLA_TARGETS).exists() {
            gradle(
                "parity/targeting/trace.gradle",
                ":canvas-server:rustoliaTargetDump",
                &[],
            );
        }
        settings.targeting = Some(Arc::new(
            Targeting::load(VANILLA_TARGETS, &registries).unwrap(),
        ));
    }
    if matches!(cases[0].0, "liquid" | "buckets" | "cauldron" | "snow") {
        use rustolia::fluids::{Fluids, VANILLA_FLUIDS};
        if !Path::new(VANILLA_FLUIDS).exists() {
            gradle(
                "parity/fluids/trace.gradle",
                ":canvas-server:rustoliaFluidDump",
                &[],
            );
        }
        settings.fluids = Some(Arc::new(Fluids::load(VANILLA_FLUIDS, &registries).unwrap()));
    }
    if matches!(cases[0].0, "maps" | "cartography") {
        use rustolia::maps::colors::{Colors, VANILLA_MAP_COLORS};
        if !Path::new(VANILLA_MAP_COLORS).exists() {
            gradle(
                "parity/registry/map_colors.gradle",
                ":canvas-server:rustoliaMapColorsDump",
                &[],
            );
        }
        settings.map_colors = Some(Arc::new(
            Colors::load(VANILLA_MAP_COLORS, &registries).unwrap(),
        ));
    }
    if matches!(
        cases[0].0,
        "craft" | "stew" | "fireworks" | "books" | "maps" | "smelt"
    ) {
        use rustolia::crafting::{RecipeBook, VANILLA_RECIPES};
        if !Path::new(VANILLA_RECIPES).exists()
            || RecipeBook::load(VANILLA_RECIPES, &registries)
                .unwrap()
                .displays()
                .is_empty()
        {
            gradle(
                "parity/crafting/trace.gradle",
                ":canvas-server:rustoliaCraftingDump",
                &[],
            );
        }
        settings.recipes = Some(Arc::new(
            RecipeBook::load(VANILLA_RECIPES, &registries).unwrap(),
        ));
    }
    if matches!(
        cases.first().unwrap().0,
        "eat" | "drink" | "foodEffects" | "chorus" | "ominous" | "stew" | "cauldron"
    ) {
        use rustolia::consumption::{Consumables, VANILLA_CONSUMABLES};
        if !Path::new(VANILLA_CONSUMABLES).exists() {
            gradle(
                "parity/consumption/trace.gradle",
                ":canvas-server:rustoliaConsumptionDump",
                &[],
            );
        }
        settings.consumables = Some(Arc::new(
            Consumables::load(VANILLA_CONSUMABLES, &registries).unwrap(),
        ));
    }
    if cases.first().unwrap().0 == "grindstone" {
        use rustolia::grindstone::{Grindstones, VANILLA_GRINDSTONE};
        if !Path::new(VANILLA_GRINDSTONE).exists() {
            gradle(
                "parity/grindstone/trace.gradle",
                ":canvas-server:rustoliaGrindstoneDump",
                &[],
            );
        }
        settings.grindstones = Some(Arc::new(
            Grindstones::load(VANILLA_GRINDSTONE, &registries).unwrap(),
        ));
    }
    if cases.first().unwrap().0 == "smithing" {
        use rustolia::smithing::{Smithing, VANILLA_SMITHING};
        if !Path::new(VANILLA_SMITHING).exists() {
            gradle(
                "parity/smithing/trace.gradle",
                ":canvas-server:rustoliaSmithingDump",
                &[],
            );
        }
        settings.smithing = Some(Arc::new(
            Smithing::load(VANILLA_SMITHING, &registries).unwrap(),
        ));
    }
    if matches!(
        cases[0].0,
        "brew" | "drink" | "copyMachines" | "splash" | "cloud"
    ) {
        use rustolia::brewing::{Brewing, VANILLA_BREWING};
        if !Path::new(VANILLA_BREWING).exists() {
            gradle(
                "parity/brewing/trace.gradle",
                ":canvas-server:rustoliaBrewingDump",
                &[],
            );
        }
        settings.brewing = Some(Arc::new(
            Brewing::load(VANILLA_BREWING, &registries).unwrap(),
        ));
        if matches!(cases[0].0, "brew" | "drink") {
            settings.rate = rustolia::tick::TickRate::new(80.).unwrap();
        }
    }
    if cases.first().unwrap().0 == "stonecutter" {
        use rustolia::stonecutter::{Stonecutters, VANILLA_STONECUTTER};
        if !Path::new(VANILLA_STONECUTTER).exists() {
            gradle(
                "parity/stonecutter/trace.gradle",
                ":canvas-server:rustoliaStonecutterDump",
                &[],
            );
        }
        settings.stonecutters = Some(Arc::new(
            Stonecutters::load(VANILLA_STONECUTTER, &registries).unwrap(),
        ));
    }
    if matches!(cases[0].0, "anvil" | "enchant") {
        use rustolia::anvil::{Anvils, VANILLA_ANVIL};
        if !Path::new(VANILLA_ANVIL).exists() {
            gradle(
                "parity/anvil/trace.gradle",
                ":canvas-server:rustoliaAnvilDump",
                &[],
            );
        }
        settings.anvils = Some(Arc::new(Anvils::load(VANILLA_ANVIL, &registries).unwrap()));
    }
    if cases.first().unwrap().0 == "table" {
        use rustolia::enchanting::{Enchanting, VANILLA_ENCHANTING};
        if !Path::new(VANILLA_ENCHANTING).exists() {
            gradle(
                "parity/enchanting/trace.gradle",
                ":canvas-server:rustoliaEnchantingDump",
                &[],
            );
        }
        settings.enchanting = Some(Arc::new(
            Enchanting::load(VANILLA_ENCHANTING, &registries).unwrap(),
        ));
    }
    if matches!(cases[0].0, "craft" | "smelt") {
        // The recipe book assertions isolate explicit crafting and furnace
        // awards from the inventory-change recipe advancement triggers.
        settings.disable_criterion_trigger = true;
    }
    if matches!(cases[0].0, "smelt" | "copyMachines") {
        use rustolia::furnace::{Furnaces, VANILLA_FURNACES};
        if !Path::new(VANILLA_FURNACES).exists()
            || Furnaces::load(VANILLA_FURNACES, &registries)
                .unwrap()
                .displays()
                .is_empty()
        {
            gradle(
                "parity/furnace/trace.gradle",
                ":canvas-server:rustoliaFurnaceDump",
                &[],
            );
        }
        settings.furnaces = Some(Arc::new(
            Furnaces::load(VANILLA_FURNACES, &registries).unwrap(),
        ));
    }
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("local-play-{}-{nonce}", std::process::id()));
    let machines = if cases[0].0 == "copyMachines" {
        let source = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        machine_fixture(source.path(), "create");
        let before = machine_source(source.path());
        let copy = rustolia::level::copy_world(source.path(), &path).unwrap();
        Some((source, before, copy))
    } else {
        std::fs::create_dir(&path).unwrap();
        None
    };
    let world = Scratch(path);
    match cases[0].0 {
        "weather" => seed_weather(&world.0),
        "scoreboard" => seed_scoreboard(&world.0),
        _ => {}
    }
    let mut saved_weather: Option<(i64, rustolia::level::WeatherData)> = None;
    let mut saved_experience = None;
    let mut saved_enchantment_seed = None;
    let mut saved_mob = None;
    let mut saved_bone_meal = None;
    let mut saved_birch = None;
    let mut saved_square_tree = None;
    let mut saved_stopwatch = None;
    let mut saved_maps = None;
    let mut splash_ticks = [3240, 3600];
    let mut saved_cloud = None;
    for &(visit, expected) in cases {
        if visit == "enchantSaved" {
            settings.enchant_command.uncap_max_level = true;
        }
        if visit.starts_with("duel") {
            settings.flush_location_while_knockback = matches!(visit, "duelFlush" | "duelFilter");
            settings.filter_velocity_packet = matches!(visit, "duelSaved" | "duelFilter");
            settings.combat.imitate_sword_blocking = visit == "duelSword";
        }
        let server =
            LocalServer::with_settings(&world.0, 0, Arc::clone(&registries), settings.clone())
                .unwrap();
        let access = server.world_access();
        assert!(access.set_view_distance(2));
        assert!(access.set_simulation_distance(2));
        if visit == "terrain" {
            use rustolia::gamerules::{Rule, Value};
            let rules = server.game_rule_access();
            let (ready, applied) = std::sync::mpsc::channel();
            access
                .scheduler()
                .schedule_global(1, None, move |_, _| {
                    ready
                        .send(rules.set(Rule::RespawnRadius, Value::Int(0)))
                        .unwrap();
                })
                .unwrap();
            assert!(
                applied
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .unwrap()
                    .unwrap()
            );
        }
        if matches!(
            visit,
            "difficulty"
                | "teams"
                | "duel"
                | "duelFlush"
                | "duelShield"
                | "duelSword"
                | "thrownSurvival"
                | "thrownCreative"
                | "pearl"
                | "bossbar"
                | "regionbar"
                | "worldSpawn"
                | "enchant"
                | "xp"
                | "effect"
                | "clear"
                | "give"
                | "trigger"
        ) {
            assert_eq!(
                server
                    .set_operator("RustoliaProbe", true)
                    .unwrap()
                    .as_deref(),
                Some("RustoliaProbe")
            );
        }
        if matches!(
            visit,
            "eat"
                | "drink"
                | "foodEffects"
                | "stew"
                | "chorus"
                | "submerge"
                | "armor"
                | "movementInputs"
                | "xpBottle"
                | "deadDisconnect"
        ) {
            use rustolia::player_data::{PlayerData, PlayerPose, PlayerStore, Vitals};
            let profile = rustolia::protocol::Profile::offline("RustoliaProbe").unwrap();
            let mut data = PlayerData::new_creative(
                &profile.name,
                profile.id,
                PlayerPose {
                    pos: if visit == "chorus" {
                        [40., 72., 40.]
                    } else {
                        [40.5, 64., 40.5]
                    },
                    grounded: true,
                    ..Default::default()
                },
            )
            .unwrap();
            data.set_vitals(Vitals {
                health: if visit == "drink" { 10. } else { 20. },
                food: 10,
                saturation: 0.,
                ..Default::default()
            })
            .unwrap();
            if visit == "xpBottle" {
                data.set_abilities(rustolia::player_data::PlayerAbilities::new(
                    rustolia::properties::GameMode::Survival,
                ))
                .unwrap();
                data.set_stack(
                    0,
                    Some(rustolia::player_data::Item::new("experience_bottle", 2).unwrap()),
                )
                .unwrap();
            }
            if visit == "submerge" {
                data.set_exposure(rustolia::player_data::Exposure {
                    air: 20,
                    max_air: 20,
                    ..Default::default()
                })
                .unwrap();
            }
            if visit == "deadDisconnect" {
                let mut effects = rustolia::effects::ActiveEffects::default();
                effects
                    .drink(&[rustolia::brewing::Effect {
                        effect: "minecraft:fire_resistance".into(),
                        duration: 3500,
                        amplifier: 0,
                        visible: true,
                        icon: true,
                        ambient: false,
                        instant: false,
                    }])
                    .unwrap();
                data.set_active_effects(&effects).unwrap();
            }
            PlayerStore::open_disposable(&world.0)
                .unwrap()
                .save(&data)
                .unwrap();
        }
        if matches!(visit, "anvil" | "table") {
            use rustolia::player_data::{PlayerData, PlayerPose, PlayerStore};
            let profile = rustolia::protocol::Profile::offline("RustoliaProbe").unwrap();
            let mut data = PlayerData::new_creative(
                &profile.name,
                profile.id,
                PlayerPose {
                    pos: [40.5, 64., 40.5],
                    grounded: true,
                    ..Default::default()
                },
            )
            .unwrap();
            data.set_experience(rustolia::experience::Experience {
                seed: 8921,
                progress: 0.5,
                total: 1024,
                level: 30,
                score: 12,
            })
            .unwrap();
            PlayerStore::open_disposable(&world.0)
                .unwrap()
                .save(&data)
                .unwrap();
        }
        let thrown = matches!(visit, "thrownSurvival" | "thrownCreative" | "pearl");
        if thrown
            || matches!(
                visit,
                "duel" | "duelFlush" | "duelShield" | "duelSword" | "splash" | "cloud"
            )
        {
            use rustolia::player_data::{
                PlayerAbilities, PlayerData, PlayerPose, PlayerStore, Vitals,
            };
            use rustolia::properties::GameMode;
            let store = PlayerStore::open_disposable(&world.0).unwrap();
            let guest = match visit {
                "splash" | "cloud" => [40.5, 64., 41.625],
                _ if thrown => [42.5, 64., 40.5],
                _ => [40.5, 64., 42.5],
            };
            for (name, pos) in [
                ("RustoliaProbe", [40.5, 64., 40.5]),
                ("RustoliaGuest", guest),
            ] {
                let profile = rustolia::protocol::Profile::offline(name).unwrap();
                let pose = PlayerPose {
                    pos,
                    grounded: true,
                    ..Default::default()
                };
                let mut data = PlayerData::new_creative(name, profile.id, pose).unwrap();
                if visit != "thrownCreative" {
                    data.set_abilities(PlayerAbilities::new(GameMode::Survival))
                        .unwrap();
                }
                if matches!(visit, "splash" | "cloud") && name == "RustoliaProbe" {
                    let item = if visit == "cloud" {
                        "lingering_potion"
                    } else {
                        "splash_potion"
                    };
                    let mut potion = rustolia::player_data::Item::new(item, 1).unwrap();
                    potion.set_potion("swiftness", &registries).unwrap();
                    data.set_stack(0, Some(potion)).unwrap();
                }
                if thrown && name == "RustoliaProbe" {
                    let items: &[(usize, &str)] = if visit == "pearl" {
                        &[(0, "ender_pearl")]
                    } else {
                        &[(0, "snowball"), (40, "blue_egg")]
                    };
                    for &(slot, id) in items {
                        data.set_stack(
                            slot,
                            Some(rustolia::player_data::Item::new(id, 2).unwrap()),
                        )
                        .unwrap();
                    }
                }
                if matches!(visit, "duelShield" | "duelSword") {
                    let (slot, id) = match (name, visit) {
                        ("RustoliaGuest", "duelSword") => (0, "iron_sword"),
                        ("RustoliaGuest", _) => (40, "shield"),
                        _ => (1, "iron_axe"),
                    };
                    data.set_stack(slot, Some(rustolia::player_data::Item::new(id, 1).unwrap()))
                        .unwrap();
                }
                if visit == "duelFlush" && name == "RustoliaGuest" {
                    // Prevent healing before the first gamerule command.
                    data.set_vitals(Vitals {
                        health: 3.,
                        food: 10,
                        saturation: 0.,
                        ..Default::default()
                    })
                    .unwrap();
                }
                store.save(&data).unwrap();
            }
        }
        if visit == "cloudSaved" {
            // Watch the saved cloud from outside its radius. Neither original
            // recipient is online, so reapplication cannot consume the cloud.
            use rustolia::player_data::{PlayerAbilities, PlayerData, PlayerPose, PlayerStore};
            let name = "RustoliaWatcher";
            let id = rustolia::protocol::Profile::offline(name).unwrap().id;
            let pose = PlayerPose {
                pos: [46.5, 64., 41.625],
                grounded: true,
                ..Default::default()
            };
            let mut watcher = PlayerData::new_creative(name, id, pose).unwrap();
            watcher
                .set_abilities(PlayerAbilities::new(
                    rustolia::properties::GameMode::Survival,
                ))
                .unwrap();
            PlayerStore::open_disposable(&world.0)
                .unwrap()
                .save(&watcher)
                .unwrap();
        }
        let address = server.address();
        assert!(address.ip().is_loopback());
        let stdout = gradle(
            "parity/play/trace.gradle",
            ":canvas-server:rustoliaLocalClient",
            &[
                format!("-PrustoliaPort={}", address.port()),
                format!("-PrustoliaVisit={visit}"),
            ],
        );
        server.shutdown().unwrap();
        if matches!(visit, "cloud" | "cloudSaved") {
            let (uuid, radius) = stdout
                .lines()
                .find_map(|line| line.split_once("TRACE cloud ")?.1.trim().split_once(' '))
                .expect("client reported cloud UUID and radius");
            let radius = radius.parse::<f32>().unwrap();
            if let Some((expected, previous)) = &saved_cloud {
                assert_eq!(uuid, expected, "cloud replaced after restart");
                assert!(radius <= *previous, "cloud radius reset on reload");
            } else {
                saved_cloud = Some((uuid.to_owned(), radius));
            }
        }
        if matches!(visit, "splash" | "splashSaved" | "cloud") {
            use rustolia::effects::Kind;
            let store = rustolia::player_data::PlayerStore::open_disposable(&world.0).unwrap();
            for (name, ticks) in ["RustoliaProbe", "RustoliaGuest"]
                .into_iter()
                .zip(&mut splash_ticks)
            {
                let id = rustolia::protocol::Profile::offline(name).unwrap().id;
                let data = store.load(id).unwrap().unwrap();
                assert_eq!(data.inventory(0), Some(&None));
                let effects = data.active_effects().unwrap();
                assert_eq!(effects.iter().len(), 1);
                let speed = effects.get(Kind::Speed).unwrap().current();
                assert_eq!(speed.amplifier, 0);
                assert!(speed.visible && speed.icon && !speed.ambient);
                let upper = if visit == "cloud" { 900 } else { *ticks - 1 };
                assert!(
                    (1..=upper).contains(&speed.duration),
                    "{name} on {visit} had {speed:?}"
                );
                *ticks = speed.duration;
            }
        }
        if visit == "pearl" {
            use rustolia::player_data::{Item, PlayerStore};
            let store = PlayerStore::open_disposable(&world.0).unwrap();
            let load = |name| {
                store
                    .load(rustolia::protocol::Profile::offline(name).unwrap().id)
                    .unwrap()
                    .unwrap()
            };
            let actor = load("RustoliaProbe");
            let guest = load("RustoliaGuest");
            assert_eq!(
                actor.inventory(0),
                Some(&Some(Item::new("ender_pearl", 1).unwrap()))
            );
            assert_eq!(actor.vitals().unwrap().health, 15.);
            let [x, y, z] = actor.pose.pos;
            assert!(
                (x - 40.5).abs() < 0.03
                    && (65.46..65.52).contains(&y)
                    && (41.95..42.02).contains(&z)
            );
            assert_eq!(guest.pose.pos, [42.5, 64., 40.5]);
            assert_eq!(guest.vitals().unwrap().health, 20.);
        } else if thrown {
            use rustolia::player_data::{Item, PlayerStore};
            let id = rustolia::protocol::Profile::offline("RustoliaProbe")
                .unwrap()
                .id;
            let player = PlayerStore::open_disposable(&world.0)
                .unwrap()
                .load(id)
                .unwrap()
                .unwrap();
            let count = if visit == "thrownCreative" { 2 } else { 1 };
            for (slot, id) in [(0, "snowball"), (40, "blue_egg")] {
                assert_eq!(
                    player.inventory(slot),
                    Some(&Some(Item::new(id, count).unwrap())),
                    "{id} on {visit}"
                );
            }
        }
        if visit.starts_with("duel") {
            let store = rustolia::player_data::PlayerStore::open_disposable(&world.0).unwrap();
            let guest = match visit {
                "duel" | "duelShield" => 19.,
                "duelSword" => 15.,
                "duelSwordOff" => 14.,
                "duelSaved" => 18.,
                "duelFlush" => 1.,
                "duelFilter" => 0.,
                _ => unreachable!(),
            };
            for (name, expected) in [("RustoliaProbe", 20.), ("RustoliaGuest", guest)] {
                let id = rustolia::protocol::Profile::offline(name).unwrap().id;
                let data = store.load(id).unwrap().unwrap();
                assert_eq!(data.vitals().unwrap().health, expected, "{name} on {visit}");
                if visit.starts_with("duelSword") {
                    let (slot, id) = if name == "RustoliaGuest" {
                        (0, "iron_sword")
                    } else {
                        (1, "iron_axe")
                    };
                    let pristine = rustolia::player_data::Item::new(id, 1).unwrap();
                    assert_eq!(
                        data.inventory(slot),
                        Some(&Some(pristine)),
                        "{name} on {visit}"
                    );
                }
                if visit == "duelShield" {
                    let (slot, id, damage) = if name == "RustoliaGuest" {
                        (40, "minecraft:shield", 10)
                    } else {
                        (1, "minecraft:iron_axe", 0)
                    };
                    let item = data.inventory(slot).unwrap().as_ref().unwrap();
                    assert_eq!(
                        (item.id.as_str(), item.count, item.damage()),
                        (id, 1, damage)
                    );
                }
                if expected == 0. {
                    assert_eq!(data.last_death().unwrap().unwrap().1, [40, 64, 42]);
                } else {
                    assert!(data.last_death().unwrap().is_none());
                }
            }
        }
        if matches!(visit, "regionbar" | "regionbarSaved") {
            use rustolia::nbt::{Compound, Tag};
            use rustolia::player_data::{PlayerData, player_path};
            let id = rustolia::protocol::Profile::offline("RustoliaProbe")
                .unwrap()
                .id;
            let player = PlayerData::read(player_path(&world.0, id), id).unwrap();
            // Disabled entries retain their placement. The default boss
            // placement and disabled flag are both omitted by the codec.
            let mut ram = Compound::new();
            if visit == "regionbar" {
                ram.insert("enabled", Tag::Byte(1));
            }
            let mut tps = ram.clone();
            tps.insert("placement", Tag::String("ACTION_BAR".into()));
            assert_eq!(player.as_nbt().get("TpsBar"), Some(&Tag::Compound(tps)));
            assert_eq!(player.as_nbt().get("RamBar"), Some(&Tag::Compound(ram)));
        }
        if matches!(visit, "bed" | "bedSaved" | "sleep") {
            use rustolia::nbt::Tag;
            use rustolia::player_data::{PlayerData, player_path};
            let id = rustolia::protocol::Profile::offline("RustoliaProbe")
                .unwrap()
                .id;
            let player = PlayerData::read(player_path(&world.0, id), id).unwrap();
            if visit == "sleep" {
                assert_eq!(player.pose.pos, [40.5, 64., 40.5]);
                let stone = player.inventory(0).unwrap().as_ref().unwrap();
                assert_eq!((stone.id.as_str(), stone.count), ("minecraft:stone", 1));
            } else {
                assert!(player.inventory(0).unwrap().is_none());
            }
            let spawn = player.as_nbt().get("respawn");
            if visit != "bedSaved" {
                let Some(Tag::Compound(home)) = spawn else {
                    panic!("missing personal bed spawn");
                };
                assert_eq!(
                    home.get("dimension"),
                    Some(&Tag::String("minecraft:overworld".into()))
                );
                assert_eq!(home.get("pos"), Some(&Tag::IntArray(vec![42, 64, 40])));
                assert_eq!(home.get("yaw"), Some(&Tag::Float(0)));
                assert_eq!(home.get("pitch"), Some(&Tag::Float(0)));
                assert!(matches!(home.get("forced"), None | Some(Tag::Byte(0))));
            } else {
                assert!(spawn.is_none(), "missing bed did not clear the spawn");
                assert_eq!(player.pose.pos, [40.5, 64., 40.5]);
                assert_eq!(player.last_death().unwrap().unwrap().1, [41, 64, 40]);
            }
        }
        if visit == "maps" {
            saved_maps = Some(saved_map_checksums(&world.0));
        } else if visit == "mapsSaved" {
            let checksums = saved_map_checksums(&world.0);
            assert_eq!(checksums, saved_maps.unwrap());
            check_map_packet(&stdout, checksums[1]);
        } else if matches!(visit, "cartography" | "cartographySaved") {
            check_cartography(&world.0, &stdout);
        }
        if matches!(visit, "stopwatch" | "stopwatchSaved") {
            let elapsed = stdout
                .lines()
                .find_map(|line| line.split_once("TRACE stopwatch "))
                .expect("client reported elapsed milliseconds")
                .1
                .trim()
                .parse::<u64>()
                .unwrap();
            if visit == "stopwatchSaved" {
                assert!(
                    elapsed >= saved_stopwatch.unwrap(),
                    "stopwatch went backwards"
                );
            } else {
                saved_stopwatch = Some(elapsed);
            }
        }
        if matches!(visit, "farming" | "farmingSaved") {
            let count: u8 = stdout
                .lines()
                .find_map(|line| line.split_once("TRACE farming bone meal "))
                .expect("client reported remaining bone meal")
                .1
                .trim()
                .parse()
                .unwrap();
            assert!((2..=4).contains(&count));
            if visit == "farmingSaved" {
                assert_eq!(saved_bone_meal, Some(count));
            } else {
                saved_bone_meal = Some(count);
            }
        }
        if matches!(visit, "birch" | "birchSaved") {
            use rustolia::player_data::{PlayerData, player_path};
            use rustolia::region::ChunkPos;
            let [meals, height, corners]: [u16; 3] = stdout
                .lines()
                .find_map(|line| line.split_once("TRACE birch "))
                .expect("client reported birch growth")
                .1
                .split_whitespace()
                .map(|n| n.parse::<u16>().unwrap())
                .collect::<Vec<_>>()
                .try_into()
                .unwrap();
            assert!((1..=62).contains(&meals) && (5..=7).contains(&height));
            let tree = (meals, height, corners);
            if visit == "birchSaved" {
                assert_eq!(
                    saved_birch,
                    Some(tree),
                    "birch or inventory changed on restart"
                );
            } else {
                saved_birch = Some(tree);
            }
            let rules = rustolia::gamerules::SavedRules::open_disposable(&world.0)
                .unwrap()
                .values;
            assert_eq!(rules.random_tick_speed, 0);
            let id = rustolia::protocol::Profile::offline("RustoliaProbe")
                .unwrap()
                .id;
            let data = PlayerData::read(player_path(&world.0, id), id).unwrap();
            assert_eq!(data.selected, 1);
            let sapling = data.inventory(0).unwrap().as_ref().unwrap();
            assert_eq!(
                (sapling.id.as_str(), sapling.count),
                ("minecraft:birch_sapling", 1)
            );
            let meal = data.inventory(1).unwrap().as_ref().unwrap();
            assert_eq!(
                (meal.id.as_str(), u16::from(meal.count)),
                ("minecraft:bone_meal", meals)
            );
            assert!((2..=40).all(|slot| data.inventory(slot).unwrap().is_none()));
            let pos = ChunkPos::new(2, 2);
            let mut region = rustolia::storage::RegionFile::open(&world.0, pos.into()).unwrap();
            let trunk = region.read_chunk(pos).unwrap().unwrap();
            let canopy = region.read_chunk(ChunkPos::new(3, 2)).unwrap().unwrap();
            let top = 63 + i32::from(height);
            assert!(*trunk.block(47, 63, 40).unwrap().name() == "minecraft:dirt");
            for y in 64..=top {
                let log = trunk.block(47, y, 40).unwrap();
                assert!(
                    *log.name() == "minecraft:birch_log" && *log.property("axis").unwrap() == "y"
                );
            }
            let leaf = canopy.block(48, top, 40).unwrap();
            assert!(*leaf.name() == "minecraft:birch_leaves");
            assert!(*leaf.property("persistent").unwrap() == "false");
            assert!(*leaf.property("distance").unwrap() == "1");
        }
        if matches!(visit, "paleOak" | "paleOakSaved" | "jungle" | "jungleSaved") {
            use rustolia::region::ChunkPos;
            let jungle = visit.starts_with("jungle");
            let (marker, log_name, trunk_top) = if jungle {
                ("TRACE jungle ", "minecraft:jungle_log", 72)
            } else {
                ("TRACE paleOak ", "minecraft:pale_oak_log", 66)
            };
            let trace = stdout
                .lines()
                .find_map(|line| line.split_once(marker))
                .expect("client reported 2x2 sapling growth")
                .1
                .trim();
            let (meals, shape) = trace.split_once(' ').unwrap();
            assert!((1..=62).contains(&meals.parse::<u8>().unwrap()));
            assert!(shape.contains('F'));
            assert_eq!(shape.contains(['N', 'E', 'S', 'W']), jungle);
            if visit.ends_with("Saved") {
                assert_eq!(
                    saved_square_tree.as_deref(),
                    Some(trace),
                    "tree, vine attachments or inventory changed"
                );
            } else {
                saved_square_tree = Some(trace.to_owned());
            }
            let mut region =
                rustolia::storage::RegionFile::open(&world.0, ChunkPos::new(2, 2).into()).unwrap();
            for (x, z) in [(47, 47), (48, 47), (47, 48), (48, 48)] {
                let chunk = region
                    .read_chunk(ChunkPos::new(x >> 4, z >> 4))
                    .unwrap()
                    .unwrap();
                assert!(*chunk.block(x, 63, z).unwrap().name() == "minecraft:dirt");
                for y in 64..=trunk_top {
                    let log = chunk.block(x, y, z).unwrap();
                    assert!(*log.name() == log_name && *log.property("axis").unwrap() == "y");
                }
            }
        }
        if matches!(
            visit,
            "mobs"
                | "mobsSaved"
                | "husbandry"
                | "husbandrySaved"
                | "breeding"
                | "breedingSaved"
                | "breedingLocked"
        ) {
            let marker = match visit.trim_end_matches("Saved") {
                "husbandry" => "TRACE mob sheep ",
                "breeding" | "breedingLocked" => {
                    check_cow_ages(&world.0, visit);
                    "TRACE mob calf "
                }
                _ => "TRACE mob pig ",
            };
            let uuid = stdout
                .lines()
                .find_map(|line| line.split_once(marker).map(|(_, id)| id.trim()))
                .expect("client reported mob UUID");
            if visit.ends_with("Saved") || visit == "breedingLocked" {
                assert_eq!(saved_mob.as_deref(), Some(uuid), "mob changed on restart");
            } else {
                saved_mob = Some(uuid.to_owned());
            }
        }
        if matches!(visit, "weather" | "weatherSaved") {
            use rustolia::clocks::{OVERWORLD, WorldClocks};
            let rules = rustolia::gamerules::SavedRules::open_disposable(&world.0)
                .unwrap()
                .values;
            assert!(rules.advance_weather && !rules.advance_time);
            let clocks = WorldClocks::open_disposable(&world.0, &registries).unwrap();
            assert_eq!(clocks.state(OVERWORLD).unwrap().total_ticks, 0);
            let weather = rustolia::level::Dimension {
                id: OVERWORLD.to_owned(),
                path: world.0.clone(),
            }
            .weather()
            .unwrap()
            .unwrap();
            assert!(weather.raining && weather.thundering);
            assert_eq!(weather.clear_weather_time, 0);
            assert!((1..=24_000).contains(&weather.rain_time));
            assert!((1..=15_600).contains(&weather.thunder_time));
            if let Some((time, previous)) = saved_weather {
                // Both timers resume on the same global tick as game time.
                let elapsed = clocks.game_time() - time;
                assert!(elapsed > 0);
                assert_eq!(i64::from(previous.rain_time - weather.rain_time), elapsed);
                assert_eq!(
                    i64::from(previous.thunder_time - weather.thunder_time),
                    elapsed
                );
            }
            saved_weather = Some((clocks.game_time(), weather));
        }
        if cases[0].0 == "deadDisconnect" {
            use rustolia::experience::Experience;
            use rustolia::player_data::{PlayerStore, RespawnExperience};
            let id = rustolia::protocol::Profile::offline("RustoliaProbe")
                .unwrap()
                .id;
            let store = PlayerStore::open_disposable(&world.0).unwrap();
            let mut data = store.load(id).unwrap().unwrap();
            let (dimension, death) = data.last_death().unwrap().unwrap();
            assert_eq!(dimension, "minecraft:overworld");
            assert_eq!(death, [1576, 64, 40]);
            let dead = matches!(visit, "deadDisconnect" | "deadWait");
            assert_eq!(data.active_effects().unwrap().is_empty(), !dead);
            assert_eq!(data.vitals().unwrap().health, if dead { 0. } else { 20. });
            assert_eq!(data.pose.pos, [if dead { 1576.5 } else { 40.5 }, 64., 40.5]);
            let current = Experience {
                level: 10,
                total: 160,
                score: 12,
                progress: 0.5,
                seed: -312,
            };
            let pending = RespawnExperience {
                keep_level: false,
                new_level: 2,
                new_total_exp: 16,
                new_exp: 11,
            };
            if visit == "deadDisconnect" {
                // Seed a saved Bukkit death proposal separately from live XP.
                data.set_experience(current).unwrap();
                data.set_respawn_experience(pending).unwrap();
                store.save(&data).unwrap();
            } else {
                assert_eq!(data.respawn_experience().unwrap(), pending);
                let reset = Experience {
                    level: 3,
                    total: 27,
                    score: 23,
                    progress: 0.,
                    seed: current.seed,
                };
                assert_eq!(
                    data.experience().unwrap(),
                    if dead { current } else { reset }
                );
            }
        }
        if visit == "loadGate" {
            let id = rustolia::protocol::Profile::offline("RustoliaProbe")
                .unwrap()
                .id;
            let path = rustolia::player_data::player_path(&world.0, id);
            let saved = rustolia::player_data::PlayerData::read(path, id).unwrap();
            assert_eq!(saved.pose.pos, [41.5, 64., 40.5]);
            assert_eq!(saved.pose.rotation, [45., -7.5]);
        }
        if visit == "movementInputs" {
            let id = rustolia::protocol::Profile::offline("RustoliaProbe")
                .unwrap()
                .id;
            let data = rustolia::player_data::PlayerData::read(
                rustolia::player_data::player_path(&world.0, id),
                id,
            )
            .unwrap();
            assert!((data.vitals().unwrap().exhaustion - 0.2).abs() < 1e-5);
            assert_eq!(data.exposure().unwrap().frozen, 0);
            assert_eq!(data.vitals().unwrap().health, 18.);
        }
        if visit == "spawnpoint" {
            use rustolia::player_data::{PlayerData, player_path};
            let id = rustolia::protocol::Profile::offline("RustoliaProbe")
                .unwrap()
                .id;
            let player = PlayerData::read(player_path(&world.0, id), id).unwrap();
            let home = player.respawn_config().unwrap().unwrap();
            assert_eq!(home.dimension, "minecraft:overworld");
            assert_eq!(home.pos, [41, 64, 40]);
            assert_eq!(home.rotation, [123.5, -22.25]);
            assert!(home.forced);
            assert_eq!(player.last_death().unwrap().unwrap().1, [40, 64, 40]);
            assert_eq!(player.pose.pos, [41.5, 64.1, 40.5]);
            assert_eq!(player.pose.rotation, [123.5, 0.]);
        }
        if visit == "armor" {
            let id = rustolia::protocol::Profile::offline("RustoliaProbe")
                .unwrap()
                .id;
            let data = rustolia::player_data::PlayerData::read(
                rustolia::player_data::player_path(&world.0, id),
                id,
            )
            .unwrap();
            assert!(data.inventory(39).unwrap().is_none());
            let chest = data.inventory(38).unwrap().as_ref().unwrap();
            assert_eq!(chest.id, "minecraft:diamond_chestplate");
            assert_eq!(chest.damage(), 1);
            assert!(data.inventory(0).unwrap().is_none());
            let swapped = data.inventory(40).unwrap().as_ref().unwrap();
            assert_eq!(swapped.id, "minecraft:iron_chestplate");
            assert_eq!((swapped.count, swapped.damage()), (1, 0));
            assert_eq!(data.vitals().unwrap().health, 20.);
        }
        if visit == "chorus" {
            let id = rustolia::protocol::Profile::offline("RustoliaProbe")
                .unwrap()
                .id;
            let data = rustolia::player_data::PlayerData::read(
                rustolia::player_data::player_path(&world.0, id),
                id,
            )
            .unwrap();
            assert!((64.0..65.).contains(&data.pose.pos[1]));
            assert_eq!(data.pose.rotation, [15., 5.]);
            assert_eq!(data.inventory(0).unwrap().as_ref().unwrap().count, 1);
            assert_eq!(data.vitals().unwrap().fall_distance, 0.);
        }
        if visit == "foodEffects" {
            use rustolia::effects::Kind;
            let id = rustolia::protocol::Profile::offline("RustoliaProbe")
                .unwrap()
                .id;
            let data = rustolia::player_data::PlayerData::read(
                rustolia::player_data::player_path(&world.0, id),
                id,
            )
            .unwrap();
            let vitals = data.vitals().unwrap();
            assert_eq!(vitals.health, 20.);
            assert!(vitals.exhaustion >= 0.5);
            let effects = data.active_effects().unwrap();
            assert_eq!(effects.level(Kind::Poison), 0);
            assert_eq!(effects.level(Kind::Hunger), 3);
            assert_eq!(effects.level(Kind::Nausea), 1);
            assert_eq!(effects.level(Kind::Resistance), 1);
            assert_eq!(effects.level(Kind::Absorption), 4);
            assert!(effects.absorption() > 0. && effects.absorption() < 16.);
        }
        if matches!(visit, "stew" | "stewSaved") {
            let id = rustolia::protocol::Profile::offline("RustoliaProbe")
                .unwrap()
                .id;
            let data = rustolia::player_data::PlayerData::read(
                rustolia::player_data::player_path(&world.0, id),
                id,
            )
            .unwrap();
            let stack = data.inventory(8).unwrap().as_ref().unwrap();
            if visit == "stew" {
                assert_eq!(stack.id, "minecraft:suspicious_stew");
                assert!(
                    stack
                        .components()
                        .get("minecraft:suspicious_stew_effects")
                        .is_some()
                );
                assert_eq!(data.vitals().unwrap().food, 10);
            } else {
                assert_eq!(stack.id, "minecraft:bowl");
                assert_eq!(data.vitals().unwrap().food, 16);
            }
        }
        if matches!(visit, "ominous" | "omenSaved") {
            let id = rustolia::protocol::Profile::offline("RustoliaProbe")
                .unwrap()
                .id;
            let data = rustolia::player_data::PlayerData::read(
                rustolia::player_data::player_path(&world.0, id),
                id,
            )
            .unwrap();
            let effects = data.active_effects().unwrap();
            let bottle = data.inventory(40).unwrap().as_ref().unwrap();
            assert_eq!(
                (bottle.id.as_str(), bottle.count),
                ("minecraft:ominous_bottle", 1)
            );
            if visit == "ominous" {
                let layer = effects
                    .get(rustolia::effects::Kind::BadOmen)
                    .unwrap()
                    .current();
                assert!((1..=120_000).contains(&layer.duration));
                assert!(!layer.visible && layer.icon && !layer.ambient);
            } else {
                assert_eq!(effects.iter().len(), 0);
                assert_eq!(
                    data.inventory(0).unwrap().as_ref().unwrap().id,
                    "minecraft:bucket"
                );
            }
        }
        if matches!(visit, "drink" | "drank") {
            let id = rustolia::protocol::Profile::offline("RustoliaProbe")
                .unwrap()
                .id;
            let data = rustolia::player_data::PlayerData::read(
                rustolia::player_data::player_path(&world.0, id),
                id,
            )
            .unwrap();
            assert_eq!(data.vitals().unwrap().health, 18.);
            let effects = data.active_effects().unwrap();
            if visit == "drink" {
                let saved = effects
                    .get(rustolia::effects::Kind::FireResistance)
                    .unwrap()
                    .current();
                assert!((1..3600).contains(&saved.duration));
            } else {
                assert_eq!(effects.iter().len(), 0);
                assert!(data.as_nbt().get("active_effects").is_none());
            }
        }
        if matches!(visit, "brew" | "brewed") {
            let pos = rustolia::region::ChunkPos::new(2, 2);
            let mut region = rustolia::storage::RegionFile::open(&world.0, pos.into()).unwrap();
            let chunk = region.read_chunk(pos).unwrap().unwrap();
            let stand = chunk.brewing_stand(41, 64, 40, &registries).unwrap();
            assert_eq!(stand.data()[1..], [19, 400, 20]);
            assert!(stand.slots()[4].is_none());
            if visit == "brew" {
                assert!((1..=400).contains(&stand.data()[0]));
                assert_eq!(stand.bottles(), [true; 3]);
                assert_eq!(
                    stand.slots()[3].as_ref().unwrap().id,
                    "minecraft:magma_cream"
                );
            } else {
                assert!(stand.slots().iter().all(Option::is_none));
                assert_eq!(stand.data()[0], 0);
                let uuid = rustolia::protocol::Profile::offline("RustoliaProbe")
                    .unwrap()
                    .id;
                let path = rustolia::player_data::player_path(&world.0, uuid);
                let data = rustolia::player_data::PlayerData::read(path, uuid).unwrap();
                for (i, id) in [
                    "minecraft:potion",
                    "minecraft:splash_potion",
                    "minecraft:lingering_potion",
                ]
                .into_iter()
                .enumerate()
                {
                    let item = data.inventory(8 - i).unwrap().as_ref().unwrap();
                    assert_eq!(item.id, id);
                    assert_eq!(item.potion().as_deref(), Some("minecraft:fire_resistance"));
                }
            }
        }
        if matches!(visit, "stonecutter" | "stonecut") {
            let uuid = rustolia::protocol::Profile::offline("RustoliaProbe")
                .unwrap()
                .id;
            let path = rustolia::player_data::player_path(&world.0, uuid);
            let data = rustolia::player_data::PlayerData::read(path, uuid).unwrap();
            for (slot, name, count) in [
                (6, "minecraft:stone_slab", 6),
                (7, "minecraft:cut_copper_slab", 8),
                (8, "minecraft:cut_copper_slab", 64),
            ] {
                let item = data.inventory(slot).unwrap().as_ref().unwrap();
                assert_eq!((item.id.as_str(), item.count), (name, count));
            }
            assert!(data.inventory(9).unwrap().is_none() && data.inventory(10).unwrap().is_none());
        }
        if matches!(visit, "smithing" | "smithed") {
            let uuid = rustolia::protocol::Profile::offline("RustoliaProbe")
                .unwrap()
                .id;
            let path = rustolia::player_data::player_path(&world.0, uuid);
            let data = rustolia::player_data::PlayerData::read(path, uuid).unwrap();
            let armor = data.inventory(8).unwrap().as_ref().unwrap();
            assert_eq!(armor.id, "minecraft:netherite_chestplate");
            assert_eq!(
                (armor.count, armor.damage(), armor.repair_cost()),
                (1, 142, 7)
            );
            assert_eq!(armor.enchantment("protection"), 3);
            let trim = armor.trim().unwrap();
            assert_eq!(trim.material, "minecraft:amethyst");
            assert_eq!(trim.pattern, "minecraft:coast");
            for (slot, name, count) in [
                (1, "minecraft:netherite_ingot", 4),
                (9, "minecraft:coast_armor_trim_smithing_template", 1),
                (10, "minecraft:amethyst_shard", 1),
            ] {
                let item = data.inventory(slot).unwrap().as_ref().unwrap();
                assert_eq!((item.id.as_str(), item.count), (name, count));
            }
            for i in 11..=13 {
                assert!(data.inventory(i).unwrap().is_none());
            }
        }
        if matches!(visit, "grindstone" | "groundBook") {
            let uuid = rustolia::protocol::Profile::offline("RustoliaProbe")
                .unwrap()
                .id;
            let path = rustolia::player_data::player_path(&world.0, uuid);
            let data = rustolia::player_data::PlayerData::read(path, uuid).unwrap();
            let book = data.inventory(8).unwrap().as_ref().unwrap();
            assert_eq!((book.id.as_str(), book.count), ("minecraft:book", 1));
            assert!(!book.has_components() && data.inventory(9).unwrap().is_none());
        }
        if matches!(visit, "anvil" | "anvilSaved") {
            let uuid = rustolia::protocol::Profile::offline("RustoliaProbe")
                .unwrap()
                .id;
            let path = rustolia::player_data::player_path(&world.0, uuid);
            let data = rustolia::player_data::PlayerData::read(path, uuid).unwrap();
            let xp = data.experience().unwrap();
            assert_eq!(
                (xp.level, xp.total, xp.progress, xp.seed),
                (25, 1024, 0.5, 8921)
            );
            let tool = data.inventory(8).unwrap().as_ref().unwrap();
            assert_eq!(tool.id, "minecraft:iron_pickaxe");
            assert_eq!(tool.custom_name().as_deref(), Some("Mine雪🥕"));
            assert_eq!((tool.damage(), tool.repair_cost()), (0, 3));
            assert_eq!(data.inventory(1).unwrap().as_ref().unwrap().count, 3);
            assert!(data.inventory(9).unwrap().is_none() && data.inventory(10).unwrap().is_none());
            let pos = rustolia::region::ChunkPos::new(2, 2);
            let mut region = rustolia::storage::RegionFile::open(&world.0, pos.into()).unwrap();
            let chunk = region.read_chunk(pos).unwrap().unwrap();
            let state = chunk.block(42, 64, 40).unwrap();
            assert!(
                *state.name() == "minecraft:anvil" || *state.name() == "minecraft:chipped_anvil"
            );
            assert!(*state.property("facing").unwrap() == "west");
        }
        if matches!(visit, "table" | "tableSaved") {
            let uuid = rustolia::protocol::Profile::offline("RustoliaProbe")
                .unwrap()
                .id;
            let path = rustolia::player_data::player_path(&world.0, uuid);
            let data = rustolia::player_data::PlayerData::read(path, uuid).unwrap();
            let xp = data.experience().unwrap();
            assert_eq!(
                (xp.level, xp.total, xp.progress, xp.score),
                (27, 1024, 0.5, 12)
            );
            let action = if visit == "table" { "new" } else { "restored" };
            assert!(stdout.contains(&format!("TRACE {action} table seed {}", xp.seed as i16)));
            let book = data.inventory(1).unwrap().as_ref().unwrap();
            assert_eq!(book.id, "minecraft:enchanted_book");
            assert!(
                book.components()
                    .get("minecraft:stored_enchantments")
                    .is_some()
            );
            assert_eq!(data.inventory(9).unwrap().as_ref().unwrap().count, 1);
            assert!(data.inventory(10).unwrap().is_none());
            let pos = rustolia::region::ChunkPos::new(2, 2);
            let mut region = rustolia::storage::RegionFile::open(&world.0, pos.into()).unwrap();
            let chunk = region.read_chunk(pos).unwrap().unwrap();
            if visit == "table" {
                let fields = chunk.enchanting_table(42, 64, 40).unwrap();
                assert!(fields.get("Items").is_none());
                saved_enchantment_seed = Some(xp.seed);
            } else {
                assert!(chunk.block_entities().unwrap().is_empty());
                assert!(*chunk.block(42, 64, 40).unwrap().name() == "minecraft:air");
                assert_eq!(saved_enchantment_seed, Some(xp.seed));
            }
        }
        if matches!(visit, "clear" | "give") {
            use rustolia::player_data::{PlayerData, player_path};
            for name in ["RustoliaProbe", "RustoliaGuest"] {
                let id = rustolia::protocol::Profile::offline(name).unwrap().id;
                let data = PlayerData::read(player_path(&world.0, id), id).unwrap();
                let actual: Vec<_> = (0..=40)
                    .filter_map(|slot| {
                        let item = data.inventory(slot).unwrap().as_ref()?;
                        Some((slot, item.id.as_str(), item.count))
                    })
                    .collect();
                let expected: &[(usize, &str, u8)] = match (visit, name) {
                    ("clear", "RustoliaGuest") => &[(11, "minecraft:dirt", 4)],
                    ("give", "RustoliaGuest") => &[
                        (0, "minecraft:dirt", 1),
                        (1, "minecraft:stone", 64),
                        (2, "minecraft:stone", 1),
                        (3, "minecraft:diamond", 1),
                    ],
                    _ => &[],
                };
                assert_eq!(actual, expected, "{name}");
            }
        }
        if matches!(visit, "effect" | "effectSaved") {
            use rustolia::effects::Kind;
            let store = rustolia::player_data::PlayerStore::open_disposable(&world.0).unwrap();
            for name in ["RustoliaProbe", "RustoliaGuest"] {
                let id = rustolia::protocol::Profile::offline(name).unwrap().id;
                let data = store.load(id).unwrap().unwrap();
                let effects = data.active_effects().unwrap();
                if name == "RustoliaProbe" && visit == "effect" {
                    assert_eq!(effects.iter().len(), 1);
                    let speed = effects.get(Kind::Speed).unwrap().current();
                    assert_eq!(speed.amplifier, 1);
                    assert!(!speed.visible && !speed.icon && !speed.ambient);
                    assert!((1..800).contains(&speed.duration), "{speed:?}");
                } else {
                    assert!(effects.is_empty(), "{name} retained an effect on {visit}");
                }
            }
        }
        if visit == "xp" {
            use rustolia::player_data::{PlayerData, player_path};
            for (name, expected) in [
                ("RustoliaProbe", (4, 12.0_f32 / 15.0, 0, 0)),
                ("RustoliaGuest", (2, 1.0_f32 - 1.0 / 11.0, 6, 6)),
            ] {
                let id = rustolia::protocol::Profile::offline(name).unwrap().id;
                let data = PlayerData::read(player_path(&world.0, id), id).unwrap();
                let xp = data.experience().unwrap();
                assert_eq!(
                    (xp.level, xp.progress, xp.total, xp.score),
                    expected,
                    "{name}"
                );
            }
        }
        if matches!(visit, "enchant" | "enchantSaved") {
            use rustolia::player_data::{PlayerData, player_path};
            let id = rustolia::protocol::Profile::offline("RustoliaProbe")
                .unwrap()
                .id;
            let data = PlayerData::read(player_path(&world.0, id), id).unwrap();
            let tool = data.inventory(0).unwrap().as_ref().unwrap();
            assert_eq!(data.selected, 0);
            assert_eq!(tool.id, "minecraft:iron_pickaxe");
            assert_eq!((tool.count, tool.damage()), (1, 7));
            assert_eq!(tool.enchantment("mending"), 1);
            assert_eq!(tool.enchantment("unbreaking"), 3);
            assert_eq!(
                tool.enchantment("efficiency"),
                if visit == "enchant" { 0 } else { 6 }
            );
        }
        if visit == "enchantedMining" {
            let id = rustolia::protocol::Profile::offline("RustoliaProbe")
                .unwrap()
                .id;
            let data = rustolia::player_data::PlayerData::read(
                rustolia::player_data::player_path(&world.0, id),
                id,
            )
            .unwrap();
            let stack = data.inventory(0).unwrap().as_ref().unwrap();
            assert_eq!(stack.damage(), 0);
            assert_eq!(stack.enchantment("mending"), 1);
            assert_eq!(stack.enchantment("efficiency"), 10);
            assert_eq!(data.selected, 1);
            assert!((2..=6).contains(&data.experience().unwrap().total));
        }
        if matches!(visit, "shelf" | "shelfSaved") {
            use rustolia::player_data::{Item, PlayerData, player_path};
            let pos = rustolia::region::ChunkPos::new(2, 2);
            let mut region = rustolia::storage::RegionFile::open(&world.0, pos.into()).unwrap();
            let chunk = region.read_chunk(pos).unwrap().unwrap();
            let shelf = chunk.shelf(40, 64, 42, &registries).unwrap();
            let mut slots = [const { None }; 6];
            if visit == "shelf" {
                slots[0] = Some(Item::new("book", 1).unwrap());
                slots[5] = Some(Item::new("enchanted_book", 1).unwrap());
            }
            assert_eq!(shelf.slots, slots);
            assert_eq!(shelf.last, 5);
            assert_eq!(chunk.block(40, 64, 42), Some(&shelf.state("north")));
            let id = rustolia::protocol::Profile::offline("RustoliaProbe")
                .unwrap()
                .id;
            let player = PlayerData::read(player_path(&world.0, id), id).unwrap();
            let count = if visit == "shelf" { 2 } else { 3 };
            assert_eq!(player.hotbar[2], Some(Item::new("book", count).unwrap()));
            assert!(player.inventory(40).unwrap().is_none());
        }
        if matches!(visit, "lectern" | "lecternSaved") {
            use rustolia::nbt::Tag;
            use rustolia::player_data::{PlayerData, player_path};
            let taken = visit == "lecternSaved";
            let pos = rustolia::region::ChunkPos::new(2, 2);
            let mut region = rustolia::storage::RegionFile::open(&world.0, pos.into()).unwrap();
            let chunk = region.read_chunk(pos).unwrap().unwrap();
            let [Tag::Compound(fields)] = chunk.block_entities().unwrap() else {
                panic!("expected one lectern");
            };
            assert!(
                matches!(fields.get("id"), Some(Tag::String(id)) if *id == "minecraft:lectern")
            );
            assert_eq!(fields.get("Page"), (!taken).then_some(&Tag::Int(1)));
            assert_eq!(fields.get("Book").is_some(), !taken);
            for name in ["RustoliaProbe", "RustoliaGuest"] {
                let id = rustolia::protocol::Profile::offline(name).unwrap().id;
                let path = player_path(&world.0, id);
                if !taken && name == "RustoliaGuest" {
                    continue;
                }
                let player = PlayerData::read(path, id).unwrap();
                let held: Vec<_> = (0..=40)
                    .filter_map(|i| player.inventory(i).unwrap().as_ref())
                    .collect();
                if taken && name == "RustoliaProbe" {
                    assert_eq!(held.len(), 1);
                    assert_eq!(held[0].count, 1);
                    assert_eq!(held[0].writable_book().unwrap().pages.len(), 3);
                } else {
                    assert!(held.is_empty(), "{name} retained a second copy");
                }
            }
        }
        if matches!(visit, "comparator" | "comparatorSaved") {
            use rustolia::nbt::Tag;
            let pos = rustolia::region::ChunkPos::new(2, 2);
            let mut region = rustolia::storage::RegionFile::open(&world.0, pos.into()).unwrap();
            let chunk = region.read_chunk(pos).unwrap().unwrap();
            let entities = chunk.block_entities().unwrap();
            if visit == "comparator" {
                let [Tag::Compound(fields)] = entities else {
                    panic!("expected a single comparator")
                };
                assert!(
                    matches!(fields.get("id"), Some(Tag::String(name)) if *name == "minecraft:comparator")
                );
                assert_eq!(fields.get("OutputSignal"), Some(&Tag::Int(2)));
                assert_eq!(fields.get("x"), Some(&Tag::Int(47)));
            } else {
                assert!(entities.is_empty(), "removed comparator remained on disk");
                assert!(*chunk.block(47, 64, 42).unwrap().name() == "minecraft:air");
            }
        }
        if matches!(visit, "loom" | "loomSaved") {
            use rustolia::player_data::{BannerLayer, PlayerData, player_path};
            let pos = rustolia::region::ChunkPos::new(2, 2);
            let mut region = rustolia::storage::RegionFile::open(&world.0, pos.into()).unwrap();
            let chunk = region.read_chunk(pos).unwrap().unwrap();
            let loom = chunk.block(41, 64, 40).unwrap();
            assert!(*loom.name() == "minecraft:loom");
            assert!(*loom.property("facing").unwrap() == "north");
            let id = rustolia::protocol::Profile::offline("RustoliaProbe")
                .unwrap()
                .id;
            let data = PlayerData::read(player_path(&world.0, id), id).unwrap();
            assert_eq!(data.selected, 0);
            let hand = data.inventory(0).unwrap().as_ref().unwrap();
            assert_eq!((hand.id.as_str(), hand.count), ("minecraft:loom", 1));
            let result = data.inventory(8).unwrap().as_ref().unwrap();
            assert_eq!(
                (result.id.as_str(), result.count),
                ("minecraft:white_banner", 1)
            );
            assert_eq!(
                result.banner_patterns().unwrap(),
                [BannerLayer {
                    pattern: "minecraft:rhombus".into(),
                    color: "blue".into(),
                }]
            );
            assert!((1..=40).all(|slot| slot == 8 || data.inventory(slot).unwrap().is_none()));
        }
        if visit == "mudBottles" {
            let pos = rustolia::region::ChunkPos::new(2, 2);
            let mut region = rustolia::storage::RegionFile::open(&world.0, pos.into()).unwrap();
            let chunk = region.read_chunk(pos).unwrap().unwrap();
            for x in 39..=42 {
                assert_eq!(*chunk.block(x, 63, 42).unwrap().name(), "minecraft:mud");
            }
            let id = rustolia::protocol::Profile::offline("RustoliaProbe")
                .unwrap()
                .id;
            let store = rustolia::player_data::PlayerStore::open_disposable(&world.0).unwrap();
            let data = store.load(id).unwrap().unwrap();
            let glass = data.inventory(0).unwrap().as_ref().unwrap();
            assert_eq!(
                (glass.id.as_str(), glass.count),
                ("minecraft:glass_bottle", 1)
            );
            assert!(data.inventory(40).unwrap().is_none() && data.inventory(1).unwrap().is_none());
        }
        if matches!(visit, "cauldron" | "bannerWash" | "bannerWashSaved") {
            let pos = rustolia::region::ChunkPos::new(2, 2);
            let mut region = rustolia::storage::RegionFile::open(&world.0, pos.into()).unwrap();
            let chunk = region.read_chunk(pos).unwrap().unwrap();
            let state = chunk.block(40, 64, 42).unwrap();
            assert!(*state.name() == "minecraft:water_cauldron");
            assert!(*state.property("level").unwrap() == "2");
            let id = rustolia::protocol::Profile::offline("RustoliaProbe")
                .unwrap()
                .id;
            let data = rustolia::player_data::PlayerData::read(
                rustolia::player_data::player_path(&world.0, id),
                id,
            )
            .unwrap();
            if visit == "cauldron" {
                for (slot, item) in [
                    (1, "bucket"),
                    (2, "lava_bucket"),
                    (3, "powder_snow_bucket"),
                    (4, "ominous_bottle"),
                    (5, "bucket"),
                    (40, "potion"),
                ] {
                    let stack = data.inventory(slot).unwrap().as_ref().unwrap();
                    assert_eq!(stack.id, format!("minecraft:{item}"));
                    assert_eq!(stack.count, 1);
                }
                let potion = data.inventory(40).unwrap().as_ref().unwrap();
                assert_eq!(potion.potion().as_deref(), Some("minecraft:water"));
            } else {
                use rustolia::player_data::BannerLayer;
                assert_eq!(data.selected, 0);
                let stack = data.inventory(0).unwrap().as_ref().unwrap();
                assert_eq!(
                    (stack.id.as_str(), stack.count),
                    ("minecraft:white_banner", 1)
                );
                assert_eq!(
                    stack.banner_patterns().unwrap(),
                    [
                        BannerLayer {
                            pattern: "minecraft:stripe_bottom".into(),
                            color: "cyan".into(),
                        },
                        BannerLayer {
                            pattern: "minecraft:rhombus".into(),
                            color: "red".into(),
                        },
                    ]
                );
                assert!((1..=40).all(|slot| data.inventory(slot).unwrap().is_none()));
            }
        }
        if visit == "buckets" {
            let pos = rustolia::region::ChunkPos::new(2, 2);
            let mut region = rustolia::storage::RegionFile::open(&world.0, pos.into()).unwrap();
            let chunk = region.read_chunk(pos).unwrap().unwrap();
            let slab = chunk.block(40, 63, 42).unwrap();
            assert!(*slab.name() == "minecraft:stone_slab");
            assert!(!registries.chunk_metadata(slab).unwrap().has_fluid);
            let id = rustolia::protocol::Profile::offline("RustoliaProbe")
                .unwrap()
                .id;
            let data = rustolia::player_data::PlayerData::read(
                rustolia::player_data::player_path(&world.0, id),
                id,
            )
            .unwrap();
            for (slot, item) in [
                (0, "minecraft:bucket"),
                (1, "minecraft:water_bucket"),
                (40, "minecraft:lava_bucket"),
            ] {
                let stack = data.inventory(slot).unwrap().as_ref().unwrap();
                assert_eq!((stack.id.as_str(), stack.count), (item, 1));
            }
        }
        if visit == "liquid" {
            let pos = rustolia::region::ChunkPos::new(2, 2);
            let mut region = rustolia::storage::RegionFile::open(&world.0, pos.into()).unwrap();
            let data = region.read_chunk(pos).unwrap().unwrap();
            assert!(*data.block(42, 63, 41).unwrap().name() == "minecraft:water");
            assert!(*data.block(43, 63, 41).unwrap().name() == "minecraft:obsidian");
        }
        if visit == "submerge" {
            let uuid = rustolia::protocol::Profile::offline("RustoliaProbe")
                .unwrap()
                .id;
            let path = rustolia::player_data::player_path(&world.0, uuid);
            let data = rustolia::player_data::PlayerData::read(path, uuid).unwrap();
            assert_eq!(
                data.exposure().unwrap(),
                rustolia::player_data::Exposure {
                    air: 20,
                    max_air: 20,
                    fire: -20,
                    ..Default::default()
                }
            );
            assert_eq!(data.vitals().unwrap().health, 13.);
        }
        if matches!(
            visit,
            "harvest" | "mined" | "smelting" | "smelted" | "grindstone" | "groundBook" | "xpBottle"
        ) {
            let observed = stdout
                .lines()
                .find_map(|line| line.strip_prefix("TRACE collected XP "))
                .unwrap()
                .parse::<i32>()
                .unwrap();
            if let Some(previous) = saved_experience {
                assert_eq!(observed, previous);
            }
            saved_experience = Some(observed);
            let uuid = rustolia::protocol::Profile::offline("RustoliaProbe")
                .unwrap()
                .id;
            let path = rustolia::player_data::player_path(&world.0, uuid);
            let data = rustolia::player_data::PlayerData::read(path, uuid).unwrap();
            assert_eq!(data.experience().unwrap().total, observed);
            if visit == "xpBottle" {
                assert!((3..=11).contains(&observed));
                assert_eq!(
                    data.inventory(0),
                    Some(&Some(
                        rustolia::player_data::Item::new("experience_bottle", 1).unwrap()
                    ))
                );
            }
        }
        if visit == "terrain" {
            let mut mismatch = settings.clone();
            mismatch.terrain_seed = Some(1);
            assert!(LocalServer::with_settings(&world.0, 0, registries.clone(), mismatch).is_err());
            assert!(LocalServer::start(&world.0, 0, registries.clone()).is_err());
            let pos = rustolia::region::ChunkPos::new(2, 2);
            let mut region = rustolia::storage::RegionFile::open(&world.0, pos.into()).unwrap();
            assert_eq!(region.entries().count(), 1);
            let data = region.read_chunk(pos).unwrap().unwrap();
            assert!(*data.status() == "minecraft:biomes");
        }
        assert!(
            stdout.contains(&format!("TRACE LocalClient {visit} verified {expected}")),
            "{stdout}"
        );
    }
    if let Some((source, before, copy)) = machines {
        machine_fixture(&copy, "verify");
        assert!(
            machine_source(source.path()) == before,
            "modified source save"
        );
    }
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn weather_game_rule_tracks_storm_packets_and_resumes_countdowns_after_restart() {
    visits(&[("weather", "25 chunks"), ("weatherSaved", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_joins_breaks_a_block_and_observes_it_after_restart() {
    visits(&[
        ("fresh", "25 chunks"),
        ("reopen", "25 chunks, restored pose and selected stone"),
    ]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_player_latency_updates_use_keepalive_replies() {
    visits(&[("playerLatency", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_players_receive_relative_poses_and_head_turns() {
    visits(&[(
        "movementTracking",
        "2 players, relative poses and head turns",
    )]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_players_share_edits_travel_between_regions_and_disconnect() {
    visits(&[("multiplayer", "2 players, 100 chunks, 50 forgotten")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_command_completion_relative_coordinates_and_light_updates() {
    visits(&[("commands", "35 chunks"), ("clocks", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_stopwatch_commands_and_suggestions_survive_restart() {
    visits(&[("stopwatch", "25 chunks"), ("stopwatchSaved", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_visible_scoreboard_updates_reach_both_players_and_survive_restart() {
    visits(&[
        ("scoreboard", "2 players, 50 chunks"),
        ("scoreboardSaved", "25 chunks"),
    ]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_trigger_works_once_per_enable_and_stays_armed_across_restart() {
    visits(&[
        ("trigger", "2 players, 50 chunks"),
        ("triggerSaved", "25 chunks"),
    ]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_pvp_rules_and_team_protection_survive_restart() {
    visits(&[
        ("duel", "2 players, 50 chunks"),
        ("duelSaved", "2 players, 50 chunks"),
    ]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_pvp_observer_velocity_and_kill_credit() {
    visits(&[
        ("duelFlush", "2 players, 50 chunks"),
        ("duelFilter", "2 players, 50 chunks"),
    ]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_pvp_shield_direction_axe_disable_and_recovery() {
    visits(&[("duelShield", "2 players, 50 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_sword_blocking_overlay_and_disable_after_restart() {
    visits(&[
        ("duelSword", "2 players, 50 chunks"),
        ("duelSwordOff", "2 players, 50 chunks"),
    ]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_snowballs_and_eggs_reach_both_peers_and_consume_only_in_survival() {
    for visit in ["thrownSurvival", "thrownCreative"] {
        visits(&[(visit, "2 players, 50 chunks")]);
    }
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_splash_swiftness_hits_both_players_and_survives_restart() {
    visits(&[
        ("splash", "2 players, 50 chunks"),
        ("splashSaved", "2 players, 50 chunks"),
    ]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_ender_pearl_moves_only_the_owner_and_rejects_cooldown_retry() {
    visits(&[("pearl", "2 players, 50 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_experience_bottle_pairs_breaks_and_awards_the_collected_orbs() {
    visits(&[("xpBottle", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_lingering_swiftness_reaches_two_players_and_reloads_the_cloud() {
    visits(&[
        ("cloud", "2 players, 50 chunks"),
        ("cloudSaved", "25 chunks"),
    ]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_team_commands_reach_both_players_and_survive_restart() {
    visits(&[
        ("teams", "2 players, 75 chunks"),
        ("teamsSaved", "2 players, 50 chunks"),
    ]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_bossbar_updates_reach_both_players_and_survive_restart() {
    visits(&[
        ("bossbar", "2 players, 50 chunks"),
        ("bossbarSaved", "2 players, 50 chunks"),
    ]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_regionbar_toggles_placement_and_custom_formats_survive_restart() {
    visits(&[("regionbar", "25 chunks"), ("regionbarSaved", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_setworldspawn_updates_both_compasses_and_new_profiles_after_restart() {
    visits(&[
        ("worldSpawn", "2 players, 50 chunks"),
        ("worldSpawnSaved", "25 chunks"),
    ]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_difficulty_changes_reach_peers_and_survive_restart() {
    visits(&[
        ("difficulty", "2 players, 50 chunks"),
        ("difficultySaved", "25 chunks"),
    ]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_mode_changes_mining_tool_wear_and_finite_stacks_persist() {
    visits(&[("modes", "25 chunks"), ("survival", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_reads_seeded_terrain_and_observes_only_the_saved_edit_after_restart() {
    visits(&[("terrain", "25 chunks"), ("terrainSaved", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_chest_viewers_share_slots_and_recover_the_cursor_after_disconnect() {
    visits(&[
        ("containers", "2 viewers, 50 chunks"),
        ("chestSaved", "25 chunks"),
    ]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_hopper_viewers_share_slots_and_auto_transfer_after_restart() {
    visits(&[
        ("hopper", "2 viewers, 50 chunks"),
        ("hopperSaved", "25 chunks"),
    ]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_commands_update_hidden_inventory_while_chest_is_open() {
    visits(&[("hiddenInventory", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_thrown_items_fall_persist_and_transfer_back_to_a_player_exactly_once() {
    visits(&[
        ("throw", "25 chunks"),
        ("pickup", "25 chunks"),
        ("pickedUp", "25 chunks"),
    ]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_survival_miner_collects_harvested_ore_and_keeps_the_tool_and_loot() {
    visits(&[("harvest", "25 chunks"), ("mined", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_player_and_workbench_crafts_consume_inputs_and_persist_results() {
    visits(&[("craft", "25 chunks"), ("crafted", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_firework_stars_and_multistar_rockets_survive_restart() {
    visits(&[("fireworks", "25 chunks"), ("fireworksSaved", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_sign_editors_track_ownership_both_sides_and_restart() {
    visits(&[
        ("signs", "2 players, 50 chunks"),
        ("signsSaved", "25 chunks"),
    ]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_hanging_signs_chain_attach_and_reopen_after_restart() {
    visits(&[
        ("hangingSigns", "25 chunks"),
        ("hangingSignsSaved", "25 chunks"),
    ]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_lectern_persists_shared_pages_and_rejects_stale_book_takes() {
    visits(&[("lectern", "25 chunks"), ("lecternSaved", "50 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_chiseled_shelf_face_slots_survive_restart_and_drop_overflow() {
    visits(&[("shelf", "25 chunks"), ("shelfSaved", "50 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_book_edits_signing_and_cloning_survive_restart() {
    visits(&[("books", "25 chunks"), ("booksSaved", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_empty_map_creation_and_extension_survive_restart() {
    visits(&[("maps", "25 chunks"), ("mapsSaved", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_cartography_clones_locks_and_scales_across_restart() {
    visits(&[
        ("cartography", "25 chunks"),
        ("cartographySaved", "25 chunks"),
    ]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_bed_respawn_survives_restart_and_falls_back_after_removal() {
    visits(&[("bed", "25 chunks"), ("bedSaved", "75 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_sleep_skips_midnight_and_restores_movement_and_held_item_use() {
    visits(&[("sleep", "50 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_fall_damage_food_regeneration_death_and_respawn_survive_a_restart() {
    visits(&[("vitals", "100 chunks"), ("respawned", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn dead_login_waits_for_respawn_and_replaces_fallback_and_distant_view() {
    visits(&[
        ("deadDisconnect", "50 chunks"),
        ("deadWait", "26 chunks"),
        ("deadLogin", "51 chunks"),
        ("respawned", "25 chunks"),
    ]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_released_and_completed_food_uses_update_hands_hunger_and_containers() {
    visits(&[("eat", "25 chunks"), ("fed", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_blast_furnace_recovers_in_progress_and_yields_one_saved_ingot() {
    visits(&[
        ("smelt", "25 chunks"),
        ("smelting", "25 chunks"),
        ("smelted", "25 chunks"),
    ]);
}

#[cfg(any(target_os = "linux", windows))]
#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_copied_workstations_finish_and_transfer_across_restart() {
    visits(&[
        ("copyMachines", "25 chunks"),
        ("copyMachinesSaved", "25 chunks"),
    ]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_drowning_suffocation_and_lava_update_health_and_persist_air() {
    visits(&[("submerge", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_water_flows_across_an_excavated_channel_and_hardens_lava() {
    visits(&[("liquid", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_flint_and_offhand_fire_charge_ignite_both_fires_and_survive_restart() {
    visits(&[("ignition", "25 chunks"), ("ignitionSaved", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_spawnpoint_forces_air_respawn_and_preserves_configured_rotation() {
    visits(&[("spawnpoint", "50 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_armor_absorbs_damage_breaks_and_survives_void_death_with_keep_inventory() {
    visits(&[("armor", "50 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_posture_fits_under_slabs_and_changes_with_sprint_water_and_snow() {
    visits(&[("movementInputs", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_buckets_place_pick_up_and_waterlog_with_both_hands() {
    visits(&[("buckets", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_spawn_egg_summon_attack_and_mob_identity_survive_restart() {
    visits(&[("mobs", "25 chunks"), ("mobsSaved", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_spawner_egg_updates_and_block_entity_tags_survive_restart() {
    visits(&[("spawners", "25 chunks"), ("spawnersSaved", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_sheep_dye_shearing_and_cow_milking_survive_restart() {
    visits(&[("husbandry", "25 chunks"), ("husbandrySaved", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_cow_breeding_and_calf_feeding_survive_restart() {
    visits(&[
        ("breeding", "25 chunks"),
        ("breedingSaved", "25 chunks"),
        ("breedingLocked", "25 chunks"),
    ]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_survival_tilling_offhand_planting_and_bone_meal_survive_restart() {
    visits(&[("farming", "25 chunks"), ("farmingSaved", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_berry_harvest_and_both_fruit_stems() {
    visits(&[("fruit", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_bamboo_planting_stacking_and_bone_meal_survive_restart() {
    visits(&[("bamboo", "25 chunks"), ("bambooSaved", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_birch_sapling_grows_across_chunk_seam_and_survives_restart() {
    visits(&[("birch", "25 chunks"), ("birchSaved", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_pale_oak_saplings_grow_across_four_chunks_and_survive_restart() {
    visits(&[("paleOak", "25 chunks"), ("paleOakSaved", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_jungle_saplings_grow_across_four_chunks_and_survive_restart() {
    visits(&[("jungle", "25 chunks"), ("jungleSaved", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_leaf_distance_decay_and_placed_leaves_survive_restart() {
    visits(&[("leaves", "25 chunks"), ("leavesSaved", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_player_snow_layers_and_lit_ice_melt_survive_restart() {
    visits(&[("snow", "25 chunks"), ("snowSaved", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_water_bottles_make_mud_with_both_hands_and_save_the_remainders() {
    visits(&[("mudBottles", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_cauldron_levels_and_both_hands_persist_after_eleven_exchanges() {
    visits(&[("cauldron", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_patterned_banner_wash_keeps_earlier_layers_across_restart() {
    visits(&[
        ("bannerWash", "25 chunks"),
        ("bannerWashSaved", "25 chunks"),
    ]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_loom_weaves_a_banner_and_restores_it_after_restart() {
    visits(&[("loom", "25 chunks"), ("loomSaved", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_enchant_command_preserves_the_tool_and_respects_the_level_cap_after_restart() {
    visits(&[("enchant", "25 chunks"), ("enchantSaved", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_xp_commands_update_only_the_target_and_save_both_players() {
    visits(&[("xp", "2 players, 50 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_clear_counts_and_removes_items_for_self_and_an_online_player() {
    visits(&[("clear", "2 players, 50 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_effect_command_counts_successes_and_reloads_hidden_speed() {
    visits(&[
        ("effect", "2 players, 50 chunks"),
        ("effectSaved", "2 players, 50 chunks"),
    ]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_give_grants_split_stacks_to_a_named_online_player() {
    visits(&[("give", "2 players, 50 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_efficiency_mining_repairs_enchanted_tool_before_crediting_xp() {
    visits(&[("enchantedMining", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_enchanting_table_applies_book_offers_and_recovers_on_disconnect() {
    visits(&[("table", "25 chunks"), ("tableSaved", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_anvil_repairs_renames_and_preserves_unspent_material_on_disconnect() {
    visits(&[("anvil", "25 chunks"), ("anvilSaved", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_item_stays_in_the_source_region_and_is_collected_once_after_return() {
    visits(&[("regionPickup", "75 chunks"), ("pickedUp", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_grindstone_returns_book_and_pays_survival_experience() {
    visits(&[("grindstone", "25 chunks"), ("groundBook", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_smithing_upgrades_and_trims_survive_restart() {
    visits(&[("smithing", "25 chunks"), ("smithed", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_stonecutter_recipes_and_outputs_survive_restart() {
    visits(&[("stonecutter", "25 chunks"), ("stonecut", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_brewing_stand_finishes_potions_after_restart() {
    visits(&[("brew", "25 chunks"), ("brewed", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_drinks_apply_effects_and_recover_remaining_duration() {
    visits(&[("drink", "25 chunks"), ("drank", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_offhand_ominous_bottle_persists_then_milk_clears_bad_omen() {
    visits(&[("ominous", "25 chunks"), ("omenSaved", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_crafted_stew_survives_restart_and_applies_its_flower_effect() {
    visits(&[("stew", "25 chunks"), ("stewSaved", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_food_effects_absorb_damage_and_honey_cures_poison() {
    visits(&[("foodEffects", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_barrel_uses_configured_rows_and_recovers_the_last_slot_after_disconnect() {
    visits(&[("barrel", "25 chunks"), ("barrelSaved", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_redstone_crosses_chunks_restarts_and_releases_the_button() {
    visits(&[("redstone", "25 chunks"), ("redstoneSaved", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_door_halves_hinges_and_power_survive_restart_and_drop_once() {
    visits(&[("doors", "25 chunks"), ("doorsSaved", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_fence_gate_reverses_and_preserves_power_fence_and_pane_connections() {
    visits(&[("gates", "25 chunks"), ("gatesSaved", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_repeater_crosses_chunks_cycles_delays_and_reopens_powered() {
    visits(&[("repeater", "25 chunks"), ("repeaterSaved", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_comparator_transmits_cauldron_levels_and_restores_analog_output() {
    visits(&[
        ("comparator", "25 chunks"),
        ("comparatorSaved", "25 chunks"),
    ]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_disabled_signals_preserve_switch_and_wire_shape_without_power() {
    visits(&[("redstoneDisabled", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_floor_and_wall_torches_invert_a_powered_mount_and_release_the_lamp() {
    visits(&[("torches", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_chest_lid_uses_redstone_conduction_and_the_world_override() {
    visits(&[("chestLid", "25 chunks")]);
    visits(&[("chestLidOverride", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_chorus_fruit_teleports_on_owner_and_honors_cooldown() {
    visits(&[("chorus", "25 chunks")]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_double_chest_opens_from_both_sides_and_splits_without_losing_items() {
    visits(&[
        ("doubleChest", "25 chunks"),
        ("doubleChestSaved", "25 chunks"),
    ]);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn player_loaded_packet_enables_edits_and_movement_after_the_position_ack() {
    visits(&[("loadGate", "25 chunks")]);
}
