// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use rustolia_plugin_api::{
    HostBridge, PluginContext, PluginMeta, RustoliaPlugin, Uuid,
    commands::CommandBuilder,
    events::{Event, EventPriority, EventRegistry, ServerCommandEvent},
    pdc::{NamespacedKey, Value},
    scheduler::{Schedule, Task, TaskHandle},
    text::Component,
    world::{BlockPos, BlockState},
};
use std::sync::{Arc, Mutex};
use tempfile::tempdir;

fn meta(name: &str) -> PluginMeta {
    PluginMeta {
        name: name.into(),
        folia_supported: true,
        ..Default::default()
    }
}
#[test]
fn dependencies_override_lexical_order() {
    let mut a = meta("A");
    let mut b = meta("B");
    let mut c = meta("C");
    let d = meta("D");
    a.depend.push("B".into());
    b.soft_depend = vec!["C".into(), "Missing".into()];
    c.load_before.push("D".into());
    assert_eq!(
        discovery::resolve([&d, &a, &c, &b]).unwrap(),
        ["C", "B", "A", "D"]
    );
    let mut z = meta("Z");
    z.load_before.push("A".into());
    assert_eq!(discovery::resolve([&z, &a, &b]).unwrap(), ["B", "Z", "A"]);
}
#[test]
fn hard_cycles_missing_and_duplicates_fail() {
    let mut a = meta("A");
    let mut b = meta("B");
    a.depend.push("B".into());
    assert!(
        discovery::resolve([&a])
            .unwrap_err()
            .to_string()
            .contains("missing")
    );
    b.depend.push("A".into());
    assert!(
        discovery::resolve([&a, &b])
            .unwrap_err()
            .to_string()
            .contains("circular")
    );
    assert!(discovery::resolve([&a, &a]).is_err());
    assert!(discovery::resolve([&meta("Hi"), &meta("hi")]).is_err());
    b.depend = vec!["B".into()];
    assert!(discovery::resolve([&b]).is_err());
}
#[test]
fn installed_optional_dependencies_cannot_form_cycles() {
    let mut a = meta("A");
    let mut b = meta("B");
    a.soft_depend.push("B".into());
    b.soft_depend.push("A".into());
    assert!(discovery::resolve([&b, &a]).is_err());
}
#[test]
fn preopen_confined_to_one_directory() {
    let root = tempdir().unwrap();
    for name in [
        "", ".", "..", "../x", "a/b", "/tmp", r"a\b", "C:drive", "CON", "a.", "a\0b",
    ] {
        assert!(HostState::new(root.path(), name, ()).is_err(), "{name}");
    }
    HostState::new(root.path(), "Good_1", ()).unwrap();
    assert!(root.path().join("plugins/Good_1").is_dir());
}
#[cfg(unix)]
#[test]
fn symlinks_at_either_boundary_are_rejected() {
    use std::os::unix::fs::symlink;
    for at_parent in [true, false] {
        let root = tempdir().unwrap();
        let outside = tempdir().unwrap();
        let plugins = root.path().join("plugins");
        let target = if at_parent {
            plugins
        } else {
            std::fs::create_dir(&plugins).unwrap();
            plugins.join("Good")
        };
        symlink(outside.path(), target).unwrap();
        assert!(HostState::new(root.path(), "Good", ()).is_err());
        assert!(!outside.path().join("Good").exists());
    }
}
#[test]
fn stable_priority_across_stores() {
    use abi::events::EventPriority::*;
    let mut listeners = [Monitor, Normal, High, Low, Normal, Lowest, Highest]
        .into_iter()
        .enumerate()
        .map(|(handler, priority)| event_bridge::Subscription {
            target: (),
            priority,
            handler: handler as u64,
            ignore_cancelled: false,
        })
        .collect::<Vec<_>>();
    event_bridge::order(&mut listeners);
    assert_eq!(
        listeners.iter().map(|s| s.handler).collect::<Vec<_>>(),
        [5, 3, 1, 4, 2, 6, 0]
    );
}
#[test]
fn cancelled_listeners_and_monitor_writes_are_skipped() {
    let mut registry = EventRegistry::default();
    registry.listen(
        EventPriority::Monitor,
        false,
        |e: &mut ServerCommandEvent| e.command.clear(),
    );
    registry.listen(EventPriority::Normal, true, |_: &mut ServerCommandEvent| {
        panic!("cancelled")
    });
    registry.listen(
        EventPriority::Lowest,
        false,
        |e: &mut ServerCommandEvent| {
            e.command.push('!');
            e.cancelled = true
        },
    );
    let mut event = Event::ServerCommand(ServerCommandEvent {
        command: "stop".into(),
        cancelled: false,
    });
    registry.dispatch(&mut event);
    let Event::ServerCommand(event) = event else {
        panic!()
    };
    assert_eq!(event.command, "stop!");
    assert!(event.cancelled);
}

