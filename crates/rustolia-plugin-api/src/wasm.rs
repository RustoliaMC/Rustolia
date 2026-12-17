// SPDX-License-Identifier: GPL-3.0-only
//! Synchronous component adapter. A store serializes calls to its guest.
//! Never retain a registry borrow across a user callback or a host import.
use crate::{commands::*, events::*, player::Player, scheduler::*, *};
use std::{cell::RefCell, collections::BTreeMap, marker::PhantomData};
pub mod wit {
    wit_bindgen::generate!({
        path: "../../wit/rustolia-plugin",
        world: "plugin",
        pub_export_macro: true,
    });
}
use wit::rustolia::plugin as abi;
mod convert;
use convert::*;

#[derive(Default)]
struct Registry {
    next: u64,
    plugin: Option<Box<dyn RustoliaPlugin>>,
    listeners: BTreeMap<u64, Listener>,
    commands: BTreeMap<u64, CommandBuilder>,
    tasks: BTreeMap<u64, (Task, Option<u64>)>,
}
thread_local! {
    static STATE: RefCell<Registry> = RefCell::default();
}

fn allocate() -> u64 {
    STATE.with_borrow_mut(|r| {
        r.next += 1;
        r.next
    })
}
fn remove_task(id: u64) {
    STATE.with_borrow_mut(|r| {
        if let Some((_, Some(other))) = r.tasks.remove(&id) {
            r.tasks.remove(&other);
        }
    });
}
fn error(err: abi::types::Error) -> String {
    format!("{err:?}")
}
struct Bridge;
impl HostBridge for Bridge {
    fn schedule(&self, request: Schedule, task: Task, retired: Option<Task>) -> Result<TaskHandle> {
        use abi::{
            async_scheduler as pool, entity_scheduler as entity, global_region_scheduler as global,
            region_scheduler as region,
        };
        let id = allocate();
        // Retiring an entity also releases its execution handler when the
        // caller supplied no retirement callback.
        let retired = match request.owner {
            Owner::Entity(_) => Some(retired.unwrap_or_else(|| Arc::new(|| {}))),
            _ => retired,
        };
        let retire = retired.map(|callback| {
            let other = allocate();
            STATE.with_borrow_mut(|r| r.tasks.insert(other, (callback, Some(id))));
            other
        });
        STATE.with_borrow_mut(|r| r.tasks.insert(id, (task, retire)));
        let Schedule {
            owner,
            delay,
            period,
        } = request;
        type Cancel = fn(u64) -> bool;
        let (scheduled, cancel): (_, Cancel) = match owner {
            Owner::Global => (
                match period {
                    Some(p) => global::run_at_fixed_rate(id, delay, p),
                    None if delay == 0 => global::run(id),
                    None => global::run_delayed(id, delay),
                },
                global::cancel,
            ),
            Owner::Region(w, x, z) => (
                match period {
                    Some(p) => region::run_at_fixed_rate(w, x, z, id, delay, p),
                    None if delay == 0 => region::run(w, x, z, id),
                    None => region::run_delayed(w, x, z, id, delay),
                },
                region::cancel,
            ),
            Owner::Entity(e) => (
                match period {
                    Some(p) => entity::run_at_fixed_rate(e, id, retire, delay, p),
                    None if delay == 0 => entity::run(e, id, retire),
                    None => entity::run_delayed(e, id, retire, delay),
                },
                entity::cancel,
            ),
            Owner::Async => (
                match period {
                    Some(p) => pool::run_at_fixed_rate_ms(id, delay, p),
                    None if delay == 0 => pool::run_now(id),
                    None => pool::run_delayed_ms(id, delay),
                },
                pool::cancel,
            ),
        };
        let handle = scheduled.inspect_err(|_| remove_task(id)).map_err(error)?;
        Ok(TaskHandle::new(handle, move || {
            if cancel(handle) {
                remove_task(id);
                true
            } else {
                false
            }
        }))
    }
    fn register_command(&self, builder: CommandBuilder) -> Result {
        let id = allocate();
        let nodes: Vec<_> = builder.nodes().iter().map(node).collect();
        abi::command::register(&nodes, id).map_err(error)?;
        STATE.with_borrow_mut(|r| r.commands.insert(id, builder));
        Ok(())
    }
    fn register_events(&self, events: EventRegistry) -> Result {
        for listener in events.0 {
            let id = allocate();
            abi::events::listen(
                listener.kind.into(),
                listener.priority.into(),
                listener.ignore_cancelled,
                id,
            )
            .map_err(error)?;
            STATE.with_borrow_mut(|r| r.listeners.insert(id, listener));
        }
        Ok(())
    }
    fn broadcast(&self, message: Component) {
        abi::server::broadcast(&spans(message))
    }
    fn send_message(&self, player: Uuid, message: Component) -> Result {
        abi::player::send_message(player, &spans(message)).map_err(error)
    }
    fn log(&self, message: &str) {
        abi::logging::info(message, &abi::logging::Fields::new())
    }
    fn has_permission(&self, player: Uuid, node: &str) -> bool {
        abi::permissions::has_permission(player, node)
    }
    fn get_block(&self, world: Uuid, pos: world::BlockPos) -> Result<world::BlockState> {
        abi::world::get_block(world, pos.into())
            .map(Into::into)
            .map_err(error)
    }
    fn set_block(&self, world: Uuid, state: world::BlockState, physics: bool) -> Result {
        abi::world::set_block(world, &state.into(), physics).map_err(error)
    }
    fn player_data(&self, player: Uuid, key: &pdc::NamespacedKey) -> Result<Option<pdc::Value>> {
        let id = abi::entity::inspect(player).map_err(error)?.pdc;
        abi::pdc::get(id, &key.clone().into())
            .map(|v| v.map(Into::into))
            .map_err(error)
    }
    fn set_player_data(&self, player: Uuid, key: &pdc::NamespacedKey, value: pdc::Value) -> Result {
        let id = abi::entity::inspect(player).map_err(error)?.pdc;
        abi::pdc::set(id, &key.clone().into(), &value.into()).map_err(error)
    }
}

