//! The Java clients drive the actual executable's stdin and use the pinned
//! Canvas readers, command registrations and packet codecs.
use rustolia::region::ChunkPos;
use rustolia::storage::RegionFile;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::Mutex;

fn run(scratch: &std::path::Path, task: &str, trace: &str) {
    static GRADLE: Mutex<()> = Mutex::new(());
    let _lock = GRADLE.lock().unwrap_or_else(|e| e.into_inner());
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
        "parity/console/trace.gradle",
        task,
    ])
    .arg(format!("-PrustoliaExe={}", env!("CARGO_BIN_EXE_rustolia")))
    .arg(format!("-PrustoliaConsoleDir={}", scratch.display()))
    .output()
    .expect("launch Gradle");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains(trace),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
#[ignore = "requires JDK 25, assembled Canvas and the registry snapshot"]
fn java_clients_survive_operator_checkpoints() {
    let scratch = tempfile::tempdir().unwrap();
    run(
        scratch.path(),
        ":canvas-server:rustoliaConsole",
        "TRACE console checkpoints verified",
    );
    let pos = ChunkPos::new(2, 2);
    for (dir, open) in [("", "true"), ("world", "false")] {
        let mut region = RegionFile::open(scratch.path().join(dir), pos.into()).unwrap();
        let chunk = region.read_chunk(pos).unwrap().unwrap();
        assert_eq!(
            chunk.block(42, 64, 40).unwrap().name().to_string_lossy(),
            "minecraft:gold_block"
        );
        let barrel = chunk.block(42, 64, 41).unwrap();
        assert_eq!(barrel.name().to_string_lossy(), "minecraft:barrel");
        assert_eq!(barrel.property("open").unwrap().to_string_lossy(), open);
    }
}

#[test]
#[ignore = "requires JDK 25, assembled Canvas and the registry snapshot"]
fn command_permissions_follow_canvas_operator_levels() {
    let scratch = tempfile::tempdir().unwrap();
    run(
        scratch.path(),
        ":canvas-server:rustoliaOperators",
        "TRACE operator levels verified",
    );
    let ops = rustolia::play::Operators::load(scratch.path().join("config-root"), 4).unwrap();
    let id = |name| rustolia::protocol::Profile::offline(name).unwrap().id;
    assert_eq!(ops.level(id("OfflineGrant")), Some(3));
    assert_eq!(ops.level(id("Visitor")), None);
    assert_eq!(ops.level(id("DifferentUser")), Some(4));

    // Switch the scratch configuration to online mode without presenting
    // any login. Merely typing a name must not create an offline grant.
    let config = scratch.path().join("config-root");
    let path = config.join("ops.json");
    let before = std::fs::read(&path).unwrap();
    std::fs::write(config.join("server.properties"), "online-mode=true\n").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rustolia"))
        .arg("play")
        .arg(scratch.path().join("online"))
        .arg("0")
        .arg(config)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"/op NoLogin\nstop\n")
        .unwrap();
    let result = child.wait_with_output().unwrap();
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(
        result.status.success() && error.contains("requires a verified player"),
        "{error}"
    );
    assert_eq!(std::fs::read(path).unwrap(), before);
}

#[test]
fn zero_arg_server_discovers_plugins_in_its_working_directory() {
    let root = tempfile::tempdir().unwrap();
    let plugins = root.path().join("plugins");
    std::fs::create_dir(&plugins).unwrap();
    std::fs::write(plugins.join("broken.jar"), b"invalid JAR").unwrap();
    for args in [vec![], vec!["server", "."]] {
        let output = Command::new(env!("CARGO_BIN_EXE_rustolia"))
            .current_dir(root.path())
            .args(args)
            .output()
            .unwrap();
        let message = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success());
        assert!(message.contains("Plugin preflight failed"), "{message}");
        assert!(message.contains("broken.jar"), "{message}");
    }
    for help in ["--help", "help"] {
        let output = Command::new(env!("CARGO_BIN_EXE_rustolia"))
            .current_dir(root.path())
            .arg(help)
            .output()
            .unwrap();
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).contains("rustolia server [root]"));
    }
}
