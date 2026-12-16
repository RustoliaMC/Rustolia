//! Canvas public API metadata and world unload events.

/// Runtime metadata for an unsupported type, method, or constructor.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Unsupported {
    pub reason: &'static str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UnsupportedTarget {
    Method,
    Type,
    Constructor,
}

impl Unsupported {
    pub const TARGETS: [UnsupportedTarget; 3] = [
        UnsupportedTarget::Method,
        UnsupportedTarget::Type,
        UnsupportedTarget::Constructor,
    ];
    pub const DOCUMENTED: bool = true;
    pub const RUNTIME_RETAINED: bool = true;

    pub const fn new(reason: &'static str) -> Self {
        Self { reason }
    }

    pub const fn reason(self) -> &'static str {
        self.reason
    }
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
#[repr(u8)]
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
    pub const ALL: [Self; 8] = [
        Self::Success,
        Self::FailPlayersJoining,
        Self::FailPlayersPresent,
        Self::FailAlreadyUnloading,
        Self::FailIsOverworld,
        Self::FailUnloadEvent,
        Self::FailIsShutdown,
        Self::FailUnknown,
    ];

    /// The Java enum declaration ordinal.
    pub const fn code(self) -> u8 {
        self as u8
    }

    pub fn from_code(code: u8) -> Option<Self> {
        Self::ALL.get(usize::from(code)).copied()
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Success => "SUCCESS",
            Self::FailPlayersJoining => "FAIL_PLAYERS_JOINING",
            Self::FailPlayersPresent => "FAIL_PLAYERS_PRESENT",
            Self::FailAlreadyUnloading => "FAIL_ALREADY_UNLOADING",
            Self::FailIsOverworld => "FAIL_IS_OVERWORLD",
            Self::FailUnloadEvent => "FAIL_UNLOAD_EVENT",
            Self::FailIsShutdown => "FAIL_IS_SHUTDOWN",
            Self::FailUnknown => "FAIL_UNKNOWN",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|result| result.name() == name)
    }

    pub const fn description(self) -> &'static str {
        match self {
            Self::Success => "World unload was successful",
            Self::FailPlayersJoining => {
                "World unload failed because players are currently joining the world"
            }
            Self::FailPlayersPresent => {
                "World unload failed because players are currently present in the world"
            }
            Self::FailAlreadyUnloading => {
                "World unload failed because the world is already unloading"
            }
            Self::FailIsOverworld => {
                "World unload failed because the overworld is attempting to be unloaded, which is not allowed"
            }
            Self::FailUnloadEvent => {
                "World unload failed because the WorldUnloadEvent canceled the event"
            }
            Self::FailIsShutdown => "World unload failed because we are in shutdown",
            Self::FailUnknown => "World unload failed for some unknown reason",
        }
    }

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
    fn world_unload_names_ordinals_and_descriptions_follow_the_java_enum() {
        let variants = [
            (Success, "SUCCESS", "successful"),
            (
                FailPlayersJoining,
                "FAIL_PLAYERS_JOINING",
                "joining the world",
            ),
            (
                FailPlayersPresent,
                "FAIL_PLAYERS_PRESENT",
                "present in the world",
            ),
            (
                FailAlreadyUnloading,
                "FAIL_ALREADY_UNLOADING",
                "already unloading",
            ),
            (FailIsOverworld, "FAIL_IS_OVERWORLD", "not allowed"),
            (FailUnloadEvent, "FAIL_UNLOAD_EVENT", "canceled the event"),
            (FailIsShutdown, "FAIL_IS_SHUTDOWN", "in shutdown"),
            (FailUnknown, "FAIL_UNKNOWN", "unknown reason"),
        ];
        for (code, (variant, name, description)) in (0u8..).zip(variants) {
            assert_eq!(variant.code(), code);
            assert_eq!(variant.name(), name);
            assert_eq!(WorldUnloadResult::from_code(code), Some(variant));
            assert_eq!(WorldUnloadResult::from_name(name), Some(variant));
            assert!(variant.description().contains(description));
            assert_eq!(variant.is_success(), code == 0);
            assert_eq!(variant.is_failure(), code != 0);
        }
        assert_eq!(WorldUnloadResult::from_code(8), None);
        assert_eq!(WorldUnloadResult::from_name("success"), None);
    }

    #[test]
    fn unsupported_annotation_preserves_its_reason_and_targets() {
        assert_eq!(Unsupported::default().reason(), "");
        assert_eq!(Unsupported::new("Experimental").reason(), "Experimental");
        assert_eq!(
            Unsupported::TARGETS,
            [
                UnsupportedTarget::Method,
                UnsupportedTarget::Type,
                UnsupportedTarget::Constructor
            ]
        );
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
