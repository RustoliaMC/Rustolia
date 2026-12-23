// SPDX-License-Identifier: GPL-3.0-only
use crate::{
    ServerBackend,
    bindings::{Runtime, RuntimePre},
    host_state::HostState,
};
use rustolia_plugin_api::{PluginContext, RustoliaPlugin};
use wasmtime::{Error, Result, Store, Trap, ensure};

#[derive(Debug, PartialEq, Eq)]
enum Phase {
    New,
    Loaded,
    Enabled,
    Stopped,
}

const MAX_EXHAUSTIONS: u8 = 10;

#[derive(Default)]
pub(crate) struct FuelStreak(u8);
impl FuelStreak {
    pub(crate) fn record<T>(&mut self, result: &Result<T>) -> bool {
        match result {
            Ok(_) => {
                self.0 = 0;
                false
            }
            Err(err) if matches!(err.downcast_ref::<Trap>(), Some(Trap::OutOfFuel)) => {
                self.0 += 1;
                self.0 >= MAX_EXHAUSTIONS
            }
            Err(_) => true,
        }
    }
}

pub struct Instance<B: ServerBackend> {
    pub(crate) store: Option<Store<HostState<B>>>,
    pre: RuntimePre<HostState<B>>,
    guest: Runtime,
    phase: Phase,
    fuel: FuelStreak,
}
impl<B: ServerBackend> Instance<B> {
    pub(crate) fn new(
        store: Store<HostState<B>>,
        guest: Runtime,
        pre: RuntimePre<HostState<B>>,
    ) -> Self {
        Self {
            store: Some(store),
            pre,
            guest,
            phase: Phase::New,
            fuel: FuelStreak::default(),
        }
    }
    pub fn backend_mut(&mut self) -> &mut B {
        &mut self.store.as_mut().unwrap().data_mut().backend
    }
    fn stop(&mut self) {
        if self.phase != Phase::Stopped {
            self.phase = Phase::Stopped;
            self.backend_mut().shutdown()
        }
    }
    // Wasmtime poisons the entire component store on a trap. Rebuild the
    // guest before the next call, without retrying the failed callback.
    fn recover(&mut self) -> Result<()> {
        let state = self.store.as_mut().unwrap().data_mut();
        for id in std::mem::take(&mut state.repeating).into_keys() {
            state.backend.cancel(id);
        }
        state.reset_guest()?;
        let state = self.store.take().unwrap().into_data();
        let store = self.store.insert(Store::new(self.pre.engine(), state));
        store.limiter(|s| &mut s.limits);
        store.set_fuel(crate::FUEL)?;
        self.guest = instantiate(&self.pre, store)?;
        if matches!(self.phase, Phase::Loaded | Phase::Enabled) {
            store.set_fuel(crate::FUEL)?;
            self.guest.call_on_load(&mut *store)?.map_err(Error::msg)?;
        }
        if self.phase == Phase::Enabled {
            store.set_fuel(crate::FUEL)?;
            self.guest
                .call_on_enable(&mut *store)?
                .map_err(Error::msg)?;
            store.data_mut().startup.finish()?;
        }
        Ok(())
    }
    fn call<T>(
        &mut self,
        f: impl FnOnce(&Runtime, &mut Store<HostState<B>>) -> Result<T>,
    ) -> Result<T> {
        let result = (|| {
            if self.fuel.0 > 0 {
                self.recover()?;
            }
            let store = self.store.as_mut().unwrap();
            store.set_fuel(crate::FUEL)?;
            f(&self.guest, store)
        })();
        let stop = self.fuel.record(&result);
        if let Err(err) = &result
            && matches!(err.downcast_ref::<Trap>(), Some(Trap::OutOfFuel))
        {
            let count = self.fuel.0;
            let action = if stop {
                "stopping plugin"
            } else {
                "restarting guest on next call"
            };
            crate::abi::logging::Host::error(
                self.backend_mut(),
                format!(
                    "Plugin ran out of fuel ({count}/{MAX_EXHAUSTIONS} consecutive calls), {action}"
                ),
                vec![],
            );
        }
        if stop {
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
        if let Err(message) = self.call(|g, s| {
            let result = g.call_on_enable(&mut *s)?;
            if result.is_ok() {
                s.data_mut().startup.finish()?;
            }
            Ok(result)
        })? {
            let _ = self.disable();
            return Err(Error::msg(message));
        }
        self.phase = Phase::Enabled;
        Ok(())
    }
    pub fn disable(&mut self) -> Result<()> {
        let result = if self.fuel.0 == 0 && matches!(self.phase, Phase::Enabled | Phase::Loaded) {
            self.call(|g, s| {
                s.data_mut().extensions.disabling = true;
                let result = g.call_on_disable(&mut *s);
                s.data_mut().extensions.disabling = false;
                result
            })
        } else {
            Ok(())
        };
        self.stop();
        result
    }
    /// Pass finished=true on the final execution or retirement.
    pub fn task(&mut self, handler: u64, finished: bool) -> Result<()> {
        if finished {
            self.store
                .as_mut()
                .unwrap()
                .data_mut()
                .repeating
                .retain(|_, job| job.handler != handler && job.retired != Some(handler));
        }
        self.dispatch(|g, s| {
            // A store runs a single callback at a time. Repeating jobs
            // retain their registration while their handler runs.
            s.data_mut().extensions.running_task = Some(!finished);
            let result = g.call_handle_task(&mut *s, handler, finished);
            s.data_mut().extensions.running_task = None;
            result
        })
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

pub(crate) fn instantiate<B: ServerBackend>(
    pre: &RuntimePre<HostState<B>>,
    store: &mut Store<HostState<B>>,
) -> Result<Runtime> {
    let instance = pre.instance_pre().instantiate(&mut *store)?;
    store.data_mut().extensions.callback = instance
        .get_typed_func(&mut *store, "handle-extended-event")
        .ok();
    Runtime::new(store, &instance)
}
