//! Standalone animal behavior and variant registries for Minecraft 26.3.
//! World queries, navigation, inventory changes and emitted events are supplied by the caller.

#![forbid(unsafe_code)]

pub mod cow;
pub mod equine;
pub mod frog;
pub mod golem;
pub mod packages;
pub mod pig;
pub mod registries;
pub mod sniffer;
pub mod variant;
pub mod wire;

pub use registries::{chicken, feline, nautilus, wolf};

/// Block coordinates in X, Y, Z order.
pub type BlockPos = [i32; 3];

/// A source of uniformly distributed indices in `0..bound`.
/// Selection never calls this with a zero bound.
pub trait RandomSource {
    fn index(&mut self, bound: usize) -> usize;
}

impl<F: FnMut(usize) -> usize> RandomSource for F {
    fn index(&mut self, bound: usize) -> usize {
        self(bound)
    }
}

pub(crate) fn choose<'a, T>(items: &'a [T], random: &mut impl RandomSource) -> Option<&'a T> {
    if items.is_empty() {
        return None;
    }
    items.get(random.index(items.len()))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dimensions {
    pub width: f32,
    pub height: f32,
    pub eye_height: f32,
    pub passenger_y: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sound {
    pub id: &'static str,
    pub volume: f32,
    pub pitch: f32,
}

impl Sound {
    pub const fn new(id: &'static str, volume: f32, pitch: f32) -> Self {
        Self { id, volume, pitch }
    }
}

/// Shared goal types. The caller executes these through the mob's goal scheduler.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Goal {
    Float,
    Panic(f64),
    Breed(f64),
    Tempt {
        speed: f64,
        ingredient: &'static str,
        scared_by_movement: bool,
    },
    FollowParent(f64),
    WaterAvoidingRandomStroll(f64),
    LookAtPlayer(f32),
    RandomLookAround,
}

#[cfg(test)]
mod tests;
