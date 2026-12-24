// SPDX-License-Identifier: GPL-3.0-only
//! Optional imports and callback for API additions past the original world.
//! A component built against the original world needs no extra exports.
use crate::{ServerBackend, host_state::HostState, lifecycle::Instance};
use rustolia_plugin_api::{
    events::{Event, EventKind, EventPriority},
    wire::{self, Request},
};
use std::collections::BTreeSet;
use wasmtime::{
    StoreContextMut,
    component::{Linker, TypedFunc},
    ensure,
};

pub trait ExtendedBackend {
    fn configure(&mut self, _root: &std::path::Path) {}
    fn subscribed(&mut self, _kind: EventKind) {}
    fn biome_at(
        &mut self,
        _world: rustolia_plugin_api::Uuid,
        _pos: crate::abi::types::BlockPos,
    ) -> rustolia_plugin_api::services::ServiceResult<crate::abi::types::NamespacedKey> {
        Err(rustolia_plugin_api::services::PluginError::Unavailable)
    }

    fn chunk_loaded(
        &mut self,
        _world: rustolia_plugin_api::Uuid,
        _pos: crate::abi::types::ChunkPos,
    ) -> rustolia_plugin_api::services::ServiceResult<bool> {
        Err(rustolia_plugin_api::services::PluginError::Unavailable)
    }

    fn update_boss_bar_style(
        &mut self,
        id: String,
        title: crate::abi::text::TextComponent,
        progress: f32,
        color: &str,
        overlay: &str,
        effects: crate::abi::services::BossFlags,
    ) -> rustolia_plugin_api::services::ServiceResult
    where
        Self: crate::abi::boss_bar::Host,
    {
        if effects != crate::abi::services::BossFlags::empty() {
            return Err(rustolia_plugin_api::services::PluginError::Unavailable);
        }
        self.update_styled(id, title, progress, color.into(), overlay.into())
            .map_err(Into::into)
    }

