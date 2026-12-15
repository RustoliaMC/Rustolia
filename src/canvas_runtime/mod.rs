//! Standalone runtime components from Canvas 26.3 (protocol 777).
#![forbid(unsafe_code)]

pub mod configuration;
pub mod spark;
pub mod threadedregions;
pub mod util;
pub mod world;

/// Package boundary for the Canvas command framework.
pub mod commands {}
/// Package boundary for Canvas command implementations.
pub mod subcommands {}

use std::sync::{Mutex, MutexGuard, PoisonError};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
