//! Minecraft's quantized trigonometry table shared by carvers and ores.
use std::sync::LazyLock;

const SCALE: f64 = 10430.378350470453;
static SIN: LazyLock<Vec<f32>> = LazyLock::new(|| {
    (0..65536)
        .map(|i| (f64::from(i) / SCALE).sin() as f32)
        .collect()
});

pub(crate) fn sin(angle: f32) -> f32 {
    SIN[(f64::from(angle) * SCALE) as i64 as usize & 65535]
}
pub(crate) fn cos(angle: f32) -> f32 {
    SIN[(f64::from(angle) * SCALE + 16384.) as i64 as usize & 65535]
}
