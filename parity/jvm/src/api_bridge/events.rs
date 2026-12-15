//! Paper and Bukkit event contracts share a dispatcher and thread classification.
//! Each Java handler list retains its own inheritance and cancellation rules.

use rustolia::{bukkit_api_events as bukkit, paper_api_events as paper, region::ChunkPos};

#[derive(Default)]
pub struct Events {
    session: Option<u64>,
    pub paper: paper::EventBus,
    pub bukkit: bukkit::HandlerRegistry,
}

#[derive(Clone, Copy)]
pub enum Origin {
    Region { dimension: i32, chunk: ChunkPos },
    Global,
    OffTick,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DispatchError {
    WrongOwner,
    ClosedSession,
    Paper(paper::EventError),
    Bukkit(bukkit::DispatchError),
}

impl Events {
    pub(crate) fn for_session(session: u64) -> Self {
        Self {
            session: Some(session),
            ..Self::default()
        }
    }

    fn check_session(&self) -> Result<(), DispatchError> {
        if self
            .session
            .is_some_and(|id| !crate::plugins::bridge_session_is_active(id))
        {
            return Err(DispatchError::ClosedSession);
        }
        Ok(())
    }

    pub fn active() -> Option<std::sync::Arc<Self>> {
        crate::plugins::bridge_events()
    }

    pub fn register_paper<P: paper::Payload>(
        &self,
        options: bukkit::EventHandler,
        callback: impl Fn(&paper::EventContext, &P) + Send + Sync + 'static,
    ) -> Result<paper::Registration, paper::EventError> {
        let priority = match options.priority {
            bukkit::EventPriority::Lowest => paper::Priority::Lowest,
            bukkit::EventPriority::Low => paper::Priority::Low,
            bukkit::EventPriority::Normal => paper::Priority::Normal,
            bukkit::EventPriority::High => paper::Priority::High,
            bukkit::EventPriority::Highest => paper::Priority::Highest,
            bukkit::EventPriority::Monitor => paper::Priority::Monitor,
        };
        self.paper
            .register(priority, options.ignore_cancelled, callback)
    }

    pub fn dispatch_paper<P: paper::Payload>(
        &self,
        origin: Origin,
        event: &paper::Event<P>,
    ) -> Result<paper::DispatchReport, DispatchError> {
        self.check_session()?;
        self.paper
            .dispatch(
                event,
                if is_tick(origin)? {
                    paper::DispatchThread::Tick
                } else {
                    paper::DispatchThread::Other
                },
            )
            .map_err(DispatchError::Paper)
    }

    pub fn dispatch_bukkit(
        &self,
        origin: Origin,
        event: &mut dyn bukkit::Event,
        enabled: impl Fn(bukkit::Handle) -> bool,
    ) -> Result<bukkit::DispatchReport, DispatchError> {
        self.check_session()?;
        self.bukkit
            .dispatch_enabled(
                event,
                if is_tick(origin)? {
                    bukkit::DispatchThread::Tick
                } else {
                    bukkit::DispatchThread::Other
                },
                enabled,
            )
            .map_err(DispatchError::Bukkit)
    }
}

fn is_tick(origin: Origin) -> Result<bool, DispatchError> {
    match origin {
        Origin::Region { dimension, chunk } if super::scheduling::owns(dimension, chunk) => {
            Ok(true)
        }
        Origin::Global if super::scheduling::owns_global() => Ok(true),
        Origin::OffTick if !super::scheduling::is_tick_thread() => Ok(false),
        _ => Err(DispatchError::WrongOwner),
    }
}
