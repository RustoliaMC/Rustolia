use super::{ConfigError, Result};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Constraint {
    Positive,
    Min(f64),
    Max(f64),
}

impl Constraint {
    pub fn validate(self, number: Option<f64>) -> Result<()> {
        let Some(number) = number else {
            return Ok(());
        };
        let message = match self {
            Self::Positive if number <= 0.0 => format!("{number} should be positive"),
            Self::Min(min) if number < min => format!("{number} is less than the min {min}"),
            Self::Max(max) if number > max => format!("{number} is greater than the max {max}"),
            _ => return Ok(()),
        };
        Err(ConfigError::new(message))
    }
}

/// Bounds used by post-processors that clamp values. Paper's Min and Max validators reject.
pub fn clamp(number: f64, min: f64, max: f64) -> Result<f64> {
    if number.is_nan() || min.is_nan() || max.is_nan() || min > max {
        return Err(ConfigError::new("Invalid numeric clamp"));
    }
    Ok(number.max(min).min(max))
}
