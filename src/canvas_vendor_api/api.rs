//! Canvas public API metadata and world unload events.

/// Runtime metadata for an unsupported type, method, or constructor.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Unsupported {
    pub reason: &'static str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PackageInfo {
    pub name: &'static str,
    pub null_marked: bool,
    pub deprecated: bool,
    pub internal: bool,
}

pub const PACKAGES: [PackageInfo; 5] = [
    package("io.canvasmc.canvas", false),
    package("io.canvasmc.canvas.event", false),
    package("io.canvasmc.canvas.event.world", false),
    package("io.canvasmc.canvas.region", false),
    package("io.canvasmc.canvas.simd", true),
];

const fn package(name: &'static str, internal: bool) -> PackageInfo {
    PackageInfo {
        name,
        null_marked: true,
        deprecated: internal,
        internal,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorldUnloadResult {
    Success,
    FailPlayersJoining,
    FailPlayersPresent,
    FailAlreadyUnloading,
    FailIsOverworld,
    FailUnloadEvent,
    FailIsShutdown,
    FailUnknown,
}

impl WorldUnloadResult {
    pub const fn is_success(self) -> bool {
        matches!(self, Self::Success)
    }

    pub const fn is_failure(self) -> bool {
        !self.is_success()
    }
}

/// Fired on the global region during an asynchronous world unload.
/// The event itself uses the synchronous world-event dispatch contract.
#[derive(Debug)]
pub struct WorldUnloadAsyncEvent<W> {
    world: W,
    cancelled: bool,
}

impl<W> WorldUnloadAsyncEvent<W> {
    pub fn new(world: W) -> Self {
        Self {
            world,
            cancelled: false,
        }
    }

    pub fn world(&self) -> &W {
        &self.world
    }

    pub const fn is_asynchronous(&self) -> bool {
        false
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    pub fn set_cancelled(&mut self, cancelled: bool) {
        self.cancelled = cancelled;
    }
}

type UnloadHandler<W> = Box<dyn Fn(&mut WorldUnloadAsyncEvent<W>) + Send + Sync>;

/// The server owns one handler list for this event type.
pub struct WorldUnloadHandlers<W>(Vec<UnloadHandler<W>>);

impl<W> Default for WorldUnloadHandlers<W> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<W> WorldUnloadHandlers<W> {
    pub fn register(
        &mut self,
        handler: impl Fn(&mut WorldUnloadAsyncEvent<W>) + Send + Sync + 'static,
    ) {
        self.0.push(Box::new(handler));
    }

    pub fn dispatch(&self, event: &mut WorldUnloadAsyncEvent<W>) {
        for handler in &self.0 {
            handler(event);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use WorldUnloadResult::*;

    #[test]
    fn unload_results_and_event_state() {
        assert!(Success.is_success());
        for result in [
            FailPlayersJoining,
            FailPlayersPresent,
            FailAlreadyUnloading,
            FailIsOverworld,
            FailUnloadEvent,
            FailIsShutdown,
            FailUnknown,
        ] {
            assert!(result.is_failure());
        }
        let mut handlers = WorldUnloadHandlers::default();
        handlers.register(|event| event.set_cancelled(true));
        let mut event = WorldUnloadAsyncEvent::new("nether");
        assert_eq!(event.world(), &"nether");
        assert!(!event.is_cancelled());
        assert!(!event.is_asynchronous());
        handlers.dispatch(&mut event);
        assert!(event.is_cancelled());
        event.set_cancelled(false);
        assert!(!event.is_cancelled());
    }

    #[test]
    fn package_descriptors_and_unsupported_default() {
        assert_eq!(Unsupported::default().reason, "");
        assert!(PACKAGES.iter().all(|package| package.null_marked));
        assert_eq!(
            PACKAGES
                .iter()
                .filter(|package| package.internal && package.deprecated)
                .count(),
            1
        );
        assert_eq!(PACKAGES[4].name, "io.canvasmc.canvas.simd");
    }
}
