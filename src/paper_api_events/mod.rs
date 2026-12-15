//! Owned event snapshots and typed listeners for Paper and DestroyStokyo.
//!
//! The caller captures state on its owner, dispatches the event, and applies the
//! resulting edits under the appropriate owner. Handles identify objects for
//! that caller. The event bus provides no access to live server state.
//!
//! Register listeners with an [EventBus], wrap a payload in [Event], then
//! dispatch using the current thread classification. Read cancellation from
//! [EventContext] and the resulting overrides from the payload. The bus can
//! dispatch independent events concurrently. An individual event can move to
//! another thread with its snapshots and overrides.
//!
//! The inventory covers 105 unmapped sources at Canvas `0cb80d2c` and Paper
//! `1f0289c0`, including package declarations and executor implementation files.
#![forbid(unsafe_code)]

use std::any::Any;

mod catalog;
mod descriptors;
mod dispatch;
mod snapshot;

pub use catalog::*;
pub use dispatch::*;
pub use executor::EventExecutor;
pub use snapshot::*;

mod sealed {
    use super::*;

    pub trait Projection {
        fn project(&self, target: EventKind) -> Option<&dyn Any>;
    }
}

/// An owned event payload with a fixed Java event identity.
pub trait Payload: sealed::Projection + Send + 'static {
    const KIND: EventKind;
}

// Inherited payloads embed the parent once. A parent listener on a shared
// handler list receives a projection of the same payload and cancellation state.
// Listeners borrow payloads immutably. Only the fields with setters use local
// interior mutability. No reference into an editable field escapes its getter.
macro_rules! payload {
    ($name:ident using $ctor:ident $($body:tt)*) => {
        payload!(@impl $ctor; $name $($body)*);
    };
    ($name:ident $($body:tt)*) => {
        payload!(@impl pub new; $name $($body)*);
    };
    (
        @impl $visibility:vis $ctor:ident;
        $name:ident $( : ($base:ident : $parent:ident) )? {
            $($field:ident : $ty:ty $(=> $setter:tt)?),* $(,)?
        }
        $(defaults {
            $($default:ident : $dt:ty $(=> $ds:ident)? = $init:expr),* $(,)?
        })?
    ) => {
        #[derive(Clone, Debug, PartialEq)]
        pub struct $name {
            $( $base: $parent, )?
            $($field: payload!(@storage $ty $(, $setter)?),)*
            $($($default: std::cell::RefCell<$dt>,)*)?
        }

        impl $name {
            // Some Java constructors carry several independent snapshot values.
            #[allow(clippy::too_many_arguments)]
            $visibility fn $ctor($( $base: $parent, )? $($field: $ty),*) -> Self {
                $( $(let $default: $dt = $init;)* )?
                Self {
                    $( $base, )?
                    $($field: payload!(@init $field $(, $setter)?),)*
                    $($($default: std::cell::RefCell::new($default),)*)?
                }
            }

            $(
                pub fn base(&self) -> &$parent { &self.$base }
            )?

            $(
                payload!(@access $field, $ty $(, $setter)?);
            )*
            $($(
                pub fn $default(&self) -> $dt { self.$default.borrow().clone() }
                $(pub fn $ds(&self, value: $dt) { self.$default.replace(value); })?
            )*)?
        }

        impl Payload for $name {
            const KIND: EventKind = EventKind::$name;
        }

        impl sealed::Projection for $name {
            fn project(&self, target: EventKind) -> Option<&dyn Any> {
                if target == Self::KIND {
                    return Some(self);
                }
                payload!(@parent self, target $(, $base)?)
            }
        }
    };
    (@parent $this:ident, $target:ident) => { None };
    (@parent $this:ident, $target:ident, $base:ident) => {
        $this.$base.project($target)
    };
    (@storage $ty:ty) => { $ty };
    (@storage $ty:ty, $setter:tt) => { std::cell::RefCell<$ty> };
    (@init $field:ident) => { $field };
    (@init $field:ident, $setter:tt) => { std::cell::RefCell::new($field) };
    (@access $field:ident, $ty:ty) => {
        pub fn $field(&self) -> &$ty { &self.$field }
    };
    (@access $field:ident, $ty:ty, _) => {
        pub fn $field(&self) -> $ty { self.$field.borrow().clone() }
    };
    (@access $field:ident, $ty:ty, $setter:ident) => {
        pub fn $field(&self) -> $ty { self.$field.borrow().clone() }
        pub fn $setter(&self, value: $ty) { self.$field.replace(value); }
    };
}

pub mod block;
pub mod brigadier;
pub mod connection;
pub mod entity;
pub mod executor;
pub mod inventory;
pub mod packet;
pub mod player;
pub mod profile;
pub mod server;
pub mod world;

#[cfg(test)]
mod tests;
