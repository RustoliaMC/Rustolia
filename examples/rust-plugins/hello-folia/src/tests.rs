// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use rustolia_plugin_api::{
    HostBridge, Uuid,
    commands::{CommandContext, CommandSender},
    events::Event,
    pdc::Value,
    permissions::PermissionDefault,
    player::Player,
    scheduler::{Owner, Schedule, Task},
    world::{BlockState, Location},
};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Mock {
    commands: Mutex<Vec<CommandBuilder>>,
    listeners: Mutex<EventRegistry>,
    jobs: Mutex<Vec<(Schedule, Task)>>,
    completions: Mutex<Vec<Task>>,
    logs: Mutex<Vec<String>>,
    warnings: Mutex<Vec<String>>,
    visits: Mutex<Option<Value>>,
    messages: Mutex<Vec<Component>>,
    blocks: Mutex<Vec<BlockPos>>,
    permissions: Mutex<Vec<(String, PermissionDefault)>>,
}
impl HostBridge for Mock {
    fn schedule(&self, s: Schedule, job: Task, _: Option<Task>) -> Result<TaskHandle> {
        let mut jobs = self.jobs.lock().unwrap();
        jobs.push((s, job));
        Ok(TaskHandle::new(jobs.len() as u64, || false))
    }
    fn register_command(&self, c: CommandBuilder) -> Result {
        self.commands.lock().unwrap().push(c);
        Ok(())
    }
    fn register_events(&self, e: EventRegistry) -> Result {
        *self.listeners.lock().unwrap() = e;
        Ok(())
    }
    fn log(&self, message: &str) {
        self.logs.lock().unwrap().push(message.into());
    }
    fn log_warn(&self, message: &str) {
        self.warnings.lock().unwrap().push(message.into());
    }
    fn teleport_player_async(&self, _: Uuid, _: Location, on_complete: Option<Task>) -> Result {
        self.completions.lock().unwrap().extend(on_complete);
        Ok(())
    }
    fn broadcast(&self, c: Component) {
        self.messages.lock().unwrap().push(c)
    }
    fn send_message(&self, id: Uuid, c: Component) -> Result {
        assert_eq!(id, (1, 2));
        self.broadcast(c);
        Ok(())
    }
    fn has_permission(&self, _: Uuid, _: &str) -> bool {
        false
    }
    fn register_permission(&self, node: &str, default: PermissionDefault) -> Result {
        self.permissions
            .lock()
            .unwrap()
            .push((node.into(), default));
        Ok(())
    }
    fn from_mini_message(&self, input: &str) -> Result<Component> {
        // Strip tags the way a minimal parser would, keeping the text.
        let mut text = String::new();
        let mut in_tag = false;
        for c in input.chars() {
            match c {
                '<' => in_tag = true,
                '>' => in_tag = false,
                c if !in_tag => text.push(c),
                _ => {}
            }
        }
        Ok(Component::text(text))
    }
    fn get_block(&self, world: Uuid, pos: BlockPos) -> Result<BlockState> {
        assert_eq!(world, (3, 4));
        self.blocks.lock().unwrap().push(pos);
        Ok(BlockState {
            pos,
            material: NamespacedKey::new("minecraft", "stone")?,
            properties: vec![],
        })
    }
    fn player_data(&self, _: Uuid, key: &NamespacedKey) -> Result<Option<Value>> {
        assert_eq!(key, &NamespacedKey::new("hello_folia", "visits")?);
        Ok(self.visits.lock().unwrap().clone())
    }
    fn set_player_data(&self, _: Uuid, _: &NamespacedKey, v: Value) -> Result {
        *self.visits.lock().unwrap() = Some(v);
        Ok(())
    }
}

