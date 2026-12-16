//! Only launch JARs built from this repository's isolated source fixtures.
#![cfg(any(target_os = "linux", target_os = "macos"))]

use rustolia::player_data::{Item, PlayerData, player_path};
use rustolia::protocol::Profile;
use rustolia::region::ChunkPos;
use rustolia::storage::{RegionFile, RegionPos};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

// The launcher tests build the same classpath and fixture JARs.
static LAUNCHER: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct Process(Child, PathBuf, Option<PathBuf>);

impl Process {
    fn spawn(command: &mut Command, log: PathBuf) -> Self {
        Self::spawn_with_stderr(command, log, None)
    }

    fn spawn_with_stderr(command: &mut Command, log: PathBuf, stderr: Option<PathBuf>) -> Self {
        let output = File::create(&log).unwrap();
        let errors = match &stderr {
            Some(path) => File::create(path).unwrap(),
            None => output.try_clone().unwrap(),
        };
        let child = command
            .stdin(Stdio::piped())
            .stdout(output)
            .stderr(errors)
            .spawn()
            .unwrap();
        Self(child, log, stderr)
    }

    fn log(&self) -> String {
        let mut log = String::from_utf8_lossy(&fs::read(&self.1).unwrap()).into_owned();
        if let Some(stderr) = &self.2 {
            log.push('\n');
            log.push_str(&String::from_utf8_lossy(&fs::read(stderr).unwrap()));
        }
        log
    }

