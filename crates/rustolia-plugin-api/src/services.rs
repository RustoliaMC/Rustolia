// SPDX-License-Identifier: GPL-3.0-only
//! Structured failures for component service operations.

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginError {
    NotFound,
    OutOfBounds,
    RegionNotOwned,
    InvalidArgument(String),
    PermissionDenied,
    Unavailable,
    Internal,
}

impl std::fmt::Display for PluginError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound => f.write_str("resource not found"),
            Self::OutOfBounds => f.write_str("argument out of bounds"),
            Self::RegionNotOwned => f.write_str("region not owned"),
            Self::InvalidArgument(reason) => write!(f, "invalid argument: {reason}"),
            Self::PermissionDenied => f.write_str("permission denied"),
            Self::Unavailable => f.write_str("operation unavailable"),
            Self::Internal => f.write_str("internal error"),
        }
    }
}

impl std::error::Error for PluginError {}

pub type ServiceResult<T = ()> = Result<T, PluginError>;

/// Validate a complete slot range before reading slots from the host.
pub fn inventory_range(size: u32, start: u32, count: u32) -> ServiceResult<std::ops::Range<u32>> {
    let end = start.checked_add(count).ok_or(PluginError::OutOfBounds)?;
    if end > size {
        return Err(PluginError::OutOfBounds);
    }
    Ok(start..end)
}

pub fn boss_progress(progress: f32) -> ServiceResult {
    if !(0.0..=1.0).contains(&progress) {
        return Err(PluginError::InvalidArgument("invalid boss progress".into()));
    }
    Ok(())
}

pub fn world_column(x: i32, z: i32) -> ServiceResult {
    if !(-30_000_000..30_000_000).contains(&x) || !(-30_000_000..30_000_000).contains(&z) {
        return Err(PluginError::OutOfBounds);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inventory_ranges_reject_overflow_and_preserve_empty_tail() {
        assert_eq!(inventory_range(9, 4, 2), Ok(4..6));
        assert_eq!(inventory_range(9, 9, 0), Ok(9..9));
        assert_eq!(inventory_range(9, 9, 1), Err(PluginError::OutOfBounds));
        assert_eq!(
            inventory_range(u32::MAX, u32::MAX, 1),
            Err(PluginError::OutOfBounds)
        );
    }

    #[test]
    fn progress_and_world_bounds_are_typed() {
        assert!(boss_progress(0.0).is_ok());
        assert!(boss_progress(1.0).is_ok());
        for progress in [f32::NAN, f32::INFINITY, -0.1, 1.1] {
            assert!(matches!(
                boss_progress(progress),
                Err(PluginError::InvalidArgument(_))
            ));
        }
        assert!(world_column(-30_000_000, 29_999_999).is_ok());
        assert_eq!(world_column(0, 30_000_000), Err(PluginError::OutOfBounds));
    }
}
