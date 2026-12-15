use rustolia::chunk::DATA_VERSION;
use rustolia::config::Autosave;
use rustolia::nbt::{self, Compound, Limits, Tag};
use rustolia::play::LocalServer;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use rustolia::storage::Compression;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

fn saved(path: &Path) -> Compound {
    let bytes = Compression::Gzip
        .decode(&fs::read(path).unwrap(), 1 << 20)
        .unwrap();
    let mut root = nbt::read_file(&bytes, Limits::default()).unwrap();
    assert_eq!(root.get("DataVersion"), Some(&Tag::Int(DATA_VERSION)));
    let Some(Tag::Compound(mut data)) = root.remove("data") else {
        panic!("missing saved data");
    };
    let Some(Tag::Compound(watches)) = data.remove("stopwatches") else {
        panic!("missing stopwatch map");
    };
    watches
}

fn elapsed(watches: &Compound, id: &str) -> i64 {
    match watches.get(id) {
        Some(Tag::Long(ms)) if *ms >= 0 => *ms,
        value => panic!("invalid elapsed milliseconds for {id}: {value:?}"),
    }
}

fn rejected(server: &LocalServer, command: &str) {
    let error = server.world_command(command).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidInput, "{command}: {error}");
}

#[test]
#[ignore = "requires a current vanilla registry snapshot"]
fn stopwatch_autosaves_manual_checkpoint_and_reload() {
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap());
    let world = tempfile::tempdir().unwrap();
    let file = world.path().join("data/minecraft/stopwatches.dat");
    let disabled = Autosave {
        autosave_stopwatches: false,
        ..Default::default()
    };
    let enabled = Autosave {
        autosave_time: false,
        ..Default::default()
    };
    let server = LocalServer::start(world.path(), 0, registry.clone()).unwrap();
    server.world_command("stopwatch create test:race").unwrap();
    rejected(&server, "stopwatch create test:race");
    server.autosave(&disabled).unwrap();
    assert!(!file.try_exists().unwrap());

    server.save_all(true).unwrap();
    let manual = elapsed(&saved(&file), "test:race");
    server.shutdown().unwrap();
    let stopped = elapsed(&saved(&file), "test:race");
    assert!(stopped >= manual);

    let server = LocalServer::start(world.path(), 0, registry.clone()).unwrap();
    let reply = server.world_command("stopwatch query test:race").unwrap();
    assert!(reply.contains("test:race"), "{reply}");
    server.autosave(&enabled).unwrap();
    let resumed = elapsed(&saved(&file), "test:race");
    assert!(resumed >= stopped);

    // Nonempty stopwatches stay dirty even without a command between saves.
    std::thread::sleep(Duration::from_millis(10));
    server.autosave(&enabled).unwrap();
    assert!(elapsed(&saved(&file), "test:race") > resumed);

    // Both elapsed values are sampled together. Restarting the older
    // stopwatch must make it no older than the newly created one.
    server.world_command("stopwatch create marker").unwrap();
    server.world_command("stopwatch restart test:race").unwrap();
    server.autosave(&enabled).unwrap();
    let pair = saved(&file);
    assert_eq!(pair.len(), 2);
    assert!(elapsed(&pair, "test:race") <= elapsed(&pair, "minecraft:marker"));

    server.world_command("stopwatch remove marker").unwrap();
    server.world_command("stopwatch remove test:race").unwrap();
    rejected(&server, "stopwatch query test:race");
    server.autosave(&disabled).unwrap();
    assert_eq!(saved(&file), pair);
    server.autosave(&enabled).unwrap();
    assert!(saved(&file).is_empty());
    server.shutdown().unwrap();

    let server = LocalServer::start(world.path(), 0, registry).unwrap();
    rejected(&server, "stopwatch query test:race");
    rejected(&server, "stopwatch query marker");
    server.shutdown().unwrap();
}
