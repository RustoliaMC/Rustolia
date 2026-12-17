// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use rustolia_plugin_api::{
    HostBridge, Uuid,
    commands::{CommandContext, CommandSender},
    events::Event,
    pdc::Value,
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
    visits: Mutex<Option<Value>>,
    messages: Mutex<Vec<Component>>,
    blocks: Mutex<Vec<BlockPos>>,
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
    fn log(&self, _: &str) {}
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
    assert_eq!(bridge.messages.lock().unwrap().len(), 4);
    plugin.on_disable(&ctx);
    Ok(())
}
