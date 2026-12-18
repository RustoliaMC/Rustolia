/// How the Java constructor sets Bukkit's asynchronous flag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AsyncDeclaration {
    Synchronous,
    Asynchronous,
    /// The flag is the negation of Bukkit's primary-thread predicate.
    OffPrimaryThread,
    /// The caller passes the flag to the constructor.
    Explicit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventForm {
    Abstract,
    Concrete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cancellation {
    None,
    Flag,
    /// Inventory interaction events use their result as the cancellation state.
    Result,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventDescriptor {
    pub kind: EventKind,
    pub java_class: &'static str,
    pub form: EventForm,
    pub cancellation: Cancellation,
    pub async_declaration: AsyncDeclaration,
    /// Nearest superclass first, ending with Bukkit's Event.
    pub superclasses: &'static [&'static str],
    /// Fully qualified class that owns the Java HandlerList.
    pub handler_list: Option<&'static str>,
}

impl EventDescriptor {
    pub const fn is_cancellable(&self) -> bool {
        !matches!(self.cancellation, Cancellation::None)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceKind {
    Event(EventKind),
    Package,
    Executor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceDescriptor {
    pub java_path: &'static str,
    pub kind: SourceKind,
}

macro_rules! events {
    ($($kind:ident: $form:ident, $async:ident, $cancel:ident, $handlers:expr,
        $class:literal, [$($parent:literal),*];)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum EventKind { $($kind),* }

        impl EventKind {
            pub const ALL: &'static [Self] = &[$(Self::$kind),*];

            pub const fn descriptor(self) -> &'static EventDescriptor {
                match self {
                    $(Self::$kind => &EventDescriptor {
                        kind: Self::$kind,
                        java_class: $class,
                        form: EventForm::$form,
                        cancellation: Cancellation::$cancel,
                        async_declaration: AsyncDeclaration::$async,
                        superclasses: &[$($parent),*],
                        handler_list: $handlers,
                    }),*
                }
            }
        }
    };
}

macro_rules! source {
    ($path:literal, $kind:ident $(($event:path))?) => {
        SourceDescriptor { java_path: $path, kind: SourceKind::$kind $(($event))? }
    };
}

pub use super::descriptors::{EventKind, SOURCES};
pub(super) use events;
pub(super) use source;
