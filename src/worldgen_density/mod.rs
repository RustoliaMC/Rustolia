//! Canvas density graphs, sampler contexts, terrain blending and generation presets.
pub mod blending;
pub mod buffer;
pub mod carver;
pub mod compiler;
pub mod flat;
pub mod generators;
mod interval;
pub mod material;
pub mod ops;
pub mod presets;
pub mod sampler;
pub mod spline;
pub mod synth;

pub use buffer::{
    DensityBuffer, DensityBufferArena, DensityBufferPool, DensityVolume, ScopedDensityBuffer,
};
pub use compiler::{CompileContext, DensityFunctionCompiler, DfRewriteRule};
pub use generators::{DensityAxis, DistanceMetric, TilingMode};
pub use ops::{DensityFunction, DensityFunctions, DensityOp, Rounding};
pub use sampler::{
    BoundDensitySampler, CacheId, CachingDensitySampler, ContextBoundSampler, DensitySampler,
    DensitySamplerSet, SamplerContext,
};

fn lerp(t: f32, a: f32, b: f32) -> f32 {
    a + t * (b - a)
}

fn min(a: f32, b: f32) -> f32 {
    if a.is_nan() || a < b || (a == b && a.is_sign_negative()) {
        a
    } else {
        b
    }
}

fn max(a: f32, b: f32) -> f32 {
    if a.is_nan() || a > b || (a == b && b.is_sign_negative()) {
        a
    } else {
        b
    }
}

fn clamp(value: f32, min: f32, max: f32) -> f32 {
    if value < min {
        min
    } else {
        self::min(value, max)
    }
}

fn identifier(id: &str) -> String {
    if id.contains(':') {
        id.to_owned()
    } else {
        format!("minecraft:{id}")
    }
}

fn valid_identifier(id: &str) -> bool {
    let (namespace, path) = id.split_once(':').unwrap_or(("minecraft", id));
    let allowed =
        |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'-');
    !namespace.is_empty()
        && !path.is_empty()
        && namespace.bytes().all(allowed)
        && path.bytes().all(|b| allowed(b) || b == b'/')
}

fn deserialize_identifier<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let id = <String as serde::Deserialize>::deserialize(d)?;
    if valid_identifier(&id) {
        Ok(identifier(&id))
    } else {
        Err(serde::de::Error::custom(format!("invalid identifier {id}")))
    }
}

#[cfg(test)]
mod tests;