    fn wait(&mut self, expected: &[&str], exit: Option<bool>) -> String {
        let start = Instant::now();
        loop {
            let status = self.0.try_wait().unwrap();
            let log = self.log();
            if status.map(|s| s.success()) == exit && expected.iter().all(|s| log.contains(s)) {
                return log;
            }
            assert!(
                status.is_none() && start.elapsed() < Duration::from_secs(150),
                "expected {expected:?} and exit {exit:?}, got {status:?}\n{log}"
            );
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    fn close(&mut self) {
        drop(self.0.stdin.take());
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("{}", self.log());
        }
        self.close();
        if self.0.try_wait().unwrap().is_none() {
            let _ = self.0.kill();
        }
        let _ = self.0.wait();
    }
}

fn launch(args: &[&str], log: PathBuf) -> Process {
    Process::spawn(
        Command::new("bash")
            .arg("parity/plugins/launch.sh")
            .env("RUSTOLIA_PLUGIN_TMPDIR", log.parent().unwrap())
            .env("RUSTOLIA_PLUGIN_CONFIG", log.parent().unwrap())
            .args(args),
        log,
    )
}

fn session(log: &str) -> PathBuf {
    let path = Path::new(
        log.lines()
            .find_map(|s| s.strip_prefix("RUSTOLIA SESSION "))
            .unwrap(),
    );

    path.to_owned()
}

fn java_binary() -> PathBuf {
    std::env::var_os("JAVA_HOME")
        .map(|home| PathBuf::from(home).join("bin/java"))
        .unwrap_or_else(|| "java".into())
}

fn java_reference(root: &Path, main: &str, expected: &[&str]) -> String {
    let dir = root.join("reference");
    fs::create_dir_all(dir.join("plugins")).unwrap();
    let jars = fs::canonicalize("canvas-server/build/rustolia/jars").unwrap();
    let mut reference = Process::spawn(
        Command::new(java_binary())
            .arg(format!("@{}", root.join("jvm.args").display()))
            .arg(main)
            .arg(jars.join("foundation.jar"))
            .arg(jars.join("demo.jar"))
            .current_dir(&dir),
        dir.join("reference.log"),
    );
    let baseline = reference.wait(expected, Some(true));
    assert!(!baseline.contains("SEVERE:"), "{baseline}");
    baseline
}

fn compare_life(root: &Path, packets: &str, host: &str, profile: &PlayerData) {
    let saved = profile.vitals().unwrap();
    let baseline = java_reference(
        root,
        "LifeReference",
        &[
            "LIFE RESULT ",
            "AWARD RESULT ",
            "CAULDRON PROBE edited natural fill and vetoed player and mob extinguish",
            "BANNER PROBE vetoed wash and rejected unowned block",
            "FIRE PROBE verified burn, ignite, spread and shape fade",
            "DECAY PROBE verified leaves, grass, mycelium, snow and ice",
            "FORM PROBE edited and cancelled ice, new snow and snow accumulation",
            "GROWTH PROBE verified event order, cancellation, edits and ownership",
            "BED PROBE default, force, deny and veto leaving broken bed",
            "SPAWN PROBE redirected BED and cancelled missing block reset",
            "HOPPER PROBE push, pull, double chest, skip, veto and replacement",
            "SIGN PROBE both sides, owner, veto and literal edits",
            "LECTERN PROBE insertion, page edits and take veto",
            "INTERACT PROBE bookshelf, hopper and anchor decisions",
            "ANIMAL LOVE veto ticks ownership",
            "MELEE PROBE veto, edit, actor and death",
            "LAUNCH PROBE egg and snowball order veto consumption velocity",
            "XP BOTTLE PROBE launch impact experience and effects",
            "PROJECTILE HIT PROBE legacy veto block player and mob",
            "TARGET HIT PROBE veto, signal edits, bounds and absent shooter",
            "WEAVING PROBE independent cobweb veto and mob ownership",
            "POWDER PROBE default cancellation, override and veto",
            "EFFECT COMMAND PROBE add override hidden remove and clear veto",
            "EFFECT DOSE PROBE drink milk food splash and cloud sources",
            "EFFECT TICK PROBE independent periodic veto on owner",
            "EQUIP PROBE occupied veto empty slot and stack copies",
            "WATER BLOCK PROBE player mud and independent thrown douse veto",
            "SLIME SPLIT PROBE count changes, veto and owner scope",
            "SLIME SPAWN PROBE five reasons, veto and pre-insertion scope",
            "HATCH PROBE order edits veto and absent shooter",
            "SPLASH LAUNCH PROBE contents effects veto consumption velocity",
            "SPLASH IMPACT PROBE water potion hit context intensities and cancellation",
            "PEARL PROBE launch and cooldown group veto zero and edit",
            "CLOUD APPLY PROBE filtering order cancellation and empty list",
            "CLOUD PROBE launch order veto removal and empty creation",
            "Foundation disabled",
        ],
    );
    fn events(log: &str) -> Vec<&str> {
        log.lines()
            .filter_map(|line| line.strip_prefix("LIFE EVENT "))
            .collect()
    }
    let expected = events(&baseline);
    assert_eq!(expected.len(), 31);
    assert_eq!(events(packets), expected);
    fn drops(log: &str) -> Vec<&str> {
        log.lines()
            .filter_map(|line| line.split_once("GardenGuard drops ").map(|(_, data)| data))
            .collect()
    }
    assert_eq!(drops(&baseline), ["true 1 1", "false 0 1", "false 1 2"]);
    assert_eq!(drops(host), drops(&baseline));
    let awards = baseline
        .lines()
        .find_map(|line| line.strip_prefix("AWARD RESULT "))
        .unwrap();
    assert_eq!(
        awards,
        format!(
            "{} {} {} {}",
            profile.experience().unwrap().total,
            profile.hotbar[3].as_ref().unwrap().damage(),
            profile.hotbar[4].as_ref().unwrap().count,
            profile.hotbar[5].as_ref().unwrap().count
        )
    );
    let state: Vec<f32> = baseline
        .lines()
        .find_map(|line| line.strip_prefix("LIFE RESULT "))
        .unwrap()
        .split_whitespace()
        .map(|value| value.parse().unwrap())
        .collect();
    assert_eq!(
        state,
        [
            saved.health,
            saved.food as f32,
            saved.saturation,
            saved.exhaustion
        ]
    );
}

fn start_fixture(temp: &tempfile::TempDir, main: &str) -> (Process, Process, PathBuf) {
    let mut host = launch(&["--fixture"], temp.path().join("host.log"));
    let start = host.wait(
        &["RUSTOLIA READY 127.0.0.1:", "GardenGuard global true"],
        None,
    );
    let root = session(&start);
    let port: u16 = start
        .lines()
        .find_map(|s| s.strip_prefix("RUSTOLIA READY 127.0.0.1:"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert_ne!(port, 0);
    let client = Process::spawn(
        Command::new(java_binary())
            .arg(format!("@{}", root.join("jvm.args").display()))
            .arg(main)
            .arg(port.to_string())
            .current_dir(temp.path()),
        temp.path().join("client.log"),
    );
    (host, client, root)
}

const PAPER_WORKFLOW_REFUSAL: &str =
    "Could not load plugin 'PaperWorkflow v1' as it is not marked as supporting Folia!";

fn paper_workflow_gradle() -> Command {
    let mut gradle = Command::new("./gradlew");
    gradle.args([
        "--quiet",
        "--console=plain",
        "--no-configuration-cache",
        "--no-parallel",
        "-I",
        "parity/plugins/trace.gradle",
    ]);
    gradle
}

fn build_paper_workflow(gradle: &mut Command, options: &Path) -> PathBuf {
    assert!(
        gradle
            .arg(format!("-PrustoliaHostOptions={}", options.display()))
            .args([
                ":canvas-server:rustoliaLauncher",
                ":canvas-server:rustoliaPaperWorkflowJar",
                ":canvas-server:rustoliaPaperWorkflowUnsupportedJar",
            ])
            .status()
            .unwrap()
            .success()
    );
    fs::canonicalize("canvas-server/build/rustolia/jars").unwrap()
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn paper_workflow_uses_public_apis_over_live_tcp() {
    let _guard = LAUNCHER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let options = root.join("jvm.args");
    let registry = PathBuf::from("target/registry/vanilla.bin");
    let targeting = registry.with_file_name("targets.bin");
    let mut gradle = paper_workflow_gradle();
    if !registry.exists() {
        gradle.args([
            "-I",
            "parity/registry/dump.gradle",
            ":canvas-server:rustoliaRegistryDump",
        ]);
    }
    if !targeting.exists() {
        gradle.args([
            "-I",
            "parity/targeting/trace.gradle",
            ":canvas-server:rustoliaTargetDump",
        ]);
    }
    let jars = build_paper_workflow(&mut gradle, &options);
    let target = Path::new(env!("CARGO_TARGET_TMPDIR")).parent().unwrap();
    assert!(
        Command::new(env!("CARGO"))
            .args(["build", "--locked", "-p", "rustolia-jvm"])
            .env("CARGO_TARGET_DIR", target)
            .status()
            .unwrap()
            .success()
    );
    let native = fs::canonicalize(target.join("debug").join(format!(
        "{}rustolia_jvm{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_SUFFIX
    )))
    .unwrap();
    let registry = fs::canonicalize(registry).unwrap();
    let targeting = fs::canonicalize(targeting).unwrap();
    let world = root.join("world");
    fs::create_dir(&world).unwrap();
    let java = |main: &str| {
        let mut command = Command::new(java_binary());
        command
            .arg(format!("@{}", options.display()))
            .arg(main)
            .current_dir(root);
        command
    };
    let launcher = |jar: &str| {
        let mut command = java("PluginLauncher");
        command
            .arg(&native)
            .arg(jars.join(jar))
            .env_remove("RUSTOLIA_PLUGIN_API_PROBE")
            .env_remove("RUSTOLIA_PLUGIN_GAMEPLAY")
            .env_remove("RUSTOLIA_PLUGIN_SEED")
            .env_remove("RUSTOLIA_PLUGIN_CONFIG")
            .env("RUSTOLIA_PLUGIN_SAVE", &world)
            .env("RUSTOLIA_PLUGIN_REGISTRY", &registry)
            .env("RUSTOLIA_PLUGIN_TARGETING", &targeting);
        command
    };

    let unsupported = "paper-workflow-unsupported.jar";
    let refusal = PAPER_WORKFLOW_REFUSAL;
    let mut canvas = Process::spawn(
        java("PaperWorkflowClient")
            .arg("canvas-rejection")
            .arg(jars.join(unsupported)),
        root.join("canvas-rejection.log"),
    );
    canvas.wait(&[&format!("CANVAS REJECTED {refusal}")], Some(true));
    let mut rejected = Process::spawn(&mut launcher(unsupported), root.join("rejection.log"));
    let rejection = rejected.wait(
        &[&format!(
            "RUSTOLIA FAILED java.lang.IllegalArgumentException: {refusal}"
        )],
        Some(false),
    );
    assert!(!rejection.contains("RUSTOLIA READY"), "{rejection}");

    let mut host = Process::spawn(
        &mut launcher("paper-workflow.jar"),
        root.join("workflow-host.log"),
    );
    let ready = "RUSTOLIA READY 127.0.0.1:";
    let startup = host.wait(&[ready], None);
    let port = workflow_port(&startup);
    let mut client = Process::spawn(
        java("PaperWorkflowClient").arg(port.to_string()),
        root.join("workflow-client.log"),
    );
    client.wait(&["CLIENT VERIFIED PAPER WORKFLOW"], Some(true));
    verify_workflow_shutdown(&mut host, &world);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn server_cli_runs_unmodified_paper_plugin_over_live_tcp() {
    let _guard = LAUNCHER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let jars = build_paper_workflow(&mut paper_workflow_gradle(), &root.join("jvm.args"));
    let config = root.join("server config");
    fs::create_dir(&config).unwrap();
    fs::write(
        config.join("server.properties"),
        "server-port=0\nonline-mode=false\nwhite-list=false\ngamemode=creative\n",
    )
    .unwrap();
    let world = config.join("world");
    let registry = std::sync::Arc::new(
        rustolia::registry::RegistrySnapshot::load(rustolia::registry::VANILLA_SNAPSHOT).unwrap(),
    );
    rustolia::play::LocalServer::start(&world, 0, registry)
        .unwrap()
        .shutdown()
        .unwrap();
    let sessions = root.join("sessions");
    let target = Path::new(env!("CARGO_TARGET_TMPDIR")).parent().unwrap();
    let cli = |jar: &str| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rustolia"));
        command
            .arg("server")
            .arg(&config)
            .arg("--plugins")
            .arg(jars.join(jar))
            .current_dir(root)
            .env("CARGO_TARGET_DIR", target)
            .env("RUSTOLIA_PLUGIN_TMPDIR", &sessions)
            .env_remove("RUSTOLIA_PLUGIN_API_PROBE");
        command
    };

    // With no bash or java on PATH, the exact refusal must come from native preflight.
    let mut rejected = Process::spawn(
        cli("paper-workflow-unsupported.jar").env("PATH", ""),
        root.join("rejection.log"),
    );
    rejected.close();
    let rejection = rejected.wait(&[PAPER_WORKFLOW_REFUSAL], Some(false));
    assert!(
        rejection
            .lines()
            .any(|line| line.ends_with(&format!("paper-plugin.yml: {PAPER_WORKFLOW_REFUSAL}\""))),
        "{rejection}"
    );
    assert!(!rejection.contains("RUSTOLIA SESSION"), "{rejection}");
    assert!(!rejection.contains("RUSTOLIA READY"), "{rejection}");
    assert!(!sessions.exists());

    let stdout = root.join("workflow-host.log");
    let mut host = Process::spawn_with_stderr(
        &mut cli("paper-workflow.jar"),
        stdout.clone(),
        Some(root.join("workflow-host.stderr.log")),
    );
    host.wait(&["RUSTOLIA SESSION ", "RUSTOLIA READY 127.0.0.1:"], None);
    let startup = fs::read_to_string(stdout).unwrap();
    let session = session(&startup);
    assert_eq!(session.parent().unwrap(), sessions.canonicalize().unwrap());
    let port = workflow_port(&startup);
    let mut client = Process::spawn(
        Command::new(java_binary())
            .arg(format!("@{}", session.join("jvm.args").display()))
            .arg("PaperWorkflowClient")
            .arg(port.to_string())
            .current_dir(root),
        root.join("workflow-client.log"),
    );
    client.wait(&["CLIENT VERIFIED PAPER WORKFLOW"], Some(true));
    verify_workflow_shutdown(&mut host, &world);
}

fn workflow_port(startup: &str) -> u16 {
    let port = startup
        .lines()
        .find_map(|line| line.strip_prefix("RUSTOLIA READY 127.0.0.1:"))
        .unwrap()
        .parse()
        .unwrap();
    assert_ne!(port, 0);
    port
}

fn verify_workflow_shutdown(host: &mut Process, world: &Path) {
    host.close();
    let log = host.wait(
        &[
            "Workflow disabled with shutdown task cancelled",
            "RUSTOLIA STOPPED",
        ],
        Some(true),
    );
    for failure in [
        "Could not pass event",
        "Plugin command failed",
        "generated an exception",
        "Error occurred",
        "Exception in thread",
        "AssertionError",
        "Plugin host shutdown timed out",
        "RUSTOLIA FAILED",
    ] {
        assert!(!log.contains(failure), "{log}");
    }
    let mut region = RegionFile::open(world, RegionPos { x: 0, z: 0 }).unwrap();
    let chunk = region.read_chunk(ChunkPos::new(2, 2)).unwrap().unwrap();
    let edit = chunk.block(42, 63, 40).unwrap();
    assert_eq!(edit.name().to_string_lossy(), "minecraft:birch_log");
    assert_eq!(
        edit.properties().unwrap().get("axis"),
        Some(&rustolia::nbt::Tag::String("x".into()))
    );
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn mounted_region_tasks_use_the_selected_world_at_matching_coordinates() {
    let _guard = LAUNCHER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp = tempfile::tempdir().unwrap();
    let mut host = launch(&["--fixture", "--seed", "0"], temp.path().join("host.log"));
    let labels = ["fixture", "fixture_nether", "fixture_the_end"]
        .into_iter()
        .flat_map(|world| {
            ["execute", "delay", "cancel"]
                .map(|action| format!("Foundation region {world} {action}"))
        })
        .collect::<Vec<_>>();
    let mut expected = labels.iter().map(String::as_str).collect::<Vec<_>>();
    expected.push("RUSTOLIA READY 127.0.0.1:");
    host.wait(&expected, None);
    host.close();
    let log = host.wait(&["RUSTOLIA STOPPED"], Some(true));
    assert!(!log.contains("Could not pass event"), "{log}");
    assert_eq!(log.matches("Foundation region ").count(), 9, "{log}");
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn plugin_startup_and_player_permissions_match_craft_server() {
    let _guard = LAUNCHER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp = tempfile::tempdir().unwrap();
    let (mut host, mut client, root) = start_fixture(&temp, "PermissionClient");
    let packets = client.wait(&["CLIENT VERIFIED PERMISSIONS"], Some(true));
    host.wait(
        &[
            "Foundation first tick true",
            "GardenGuard quit PermitTrial true",
        ],
        None,
    );
    host.close();
    let live = host.wait(&["RUSTOLIA STOPPED"], Some(true));
    let reference = java_reference(
        &root,
        "PermissionReference",
        &["PERMISSION removed", "Foundation disabled"],
    );
    fn stages(log: &str) -> Vec<&str> {
        log.lines()
            .filter_map(|line| line.split_once("Startup trace ").map(|(_, data)| data))
            .collect()
    }
    fn permissions(log: &str) -> Vec<&str> {
        log.lines()
            .filter_map(|line| line.strip_prefix("PERMISSION "))
            .collect()
    }
    for log in [&live, &reference] {
        assert!(!log.contains("Could not pass event"), "{log}");
        assert!(
            log.split_once("Startup trace STARTUP")
                .is_some_and(|(_, tail)| tail.contains("Foundation first tick true")),
            "{log}"
        );
        assert_eq!(
            log.matches("tried to register permission 'foundation.shared'")
                .count(),
            1,
            "{log}"
        );
    }
    // Primary thread, number of worlds, world by name, startup plugin's
    // permission, postworld plugin's permission and a vanilla default.
    assert_eq!(
        stages(&reference),
        [
            "load true 0 false false false false",
            "enable true 0 false true false false",
            "Foundation true 0 false true false false",
            "init true 1 true true false false",
            "world true 1 true true false false",
            "GardenGuard true 1 true true true false",
            "STARTUP true 1 true true true true"
        ]
    );
    assert_eq!(stages(&live), stages(&reference));
    let expected = permissions(&reference);
    assert_eq!(expected.len(), 4);
    // A core permission can be granted by fallback with isPermissionSet
    // still false. Explicit false children do appear in the effective set.
    assert!(expected[0].starts_with("default minecraft.command.me=true/false"));
    assert!(expected[1].ends_with("garden.view=false/true foundation.hidden=true/true"));
    assert!(expected[2].ends_with("garden.view=true/true foundation.hidden=false/true"));
    assert_eq!(
        expected[0].split_once(' ').unwrap().1,
        expected[3].split_once(' ').unwrap().1
    );
    assert_eq!(permissions(&packets), expected);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn redstone_listener_matches_canvas_wire_overrides_and_binary_vetoes() {
    use rustolia::chunk_wire::ChunkIds;
    use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};

    let _guard = LAUNCHER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp = tempfile::tempdir().unwrap();
    let (mut host, mut client, root) = start_fixture(&temp, "SignalClient");
    client.wait(&["CLIENT WAITING FOR LAMP"], None);
    host.wait(&["GardenGuard signal 42 REDSTONE_LAMP 15 0 7"], None);
    client.0.stdin.as_mut().unwrap().write_all(&[1]).unwrap();
    let packets = client.wait(
        &[
            "CLIENT VERIFIED REDSTONE",
            "CLIENT VERIFIED HOPPER REPLACEMENT",
            "CLIENT VERIFIED SIGN EDITS",
            "CLIENT VERIFIED LECTERN EVENTS",
            "CLIENT VERIFIED SHELF AND ANCHOR",
        ],
        Some(true),
    );
    host.wait(&["GardenGuard quit SignalTrial true"], None);
    host.close();
    let live = host.wait(&["RUSTOLIA STOPPED"], Some(true));
    assert!(!live.contains("Could not pass event"), "{live}");

    let reference = java_reference(
        &root,
        "SignalReference",
        &["CANVAS VERIFIED REDSTONE", "Foundation disabled"],
    );
    fn events(log: &str) -> Vec<&str> {
        log.lines()
            .filter_map(|line| line.split_once("GardenGuard signal ").map(|(_, row)| row))
            .collect()
    }
    let expected = events(&reference);
    assert_eq!(expected.len(), 14, "{reference}");
    assert_eq!(events(&live), expected);
    let transfers: Vec<_> = live
        .lines()
        .filter_map(|line| line.split_once("GardenGuard hopper ").map(|(_, row)| row))
        .collect();
    assert_eq!(transfers, ["true STONE 1", "false DIAMOND 1"], "{live}");
    let pickups: Vec<_> = live
        .lines()
        .filter_map(|line| line.split_once("GardenGuard suction ").map(|(_, row)| row))
        .collect();
    assert_eq!(pickups, ["true", "false"], "{live}");
    let signs: Vec<_> = live
        .lines()
        .filter_map(|line| line.split_once("GardenGuard sign ").map(|(_, row)| row))
        .collect();
    assert_eq!(
        signs,
        [
            "packet FRONT true",
            "packet FRONT false",
            "change FRONT true",
            "packet BACK false",
            "change BACK false"
        ],
        "{live}"
    );
    let lectern: Vec<_> = live
        .lines()
        .filter_map(|line| line.split_once("GardenGuard lectern ").map(|(_, row)| row))
        .collect();
    assert_eq!(
        lectern,
        [
            "insert true",
            "insert false",
            "page true 1",
            "page false 2",
            "take true",
            "take false",
        ],
        "{live}"
    );
    let interactions: Vec<_> = live
        .lines()
        .filter_map(|line| line.split_once("GardenGuard use ").map(|(_, row)| row))
        .collect();
    assert_eq!(
        interactions,
        [
            "RESPAWN_ANCHOR UP DENY DENY",
            "RESPAWN_ANCHOR UP ALLOW DEFAULT",
            "CHISELED_BOOKSHELF NORTH DENY DEFAULT",
            "CHISELED_BOOKSHELF NORTH ALLOW DENY",
            "CHISELED_BOOKSHELF UP ALLOW DENY",
        ],
        "{live}"
    );
    fn states(log: &str) -> Vec<[u32; 3]> {
        log.lines()
            .filter_map(|line| line.strip_prefix("SIGNAL STATES "))
            .map(|row| {
                let mut fields = row.split_whitespace();
                let ids = std::array::from_fn(|_| fields.next().unwrap().parse().unwrap());
                assert!(fields.next().is_none());
                ids
            })
            .collect()
    }
    let expected = states(&reference);
    assert_eq!(expected.len(), 4);
    assert_eq!(states(&packets), expected);
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let mut file = RegionFile::open(root.join("world"), RegionPos { x: 0, z: 0 }).unwrap();
    let chunk = file.read_chunk(ChunkPos::new(2, 2)).unwrap().unwrap();
    let saved = [40, 41, 42].map(|x| registry.block_id(chunk.block(x, 64, 42).unwrap()).unwrap());
    assert_eq!(saved, expected[3]);
    let sign = chunk.sign(38, 64, 40).unwrap();
    assert_eq!(sign.front.lines, ["", "", "", ""]);
    assert_eq!(sign.back.lines, ["Leaf", "Oak: 4", "", "🍏 east"]);
    assert!(!chunk.lectern(40, 64, 38, &registry).unwrap().has_book());
    let shelf = chunk.shelf(38, 64, 42, &registry).unwrap();
    assert_eq!(shelf.last, 4);
    assert_eq!(shelf.slots[4], Some(Item::new("book", 1).unwrap()));
    assert_eq!(shelf.slots.iter().flatten().count(), 1);
    assert_eq!(*chunk.block(38, 65, 42).unwrap().name(), "minecraft:air");
    let anchor = chunk.block(42, 64, 38).unwrap();
    assert_eq!(*anchor.name(), "minecraft:respawn_anchor");
    assert_eq!(*anchor.property("charges").unwrap(), "1");
    let id = Profile::offline("SignalTrial").unwrap().id;
    let saved = PlayerData::read(player_path(root.join("world"), id), id).unwrap();
    assert_eq!(saved.hotbar[6], Some(Item::new("glowstone", 1).unwrap()));
    assert_eq!(saved.hotbar[7], Some(Item::new("book", 1).unwrap()));
    let books: Vec<_> = (0..=40)
        .filter_map(|i| saved.inventory(i).unwrap().as_ref()?.writable_book())
        .collect();
    assert_eq!(books.len(), 1);
    assert_eq!(books[0].pages[2].raw, "Last page 🌙");
    let collector = chunk.hopper(41, 64, 40, &registry).unwrap();
    assert_eq!(collector.slots[0], Some(Item::new("emerald", 3).unwrap()));
    assert!(collector.slots[1..].iter().all(Option::is_none));
    let hopper = chunk.hopper(42, 65, 40, &registry).unwrap();
    assert!(hopper.slots.iter().all(Option::is_none));
    let chest = rustolia::chunk::StorageGrid::SINGLE_CHEST
        .read(&chunk, [42, 64, 40], &registry)
        .unwrap();
    assert_eq!(chest[0], Some(Item::new("diamond", 1).unwrap()));
    assert!(chest[1..].iter().all(Option::is_none));
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn player_loaded_once_on_packet_or_timeout_before_quit() {
    let _guard = LAUNCHER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp = tempfile::tempdir().unwrap();
    let (mut host, mut client, _) = start_fixture(&temp, "LoadedClient");
    client.wait(&["CLIENT WAITING FOR RESPAWN TIMEOUT"], None);
    host.wait(&["GardenGuard client ready FreshLoad true true"], None);
    client.0.stdin.as_mut().unwrap().write_all(&[1]).unwrap();
    client.wait(&["CLIENT SENT DUPLICATE LOAD"], None);
    host.wait(&["GardenGuard quit FreshLoad true"], None);
    client.0.stdin.as_mut().unwrap().write_all(&[1]).unwrap();
    client.wait(&["CLIENT WAITING FOR TIMEOUT"], None);
    host.wait(&["GardenGuard client ready SlowLoad true true"], None);
    client.0.stdin.as_mut().unwrap().write_all(&[1]).unwrap();
    client.wait(&["CLIENT SENT LATE LOAD"], Some(true));
    host.wait(&["GardenGuard quit SlowLoad true"], None);
    host.close();
    let log = host.wait(&["RUSTOLIA STOPPED"], Some(true));
    assert!(!log.contains("Could not pass event"), "{log}");
    let events: Vec<_> = log
        .lines()
        .filter_map(|line| line.split_once("GardenGuard ").map(|(_, event)| event))
        .filter(|s| {
            s.starts_with("joined ")
                || s.starts_with("client ready ")
                || s.starts_with("freefall ")
                || s.starts_with("quit ")
        })
        .collect();
    assert_eq!(
        events,
        [
            "joined FreshLoad true",
            "client ready FreshLoad false true true false",
            "freefall FreshLoad true false true",
            "client ready FreshLoad false true true false",
            "freefall FreshLoad true false true",
            "client ready FreshLoad true true true false",
            "quit FreshLoad true",
            "joined SlowLoad true",
            "client ready SlowLoad true true true false",
            "quit SlowLoad true"
        ],
        "{log}"
    );
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn consume_event_matches_canvas_completion_for_both_hands() {
    let _guard = LAUNCHER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp = tempfile::tempdir().unwrap();
    let (mut host, mut client, root) = start_fixture(&temp, "ConsumeClient");
    let packets = client.wait(&["CLIENT VERIFIED CONSUMPTION"], Some(true));
    host.wait(&["GardenGuard quit ConsumeTrial true"], None);
    host.close();
    let log = host.wait(&["RUSTOLIA STOPPED"], Some(true));
    assert!(!log.contains("Could not pass event"), "{log}");
    let baseline = java_reference(
        &root,
        "ConsumeReference",
        &["CANVAS VERIFIED CONSUMPTION", "Foundation disabled"],
    );
    fn events(log: &str) -> Vec<&str> {
        log.lines()
            .filter_map(|line| line.strip_prefix("USETRACE "))
            .collect()
    }
    let expected = events(&baseline);
    assert_eq!(expected.len(), 40, "{baseline}");
    assert_eq!(events(&packets), expected);
    let id = Profile::offline("ConsumeTrial").unwrap().id;
    let saved = PlayerData::read(player_path(root.join("world"), id), id).unwrap();
    for (slot, item, count) in [
        (0, "bread", 2),
        (1, "carrot", 2),
        (2, "stone", 3),
        (4, "bowl", 1),
        (40, "glass_bottle", 2),
    ] {
        assert_eq!(
            saved.inventory(slot).unwrap(),
            &Some(Item::new(item, count).unwrap())
        );
    }
    assert_eq!(saved.hotbar[3], None);
    assert_eq!(saved.hotbar[5], None);
    let vitals = saved.vitals().unwrap();
    assert_eq!((vitals.food, vitals.saturation), (18, 18.));
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn direct_player_attack_veto_damage_edit_and_death_attribution() {
    let _guard = LAUNCHER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp = tempfile::tempdir().unwrap();
    let (mut host, mut client, root) = start_fixture(&temp, "CombatClient");
    client.wait(&["CLIENT VERIFIED MELEE EVENTS"], Some(true));
    host.wait(
        &[
            "GardenGuard quit MeleeA true",
            "GardenGuard quit MeleeB true",
        ],
        None,
    );
    host.close();
    let log = host.wait(&["RUSTOLIA STOPPED"], Some(true));
    assert!(!log.contains("Could not pass event"), "{log}");
    assert_eq!(log.matches("GardenGuard strike ").count(), 2, "{log}");
    for line in [
        "GardenGuard strike 1 true",
        "GardenGuard strike 2 false",
        "GardenGuard revived MeleeB from MeleeA",
    ] {
        assert!(log.contains(line), "{log}");
    }
    let uuid = Profile::offline("MeleeB").unwrap().id;
    let saved = PlayerData::read(player_path(root.join("world"), uuid), uuid).unwrap();
    assert_eq!(saved.vitals().unwrap().health, 7.);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn player_death_veto_retention_drops_and_experience() {
    use rustolia::nbt::{self, Tag};
    use rustolia::storage::Compression;
    let _guard = LAUNCHER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp = tempfile::tempdir().unwrap();
    let (mut host, mut client, root) = start_fixture(&temp, "DeathClient");
    client.wait(&["CLIENT VERIFIED DEATH EVENTS"], Some(true));
    host.wait(&["GardenGuard quit DeathTrial true"], None);
    host.close();
    let log = host.wait(&["RUSTOLIA STOPPED"], Some(true));
    assert!(!log.contains("Could not pass event"), "{log}");
    let baseline = java_reference(
        &root,
        "DeathReference",
        &[
            "DEATH FACTORY veto",
            "DEATH FACTORY retain",
            "DEATH FACTORY keep",
            "Foundation disabled",
        ],
    );
    fn events(log: &str) -> Vec<&str> {
        log.lines()
            .filter_map(|line| {
                line.split_once("GardenGuard death ")
                    .map(|(_, event)| event)
            })
            .collect()
    }
    assert_eq!(events(&log), events(&baseline));
    assert_eq!(
        events(&baseline),
        [
            "veto DIAMOND_PICKAXE APPLE 0 0",
            "retain DIAMOND_PICKAXE APPLE 0 0",
            "keep DIAMOND_PICKAXE EMERALD 3 21",
        ],
        "{log}"
    );
    assert_eq!(
        log.matches("GardenGuard client ready DeathTrial false true")
            .count(),
        2
    );
    let world = root.join("world");
    let uuid = Profile::offline("DeathTrial").unwrap().id;
    let profile = PlayerData::read(player_path(&world, uuid), uuid).unwrap();
    let xp = profile.experience().unwrap();
    assert_eq!((xp.level, xp.total, xp.progress), (3, 27, 0.));
    assert!(profile.respawn_experience().unwrap().keep_level);
    assert_eq!(profile.hotbar[0].as_ref().unwrap().damage(), 7);
    assert_eq!(profile.hotbar[1], Some(Item::new("emerald", 2).unwrap()));
    assert_eq!(profile.vitals().unwrap().health, 0.);
    assert_eq!(profile.last_death().unwrap().unwrap().1, [1576, 64, 40]);
    let data = Compression::Gzip
        .decode(
            &fs::read(world.join("rustolia.items.dat")).unwrap(),
            1024 * 1024,
        )
        .unwrap();
    let root = nbt::read_file(&data, Default::default()).unwrap();
    let Some(Tag::List(records)) = root.get("Entities") else {
        panic!("No ground data")
    };
    // The item and orb can land in different chunks. The save walks chunk
    // arrays in Z/X order, so either entity can be the first record.
    assert_eq!(records.len(), 2, "Wrong ground entities {records:?}");
    let entity = |name: &str| {
        records
            .iter()
            .find_map(|record| match record {
                Tag::Compound(fields)
                    if matches!(fields.get("id"), Some(Tag::String(id)) if *id == name) =>
                {
                    Some(fields)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing {name} in {records:?}"))
    };
    let item = entity("minecraft:item");
    let orb = entity("minecraft:experience_orb");
    let Some(Tag::Compound(stack)) = item.get("Item") else {
        panic!("No stack")
    };
    assert!(matches!(stack.get("id"), Some(Tag::String(id)) if *id == "minecraft:iron_ingot"));
    assert_eq!(stack.get("count"), Some(&Tag::Int(2)));
    assert_eq!(orb.get("Value"), Some(&Tag::Int(7)));
    assert_eq!(orb.get("Count"), Some(&Tag::Int(1)));
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_respawn_detaches_then_places_on_the_selected_owner() {
    let _guard = LAUNCHER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp = tempfile::tempdir().unwrap();
    let (mut host, mut client, root) = start_fixture(&temp, "RespawnClient");
    client.wait(&["CLIENT VERIFIED RESPAWN LOCATIONS"], None);
    host.wait(&["GardenGuard quit RespawnTrial true"], None);
    client.0.stdin.as_mut().unwrap().write_all(&[1]).unwrap();
    client.wait(&["CLIENT VERIFIED BED EVENTS"], Some(true));
    host.wait(&["GardenGuard quit BedTrial true"], None);
    host.close();
    let log = host.wait(&["RUSTOLIA STOPPED"], Some(true));
    assert!(!log.contains("Could not pass event"), "{log}");
    let baseline = java_reference(
        &root,
        "RespawnReference",
        &[
            "RESPAWN EVENT pre",
            "RESPAWN EVENT post",
            "Foundation disabled",
        ],
    );
    let expected: Vec<_> = baseline
        .lines()
        .filter_map(|line| line.strip_prefix("RESPAWN EVENT "))
        .collect();
    assert_eq!(expected.len(), 4, "{baseline}");
    let events: Vec<_> = log
        .lines()
        .filter_map(|line| {
            line.split_once("GardenGuard respawn ")
                .map(|(_, event)| event)
        })
        .collect();
    assert_eq!(
        events,
        [
            expected[0],
            expected[1],
            "loaded 40.5",
            expected[2],
            expected[3],
            "loaded 3112.5",
            "pre 41.5",
            "post 41.5 41.5 -90.0 0.0",
            "loaded 41.5",
        ],
        "{log}"
    );
    let bed: Vec<_> = log
        .lines()
        .filter_map(|line| line.split_once("GardenGuard bed ").map(|(_, event)| event))
        .collect();
    assert_eq!(
        bed,
        [
            "change BED",
            "set BED true",
            "enter DENY",
            "change BED",
            "set BED false",
            "enter DEFAULT",
            "leave true",
            "leave false",
            "change BED",
            "set BED false",
            "enter DEFAULT",
            "leave false",
        ],
        "{log}"
    );
    let skips: Vec<_> = log
        .lines()
        .filter_map(|line| {
            line.split_once("GardenGuard night ")
                .map(|(_, event)| event)
        })
        .collect();
    assert_eq!(skips, ["veto", "edit"], "{log}");
    let world = root.join("world");
    let uuid = Profile::offline("BedTrial").unwrap().id;
    let sleeper = PlayerData::read(player_path(&world, uuid), uuid).unwrap();
    assert_eq!(sleeper.pose.pos, [41.5, 64., 40.5]);
    assert_eq!(sleeper.pose.rotation, [-90., 0.]);
    assert_eq!(sleeper.last_death().unwrap().unwrap().1, [1576, 64, 40]);
    let uuid = Profile::offline("RespawnTrial").unwrap().id;
    let profile = PlayerData::read(player_path(&world, uuid), uuid).unwrap();
    assert_eq!(profile.pose.pos, [3112.5, 64., 40.5]);
    assert_eq!(profile.pose.rotation, [31.5, -14.]);
    assert_eq!(profile.last_death().unwrap().unwrap().1, [1576, 64, 40]);
    assert_eq!(profile.vitals().unwrap().health, 20.);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn per_player_ender_chest_permissions_and_hidden_rows() {
    let _guard = LAUNCHER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp = tempfile::tempdir().unwrap();
    let config = temp.path().join("config");
    fs::create_dir(&config).unwrap();
    fs::write(
        config.join("canvas-server.yml"),
        "purpur-containers:\n  ender-chest-six-rows: true\n  ender-chest-permission-rows: true\n",
    )
    .unwrap();
    let (mut host, mut client, root) = start_fixture(&temp, "EnderClient");
    client.wait(&["CLIENT VERIFIED ENDER CHESTS"], Some(true));
    host.wait(
        &[
            "GardenGuard quit EnderA true",
            "GardenGuard quit EnderB true",
        ],
        None,
    );
    host.close();
    let log = host.wait(&["RUSTOLIA STOPPED"], Some(true));
    assert!(!log.contains("Could not pass event"), "{log}");
    assert!(log.contains("GardenGuard vault cleanup true"), "{log}");
    for (name, first) in [("EnderA", ("redstone", 5)), ("EnderB", ("gold_ingot", 3))] {
        let uuid = Profile::offline(name).unwrap().id;
        let player = PlayerData::read(player_path(root.join("world"), uuid), uuid).unwrap();
        let ender = player.ender_items().unwrap();
        assert_eq!(ender[0], Some(Item::new(first.0, first.1).unwrap()));
        assert!(ender[1..53].iter().all(Option::is_none));
        assert_eq!(
            ender[53],
            (name == "EnderA").then(|| Item::new("diamond", 11).unwrap())
        );
        assert!(player.hotbar[6].is_none());
    }
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn unsigned_chat_visibility_validation_and_async_events() {
    let _guard = LAUNCHER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp = tempfile::tempdir().unwrap();
    let (mut host, mut client, _) = start_fixture(&temp, "ChatClient");
    client.wait(&["CLIENT VERIFIED UNSIGNED CHAT"], Some(true));
    host.wait(
        &[
            "GardenGuard async unsigned chat",
            "GardenGuard quit ChatA true",
            "GardenGuard quit ChatB true",
        ],
        None,
    );
    host.close();
    let log = host.wait(
        &[
            "GardenGuard disabled",
            "Foundation disabled",
            "RUSTOLIA STOPPED",
        ],
        Some(true),
    );
    assert!(!log.contains("Could not pass event"), "{log}");
}

// Gardener is paused in region 0. Publish only a new, unvisited region in
// this test's disposable world. Its machines sit below the grass surface.
fn seed_machines(temp: &Path, root: &Path) {
    use rustolia::brewing::BrewingStand;
    use rustolia::chunk::BlockState;
    use rustolia::furnace::{Furnace, FurnaceKind};
    use rustolia::nbt::Tag;
    use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
    use rustolia::storage::{Compression, flat_chunk, write_new_chunks};

    assert_eq!(root.parent().unwrap(), temp.canonicalize().unwrap());
    let world = root.join("world");
    assert!(root.symlink_metadata().unwrap().is_dir());
    assert!(world.symlink_metadata().unwrap().is_dir());
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let mut chunk = flat_chunk(ChunkPos::new(98, 2));
    for (x, kind) in [
        (1572, FurnaceKind::Furnace),
        (1573, FurnaceKind::BlastFurnace),
        (1574, FurnaceKind::Smoker),
    ] {
        let lit = x == 1572;
        let state = BlockState::new(kind.name())
            .with_property("facing", "north")
            .with_property("lit", if lit { "true" } else { "false" });
        chunk.set_block(x, 61, 36, state).unwrap();
        let mut furnace = Furnace::new(kind);
        if lit {
            furnace.set_cook_speed_multiplier(1.5).unwrap();
            let mut data = furnace.to_nbt([x, 61, 36], &registry).unwrap();
            data.insert("lit_time_remaining", Tag::Int(16000));
            data.insert("lit_total_time", Tag::Int(16000));
            data.insert("cooking_total_time", Tag::Int(70000));
            furnace = Furnace::from_nbt(&data, &registry).unwrap();
        }
        chunk.set_furnace(x, 61, 36, &furnace, &registry).unwrap();
    }
    let stand = BlockState::new("minecraft:brewing_stand")
        .with_property("has_bottle_0", "false")
        .with_property("has_bottle_1", "false")
        .with_property("has_bottle_2", "false");
    chunk.set_block(1575, 61, 36, stand).unwrap();
    let mut data = BrewingStand::default()
        .to_nbt([1575, 61, 36], &registry)
        .unwrap();
    data.insert("Fuel", Tag::Int(9));
    data.insert("total_fuel", Tag::Int(20));
    data.insert("total_brew_time", Tag::Int(218));
    let stand = BrewingStand::from_nbt(&data, &registry).unwrap();
    chunk
        .set_brewing_stand(1575, 61, 36, &stand, &registry)
        .unwrap();
    let region = RegionPos::from(chunk.pos());
    assert!(
        world
            .join(region.name())
            .symlink_metadata()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    );
    write_new_chunks(world, region, &[chunk], Compression::Deflate, 0).unwrap();
}

fn check_fed_cow(world: &Path, actor: [u8; 16], packets: &str, log: &str) {
    use rustolia::nbt::{self, Tag};

    let bytes = rustolia::storage::Compression::Gzip
        .decode(&fs::read(world.join("rustolia.mobs.dat")).unwrap(), 1 << 20)
        .unwrap();
    let saved = nbt::read_file(&bytes, Default::default()).unwrap();
    let Some(Tag::List(entities)) = saved.get("Entities") else {
        panic!("missing mob checkpoint");
    };
    let cause = Tag::IntArray(
        actor
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(i32::from_be_bytes)
            .collect(),
    );
    let cow = entities
        .iter()
        .find_map(|entity| match entity {
            Tag::Compound(tag) if tag.get("LoveCause") == Some(&cause) => Some(tag),
            _ => None,
        })
        .expect("missing fed cow");
    assert!(matches!(cow.get("id"), Some(Tag::String(id)) if *id == "minecraft:cow"));
    assert_eq!(cow.get("Age"), Some(&Tag::Int(0)));
    assert_eq!(cow.get("ForcedAge"), Some(&Tag::Int(0)));
    assert_eq!(cow.get("AgeLocked"), Some(&Tag::Byte(0)));
    // The final event assigns Integer.MAX_VALUE. Normal entity ticks can
    // run until shutdown, even while the client is waiting at the barrier.
    assert!(matches!(cow.get("InLove"), Some(Tag::Int(ticks)) if *ticks > i32::MAX - 20_000));
    let Some(Tag::IntArray(parts)) = cow.get("UUID") else {
        panic!("missing cow UUID");
    };
    let [a, b, c, d] = parts.as_slice() else {
        panic!("invalid cow UUID")
    };
    let id = format!("{a:08x}{b:08x}{c:08x}{d:08x}");
    assert!(
        packets.contains(&format!("CLIENT VERIFIED COW {id}")),
        "{packets}"
    );
    assert_eq!(log.matches("GardenGuard feed ").count(), 3, "{log}");
    for result in ["1 true 600", "2 false -37", "3 false 2147483647"] {
        assert!(
            log.contains(&format!("GardenGuard feed {result} {id}")),
            "{log}"
        );
    }
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn explicit_local_host_uses_folia_dependencies_and_real_tcp() {
    let _guard = LAUNCHER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp = tempfile::tempdir().unwrap();
    let (mut host, mut client, root) = start_fixture(&temp, "LauncherClient");
    client.wait(
        &["CLIENT VERIFIED EDITS, BUCKETS, CAULDRON AND FERTILIZATION OVERRIDES"],
        None,
    );
    host.wait(
        &[
            "GardenGuard rejected off-owner write",
            "GardenGuard changed rule for Gardener",
            "GardenGuard denied break by Gardener",
            "GardenGuard denied dirt",
            "GardenGuard region true",
            "GardenGuard entity true",
        ],
        None,
    );
    seed_machines(temp.path(), &root);
    client.0.stdin.as_mut().unwrap().write_all(&[1]).unwrap();
    let packets = client.wait(&["CLIENT VERIFIED COMMANDS ON TWO OWNERS"], None);
    // Stop with the client still logged in. Its quit event must precede disable.
    writeln!(host.0.stdin.as_mut().unwrap(), "stop").unwrap();
    let log = host.wait(&["RUSTOLIA STOPPED"], Some(true));
    client.close();
    client.wait(&[], Some(true));
    let mut tail = log.as_str();
    for event in [
        "Foundation loaded",
        "GardenGuard loaded",
        "Foundation enabled",
        "GardenGuard enabled",
        "GardenGuard joined Gardener true",
        "GardenGuard client ready Gardener false true",
        "GardenGuard denied break by Gardener",
        "GardenGuard bucket WATER_BUCKET HAND 40 64 42 CAULDRON clicked 64 CAULDRON UP result BUCKET 1",
        "GardenGuard cauldron BUCKET_EMPTY CAULDRON 0 WATER_CAULDRON 3 2 false",
        "GardenGuard cauldron BOTTLE_FILL WATER_CAULDRON 2 WATER_CAULDRON 1 1 true",
        "GardenGuard bucket WATER_BUCKET HAND 40 64 42 WATER_CAULDRON clicked 64 WATER_CAULDRON UP result BUCKET 1",
        "GardenGuard fertilize 38 64 40 1 0 ",
        "GardenGuard fertilize 38 64 40 2 0 ",
        "GardenGuard transfer COMMAND true false",
        "GardenGuard verified machine timers",
        "GardenGuard map 0 2",
        "GardenGuard map 1 2",
        "GardenGuard quit Gardener true",
        "GardenGuard terminal FINISHED ALREADY_EXECUTED",
        "GardenGuard disabled",
        "Foundation disabled",
        "RUSTOLIA STOPPED",
    ] {
        tail = tail
            .split_once(event)
            .unwrap_or_else(|| panic!("missing ordered {event}\n{log}"))
            .1;
    }
    assert!(!log.contains("Could not pass event"), "{log}");
    // The cancelled second pour must never reach the level listener.
    assert_eq!(log.matches("GardenGuard cauldron ").count(), 2, "{log}");
    // Both proposals must start at age zero. Only the second is changed to
    // maturity, which a single vanilla application cannot reach.
    let growth: Vec<_> = log
        .lines()
        .filter_map(|line| {
            line.split_once("GardenGuard fertilize ")
                .map(|(_, row)| row)
        })
        .collect();
    assert_eq!(growth.len(), 2, "{log}");
    assert!(
        (2..=5).any(|age| growth[0] == format!("38 64 40 1 0 {age} {age} true")),
        "{growth:?}"
    );
    assert!(
        (2..=5).any(|age| growth[1] == format!("38 64 40 2 0 {age} 7 false")),
        "{growth:?}"
    );
    assert_eq!(
        log.matches(" SELF result MILK_BUCKET 1").count(),
        2,
        "{log}"
    );
    assert_eq!(
        log.matches("GardenGuard changed rule for Gardener").count(),
        2
    );
    let values = rustolia::gamerules::SavedRules::open_disposable(root.join("world"))
        .unwrap()
        .values;
    assert_eq!(values.random_tick_speed, 5);
    assert!(values.block_drops && !values.pvp);
    for observation in [
        "GardenGuard bucket WATER_BUCKET HAND 40 64 40 AIR clicked 63 GRASS_BLOCK UP result BUCKET 1",
        "GardenGuard bucket BUCKET OFF_HAND 40 64 40 WATER clicked 64 WATER UP result WATER_BUCKET 1",
    ] {
        assert_eq!(log.matches(observation).count(), 2, "{log}");
    }
    let uuid = Profile::offline("Gardener").unwrap().id;
    check_fed_cow(&root.join("world"), uuid, &packets, &log);
    let player = PlayerData::read(player_path(root.join("world"), uuid), uuid).unwrap();
    let vitals = player.vitals().unwrap();
    compare_life(&root, &packets, &log, &player);
    assert_eq!(vitals.health, 20.);
    assert_eq!(vitals.food, 17);
    assert!((vitals.saturation - 12.4).abs() < 1e-5);
    assert_eq!(vitals.exhaustion, 0.5);
    assert_eq!(player.hotbar[2], Some(Item::new("bread", 1).unwrap()));
    assert_eq!(log.matches("GardenGuard ore false 7").count(), 1, "{log}");
    assert_eq!(log.matches("GardenGuard ore true 0").count(), 3, "{log}");
    assert_eq!(
        log.matches("GardenGuard grass drops AIR 0").count(),
        1,
        "{log}"
    );
    let tool = player.hotbar[3].as_ref().unwrap();
    assert_eq!(tool.damage(), 6);
    assert_eq!(tool.enchantment("mending"), 1);
    assert_eq!(player.hotbar[4], Some(Item::new("diamond", 3).unwrap()));
    assert_eq!(player.hotbar[5], Some(Item::new("coal", 2).unwrap()));
    assert_eq!(player.hotbar[6], Some(Item::new("bucket", 1).unwrap()));
    assert_eq!(
        player.hotbar[7],
        Some(Item::new("glass_bottle", 1).unwrap())
    );
    let experience = player.experience().unwrap();
    assert_eq!((experience.total, experience.level), (11, 1));
    assert_eq!(player.hotbar[0], Some(Item::new("map", 1).unwrap()));
    // Removing the map ID rejects the first edit as a unit. The second
    // keeps the assigned ID and both the renamed copies.
    let mut map = Item::new("filled_map", 1).unwrap();
    map.set_map_id(0).unwrap();
    assert_eq!(player.hotbar[8].as_ref(), Some(&map));
    map.set_map_id(1).unwrap();
    map.set_custom_name(Some("Orchard")).unwrap();
    map.count = 2;
    assert_eq!(player.storage[0].as_ref(), Some(&map));
    let maps = rustolia::maps::MapStore::open(&root.join("world")).unwrap();
    for id in [0, 1] {
        let saved = maps.get(id).unwrap().unwrap();
        assert_eq!((saved.x, saved.z, saved.scale), (1536, 0, 0));
    }
    assert_eq!(player.hotbar[1], Some(Item::new("emerald", 2).unwrap()));
    assert_eq!(player.offhand, Some(Item::new("honey_bottle", 2).unwrap()));
    assert_eq!(player.armor[0], Some(Item::new("iron_boots", 1).unwrap()));
    assert_eq!(player.armor[3], Some(Item::new("iron_helmet", 1).unwrap()));
    let mut file = RegionFile::open(root.join("world"), RegionPos { x: 0, z: 0 }).unwrap();
    let chunk = file.read_chunk(ChunkPos::new(2, 2)).unwrap().unwrap();
    let cauldron = chunk.block(40, 64, 42).unwrap();
    assert_eq!(*cauldron.name(), "minecraft:water_cauldron");
    assert_eq!(*cauldron.property("level").unwrap(), "2");
    let wheat = chunk.block(38, 64, 40).unwrap();
    assert_eq!(*wheat.name(), "minecraft:wheat");
    assert_eq!(*wheat.property("age").unwrap(), "7");
    for (y, leaves, stage) in [(64, "none", "0"), (65, "large", "1")] {
        let bamboo = chunk.block(38, y, 42).unwrap();
        assert_eq!(*bamboo.name(), "minecraft:bamboo");
        assert_eq!(*bamboo.property("age").unwrap(), "0");
        assert_eq!(*bamboo.property("leaves").unwrap(), leaves);
        assert_eq!(*bamboo.property("stage").unwrap(), stage);
    }
    assert_eq!(
        chunk.block(40, 64, 40).unwrap().name().to_string_lossy(),
        "minecraft:air"
    );
    assert_eq!(
        chunk.block(42, 63, 40).unwrap().name().to_string_lossy(),
        "minecraft:air"
    );
    assert_eq!(
        chunk.block(42, 64, 41).unwrap().name().to_string_lossy(),
        "minecraft:stone"
    );

    // Use the normal --plugin option with a real local path containing
    // spaces. The absent dependency must fail before any class is loaded.
    let demo = temp.path().join("Garden Guard.jar");
    fs::copy("canvas-server/build/rustolia/jars/demo.jar", &demo).unwrap();
    let mut missing = launch(
        &["--plugin", demo.to_str().unwrap()],
        temp.path().join("missing.log"),
    );
    let rejected = missing.wait(
        &["RUSTOLIA FAILED java.lang.IllegalArgumentException: GardenGuard requires Foundation"],
        Some(false),
    );
    assert!(!rejected.contains("GardenGuard loaded") && !rejected.contains("RUSTOLIA READY"));
}
