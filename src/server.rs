//! Startup for the single-world runtime and its server-list listener. The
//! status listener remains independent of simulation, including on reload.
use crate::properties::ServerProperties;
use crate::scheduler::{Executor, RuntimeStats, Scheduler, SchedulerPolicy, TickWorld};
use crate::status::{StatusResponse, StatusService};
use std::io;
use std::net::{SocketAddr, TcpListener};
use std::num::NonZeroUsize;
use std::sync::Arc;

#[must_use]
pub struct Server {
    status: StatusService,
    executor: Executor,
}

impl Server {
    /// The caller chooses the bind address. Until player login is available
    /// the command-line entry point defaults to loopback.
    pub fn start(
        listener: TcpListener,
        properties: &ServerProperties,
        world: Scheduler,
        workers: NonZeroUsize,
    ) -> io::Result<Self> {
        Self::start_with_policy(listener, properties, world, workers, SchedulerPolicy::Edf)
    }

    pub fn start_with_policy(
        listener: TcpListener,
        properties: &ServerProperties,
        world: Scheduler,
        workers: NonZeroUsize,
        policy: SchedulerPolicy,
    ) -> io::Result<Self> {
        let status = StatusService::start(
            listener,
            StatusResponse::from_properties(properties)?,
            NonZeroUsize::new(4).unwrap(),
        )?;
        let executor = Executor::start_with_policy(
            world,
            workers,
            NonZeroUsize::new(65536).unwrap(),
            policy,
            |_, _, _| {},
            |_, _| {},
        )?;
        Ok(Self { status, executor })
    }

    pub fn address(&self) -> SocketAddr {
        self.status.address()
    }

    pub fn handle(&self) -> Arc<TickWorld> {
        self.executor.handle()
    }

    /// Only status-related settings are live here. Bind and world settings
    /// take effect on the next start.
    pub fn reload_status(&self, properties: &ServerProperties) -> io::Result<()> {
        self.status
            .update(StatusResponse::from_properties(properties)?);
        Ok(())
    }

    pub fn shutdown(self) -> io::Result<RuntimeStats> {
        self.executor.request_stop();
        let network = self.status.shutdown();
        let ticks = self
            .executor
            .join()
            .map_err(|_| io::Error::other("tick worker failed"));
        network.and(ticks)
    }
}