pub struct Adapter<P>(PhantomData<P>);
impl<P: RustoliaPlugin + Default + 'static> Adapter<P> {
    fn with_plugin<T>(f: impl FnOnce(&mut dyn RustoliaPlugin, &PluginContext) -> T) -> T {
        let mut plugin = STATE
            .with_borrow_mut(|r| r.plugin.take())
            .unwrap_or_else(|| Box::new(P::default()));
        let result = f(plugin.as_mut(), &PluginContext(Arc::new(Bridge)));
        STATE.with_borrow_mut(|r| r.plugin = Some(plugin));
        result
    }
}
impl<P: RustoliaPlugin + Default + 'static> wit::Guest for Adapter<P> {
    fn metadata() -> abi::types::PluginMeta {
        Self::with_plugin(|p, _| p.metadata().into())
    }
    fn on_load() -> Result {
        Self::with_plugin(|p, c| p.on_load(c))
    }
    fn on_enable() -> Result {
        Self::with_plugin(|p, c| p.on_enable(c))
    }
    fn on_disable() {
        Self::with_plugin(|p, c| p.on_disable(c));
        STATE.with_borrow_mut(|r| *r = Registry::default());
    }
    fn handle_task(handler: u64, finished: bool) {
        let task = STATE.with_borrow(|r| r.tasks.get(&handler).map(|(task, _)| task.clone()));
        if finished {
            remove_task(handler)
        }
        if let Some(task) = task {
            task()
        }
    }
    fn handle_command(handler: u64, input: abi::command::Invocation) -> bool {
        STATE
            .with_borrow(|r| r.commands.get(&handler).cloned())
            .is_some_and(|c| c.execute(&input.into()))
    }
    fn handle_tab_complete(handler: u64, input: abi::command::Invocation) -> Vec<String> {
        STATE
            .with_borrow(|r| r.commands.get(&handler).cloned())
            .map(|c| c.complete(&input.into()))
            .unwrap_or_default()
    }
    fn handle_event(handler: u64, input: abi::events::Event) -> abi::events::Event {
        let mut event: Event = input.into();
        if let Some(listener) = STATE.with_borrow(|r| r.listeners.get(&handler).cloned()) {
            listener.invoke(&mut event)
        }
        event.into()
    }
}
#[macro_export]
macro_rules! register_plugin {
    ($plugin:ty) => {
        type RustoliaGuest = $crate::wasm::Adapter<$plugin>;
        $crate::wasm::wit::export!(RustoliaGuest with_types_in $crate::wasm::wit);
    };
}
