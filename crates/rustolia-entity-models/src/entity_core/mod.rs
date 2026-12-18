//! Standalone entity mechanics and data for Minecraft Java 26.3.
//!
//! World queries, registries, and game events enter through traits and callbacks.
//! Package-level nullability is represented by Rust types and explicit options.
#![forbid(unsafe_code)]

macro_rules! named_enum {
    ($vis:vis enum $name:ident { $($variant:ident = $id:literal => $key:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[repr(u8)]
        $vis enum $name { $($variant = $id),+ }
        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];
            pub const fn id(self) -> u8 { self as u8 }
            pub const fn name(self) -> &'static str {
                match self { $(Self::$variant => $key),+ }
            }
            pub const fn by_id(id: i32) -> Option<Self> {
                match id { $($id => Some(Self::$variant),)+ _ => None }
            }
            pub fn by_name(name: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|value| value.name() == name)
            }
        }
    };
}

pub mod animation;
pub mod decoration;
pub mod display;
pub mod effects;
pub mod interpolation;
pub mod npc;
pub mod player;
pub mod schedule;
pub mod spawn;
pub mod sulfur_cube;
mod types;
mod wire;

pub use animation::*;
pub use display::*;
pub use effects::*;
pub use interpolation::*;
pub use spawn::*;
pub use sulfur_cube::*;
pub use types::*;
pub use wire::PositionPathWireError;

pub mod ambient {
    //! Ambient entity package.
}
pub mod item {
    //! Item entity package.
}
pub mod raid {
    //! Raid entity package.
}

#[cfg(test)]
mod tests;
