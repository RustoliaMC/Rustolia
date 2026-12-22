// SPDX-License-Identifier: GPL-3.0-only
#![forbid(unsafe_code)]
//! Wave 1 component boundary. Each store owns one plugin-scoped backend.
// The guest and host generate distinct bindings from the same component
// schema. Compile the same typed payload conversions against both.
use rustolia_plugin_api as api;
pub mod command_bridge;
#[path = "../../rustolia-plugin-api/src/wasm/convert.rs"]
pub mod convert;
pub mod discovery;
pub mod event_bridge;
pub mod extension;
pub mod host_state;
pub mod lifecycle;
pub mod scheduler_bridge;
mod services;
pub use scheduler_bridge::ServerBackend;
pub mod bindings {
    wasmtime::component::bindgen!({
        path: "../../wit/rustolia-plugin",
        world: "runtime",
        additional_derives: [PartialEq],
    });
}
pub use bindings::rustolia::plugin as abi;
use host_state::HostState;
use std::path::Path;
use wasmtime::component::{Component, HasSelf, Linker, Resource};
use wasmtime::{Config, Engine, Result, Store, StoreLimits, StoreLimitsBuilder};
use wasmtime_wasi::{
    clocks::WasiClocksView,
    p2::{DynPollable, bindings::clocks::monotonic_clock},
};

const FUEL: u64 = 10_000_000;
fn limits() -> StoreLimits {
    StoreLimitsBuilder::new()
        .memory_size(64 << 20)
        .instances(64)
        .memories(8)
        .tables(16)
        .table_elements(100_000)
        .build()
}

pub struct Host(Engine);
impl Host {
    pub fn new() -> Result<Self> {
        let mut config = Config::new();
        config.wasm_component_model(true).consume_fuel(true);
        Ok(Self(Engine::new(&config)?))
    }
    pub fn instantiate<B: ServerBackend>(
        &self,
        root: &Path,
        candidate: &discovery::Candidate,
        backend: B,
    ) -> Result<lifecycle::Instance<B>> {
        let component = Component::from_binary(&self.0, &candidate.bytes)?;
        let mut state = HostState::new(root, &candidate.metadata.name, backend)?;
        state.backend.configure(root);
        state.begin_startup();
        let mut store = Store::new(&self.0, state);
        store.limiter(|s| &mut s.limits);
        store.set_fuel(FUEL)?;
        let mut linker = Linker::<HostState<B>>::new(&self.0);
        link_wasi(&mut linker)?;
        extension::link(&mut linker)?;
        macro_rules! services {
            ($($name:ident),*) => {
                $(
                    abi::$name::add_to_linker::<_, HasSelf<B>>(
                        &mut linker, |s| &mut s.backend
                    )?;
                )*
            };
        }
        services!(
            types, logging, text, pdc, item, inventory, block, world, entity, player, scoreboard,
            boss_bar, server
        );
        macro_rules! state_services {
            ($($name:ident),*) => {
                $(
                    abi::$name::add_to_linker::<_, HasSelf<HostState<B>>>(
                        &mut linker, |s| s
                    )?;
                )*
            };
        }
        state_services!(
            permissions,
            command,
            events,
            global_region_scheduler,
            region_scheduler,
            entity_scheduler,
            async_scheduler,
            services
        );
        let pre = linker
            .instantiate_pre(&component)
            .and_then(bindings::RuntimePre::new)
            .inspect_err(|_| store.data_mut().backend.shutdown())?;
        let guest = lifecycle::instantiate(&pre, &mut store)
            .inspect_err(|_| store.data_mut().backend.shutdown())?;
        Ok(lifecycle::Instance::new(store, guest, pre))
    }
}

fn link_wasi<B: Send>(linker: &mut Linker<HostState<B>>) -> Result<()> {
    wasmtime_wasi::p2::add_to_linker_sync(linker)?;

    // Guest sleep would park an owner thread inside a host call where fuel
    // cannot interrupt it. Timing callbacks use the Rustolia schedulers.
    linker.allow_shadowing(true);
    monotonic_clock::add_to_linker::<_, HasSelf<HostState<B>>>(linker, |state| state)?;
    linker.allow_shadowing(false);
    Ok(())
}

impl<B: Send> monotonic_clock::Host for HostState<B> {
    fn now(&mut self) -> Result<u64> {
        monotonic_clock::Host::now(&mut self.clocks())
    }

    fn resolution(&mut self) -> Result<u64> {
        monotonic_clock::Host::resolution(&mut self.clocks())
    }

    fn subscribe_instant(&mut self, _: u64) -> Result<Resource<DynPollable>> {
        Err(wasmtime::Error::msg(
            "use a Rustolia scheduler for delayed work",
        ))
    }

    fn subscribe_duration(&mut self, _: u64) -> Result<Resource<DynPollable>> {
        Err(wasmtime::Error::msg(
            "use a Rustolia scheduler for delayed work",
        ))
    }
}

#[cfg(test)]
mod tests;