    fn extension(&mut self, request: Request) -> Result<Vec<u8>, String>;
}
pub(crate) type Callback = TypedFunc<(u64, Vec<u8>), (Result<Vec<u8>, String>,)>;
#[derive(Clone, Copy, Debug)]
pub struct Listener {
    pub kind: EventKind,
    pub priority: EventPriority,
    pub ignore_cancelled: bool,
    pub handler: u64,
}
#[derive(Default)]
pub(crate) struct Extensions {
    pub callback: Option<Callback>,
    pub(crate) running_task: Option<bool>,
    pub(crate) disabling: bool,
    listeners: Vec<Listener>,
    channels: BTreeSet<(bool, String)>,
}
impl Extensions {
    fn subscribe(&mut self, bytes: &[u8], handler: u64) -> Result<(), String> {
        if self.callback.is_none() {
            return Err("missing extended event callback".into());
        }
        if self.listeners.len() >= 256 {
            return Err("too many extended listeners".into());
        }
        let (kind, (priority, ignore_cancelled)) = wire::decode(bytes)?;
        self.listeners.push(Listener {
            kind,
            priority,
            ignore_cancelled,
            handler,
        });
        Ok(())
    }
    fn channel(&mut self, name: &str, incoming: bool, register: bool) -> Result<Vec<u8>, String> {
        let (ns, key) = name.split_once(':').ok_or("invalid plugin channel")?;
        if name.len() > 64 || (ns == "minecraft" && key != "brand") {
            return Err("reserved or oversized plugin channel".into());
        }
        rustolia_plugin_api::pdc::NamespacedKey::new(ns, key)?;
        let key = (incoming, name.to_owned());
        if register {
            if self.channels.len() >= 256 {
                return Err("too many plugin channels".into());
            }
            self.channels.insert(key);
        } else {
            self.channels.remove(&key);
        }
        wire::encode(&())
    }
}
pub(crate) fn link<B: ServerBackend>(linker: &mut Linker<HostState<B>>) -> wasmtime::Result<()> {
    linker.root().func_wrap(
        "subscribe-extended",
        |mut store: StoreContextMut<'_, HostState<B>>, (bytes, handler): (Vec<u8>, u64)| {
            let state = store.data_mut();
            let result = state.extensions.subscribe(&bytes, handler);
            if result.is_ok()
                && let Some(listener) = state.extensions.listeners.last()
            {
                state.backend.subscribed(listener.kind);
            }
            Ok((result,))
        },
    )?;
    linker.root().func_wrap(
        "rustolia-call",
        |mut store: StoreContextMut<'_, HostState<B>>, (bytes,): (Vec<u8>,)| {
            let state = store.data_mut();
            let response = wire::decode::<Request>(&bytes).and_then(|req| match req {
                Request::EnterShutdownRegion(..) | Request::LeaveShutdownRegion
                    if !state.extensions.disabling =>
                {
                    Err("shutdown region tasks require the shutdown callback".into())
                }
                Request::Metrics if state.extensions.running_task.is_some() => {
                    let bytes = state.backend.extension(req)?;
                    let mut metrics: rustolia_plugin_api::server::SchedulerMetrics =
                        wire::decode(&bytes)?;
                    metrics.active_tasks = 1;
                    if state.extensions.running_task == Some(true) {
                        metrics.pending_tasks = metrics.pending_tasks.saturating_sub(1);
                    }
                    wire::encode(&metrics)
                }
                Request::UnloadWorldAsync(..)
                    if state.extensions.callback.is_none() || state.extensions.disabling =>
                {
                    Err("world unload callback is unavailable".into())
                }
                Request::Channel(c, i, r) => state.extensions.channel(&c, i, r),
                Request::Message(_, ref c, _)
                    if !state.extensions.channels.contains(&(false, c.clone())) =>
                {
                    Err("unregistered outgoing channel".into())
                }
                _ => state.backend.extension(req),
            });
            Ok((response,))
        },
    )?;
    Ok(())
}
impl<B: ServerBackend> Instance<B> {
    pub fn extended_listeners(&self, event: &Event) -> Vec<Listener> {
        let ext = &self.store.as_ref().unwrap().data().extensions;
        if let Event::PluginMessage(e) = event
            && !ext.channels.contains(&(true, e.channel.clone()))
        {
            return vec![];
        }
        ext.listeners
            .iter()
            .filter(|l| l.kind == event.kind())
            .copied()
            .collect()
    }
    pub fn extended_event(
        &mut self,
        listener: Listener,
        event: &mut Event,
    ) -> wasmtime::Result<()> {
        use rustolia_plugin_api::events::Cancellable;
        if listener.kind != event.kind() || (listener.ignore_cancelled && event.cancelled()) {
            return Ok(());
        }
        let payload = wire::encode(event).map_err(wasmtime::Error::msg)?;
        let result = self.extended_callback(listener.handler, payload)?;
        if listener.priority != EventPriority::Monitor {
            let output: Event = wire::decode(&result).map_err(wasmtime::Error::msg)?;
            ensure!(
                output.kind() == listener.kind,
                "guest changed extended event kind"
            );
            *event = output;
        }
        Ok(())
    }

    pub fn extended_callback(&mut self, handler: u64, payload: Vec<u8>) -> wasmtime::Result<Vec<u8>> {
        let (result,) = self.dispatch(|_, store| {
            let callback = store
                .data()
                .extensions
                .callback
                .ok_or_else(|| wasmtime::Error::msg("missing extended callback"))?;
            callback.call(store, (handler, payload))
        })?;
        result.map_err(wasmtime::Error::msg)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn channel_registration_is_directional_and_revocable() {
        let mut ext = Extensions::default();
        for name in ["test", "bad:NAME", "minecraft:register"] {
            assert!(ext.channel(name, true, true).is_err());
        }
        ext.channel("demo:test", true, true).unwrap();
        ext.channel("demo:test", false, true).unwrap();
        ext.channel("demo:test", false, false).unwrap();
        assert_eq!(
            ext.channels.into_iter().collect::<Vec<_>>(),
            [(true, "demo:test".into())]
        );
    }
}
