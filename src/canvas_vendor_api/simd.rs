//! Canvas SIMD detection contract and portable map colors.
#[path = "palette.rs"]
mod palette;
pub use palette::MAP_COLORS;
use std::num::NonZeroUsize;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VectorSpecies {
    pub vector_bits: usize,
    pub element_bits: usize,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SimdDetection {
    pub is_enabled: bool,
    pub test_run: bool,
}

pub struct SimdChecker;

impl SimdChecker {
    pub fn can_enable(
        detection: &mut SimdDetection,
        java_version: &str,
        probe: impl FnOnce() -> Option<(VectorSpecies, VectorSpecies)>,
        mut log: impl FnMut(&str),
    ) -> bool {
        if SimdDetection::java_version(java_version).is_none_or(|version| version < 17) {
            return false;
        }
        detection.test_run = true;
        let Some((int, float)) = probe() else {
            return false;
        };
        log(&format!(
            "Max SIMD vector size on this system is {} bits (int)",
            int.vector_bits
        ));
        log(&format!(
            "Max SIMD vector size on this system is {} bits (float)",
            float.vector_bits
        ));
        if int.element_bits < 2 || float.element_bits < 2 {
            log("SIMD is not properly supported on this system!");
            return false;
        }
        true
    }
}

impl SimdDetection {
    pub fn java_version(version: &str) -> Option<i32> {
        if let Some(legacy) = version.strip_prefix("1.") {
            legacy.get(..1)?.parse().ok()
        } else {
            version.split('.').next()?.split('-').next()?.parse().ok()
        }
    }

    pub fn can_enable(
        &mut self,
        java_version: &str,
        probe: impl FnOnce() -> Option<(VectorSpecies, VectorSpecies)>,
        log: impl FnMut(&str),
    ) -> bool {
        SimdChecker::can_enable(self, java_version, probe, log)
    }
}

pub struct VectorMapPalette;

impl VectorMapPalette {
    /// Maps ARGB pixels to Java signed palette bytes. As in Canvas, the last
    /// block (including a full block) uses the scalar integer distance.
    pub fn match_color_vectorized(
        input: &[u32],
        output: &mut [i8],
        lanes: NonZeroUsize,
    ) -> Result<(), OutputTooShort> {
        let output = output.get_mut(..input.len()).ok_or(OutputTooShort)?;
        let lanes = lanes.get();
        let end = input.len().saturating_sub(1) / lanes * lanes;
        let (vector, scalar) = input.split_at(end);
        let (vector_out, scalar_out) = output.split_at_mut(end);
        for (pixels, colors) in vector
            .chunks_exact(lanes)
            .zip(vector_out.chunks_exact_mut(lanes))
        {
            for (&argb, color) in pixels.iter().zip(colors) {
                *color = Self::nearest(argb, vector_distance);
            }
        }
        for (&argb, color) in scalar.iter().zip(scalar_out) {
            *color = Self::match_color(argb);
        }
        Ok(())
    }

    pub fn match_color(argb: u32) -> i8 {
        Self::nearest(argb, scalar_distance)
    }

    fn nearest<D: PartialOrd + Copy>(argb: u32, distance: impl Fn([i32; 3], [i32; 3]) -> D) -> i8 {
        if argb >> 24 < 128 {
            return 0;
        }
        let pixel = rgb(argb);
        let mut best = (4, distance(pixel, rgb(MAP_COLORS[4])));
        for (index, &entry) in MAP_COLORS.iter().enumerate().skip(5) {
            let candidate = distance(pixel, rgb(entry));
            if candidate < best.1 {
                best = (index, candidate);
            }
        }
        best.0 as i8
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OutputTooShort;

fn rgb(pixel: u32) -> [i32; 3] {
    let [_, red, green, blue] = pixel.to_be_bytes();
    [red.into(), green.into(), blue.into()]
}

fn scalar_distance([r, g, b]: [i32; 3], [cr, cg, cb]: [i32; 3]) -> i32 {
    let sum = r + cr;
    (1024 + sum) * (r - cr).pow(2) + 2048 * (g - cg).pow(2) + (1534 - sum) * (b - cb).pow(2)
}

fn vector_distance([r, g, b]: [i32; 3], [cr, cg, cb]: [i32; 3]) -> f32 {
    let mean = (r + cr) as f32 / 2.0;
    let [rd, gd, bd] = [(r - cr) as f32, (g - cg) as f32, (b - cb) as f32];
    (mean / 256.0 + 2.0) * rd * rd + 4.0 * gd * gd + ((255.0 - mean) / 256.0 + 2.0) * bd * bd
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checker_probe_and_enable_flag() {
        let mut detection = SimdDetection::default();
        assert_eq!(SimdDetection::java_version("1.8.0_42"), Some(8));
        assert_eq!(SimdDetection::java_version("25-ea"), Some(25));
        assert!(!detection.can_enable("16", || panic!("probe ran"), |_| {}));
        assert!(!detection.test_run);
        assert!(!detection.can_enable("17", || None, |_| {}));
        let species = VectorSpecies {
            vector_bits: 256,
            element_bits: 32,
        };
        let mut logs = Vec::new();
        assert!(detection.can_enable(
            "25.0.1",
            || Some((species, species)),
            |line| logs.push(line.to_owned())
        ));
        assert_eq!(logs.len(), 2);
        assert!(detection.test_run);
        assert!(!detection.is_enabled);
    }

    #[test]
    fn palette_wire_indices_alpha_and_tail() {
        let pixels: Vec<_> = MAP_COLORS[4..]
            .iter()
            .map(|color| 0xff000000 | color)
            .chain([0x7fff0000, 0x80ff0000])
            .collect();
        let mut output = vec![0; pixels.len()];
        VectorMapPalette::match_color_vectorized(
            &pixels,
            &mut output,
            NonZeroUsize::new(8).unwrap(),
        )
        .unwrap();
        for (i, &entry) in MAP_COLORS.iter().enumerate().skip(4) {
            let first = MAP_COLORS
                .iter()
                .enumerate()
                .skip(4)
                .find(|&(_, value)| *value == entry)
                .unwrap()
                .0;
            assert_eq!(output[i - 4], first as i8);
        }
        assert_eq!(output[244..], [0, 18]);
        assert_eq!(
            VectorMapPalette::match_color_vectorized(&pixels, &mut [], NonZeroUsize::MIN),
            Err(OutputTooShort)
        );
    }
}
