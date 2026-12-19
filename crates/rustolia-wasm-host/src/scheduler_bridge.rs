// SPDX-License-Identifier: GPL-3.0-only
//! The backend lives for one store and owns its registrations. It must
//! resolve owners at execution time (including after migration), never call
//! a guest inline and cancel all remaining work on shutdown.
use crate::{abi, host_state::HostState};
use abi::types::Error;
use rustolia_plugin_api::scheduler::{Owner, Schedule};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Job {
    pub schedule: Schedule,
    pub handler: u64,
    pub retired: Option<u64>,
}

/// Implement the generated service traits on the plugin's backend. Validate
/// all handles, permission checks, command trees and region ownership here.
/// Global runs on the global tick, Region on the chunk owner, Entity on its
/// current owner (or invoke retired once), Async on a bounded worker pool.
/// Task IDs are unique for the store lifetime. Only Async uses milliseconds.
pub trait ServerBackend:
    Send
    + 'static
    + crate::extension::ExtendedBackend
    + abi::types::Host
    + abi::logging::Host
    + abi::text::Host
    + abi::pdc::Host
    + abi::permissions::Host
    + abi::item::Host
    + abi::inventory::Host
    + abi::block::Host
    + abi::world::Host
    + abi::entity::Host
    + abi::player::Host
    + abi::command::Host
    + abi::events::Host
    + abi::scoreboard::Host
    + abi::boss_bar::Host
    + abi::server::Host
{
    fn enqueue(&mut self, job: Job) -> Result<u64, Error>;
    fn cancel(&mut self, id: u64) -> bool;
    fn shutdown(&mut self);
}
impl<B: ServerBackend> HostState<B> {
    fn cancel_job(&mut self, id: u64) -> bool {
        self.repeating.remove(&id);
        self.backend.cancel(id)
    }

    fn submit(
        &mut self,
        owner: Owner,
        handler: u64,
        retired: Option<u64>,
        delay: u64,
        period: Option<u64>,
    ) -> Result<u64, Error> {
        let schedule = Schedule::new(owner, delay, period).map_err(Error::Invalid)?;
        let job = Job {
            schedule,
            handler,
            retired,
        };
        // Only startup callbacks can be reconstructed after a trap.
        if period.is_some() && !self.startup.active() {
            let id = self.backend.enqueue(job)?;
            self.repeating.insert(id, job);
            return Ok(id);
        }
        self.register_once(crate::host_state::Registration::Task(job), |backend| {
            backend.enqueue(job)
        })
    }
}
impl<B: ServerBackend> abi::global_region_scheduler::Host for HostState<B> {
    fn run(&mut self, handler: u64) -> Result<u64, Error> {
        self.submit(Owner::Global, handler, None, 0, None)
    }
    fn run_delayed(&mut self, handler: u64, delay: u64) -> Result<u64, Error> {
        self.submit(Owner::Global, handler, None, delay, None)
    }
    fn run_at_fixed_rate(&mut self, handler: u64, delay: u64, period: u64) -> Result<u64, Error> {
        self.submit(Owner::Global, handler, None, delay, Some(period))
    }
    fn cancel(&mut self, id: u64) -> bool {
        self.cancel_job(id)
    }
}
impl<B: ServerBackend> abi::region_scheduler::Host for HostState<B> {
    fn run(&mut self, world: (u64, u64), x: i32, z: i32, handler: u64) -> Result<u64, Error> {
        self.submit(Owner::Region(world, x, z), handler, None, 0, None)
    }
    fn run_delayed(
        &mut self,
        world: (u64, u64),
        x: i32,
        z: i32,
        handler: u64,
        delay: u64,
    ) -> Result<u64, Error> {
        self.submit(Owner::Region(world, x, z), handler, None, delay, None)
    }
    fn run_at_fixed_rate(
        &mut self,
        world: (u64, u64),
        x: i32,
        z: i32,
        handler: u64,
        delay: u64,
        period: u64,
    ) -> Result<u64, Error> {
        self.submit(
            Owner::Region(world, x, z),
            handler,
            None,
            delay,
            Some(period),
        )
    }
    fn cancel(&mut self, id: u64) -> bool {
        self.cancel_job(id)
    }
}
impl<B: ServerBackend> abi::entity_scheduler::Host for HostState<B> {
    fn run(
        &mut self,
        entity: (u64, u64),
        handler: u64,
        retired: Option<u64>,
    ) -> Result<u64, Error> {
        self.submit(Owner::Entity(entity), handler, retired, 0, None)
    }
    fn run_delayed(
        &mut self,
        entity: (u64, u64),
        handler: u64,
        retired: Option<u64>,
        delay: u64,
    ) -> Result<u64, Error> {
        self.submit(Owner::Entity(entity), handler, retired, delay, None)
    }
    fn run_at_fixed_rate(
        &mut self,
        entity: (u64, u64),
        handler: u64,
        retired: Option<u64>,
        delay: u64,
        period: u64,
    ) -> Result<u64, Error> {
        self.submit(Owner::Entity(entity), handler, retired, delay, Some(period))
    }
    fn cancel(&mut self, id: u64) -> bool {
        self.cancel_job(id)
    }
}
impl<B: ServerBackend> abi::async_scheduler::Host for HostState<B> {
    fn run_now(&mut self, handler: u64) -> Result<u64, Error> {
        self.submit(Owner::Async, handler, None, 0, None)
    }
    fn run_delayed_ms(&mut self, handler: u64, delay: u64) -> Result<u64, Error> {
        self.submit(Owner::Async, handler, None, delay, None)
    }
    fn run_at_fixed_rate_ms(
        &mut self,
        handler: u64,
        delay: u64,
        period: u64,
    ) -> Result<u64, Error> {
        self.submit(Owner::Async, handler, None, delay, Some(period))
    }
    fn cancel(&mut self, id: u64) -> bool {
        self.cancel_job(id)
    }
}
