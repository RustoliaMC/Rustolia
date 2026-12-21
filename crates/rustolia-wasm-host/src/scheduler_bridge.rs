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
// This adapter needs only the per-store queue. Scheduling does not acquire
// another store, and the backend must dispatch jobs after the import returns.
trait JobQueue {
    fn enqueue_job(&mut self, job: Job) -> Result<u64, Error>;
    fn cancel_job(&mut self, id: u64) -> bool;
}

impl<B: ServerBackend> JobQueue for B {
    fn enqueue_job(&mut self, job: Job) -> Result<u64, Error> {
        self.enqueue(job)
    }

    fn cancel_job(&mut self, id: u64) -> bool {
        self.cancel(id)
    }
}

impl<B> HostState<B> {
    fn cancel_job(&mut self, id: u64) -> bool
    where
        B: JobQueue,
    {
        self.repeating.remove(&id);
        self.backend.cancel_job(id)
    }

    fn submit(
        &mut self,
        owner: Owner,
        handler: u64,
        retired: Option<u64>,
        delay: u64,
        period: Option<u64>,
    ) -> Result<u64, Error>
    where
        B: JobQueue,
    {
        let schedule = Schedule::new(owner, delay, period).map_err(Error::Invalid)?;
        let job = Job {
            schedule,
            handler,
            retired,
        };
        // Only startup callbacks can be reconstructed after a trap.
        if period.is_some() && !self.startup.active() {
            let id = self.backend.enqueue_job(job)?;
            self.repeating.insert(id, job);
            return Ok(id);
        }
        self.register_once(crate::host_state::Registration::Task(job), |backend| {
            backend.enqueue_job(job)
        })
    }
}
impl<B: JobQueue> abi::global_region_scheduler::Host for HostState<B> {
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
impl<B: JobQueue> abi::region_scheduler::Host for HostState<B> {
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
impl<B: JobQueue> abi::entity_scheduler::Host for HostState<B> {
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
impl<B: JobQueue> abi::async_scheduler::Host for HostState<B> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::BTreeMap, sync::mpsc, thread, time::Duration};
    use wasmtime::{
        Engine, Store, StoreContextMut,
        component::{Component, Linker},
    };

    #[derive(Default)]
    struct Queue {
        jobs: BTreeMap<u64, Job>,
        next: u64,
        overlap: Option<(mpsc::Sender<u64>, mpsc::Receiver<()>)>,
    }

    impl JobQueue for Queue {
        fn enqueue_job(&mut self, job: Job) -> Result<u64, Error> {
            self.next += 1;
            self.jobs.insert(self.next, job);
            Ok(self.next)
        }

        fn cancel_job(&mut self, id: u64) -> bool {
            self.jobs.remove(&id).is_some()
        }
    }

    #[test]
    fn separate_components_overlap_on_global_region_and_async_owners() {
        let root = tempfile::tempdir().unwrap();
        let engine = Engine::default();
        let component = Component::from_binary(
            &engine,
            include_bytes!("../tests/fixtures/parallel-task.wasm"),
        )
        .unwrap();
        let mut linker = Linker::<HostState<Queue>>::new(&engine);
        linker
            .root()
            .func_wrap(
                "during-task",
                |mut store: StoreContextMut<'_, HostState<Queue>>, (handler,): (u64,)| {
                    if let Some((entered, release)) = store.data_mut().backend.overlap.take() {
                        entered.send(handler)?;
                        release.recv_timeout(Duration::from_secs(5))?;
                    }
                    Ok(())
                },
            )
            .unwrap();
        let (entered, observed) = mpsc::channel();

        thread::scope(|scope| {
            let mut workers = Vec::new();
            let mut releases = Vec::new();
            for (owner, handler) in [
                (Owner::Global, 10),
                (Owner::Region((1, 2), -4, 5), 20),
                (Owner::Async, 30),
            ] {
                let (release, signal) = mpsc::channel();
                releases.push(release);
                let root = root.path();
                let engine = &engine;
                let component = &component;
                let linker = &linker;
                let entered = entered.clone();
                workers.push(scope.spawn(move || {
                    let mut host = HostState::new(
                        root,
                        &format!("component-{handler}"),
                        Queue {
                            overlap: Some((entered, signal)),
                            ..Default::default()
                        },
                    )
                    .unwrap();
                    let id = match owner {
                        Owner::Global => {
                            abi::global_region_scheduler::Host::run(&mut host, handler)
                        }
                        Owner::Region(world, x, z) => {
                            abi::region_scheduler::Host::run(&mut host, world, x, z, handler)
                        }
                        Owner::Async => abi::async_scheduler::Host::run_now(&mut host, handler),
                        Owner::Entity(_) => unreachable!(),
                    }
                    .unwrap();
                    assert_eq!(id, 1);
                    let job = host.backend.jobs.remove(&id).unwrap();
                    assert_eq!(job.schedule.owner, owner);
                    let mut store = Store::new(engine, host);
                    let guest = linker.instantiate(&mut store, component).unwrap();
                    let run = guest
                        .get_typed_func::<(u64,), (u64,)>(&mut store, "handle-task")
                        .unwrap();
                    assert_eq!(run.call(&mut store, (job.handler,)).unwrap(), (1,));
                    assert_eq!(run.call(&mut store, (job.handler,)).unwrap(), (2,));
                }));
            }
            let timeout = Duration::from_secs(5);
            let mut handlers: Vec<_> = (0..3)
                .map(|_| observed.recv_timeout(timeout).unwrap())
                .collect();
            handlers.sort_unstable();
            assert_eq!(handlers, [10, 20, 30]);
            for release in releases {
                release.send(()).unwrap();
            }
            for worker in workers {
                worker.join().unwrap();
            }
        });
    }
}