type TestResult<T = ()> = rustolia_plugin_api::Result<T>;
#[derive(Default)]
struct Log(Mutex<Vec<String>>);
impl HostBridge for Log {
    fn log(&self, message: &str) {
        self.0.lock().unwrap().push(message.into())
    }
    fn schedule(&self, _: Schedule, _: Task, _: Option<Task>) -> TestResult<TaskHandle> {
        unreachable!()
    }
    fn register_command(&self, _: CommandBuilder) -> TestResult {
        unreachable!()
    }
    fn register_events(&self, _: EventRegistry) -> TestResult {
        unreachable!()
    }
    fn broadcast(&self, _: Component) {
        unreachable!()
    }
    fn send_message(&self, _: Uuid, _: Component) -> TestResult {
        unreachable!()
    }
    fn has_permission(&self, _: Uuid, _: &str) -> bool {
        false
    }
    fn get_block(&self, _: Uuid, _: BlockPos) -> TestResult<BlockState> {
        unreachable!()
    }
    fn player_data(&self, _: Uuid, _: &NamespacedKey) -> TestResult<Option<Value>> {
        unreachable!()
    }
    fn set_player_data(&self, _: Uuid, _: &NamespacedKey, _: Value) -> TestResult {
        unreachable!()
    }
}
struct Probe {
    fail: bool,
}
impl RustoliaPlugin for Probe {
    fn metadata(&self) -> PluginMeta {
        meta("Probe")
    }
    fn on_load(&mut self, c: &PluginContext) -> TestResult {
        c.server().info("load");
        Ok(())
    }
    fn on_enable(&mut self, c: &PluginContext) -> TestResult {
        c.server().info("enable");
        if self.fail {
            Err("failed".into())
        } else {
            Ok(())
        }
    }
    fn on_disable(&mut self, c: &PluginContext) {
        c.server().info("disable")
    }
}
#[test]
fn static_lifecycle_is_ordered_and_cleanup_runs_once() {
    for fail in [true, false] {
        let log = Arc::new(Log::default());
        let mut plugin = lifecycle::Native::new(Probe { fail }, PluginContext(log.clone()));
        assert!(plugin.enable().is_err());
        plugin.load().unwrap();
        assert!(plugin.load().is_err());
        assert_eq!(plugin.enable().is_err(), fail);
        assert!(plugin.enable().is_err());
        if !fail {
            plugin.disable();
        }
        drop(plugin);
        assert_eq!(
            log.0.lock().unwrap().as_slice(),
            ["load", "enable", "disable"]
        );
    }
}

#[test]
fn sidecars_order_only_top_level_components() {
    let root = tempdir().unwrap();
    let folder = root.path().join("plugins");
    std::fs::create_dir_all(folder.join("nested")).unwrap();
    std::fs::write(folder.join("nested/ignored.wasm"), []).unwrap();
    for (name, dep) in [("Base", ""), ("Addon", "depend = [\"Base\"]")] {
        std::fs::write(folder.join(format!("{name}.wasm")), []).unwrap();
        std::fs::write(
            folder.join(format!("{name}.plugin.toml")),
            format!(
                r#"
name = "{name}"
version = "1"
api_version = "0.1.0"
folia_supported = true
{dep}
"#
            ),
        )
        .unwrap();
    }
    let candidates = Host::new().unwrap().discover(root.path()).unwrap();
    assert_eq!(
        candidates
            .iter()
            .map(|c| c.metadata().name.as_str())
            .collect::<Vec<_>>(),
        ["Base", "Addon"]
    );
}

#[test]
fn fuel_exhaustion_recovers_until_ten_consecutive_failures() {
    use wasmtime::{Error, Trap};
    let mut streak = lifecycle::FuelStreak::default();
    let exhausted: Result<()> = Err(Error::new(Trap::OutOfFuel).context("guest callback"));
    for _ in 0..9 {
        assert!(!streak.record(&exhausted));
    }
    assert!(!streak.record(&Ok(())));
    for _ in 0..9 {
        assert!(!streak.record(&exhausted));
    }
    assert!(streak.record(&exhausted));
    for trap in [Trap::UnreachableCodeReached, Trap::MemoryOutOfBounds] {
        assert!(lifecycle::FuelStreak::default().record(&Err::<(), _>(Error::new(trap))));
    }
}

#[test]
fn restart_reuses_startup_listeners_without_registering_twice() {
    use abi::events::{EventKind, EventPriority};
    use host_state::Registration;
    let mut state = HostState::probe();
    let listener = || {
        Registration::Listener(
            EventKind::PlayerInteractEntity,
            EventPriority::Normal,
            true,
            1,
        )
    };
    state.begin_startup();
    state.register_once(listener(), |_| Ok(0)).unwrap();
    state.startup.finish().unwrap();
    state.reset_guest().unwrap();
    state
        .register_once(listener(), |_| panic!("duplicate listener"))
        .unwrap();
    state.startup.finish().unwrap();
}
