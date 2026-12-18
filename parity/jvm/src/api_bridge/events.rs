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

/// Typed models of the Canvas asynchronous lifecycle events. Each value is
/// built by the owner of the affected entity and handed to Java by value, so
/// no chunk or region lock is ever held while a plugin callback runs.
#[allow(dead_code)]
pub mod lifecycle_events {
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Position {
        pub dimension: i32,
        pub x: f64,
        pub y: f64,
        pub z: f64,
        pub yaw: f32,
        pub pitch: f32,
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum TeleportCause {
        Command,
        Plugin,
        EnderPearl,
        EndGateway,
        Unknown,
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum PortalType {
        Nether,
        Ender,
        EndGateway,
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum RespawnReason {
        Death,
        EndPortal,
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct EntityTeleportAsync {
        pub entity: i32,
        pub origin: Position,
        pub destination: Position,
        pub cause: TeleportCause,
        pub cancelled: bool,
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct EntityPostTeleportAsync {
        pub entity: i32,
        pub origin: Position,
        pub destination: Position,
        pub cause: TeleportCause,
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub struct EntityPortalAsync {
        pub entity: i32,
        pub origin_dimension: i32,
        pub destination_dimension: i32,
        pub portal: PortalType,
        pub cancelled: bool,
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct PlayerRespawnAsync {
        pub player: u128,
        pub location: Position,
        pub is_bed: bool,
        pub is_anchor: bool,
        pub missing: bool,
        pub reason: RespawnReason,
        proposed: Position,
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub struct PlayerSave {
        pub player: u128,
        pub quit: bool,
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub struct PlayerViewEndCredits {
        pub player: u128,
        pub vanilla_shows: bool,
        shows: bool,
    }

    impl EntityTeleportAsync {
        pub fn new(
            entity: i32,
            origin: Position,
            destination: Position,
            cause: TeleportCause,
        ) -> Self {
            Self {
                entity,
                origin,
                destination,
                cause,
                cancelled: false,
            }
        }
    }

    impl EntityPortalAsync {
        pub fn new(
            entity: i32,
            origin_dimension: i32,
            destination_dimension: i32,
            portal: PortalType,
        ) -> Self {
            Self {
                entity,
                origin_dimension,
                destination_dimension,
                portal,
                cancelled: false,
            }
        }
    }

    impl PlayerRespawnAsync {
        pub fn new(
            player: u128,
            location: Position,
            is_bed: bool,
            is_anchor: bool,
            missing: bool,
            reason: RespawnReason,
        ) -> Self {
            Self {
                player,
                location,
                is_bed,
                is_anchor,
                missing,
                reason,
                proposed: location,
            }
        }

        /// The location overridden by a handler, if it differs from the proposal.
        pub fn override_location(&self) -> Option<Position> {
            (self.location != self.proposed).then_some(self.location)
        }
    }

    impl PlayerSave {
        pub fn new(player: u128, quit: bool) -> Self {
            Self { player, quit }
        }
    }

    impl PlayerViewEndCredits {
        pub fn new(player: u128, vanilla_shows: bool) -> Self {
            Self {
                player,
                vanilla_shows,
                shows: vanilla_shows,
            }
        }

        pub fn will_show(&self) -> bool {
            self.shows
        }

        pub fn set_show(&mut self, shows: bool) {
            self.shows = shows;
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub enum TeleportOutcome {
        Cancelled,
        Failed,
        Moved(Position),
    }

    /// Runs the pre event, the move and the post notification in that order.
    /// The post event reports the final destination after any handler edit and
    /// only fires once the move succeeded.
    pub fn teleport_async(
        mut event: EntityTeleportAsync,
        pre: impl FnOnce(&mut EntityTeleportAsync),
        perform: impl FnOnce(Position) -> bool,
        post: impl FnOnce(EntityPostTeleportAsync),
    ) -> TeleportOutcome {
        pre(&mut event);
        if event.cancelled {
            return TeleportOutcome::Cancelled;
        }
        if !perform(event.destination) {
            return TeleportOutcome::Failed;
        }
        post(EntityPostTeleportAsync {
            entity: event.entity,
            origin: event.origin,
            destination: event.destination,
            cause: event.cause,
        });
        TeleportOutcome::Moved(event.destination)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::cell::RefCell;

        fn at(dimension: i32, x: f64) -> Position {
            Position {
                dimension,
                x,
                y: 64.0,
                z: 0.0,
                yaw: 0.0,
                pitch: 0.0,
            }
        }

        fn teleport() -> EntityTeleportAsync {
            EntityTeleportAsync::new(7, at(0, 0.0), at(0, 10.0), TeleportCause::Plugin)
        }

        #[test]
        fn cancelled_teleport_neither_moves_nor_notifies() {
            let log = RefCell::new(Vec::new());
            let outcome = teleport_async(
                teleport(),
                |event| {
                    log.borrow_mut().push("pre");
                    event.cancelled = true;
                },
                |_| {
                    log.borrow_mut().push("move");
                    true
                },
                |_| log.borrow_mut().push("post"),
            );
            assert_eq!(outcome, TeleportOutcome::Cancelled);
            assert_eq!(*log.borrow(), ["pre"]);
        }

        #[test]
        fn teleport_runs_pre_move_post_in_order_with_edited_destination() {
            let log = RefCell::new(Vec::new());
            let moved = RefCell::new(None);
            let posted = RefCell::new(None);
            let outcome = teleport_async(
                teleport(),
                |event| {
                    log.borrow_mut().push("pre");
                    event.destination = at(1, 99.0);
                },
                |to| {
                    log.borrow_mut().push("move");
                    *moved.borrow_mut() = Some(to);
                    true
                },
                |event| {
                    log.borrow_mut().push("post");
                    *posted.borrow_mut() = Some(event);
                },
            );
            assert_eq!(outcome, TeleportOutcome::Moved(at(1, 99.0)));
            assert_eq!(*log.borrow(), ["pre", "move", "post"]);
            assert_eq!(*moved.borrow(), Some(at(1, 99.0)));
            let posted = posted.borrow().unwrap();
            assert_eq!(posted.origin, at(0, 0.0));
            assert_eq!(posted.destination, at(1, 99.0));
            assert_eq!(posted.cause, TeleportCause::Plugin);
        }

        #[test]
        fn failed_move_skips_post_notification() {
            let posted = RefCell::new(false);
            let outcome = teleport_async(
                teleport(),
                |_| {},
                |_| false,
                |_| *posted.borrow_mut() = true,
            );
            assert_eq!(outcome, TeleportOutcome::Failed);
            assert!(!*posted.borrow());
        }

        #[test]
        fn portal_event_defaults_to_uncancelled_and_keeps_route() {
            let mut event = EntityPortalAsync::new(3, 0, 1, PortalType::Nether);
            assert!(!event.cancelled);
            event.destination_dimension = 2;
            event.cancelled = true;
            assert_eq!(event.origin_dimension, 0);
            assert_eq!(event.destination_dimension, 2);
        }

        #[test]
        fn respawn_override_is_reported_only_when_edited() {
            let mut event =
                PlayerRespawnAsync::new(1, at(0, 5.0), true, false, false, RespawnReason::Death);
            assert_eq!(event.override_location(), None);
            event.location = at(0, 8.0);
            assert_eq!(event.override_location(), Some(at(0, 8.0)));
        }

        #[test]
        fn end_credits_result_can_override_vanilla() {
            let mut event = PlayerViewEndCredits::new(9, true);
            assert!(event.will_show());
            event.set_show(false);
            assert!(!event.will_show());
            assert!(event.vanilla_shows);
        }

        #[test]
        fn save_event_keeps_quit_flag() {
            assert!(PlayerSave::new(4, true).quit);
            assert!(!PlayerSave::new(4, false).quit);
        }
    }
}
