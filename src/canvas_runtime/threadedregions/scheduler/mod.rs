//! Scheduler-specific region lifecycle callbacks.

pub mod callback;
pub use callback::*;

#[cfg(test)]
mod tests;
