// SPDX-License-Identifier: GPL-3.0-only
use crate::{ServerBackend, bindings::Runtime, host_state::HostState};
use rustolia_plugin_api::{PluginContext, RustoliaPlugin};
use wasmtime::{Error, Result, Store, ensure};

#[derive(Debug, PartialEq, Eq)]
enum Phase {
    New,
    Loaded,
    Enabled,
    Stopped,
}

pub struct Instance<B: ServerBackend> {
    store: Store<HostState<B>>,
    guest: Runtime,
    phase: Phase,
}
impl<B: ServerBackend> Instance<B> {
    pub(crate) fn new(store: Store<HostState<B>>, guest: Runtime) -> Self {
        Self {
            store,
            guest,
            phase: Phase::New,
        }
    }
    pub fn backend_mut(&mut self) -> &mut B {
        &mut self.store.data_mut().backend
    }
    fn stop(&mut self) {
        if self.phase != Phase::Stopped {
            self.phase = Phase::Stopped;
            self.store.data_mut().backend.shutdown()
        }
    }
    fn call<T>(
        &mut self,
        f: impl FnOnce(&Runtime, &mut Store<HostState<B>>) -> Result<T>,
    ) -> Result<T> {
        self.store.set_fuel(crate::FUEL)?;
        let result = f(&self.guest, &mut self.store);
        if result.is_err() {
            self.stop()
        }
        result
    }
    pub(crate) fn dispatch<T>(
        &mut self,
        f: impl FnOnce(&Runtime, &mut Store<HostState<B>>) -> Result<T>,
    ) -> Result<T> {
        ensure!(self.phase == Phase::Enabled, "plugin is not enabled");
        self.call(f)
    }
    pub fn load(&mut self) -> Result<()> {
        ensure!(self.phase == Phase::New, "already loaded");
        self.call(|g, s| g.call_on_load(s)?.map_err(Error::msg))?;
        self.phase = Phase::Loaded;
        Ok(())
    }
    pub fn enable(&mut self) -> Result<()> {
        ensure!(self.phase == Phase::Loaded, "plugin must be loaded first");
        if let Err(message) = self.call(|g, s| g.call_on_enable(s))? {
            let _ = self.disable();
            return Err(Error::msg(message));
        }
        self.phase = Phase::Enabled;
        Ok(())
    }
    pub fn disable(&mut self) -> Result<()> {
        let result = if matches!(self.phase, Phase::Enabled | Phase::Loaded) {
            self.call(|g, s| g.call_on_disable(s))
        } else {
            Ok(())
        };
        self.stop();
        result
    }
    /// Pass finished=true on the final execution or retirement.
    pub fn task(&mut self, handler: u64, finished: bool) -> Result<()> {
        self.dispatch(|g, s| g.call_handle_task(s, handler, finished))
    }
}
impl<B: ServerBackend> Drop for Instance<B> {
    fn drop(&mut self) {
        let _ = self.disable();
    }
}

/// Static plugin embedding. The bridge owner revokes registered callbacks
/// after disable. Each plugin is disabled at most once.
pub struct Native<P: RustoliaPlugin> {
    plugin: P,
    ctx: PluginContext,
    phase: Phase,
}
impl<P: RustoliaPlugin> Native<P> {
    pub fn new(plugin: P, ctx: PluginContext) -> Self {
        Self {
            plugin,
            ctx,
            phase: Phase::New,
        }
    }
    pub fn load(&mut self) -> rustolia_plugin_api::Result {
        if self.phase != Phase::New {
            return Err("already loaded".into());
        }
        self.phase = Phase::Stopped;
        if !self.plugin.metadata().folia_supported {
            return Err("Folia support required".into());
        }
        self.plugin.on_load(&self.ctx)?;
        self.phase = Phase::Loaded;
        Ok(())
    }
    pub fn enable(&mut self) -> rustolia_plugin_api::Result {
        if self.phase != Phase::Loaded {
            return Err("plugin must be loaded first".into());
        }
        if let Err(e) = self.plugin.on_enable(&self.ctx) {
            self.disable();
            return Err(e);
        }
        self.phase = Phase::Enabled;
        Ok(())
    }
    pub fn disable(&mut self) {
        let previous = std::mem::replace(&mut self.phase, Phase::Stopped);
        if matches!(previous, Phase::Enabled | Phase::Loaded) {
            self.plugin.on_disable(&self.ctx)
        }
    }
}
impl<P: RustoliaPlugin> Drop for Native<P> {
    fn drop(&mut self) {
        self.disable()
    }
}