#[test]
fn hello_runs_on_owners_and_persists_across_joins() -> Result {
    let bridge = Arc::new(Mock::default());
    let ctx = PluginContext(bridge.clone());
    let mut plugin = HelloFolia::default();
    plugin.on_load(&ctx)?;
    plugin.on_enable(&ctx)?;
    let command = bridge.commands.lock().unwrap().pop().unwrap();
    assert_eq!(command.nodes()[0].name, "hello");
    assert!(command.execute(&CommandContext {
        sender: CommandSender::Player((1, 2)),
        label: "hello".into(),
        args: vec![]
    }));
    {
        use rustolia_plugin_api::text::Decorations;
        let messages = bridge.messages.lock().unwrap();
        let spans = &messages[0].0;
        assert_eq!(spans[0].color.as_deref(), Some("gold"));
        assert!(spans[0].style.contains(Decorations::BOLD));
        assert!(spans[0].unset.contains(Decorations::ITALIC));
        assert!(spans[1].style.contains(Decorations::ITALIC));
    }
    assert!(command.execute(&CommandContext {
        sender: CommandSender::Console,
        label: "hello".into(),
        args: vec![]
    }));
    assert_eq!(
        bridge.logs.lock().unwrap().last().unwrap(),
        "Hello from Folia!"
    );
    let mut event = Event::PlayerJoin(PlayerJoinEvent {
        player: Player {
            id: (1, 2),
            name: "Alex".into(),
            location: Location {
                world: (3, 4),
                x: -0.5,
                y: 65.0,
                z: -16.1,
                yaw: 0.0,
                pitch: 0.0,
            },
        },
        message: Component::default(),
        cancelled: false,
    });
    let registry = std::mem::take(&mut *bridge.listeners.lock().unwrap());
    registry.dispatch(&mut event);
    registry.dispatch(&mut event);
    assert_eq!(*bridge.visits.lock().unwrap(), Some(Value::Long(2)));
    assert!(bridge.blocks.lock().unwrap().is_empty());
    let jobs = std::mem::take(&mut *bridge.jobs.lock().unwrap());
    assert_eq!(jobs.len(), 3);
    for (index, (schedule, run)) in jobs.into_iter().enumerate() {
        assert_eq!(
            schedule.owner,
            if index == 0 {
                Owner::Global
            } else {
                Owner::Region((3, 4), -1, -2)
            }
        );
        run();
    }
    assert_eq!(
        bridge.blocks.lock().unwrap().as_slice(),
        [BlockPos {
            x: -1,
            y: 64,
            z: -17
        }; 2]
    );
    // Command reply, global broadcast, then a greeting and a tip per join.
    assert_eq!(bridge.messages.lock().unwrap().len(), 6);
    plugin.on_disable(&ctx);
    Ok(())
}

#[test]
fn load_registers_permission_and_join_tip_uses_mini_message() -> Result {
    let bridge = Arc::new(Mock::default());
    let ctx = PluginContext(bridge.clone());
    let mut plugin = HelloFolia::default();
    plugin.on_load(&ctx)?;
    assert_eq!(
        bridge.permissions.lock().unwrap().as_slice(),
        [("hello_folia.greet".to_string(), PermissionDefault::Everyone)]
    );
    let tip = ctx.from_mini_message(TIP)?;
    let plain: String = tip
        .0
        .iter()
        .map(|span| match &span.value {
            rustolia_plugin_api::text::Content::Plain(t) => t.as_str(),
            rustolia_plugin_api::text::Content::Translatable(k, _) => k.as_str(),
        })
        .collect();
    assert_eq!(plain, "Run /hello any time.");
    Ok(())
}

#[test]
fn unsupported_host_calls_are_non_fatal() -> Result {
    #[derive(Default)]
    struct Bare(Mock);
    impl HostBridge for Bare {
        fn schedule(&self, s: Schedule, j: Task, r: Option<Task>) -> Result<TaskHandle> {
            self.0.schedule(s, j, r)
        }
        fn register_command(&self, c: CommandBuilder) -> Result {
            self.0.register_command(c)
        }
        fn register_events(&self, e: EventRegistry) -> Result {
            self.0.register_events(e)
        }
        fn log(&self, _: &str) {}
        fn broadcast(&self, c: Component) {
            self.0.broadcast(c)
        }
        fn send_message(&self, id: Uuid, c: Component) -> Result {
            self.0.send_message(id, c)
        }
        fn has_permission(&self, _: Uuid, _: &str) -> bool {
            false
        }
        fn get_block(&self, w: Uuid, p: BlockPos) -> Result<BlockState> {
            self.0.get_block(w, p)
        }
        fn player_data(&self, p: Uuid, k: &NamespacedKey) -> Result<Option<Value>> {
            self.0.player_data(p, k)
        }
        fn set_player_data(&self, p: Uuid, k: &NamespacedKey, v: Value) -> Result {
            self.0.set_player_data(p, k, v)
        }
    }
    let ctx = PluginContext(Arc::new(Bare::default()));
    assert!(ctx.from_mini_message(TIP).is_err());
    assert!(ctx.server_name().is_err());
    let mut plugin = HelloFolia::default();
    plugin.on_load(&ctx)?;
    plugin.on_enable(&ctx)?;
    Ok(())
}

#[test]
fn teleport_warning_waits_for_completion() -> Result {
    let bridge = Arc::new(Mock::default());
    let ctx = PluginContext(bridge.clone());
    let target = Location {
        world: (3, 4),
        x: 1.0,
        y: 65.0,
        z: 2.0,
        yaw: 0.0,
        pitch: 0.0,
    };
    let host = ctx.clone();
    ctx.teleport_player_async(
        (1, 2),
        target,
        Some(Arc::new(move || host.server().warn("Check landing"))),
    )?;
    assert!(bridge.warnings.lock().unwrap().is_empty());
    let complete = bridge.completions.lock().unwrap().pop().unwrap();
    complete();
    assert_eq!(
        bridge.warnings.lock().unwrap().as_slice(),
        ["Check landing"]
    );
    Ok(())
}
