//! Canvas SIMD detection contract and portable map colors.
#[path = "palette.rs"]
mod palette;
pub use palette::{MAP_COLORS, OutputTooShort, VectorMapPalette};
use std::num::NonZeroUsize;
use std::panic::{AssertUnwindSafe, catch_unwind};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VectorSpecies {
    pub vector_bits: usize,
    pub element_bits: usize,
}

impl VectorSpecies {
    pub fn lane_count(self) -> Option<NonZeroUsize> {
        let element_bits = NonZeroUsize::new(self.element_bits)?;
        if !self.vector_bits.is_multiple_of(element_bits.get()) {
            return None;
        }
        NonZeroUsize::new(self.vector_bits / element_bits)
    }
}

/// The pinned checker tests the size of each element in bits.
pub const fn unsupporting_lane_size(int: VectorSpecies, float: VectorSpecies) -> bool {
    int.element_bits < 2 || float.element_bits < 2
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
        catch_unwind(AssertUnwindSafe(|| {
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
            if unsupporting_lane_size(int, float) {
                log("SIMD is not properly supported on this system!");
                return false;
            }
            true
        }))
        .unwrap_or(false)
    }
}

impl SimdDetection {
    pub fn java_version(version: &str) -> Option<i32> {
        let version = if let Some(suffix) = version.strip_prefix("1.") {
            &suffix[..suffix.chars().next()?.len_utf8()]
        } else {
            version.split('.').next()?
        };
        parse_java_int(version.split('-').next()?)
    }

    /// Publishes the capability result as GlobalConfiguration does at startup.
    pub fn initialize(
        &mut self,
        java_version: &str,
        probe: impl FnOnce() -> Option<(VectorSpecies, VectorSpecies)>,
        log: impl FnMut(&str),
    ) -> bool {
        self.is_enabled = self.can_enable(java_version, probe, log);
        self.is_enabled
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

fn parse_java_int(text: &str) -> Option<i32> {
    let text = text.strip_prefix('+').unwrap_or(text);
    if text.is_empty() {
        return None;
    }
    // Integer.parseInt works on UTF-16 code units and accepts the BMP
    // decimal digits recognized by Character.digit.
    const ZEROES: &[u32] = &[
        0x0030, 0x0660, 0x06f0, 0x07c0, 0x0966, 0x09e6, 0x0a66, 0x0ae6, 0x0b66, 0x0be6, 0x0c66,
        0x0ce6, 0x0d66, 0x0de6, 0x0e50, 0x0ed0, 0x0f20, 0x1040, 0x1090, 0x17e0, 0x1810, 0x1946,
        0x19d0, 0x1a80, 0x1a90, 0x1b50, 0x1bb0, 0x1c40, 0x1c50, 0xa620, 0xa8d0, 0xa900, 0xa9d0,
        0xa9f0, 0xaa50, 0xabf0, 0xff10,
    ];
    text.chars().try_fold(0i32, |value, ch| {
        let ch = u32::from(ch);
        let digit = ZEROES
            .iter()
            .find_map(|zero| ch.checked_sub(*zero).filter(|digit| *digit < 10))?;
        value.checked_mul(10)?.checked_add(digit as i32)
    })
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
    fn java_versions_follow_legacy_single_digit_and_java_integer_rules() {
        for (input, expected) in [
            ("1.8.0_42", Some(8)),
            ("1.17.1", Some(1)),
            ("1.٨", Some(8)),
            ("１７.0.6", Some(17)),
            ("+25-ea", Some(25)),
            ("21.0.2-azul", Some(21)),
            ("2147483647", Some(i32::MAX)),
            ("2147483648", None),
            ("17+1", None),
            ("17 ", None),
            ("-17", None),
            ("1.", None),
            ("𝟙𝟟", None),
            ("", None),
        ] {
            assert_eq!(SimdDetection::java_version(input), expected, "{input:?}");
        }
    }

    #[test]
    fn initialization_uses_element_bits_and_preserves_probe_and_logging_order() {
        let valid_one_lane = VectorSpecies {
            vector_bits: 32,
            element_bits: 32,
        };
        let invalid_many_lanes = VectorSpecies {
            vector_bits: 64,
            element_bits: 1,
        };
        assert_eq!(valid_one_lane.lane_count(), NonZeroUsize::new(1));
        assert_eq!(invalid_many_lanes.lane_count(), NonZeroUsize::new(64));
        assert!(!unsupporting_lane_size(valid_one_lane, valid_one_lane));
        assert!(unsupporting_lane_size(valid_one_lane, invalid_many_lanes));

        let mut detection = SimdDetection::default();
        assert!(detection.initialize("21", || Some((valid_one_lane, valid_one_lane)), |_| {}));
        assert!(detection.is_enabled);
        assert!(detection.test_run);

        let mut logs = Vec::new();
        assert!(!detection.initialize(
            "21",
            || Some((valid_one_lane, invalid_many_lanes)),
            |line| logs.push(line.to_owned()),
        ));
        assert_eq!(
            logs,
            [
                "Max SIMD vector size on this system is 32 bits (int)",
                "Max SIMD vector size on this system is 64 bits (float)",
                "SIMD is not properly supported on this system!",
            ]
        );
        assert!(!detection.is_enabled);
        assert!(detection.test_run);
        let probed = std::cell::Cell::new(false);
        assert!(!detection.initialize(
            "garbage",
            || {
                probed.set(true);
                None
            },
            |_| {}
        ));
        assert!(!probed.get());
        assert!(detection.test_run);
        assert!(!SimdDetection::default().initialize(
            "25",
            || panic!("provider unavailable"),
            |_| {}
        ));
        assert!(!detection.initialize(
            "25",
            || Some((valid_one_lane, valid_one_lane)),
            |_| panic!("logger failed"),
        ));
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
