//! Minecraft 26.3 data generation. Providers write to a dedicated generated-output tree.
#![forbid(unsafe_code)]

pub mod atlas_ids;
pub mod block_family;
mod cache;
mod generator;
pub mod info;
pub mod main;
pub mod metadata;
mod output;
pub mod recipes;
pub mod registries;
pub mod structures;
pub mod tags;
mod vanilla;

pub use cache::{CacheStats, HashCache, NoCache, Sha1, sha1};
pub use generator::{DataGenerator, PackGenerator};
pub use output::{
    CachedOutput, DataProvider, Identifier, PackOutput, PathProvider, Target, save_all, save_json,
    stable_json,
};
pub(crate) use output::{atomic_write, checked_path};

fn invalid(message: impl Into<String>) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidInput, message.into())
}

#[cfg(test)]
mod tests;
