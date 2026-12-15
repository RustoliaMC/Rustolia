//! Math, text, noise, serialization and host adapters.

mod geometry;
mod support;

pub mod io;
pub mod noise;
pub mod permissions;
pub mod text;

pub use geometry::*;
pub use support::*;
pub use text::{ChatPage, ChatPaginator, StringUtil};

pub struct NumberConversions;

impl NumberConversions {
    pub fn floor(value: f64) -> i32 {
        let truncated = value as i32;
        truncated.wrapping_sub(i32::from(
            value != f64::from(truncated) && value.is_sign_negative(),
        ))
    }

    pub fn ceil(value: f64) -> i32 {
        let truncated = value as i32;
        truncated.wrapping_add(i32::from(
            value != f64::from(truncated) && value.is_sign_positive(),
        ))
    }

    pub fn round(value: f64) -> i32 {
        Self::floor(value + 0.5)
    }

    pub const fn square(value: f64) -> f64 {
        value * value
    }

    pub const fn is_finite(value: f64) -> bool {
        value.is_finite()
    }

    pub fn parse_or_zero<T: std::str::FromStr + Default>(value: Option<&str>) -> T {
        value.and_then(|text| text.parse().ok()).unwrap_or_default()
    }
}
