//! Owned Bukkit event payloads and listener dispatch for Canvas 26.3.
//!
//! Capture handles and snapshots on their owner, dispatch with the current
//! thread classification, then apply any requested edits on the owner. The
//! payloads contain no live Bukkit objects or region borrows.
//! Use one [HandlerRegistry] per server. The adapter supplies plugin state,
//! material lookups, inventory slot mappings, and component serialization.
//!
//! `UNMAPPED_SOURCES` records the 127 inventory entries at Canvas `0cb80d2c`
//! and Paper `1f0289c0`. The Rust hierarchy also includes their required
//! ancestors and the discrete event contracts used alongside them.
#![forbid(unsafe_code)]

mod catalog;
mod dispatch;
mod snapshot;

pub use catalog::*;
pub use dispatch::*;
pub use snapshot::*;

/// The Bukkit cancellation interface. Cancellation state belongs to the payload.
pub trait Cancellable {
    fn is_cancelled(&self) -> bool;
    fn set_cancelled(&mut self, cancelled: bool);
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum EventResult {
    Deny,
    #[default]
    Default,
    Allow,
}

impl EventResult {
    pub const ALL: [Self; 3] = [Self::Deny, Self::Default, Self::Allow];

    pub const fn java_name(self) -> &'static str {
        match self {
            Self::Deny => "DENY",
            Self::Default => "DEFAULT",
            Self::Allow => "ALLOW",
        }
    }
}

/// A single invocation's owned event state.
pub trait Event: Send {
    fn kind(&self) -> EventKind;

    fn descriptor(&self) -> &'static EventDescriptor {
        self.kind().descriptor()
    }

    fn event_name(&self) -> &'static str {
        self.descriptor().name
    }

    fn is_asynchronous(&self) -> bool;

    fn cancellable(&self) -> Option<&dyn Cancellable> {
        None
    }

    #[doc(hidden)]
    fn project_mut(&mut self, kind: EventKind) -> Option<&mut dyn std::any::Any>;
}

impl dyn Event + '_ {
    pub fn is_cancelled(&self) -> bool {
        self.cancellable().is_some_and(Cancellable::is_cancelled)
    }
}

pub trait EventPayload: Event + 'static {
    const KIND: EventKind;
}

// Parent state is embedded once. A listener registered against a parent on a
// shared handler list edits the same state as a listener registered against the child.
macro_rules! event {
    (
        $name:ident $( : $parent:path )?,
        async = $async:ident, cancel = $cancel:ident $(($mode:ident))?,
        { $($field:ident : $ty:ty),* $(,)? }
    ) => {
        #[derive(Clone, Debug)]
        pub struct $name {
            $(base: $parent,)?
            $($field: $ty,)*
        }

        $(
            impl std::ops::Deref for $name {
                type Target = $parent;
                fn deref(&self) -> &$parent { &self.base }
            }
            impl std::ops::DerefMut for $name {
                fn deref_mut(&mut self) -> &mut $parent { &mut self.base }
            }
        )?

        impl EventPayload for $name {
            const KIND: EventKind = EventKind::$name;
        }

        impl Event for $name {
            fn kind(&self) -> EventKind { Self::KIND }

            fn is_asynchronous(&self) -> bool {
                event!(@async self, $async)
            }

            event!(@cancellable $cancel);

            fn project_mut(&mut self, kind: EventKind) -> Option<&mut dyn std::any::Any> {
                if kind == Self::KIND {
                    return Some(self);
                }
                event!(@project self, kind $(, $parent)?)
            }
        }

        event!(@cancel $name, $cancel $(, $mode)?);
    };
    (@project $this:ident, $kind:ident) => { None };
    (@project $this:ident, $kind:ident, $parent:path) => { $this.base.project_mut($kind) };
    (@async $this:ident, sync) => { false };
    (@async $this:ident, always) => { true };
    (@async $this:ident, base) => { $this.base.is_asynchronous() };
    (@async $this:ident, field) => { $this.asynchronous };
    (@cancellable yes) => {
        fn cancellable(&self) -> Option<&dyn Cancellable> { Some(self) }
    };
    (@cancellable none) => {};
    (@cancel $name:ident, none) => {};
    (@cancel $name:ident, yes, flag) => {
        impl Cancellable for $name {
            fn is_cancelled(&self) -> bool { self.cancelled }
            fn set_cancelled(&mut self, cancelled: bool) { self.cancelled = cancelled; }
        }
    };
    (@cancel $name:ident, yes, result) => {
        impl Cancellable for $name {
            fn is_cancelled(&self) -> bool { self.result == EventResult::Deny }
            fn set_cancelled(&mut self, cancelled: bool) {
                self.result = if cancelled { EventResult::Deny } else { EventResult::Allow };
            }
        }
    };
    (@cancel $name:ident, yes, base) => {
        impl Cancellable for $name {
            fn is_cancelled(&self) -> bool { Cancellable::is_cancelled(&self.base) }
            fn set_cancelled(&mut self, cancelled: bool) {
                self.base.set_cancelled(cancelled);
            }
        }
    };
    (@cancel $name:ident, yes, custom) => {};
}

macro_rules! java_enum {
    ($name:ident { $($variant:ident => $java:literal,)* }) => {
        #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub enum $name { $($variant,)* }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant,)*];

            pub const fn java_name(self) -> &'static str {
                match self { $(Self::$variant => $java,)* }
            }
        }
    };
}

pub use enums::*;
mod enums;

pub mod block;
pub mod command;
pub mod enchantment;
pub mod entity;
pub mod hanging;
pub mod inventory;
pub mod player;
pub mod raid;
pub mod server;
pub mod vehicle;
pub mod weather;
pub mod world;

#[cfg(test)]
mod tests;
