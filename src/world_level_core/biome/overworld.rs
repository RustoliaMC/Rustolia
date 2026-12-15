//! Overworld climate boxes in biome-source insertion order.

use super::keys;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ClimateParameter {
    pub min: i32,
    pub max: i32,
}

impl ClimateParameter {
    pub const fn quantize(value: f32) -> i32 {
        (value * 10_000.0) as i32
    }

    pub const fn span(min: f32, max: f32) -> Self {
        Self {
            min: Self::quantize(min),
            max: Self::quantize(max),
        }
    }

    pub const fn point(value: f32) -> Self {
        Self::span(value, value)
    }

    pub const fn join(first: Self, last: Self) -> Self {
        Self {
            min: first.min,
            max: last.max,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ClimatePoint {
    /// Temperature, humidity, continentalness, erosion, depth, and weirdness.
    pub axes: [ClimateParameter; 6],
    pub offset: i32,
    pub biome: &'static str,
}

impl ClimatePoint {
    pub fn fitness(self, target: [i32; 6]) -> u128 {
        let offset = u128::from(self.offset.unsigned_abs());
        self.axes
            .into_iter()
            .zip(target)
            .fold(offset * offset, |fitness, (axis, value)| {
                let value = i64::from(value);
                let distance = (value - i64::from(axis.max))
                    .max(i64::from(axis.min) - value)
                    .max(0) as u128;
                fitness + distance * distance
            })
    }
}

pub struct OverworldBiomeBuilder;

impl OverworldBiomeBuilder {
    pub const HIGH_START: f32 = 0.4;
    pub const PEAK_START: f32 = 0.56666666;
    pub const NEAR_INLAND_START: f32 = -0.11;
    pub const MID_INLAND_START: f32 = 0.03;
    pub const FAR_INLAND_START: f32 = 0.3;
    pub const EROSION_INDEX_1_START: f32 = -0.78;
    pub const EROSION_INDEX_2_START: f32 = -0.375;

    pub fn add_biomes(mut accept: impl FnMut(ClimatePoint)) {
        add_off_coast_biomes(&mut accept);
        add_inland_biomes(&mut accept);
        add_underground_biomes(&mut accept);
    }

    pub fn points() -> Vec<ClimatePoint> {
        let mut points = Vec::with_capacity(7594);
        Self::add_biomes(|point| points.push(point));
        points
    }

    /// The debug terrain supplies the two offset spline location lists.
    pub fn add_debug_biomes(
        erosion_locations: impl IntoIterator<Item = f32>,
        continent_locations: impl IntoIterator<Item = f32>,
        mut accept: impl FnMut(ClimatePoint),
    ) {
        let mut axes = [FULL_RANGE; 6];
        axes[4] = ClimateParameter::point(0.0);
        accept(ClimatePoint {
            axes,
            offset: ClimateParameter::quantize(0.01),
            biome: keys::PLAINS,
        });
        for (index, location) in erosion_locations.into_iter().enumerate() {
            let mut axes = axes;
            axes[3] = ClimateParameter::point(location);
            let biome = if index % 2 == 0 {
                keys::DESERT
            } else {
                keys::BADLANDS
            };
            accept(ClimatePoint {
                axes,
                offset: 0,
                biome,
            });
        }
        for location in continent_locations {
            let mut axes = axes;
            axes[2] = ClimateParameter::point(location);
            accept(ClimatePoint {
                axes,
                offset: 0,
                biome: keys::SNOWY_TAIGA,
            });
        }
    }

    /// Spawn targets omit depth. Axes are temperature, humidity,
    /// continentalness, erosion, and weirdness.
    pub const fn spawn_targets() -> [[ClimateParameter; 5]; 2] {
        let inland = ClimateParameter::join(INLAND_CONTINENTALNESS, FULL_RANGE);
        [
            [
                FULL_RANGE,
                FULL_RANGE,
                inland,
                FULL_RANGE,
                ClimateParameter::span(-1.0, -0.16),
            ],
            [
                FULL_RANGE,
                FULL_RANGE,
                inland,
                FULL_RANGE,
                ClimateParameter::span(0.16, 1.0),
            ],
        ]
    }

    pub fn deep_dark_region(erosion: f64, depth: f64) -> f64 {
        (f64::from(-0.225_f32) - erosion).min((depth - f64::from(0.9_f32)).max(0.0))
    }

    pub const TEMPERATURE_THRESHOLDS: [ClimateParameter; 5] = TEMPERATURES;
    pub const HUMIDITY_THRESHOLDS: [ClimateParameter; 5] = HUMIDITIES;
    pub const EROSION_THRESHOLDS: [ClimateParameter; 7] = EROSIONS;
    pub const CONTINENTALNESS_THRESHOLDS: [ClimateParameter; 7] = [
        MUSHROOM_FIELDS_CONTINENTALNESS,
        DEEP_OCEAN_CONTINENTALNESS,
        OCEAN_CONTINENTALNESS,
        COAST_CONTINENTALNESS,
        NEAR_INLAND_CONTINENTALNESS,
        MID_INLAND_CONTINENTALNESS,
        FAR_INLAND_CONTINENTALNESS,
    ];
    pub const WEIRDNESS_THRESHOLDS: [ClimateParameter; 2] = [
        ClimateParameter::span(-2.0, 0.0),
        ClimateParameter::span(0.0, 2.0),
    ];

    pub fn continentalness_label(continentalness: f64) -> &'static str {
        const LABELS: [&str; 7] = [
            "Mushroom fields",
            "Deep ocean",
            "Ocean",
            "Coast",
            "Near inland",
            "Mid inland",
            "Far inland",
        ];
        let index =
            Self::parameter_index(continentalness, &Self::CONTINENTALNESS_THRESHOLDS).unwrap_or(6);
        LABELS[index]
    }

    pub fn peaks_and_valleys_label(value: f64) -> &'static str {
        let thresholds = [0.05_f32, 0.26666668, 0.4, 0.56666666];
        let index = thresholds
            .into_iter()
            .position(|w| value < f64::from(peaks_and_valleys(w)))
            .unwrap_or(4);
        ["Valley", "Low", "Mid", "High", "Peak"][index]
    }

    pub fn parameter_index(value: f64, thresholds: &[ClimateParameter]) -> Option<usize> {
        let scaled = (value as f32 * 10_000.0) as i64;
        thresholds
            .iter()
            .position(|axis| scaled < i64::from(axis.max))
    }

    pub fn peaks_and_valleys_thresholds() -> [ClimateParameter; 5] {
        let [valley, low, mid, high] =
            [0.05_f32, 0.26666668, 0.4, 0.56666666].map(peaks_and_valleys);
        [
            ClimateParameter::span(-2.0, valley),
            ClimateParameter::span(valley, low),
            ClimateParameter::span(low, mid),
            ClimateParameter::span(mid, high),
            ClimateParameter::span(high, 2.0),
        ]
    }
}

fn peaks_and_valleys(weirdness: f32) -> f32 {
    -((weirdness.abs() - 0.6666667).abs() - 0.33333334) * 3.0
}

const FULL_RANGE: ClimateParameter = ClimateParameter::span(-1.0, 1.0);
const TEMPERATURES: [ClimateParameter; 5] = [
    ClimateParameter::span(-1.0, -0.45),
    ClimateParameter::span(-0.45, -0.15),
    ClimateParameter::span(-0.15, 0.2),
    ClimateParameter::span(0.2, 0.55),
    ClimateParameter::span(0.55, 1.0),
];
const HUMIDITIES: [ClimateParameter; 5] = [
    ClimateParameter::span(-1.0, -0.35),
    ClimateParameter::span(-0.35, -0.1),
    ClimateParameter::span(-0.1, 0.1),
    ClimateParameter::span(0.1, 0.3),
    ClimateParameter::span(0.3, 1.0),
];
const EROSIONS: [ClimateParameter; 7] = [
    ClimateParameter::span(-1.0, -0.78),
    ClimateParameter::span(-0.78, -0.375),
    ClimateParameter::span(-0.375, -0.2225),
    ClimateParameter::span(-0.2225, 0.05),
    ClimateParameter::span(0.05, 0.45),
    ClimateParameter::span(0.45, 0.55),
    ClimateParameter::span(0.55, 1.0),
];
const FROZEN_RANGE: ClimateParameter = TEMPERATURES[0];
const UNFROZEN_RANGE: ClimateParameter = ClimateParameter::join(TEMPERATURES[1], TEMPERATURES[4]);
const MUSHROOM_FIELDS_CONTINENTALNESS: ClimateParameter = ClimateParameter::span(-1.2, -1.05);
const DEEP_OCEAN_CONTINENTALNESS: ClimateParameter = ClimateParameter::span(-1.05, -0.455);
const OCEAN_CONTINENTALNESS: ClimateParameter = ClimateParameter::span(-0.455, -0.19);
const COAST_CONTINENTALNESS: ClimateParameter = ClimateParameter::span(-0.19, -0.11);
const INLAND_CONTINENTALNESS: ClimateParameter = ClimateParameter::span(-0.11, 0.55);
const NEAR_INLAND_CONTINENTALNESS: ClimateParameter = ClimateParameter::span(-0.11, 0.03);
const MID_INLAND_CONTINENTALNESS: ClimateParameter = ClimateParameter::span(0.03, 0.3);
const FAR_INLAND_CONTINENTALNESS: ClimateParameter = ClimateParameter::span(0.3, 1.0);
const OCEANS: [[&str; 5]; 2] = [
    [
        keys::DEEP_FROZEN_OCEAN,
        keys::DEEP_COLD_OCEAN,
        keys::DEEP_OCEAN,
        keys::DEEP_LUKEWARM_OCEAN,
        keys::WARM_OCEAN,
    ],
    [
        keys::FROZEN_OCEAN,
        keys::COLD_OCEAN,
        keys::OCEAN,
        keys::LUKEWARM_OCEAN,
        keys::WARM_OCEAN,
    ],
];
const MIDDLE_BIOMES: [[&str; 5]; 5] = [
    [
        keys::SNOWY_PLAINS,
        keys::SNOWY_PLAINS,
        keys::SNOWY_PLAINS,
        keys::SNOWY_TAIGA,
        keys::TAIGA,
    ],
    [
        keys::PLAINS,
        keys::PLAINS,
        keys::FOREST,
        keys::TAIGA,
        keys::OLD_GROWTH_SPRUCE_TAIGA,
    ],
    [
        keys::FLOWER_FOREST,
        keys::PLAINS,
        keys::FOREST,
        keys::BIRCH_FOREST,
        keys::DARK_FOREST,
    ],
    [
        keys::SAVANNA,
        keys::SAVANNA,
        keys::FOREST,
        keys::JUNGLE,
        keys::JUNGLE,
    ],
    [
        keys::DESERT,
        keys::DESERT,
        keys::DESERT,
        keys::DESERT,
        keys::DESERT,
    ],
];
const MIDDLE_BIOMES_VARIANT: [[&str; 5]; 5] = [
    [keys::ICE_SPIKES, "", keys::SNOWY_TAIGA, "", ""],
    [
        keys::DAPPLED_FOREST,
        "",
        "",
        "",
        keys::OLD_GROWTH_PINE_TAIGA,
    ],
    [
        keys::SUNFLOWER_PLAINS,
        "",
        "",
        keys::OLD_GROWTH_BIRCH_FOREST,
        "",
    ],
    [
        "",
        "",
        keys::PLAINS,
        keys::SPARSE_JUNGLE,
        keys::BAMBOO_JUNGLE,
    ],
    ["", "", "", "", ""],
];
const PLATEAU_BIOMES: [[&str; 5]; 5] = [
    [
        keys::SNOWY_PLAINS,
        keys::SNOWY_PLAINS,
        keys::SNOWY_PLAINS,
        keys::SNOWY_TAIGA,
        keys::SNOWY_TAIGA,
    ],
    [
        keys::MEADOW,
        keys::MEADOW,
        keys::FOREST,
        keys::TAIGA,
        keys::OLD_GROWTH_SPRUCE_TAIGA,
    ],
    [
        keys::MEADOW,
        keys::MEADOW,
        keys::MEADOW,
        keys::MEADOW,
        keys::PALE_GARDEN,
    ],
    [
        keys::SAVANNA_PLATEAU,
        keys::SAVANNA_PLATEAU,
        keys::FOREST,
        keys::FOREST,
        keys::JUNGLE,
    ],
    [
        keys::BADLANDS,
        keys::BADLANDS,
        keys::BADLANDS,
        keys::WOODED_BADLANDS,
        keys::WOODED_BADLANDS,
    ],
];
const PLATEAU_BIOMES_VARIANT: [[&str; 5]; 5] = [
    [keys::ICE_SPIKES, "", "", "", ""],
    [
        keys::CHERRY_GROVE,
        "",
        keys::MEADOW,
        keys::MEADOW,
        keys::OLD_GROWTH_PINE_TAIGA,
    ],
    [
        keys::CHERRY_GROVE,
        keys::CHERRY_GROVE,
        keys::FOREST,
        keys::BIRCH_FOREST,
        "",
    ],
    ["", "", "", "", ""],
    [keys::ERODED_BADLANDS, keys::ERODED_BADLANDS, "", "", ""],
];
const SHATTERED_BIOMES: [[&str; 5]; 5] = [
    [
        keys::WINDSWEPT_GRAVELLY_HILLS,
        keys::WINDSWEPT_GRAVELLY_HILLS,
        keys::WINDSWEPT_HILLS,
        keys::WINDSWEPT_FOREST,
        keys::WINDSWEPT_FOREST,
    ],
    [
        keys::WINDSWEPT_GRAVELLY_HILLS,
        keys::WINDSWEPT_GRAVELLY_HILLS,
        keys::WINDSWEPT_HILLS,
        keys::WINDSWEPT_FOREST,
        keys::WINDSWEPT_FOREST,
    ],
    [
        keys::WINDSWEPT_HILLS,
        keys::WINDSWEPT_HILLS,
        keys::WINDSWEPT_HILLS,
        keys::WINDSWEPT_FOREST,
        keys::WINDSWEPT_FOREST,
    ],
    ["", "", "", "", ""],
    ["", "", "", "", ""],
];
fn add_off_coast_biomes(biomes: &mut impl FnMut(ClimatePoint)) {
    add_surface_biome(
        biomes,
        FULL_RANGE,
        FULL_RANGE,
        MUSHROOM_FIELDS_CONTINENTALNESS,
        FULL_RANGE,
        FULL_RANGE,
        keys::MUSHROOM_FIELDS,
    );

    for (temperature_index, temperature) in TEMPERATURES.into_iter().enumerate() {
        add_surface_biome(
            biomes,
            temperature,
            FULL_RANGE,
            DEEP_OCEAN_CONTINENTALNESS,
            FULL_RANGE,
            FULL_RANGE,
            OCEANS[0][temperature_index],
        );
        add_surface_biome(
            biomes,
            temperature,
            FULL_RANGE,
            OCEAN_CONTINENTALNESS,
            FULL_RANGE,
            FULL_RANGE,
            OCEANS[1][temperature_index],
        );
    }
}

fn add_inland_biomes(biomes: &mut impl FnMut(ClimatePoint)) {
    add_mid_slice(biomes, ClimateParameter::span(-1.0, -0.93333334));
    add_high_slice(biomes, ClimateParameter::span(-0.93333334, -0.7666667));
    add_peaks(biomes, ClimateParameter::span(-0.7666667, -0.56666666));
    add_high_slice(biomes, ClimateParameter::span(-0.56666666, -0.4));
    add_mid_slice(biomes, ClimateParameter::span(-0.4, -0.26666668));
    add_low_slice(biomes, ClimateParameter::span(-0.26666668, -0.05));
    add_valleys(biomes, ClimateParameter::span(-0.05, 0.05));
    add_low_slice(biomes, ClimateParameter::span(0.05, 0.26666668));
    add_mid_slice(biomes, ClimateParameter::span(0.26666668, 0.4));
    add_high_slice(biomes, ClimateParameter::span(0.4, 0.56666666));
    add_peaks(biomes, ClimateParameter::span(0.56666666, 0.7666667));
    add_high_slice(biomes, ClimateParameter::span(0.7666667, 0.93333334));
    add_mid_slice(biomes, ClimateParameter::span(0.93333334, 1.0));
}

fn add_peaks(biomes: &mut impl FnMut(ClimatePoint), weirdness: ClimateParameter) {
    for (temperature_index, temperature) in TEMPERATURES.into_iter().enumerate() {
        for (humidity_index, humidity) in HUMIDITIES.into_iter().enumerate() {
            let middle_biome = pick_middle_biome(temperature_index, humidity_index, weirdness);
            let middle_or_badlands =
                pick_middle_or_badlands(temperature_index, humidity_index, weirdness);
            let middle_hot_or_cold =
                pick_middle_hot_or_cold(temperature_index, humidity_index, weirdness);
            let plateau_biome = pick_plateau_biome(temperature_index, humidity_index, weirdness);
            let shattered_biome =
                pick_shattered_biome(temperature_index, humidity_index, weirdness);
            let shattered_or_savanna = maybe_pick_windswept_savanna_biome(
                temperature_index,
                humidity_index,
                weirdness,
                shattered_biome,
            );
            let peak_biome = pick_peak_biome(temperature_index, humidity_index, weirdness);
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                ClimateParameter::join(COAST_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
                EROSIONS[0],
                weirdness,
                peak_biome,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                ClimateParameter::join(COAST_CONTINENTALNESS, NEAR_INLAND_CONTINENTALNESS),
                EROSIONS[1],
                weirdness,
                middle_hot_or_cold,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                ClimateParameter::join(MID_INLAND_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
                EROSIONS[1],
                weirdness,
                peak_biome,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                ClimateParameter::join(COAST_CONTINENTALNESS, NEAR_INLAND_CONTINENTALNESS),
                ClimateParameter::join(EROSIONS[2], EROSIONS[3]),
                weirdness,
                middle_biome,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                ClimateParameter::join(MID_INLAND_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
                EROSIONS[2],
                weirdness,
                plateau_biome,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                MID_INLAND_CONTINENTALNESS,
                EROSIONS[3],
                weirdness,
                middle_or_badlands,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                FAR_INLAND_CONTINENTALNESS,
                EROSIONS[3],
                weirdness,
                plateau_biome,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                ClimateParameter::join(COAST_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
                EROSIONS[4],
                weirdness,
                middle_biome,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                ClimateParameter::join(COAST_CONTINENTALNESS, NEAR_INLAND_CONTINENTALNESS),
                EROSIONS[5],
                weirdness,
                shattered_or_savanna,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                ClimateParameter::join(MID_INLAND_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
                EROSIONS[5],
                weirdness,
                shattered_biome,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                ClimateParameter::join(COAST_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
                EROSIONS[6],
                weirdness,
                middle_biome,
            );
        }
    }
}

fn add_high_slice(biomes: &mut impl FnMut(ClimatePoint), weirdness: ClimateParameter) {
    for (temperature_index, temperature) in TEMPERATURES.into_iter().enumerate() {
        for (humidity_index, humidity) in HUMIDITIES.into_iter().enumerate() {
            let middle_biome = pick_middle_biome(temperature_index, humidity_index, weirdness);
            let middle_or_badlands =
                pick_middle_or_badlands(temperature_index, humidity_index, weirdness);
            let middle_hot_or_cold =
                pick_middle_hot_or_cold(temperature_index, humidity_index, weirdness);
            let plateau_biome = pick_plateau_biome(temperature_index, humidity_index, weirdness);
            let shattered_biome =
                pick_shattered_biome(temperature_index, humidity_index, weirdness);
            let middle_or_savanna = maybe_pick_windswept_savanna_biome(
                temperature_index,
                humidity_index,
                weirdness,
                middle_biome,
            );
            let slope_biome = pick_slope_biome(temperature_index, humidity_index, weirdness);
            let peak_biome = pick_peak_biome(temperature_index, humidity_index, weirdness);
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                COAST_CONTINENTALNESS,
                ClimateParameter::join(EROSIONS[0], EROSIONS[1]),
                weirdness,
                middle_biome,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                NEAR_INLAND_CONTINENTALNESS,
                EROSIONS[0],
                weirdness,
                slope_biome,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                ClimateParameter::join(MID_INLAND_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
                EROSIONS[0],
                weirdness,
                peak_biome,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                NEAR_INLAND_CONTINENTALNESS,
                EROSIONS[1],
                weirdness,
                middle_hot_or_cold,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                ClimateParameter::join(MID_INLAND_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
                EROSIONS[1],
                weirdness,
                slope_biome,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                ClimateParameter::join(COAST_CONTINENTALNESS, NEAR_INLAND_CONTINENTALNESS),
                ClimateParameter::join(EROSIONS[2], EROSIONS[3]),
                weirdness,
                middle_biome,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                ClimateParameter::join(MID_INLAND_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
                EROSIONS[2],
                weirdness,
                plateau_biome,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                MID_INLAND_CONTINENTALNESS,
                EROSIONS[3],
                weirdness,
                middle_or_badlands,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                FAR_INLAND_CONTINENTALNESS,
                EROSIONS[3],
                weirdness,
                plateau_biome,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                ClimateParameter::join(COAST_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
                EROSIONS[4],
                weirdness,
                middle_biome,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                ClimateParameter::join(COAST_CONTINENTALNESS, NEAR_INLAND_CONTINENTALNESS),
                EROSIONS[5],
                weirdness,
                middle_or_savanna,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                ClimateParameter::join(MID_INLAND_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
                EROSIONS[5],
                weirdness,
                shattered_biome,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                ClimateParameter::join(COAST_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
                EROSIONS[6],
                weirdness,
                middle_biome,
            );
        }
    }
}

fn add_mid_slice(biomes: &mut impl FnMut(ClimatePoint), weirdness: ClimateParameter) {
    add_surface_biome(
        biomes,
        FULL_RANGE,
        FULL_RANGE,
        COAST_CONTINENTALNESS,
        ClimateParameter::join(EROSIONS[0], EROSIONS[2]),
        weirdness,
        keys::STONY_SHORE,
    );
    add_surface_biome(
        biomes,
        ClimateParameter::join(TEMPERATURES[1], TEMPERATURES[2]),
        FULL_RANGE,
        ClimateParameter::join(NEAR_INLAND_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
        EROSIONS[6],
        weirdness,
        keys::SWAMP,
    );
    add_surface_biome(
        biomes,
        ClimateParameter::join(TEMPERATURES[3], TEMPERATURES[4]),
        FULL_RANGE,
        ClimateParameter::join(NEAR_INLAND_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
        EROSIONS[6],
        weirdness,
        keys::MANGROVE_SWAMP,
    );

    for (temperature_index, temperature) in TEMPERATURES.into_iter().enumerate() {
        for (humidity_index, humidity) in HUMIDITIES.into_iter().enumerate() {
            let middle_biome = pick_middle_biome(temperature_index, humidity_index, weirdness);
            let middle_or_badlands =
                pick_middle_or_badlands(temperature_index, humidity_index, weirdness);
            let middle_hot_or_cold =
                pick_middle_hot_or_cold(temperature_index, humidity_index, weirdness);
            let shattered_biome =
                pick_shattered_biome(temperature_index, humidity_index, weirdness);
            let plateau_biome = pick_plateau_biome(temperature_index, humidity_index, weirdness);
            let beach_biome = pick_beach_biome(temperature_index, humidity_index);
            let middle_or_savanna = maybe_pick_windswept_savanna_biome(
                temperature_index,
                humidity_index,
                weirdness,
                middle_biome,
            );
            let shattered_coast_biome =
                pick_shattered_coast_biome(temperature_index, humidity_index, weirdness);
            let slope_biome = pick_slope_biome(temperature_index, humidity_index, weirdness);
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                ClimateParameter::join(NEAR_INLAND_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
                EROSIONS[0],
                weirdness,
                slope_biome,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                ClimateParameter::join(NEAR_INLAND_CONTINENTALNESS, MID_INLAND_CONTINENTALNESS),
                EROSIONS[1],
                weirdness,
                middle_hot_or_cold,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                FAR_INLAND_CONTINENTALNESS,
                EROSIONS[1],
                weirdness,
                if temperature_index == 0 {
                    slope_biome
                } else {
                    plateau_biome
                },
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                NEAR_INLAND_CONTINENTALNESS,
                EROSIONS[2],
                weirdness,
                middle_biome,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                MID_INLAND_CONTINENTALNESS,
                EROSIONS[2],
                weirdness,
                middle_or_badlands,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                FAR_INLAND_CONTINENTALNESS,
                EROSIONS[2],
                weirdness,
                plateau_biome,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                ClimateParameter::join(COAST_CONTINENTALNESS, NEAR_INLAND_CONTINENTALNESS),
                EROSIONS[3],
                weirdness,
                middle_biome,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                ClimateParameter::join(MID_INLAND_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
                EROSIONS[3],
                weirdness,
                middle_or_badlands,
            );
            if weirdness.max < 0 {
                add_surface_biome(
                    biomes,
                    temperature,
                    humidity,
                    COAST_CONTINENTALNESS,
                    EROSIONS[4],
                    weirdness,
                    beach_biome,
                );
                add_surface_biome(
                    biomes,
                    temperature,
                    humidity,
                    ClimateParameter::join(NEAR_INLAND_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
                    EROSIONS[4],
                    weirdness,
                    middle_biome,
                );
            } else {
                add_surface_biome(
                    biomes,
                    temperature,
                    humidity,
                    ClimateParameter::join(COAST_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
                    EROSIONS[4],
                    weirdness,
                    middle_biome,
                );
            }

            add_surface_biome(
                biomes,
                temperature,
                humidity,
                COAST_CONTINENTALNESS,
                EROSIONS[5],
                weirdness,
                shattered_coast_biome,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                NEAR_INLAND_CONTINENTALNESS,
                EROSIONS[5],
                weirdness,
                middle_or_savanna,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                ClimateParameter::join(MID_INLAND_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
                EROSIONS[5],
                weirdness,
                shattered_biome,
            );
            if weirdness.max < 0 {
                add_surface_biome(
                    biomes,
                    temperature,
                    humidity,
                    COAST_CONTINENTALNESS,
                    EROSIONS[6],
                    weirdness,
                    beach_biome,
                );
            } else {
                add_surface_biome(
                    biomes,
                    temperature,
                    humidity,
                    COAST_CONTINENTALNESS,
                    EROSIONS[6],
                    weirdness,
                    middle_biome,
                );
            }

            if temperature_index == 0 {
                add_surface_biome(
                    biomes,
                    temperature,
                    humidity,
                    ClimateParameter::join(NEAR_INLAND_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
                    EROSIONS[6],
                    weirdness,
                    middle_biome,
                );
            }
        }
    }
}

fn add_low_slice(biomes: &mut impl FnMut(ClimatePoint), weirdness: ClimateParameter) {
    add_surface_biome(
        biomes,
        FULL_RANGE,
        FULL_RANGE,
        COAST_CONTINENTALNESS,
        ClimateParameter::join(EROSIONS[0], EROSIONS[2]),
        weirdness,
        keys::STONY_SHORE,
    );
    add_surface_biome(
        biomes,
        ClimateParameter::join(TEMPERATURES[1], TEMPERATURES[2]),
        FULL_RANGE,
        ClimateParameter::join(NEAR_INLAND_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
        EROSIONS[6],
        weirdness,
        keys::SWAMP,
    );
    add_surface_biome(
        biomes,
        ClimateParameter::join(TEMPERATURES[3], TEMPERATURES[4]),
        FULL_RANGE,
        ClimateParameter::join(NEAR_INLAND_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
        EROSIONS[6],
        weirdness,
        keys::MANGROVE_SWAMP,
    );

    for (temperature_index, temperature) in TEMPERATURES.into_iter().enumerate() {
        for (humidity_index, humidity) in HUMIDITIES.into_iter().enumerate() {
            let middle_biome = pick_middle_biome(temperature_index, humidity_index, weirdness);
            let middle_or_badlands =
                pick_middle_or_badlands(temperature_index, humidity_index, weirdness);
            let middle_hot_or_cold =
                pick_middle_hot_or_cold(temperature_index, humidity_index, weirdness);
            let beach_biome = pick_beach_biome(temperature_index, humidity_index);
            let middle_or_savanna = maybe_pick_windswept_savanna_biome(
                temperature_index,
                humidity_index,
                weirdness,
                middle_biome,
            );
            let shattered_coast_biome =
                pick_shattered_coast_biome(temperature_index, humidity_index, weirdness);
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                NEAR_INLAND_CONTINENTALNESS,
                ClimateParameter::join(EROSIONS[0], EROSIONS[1]),
                weirdness,
                middle_or_badlands,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                ClimateParameter::join(MID_INLAND_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
                ClimateParameter::join(EROSIONS[0], EROSIONS[1]),
                weirdness,
                middle_hot_or_cold,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                NEAR_INLAND_CONTINENTALNESS,
                ClimateParameter::join(EROSIONS[2], EROSIONS[3]),
                weirdness,
                middle_biome,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                ClimateParameter::join(MID_INLAND_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
                ClimateParameter::join(EROSIONS[2], EROSIONS[3]),
                weirdness,
                middle_or_badlands,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                COAST_CONTINENTALNESS,
                ClimateParameter::join(EROSIONS[3], EROSIONS[4]),
                weirdness,
                beach_biome,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                ClimateParameter::join(NEAR_INLAND_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
                EROSIONS[4],
                weirdness,
                middle_biome,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                COAST_CONTINENTALNESS,
                EROSIONS[5],
                weirdness,
                shattered_coast_biome,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                NEAR_INLAND_CONTINENTALNESS,
                EROSIONS[5],
                weirdness,
                middle_or_savanna,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                ClimateParameter::join(MID_INLAND_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
                EROSIONS[5],
                weirdness,
                middle_biome,
            );
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                COAST_CONTINENTALNESS,
                EROSIONS[6],
                weirdness,
                beach_biome,
            );
            if temperature_index == 0 {
                add_surface_biome(
                    biomes,
                    temperature,
                    humidity,
                    ClimateParameter::join(NEAR_INLAND_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
                    EROSIONS[6],
                    weirdness,
                    middle_biome,
                );
            }
        }
    }
}

fn add_valleys(biomes: &mut impl FnMut(ClimatePoint), weirdness: ClimateParameter) {
    add_surface_biome(
        biomes,
        FROZEN_RANGE,
        FULL_RANGE,
        COAST_CONTINENTALNESS,
        ClimateParameter::join(EROSIONS[0], EROSIONS[1]),
        weirdness,
        if weirdness.max < 0 {
            keys::STONY_SHORE
        } else {
            keys::FROZEN_RIVER
        },
    );
    add_surface_biome(
        biomes,
        UNFROZEN_RANGE,
        FULL_RANGE,
        COAST_CONTINENTALNESS,
        ClimateParameter::join(EROSIONS[0], EROSIONS[1]),
        weirdness,
        if weirdness.max < 0 {
            keys::STONY_SHORE
        } else {
            keys::RIVER
        },
    );
    add_surface_biome(
        biomes,
        FROZEN_RANGE,
        FULL_RANGE,
        NEAR_INLAND_CONTINENTALNESS,
        ClimateParameter::join(EROSIONS[0], EROSIONS[1]),
        weirdness,
        keys::FROZEN_RIVER,
    );
    add_surface_biome(
        biomes,
        UNFROZEN_RANGE,
        FULL_RANGE,
        NEAR_INLAND_CONTINENTALNESS,
        ClimateParameter::join(EROSIONS[0], EROSIONS[1]),
        weirdness,
        keys::RIVER,
    );
    add_surface_biome(
        biomes,
        FROZEN_RANGE,
        FULL_RANGE,
        ClimateParameter::join(COAST_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
        ClimateParameter::join(EROSIONS[2], EROSIONS[5]),
        weirdness,
        keys::FROZEN_RIVER,
    );
    add_surface_biome(
        biomes,
        UNFROZEN_RANGE,
        FULL_RANGE,
        ClimateParameter::join(COAST_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
        ClimateParameter::join(EROSIONS[2], EROSIONS[5]),
        weirdness,
        keys::RIVER,
    );
    add_surface_biome(
        biomes,
        FROZEN_RANGE,
        FULL_RANGE,
        COAST_CONTINENTALNESS,
        EROSIONS[6],
        weirdness,
        keys::FROZEN_RIVER,
    );
    add_surface_biome(
        biomes,
        UNFROZEN_RANGE,
        FULL_RANGE,
        COAST_CONTINENTALNESS,
        EROSIONS[6],
        weirdness,
        keys::RIVER,
    );
    add_surface_biome(
        biomes,
        ClimateParameter::join(TEMPERATURES[1], TEMPERATURES[2]),
        FULL_RANGE,
        ClimateParameter::join(INLAND_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
        EROSIONS[6],
        weirdness,
        keys::SWAMP,
    );
    add_surface_biome(
        biomes,
        ClimateParameter::join(TEMPERATURES[3], TEMPERATURES[4]),
        FULL_RANGE,
        ClimateParameter::join(INLAND_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
        EROSIONS[6],
        weirdness,
        keys::MANGROVE_SWAMP,
    );
    add_surface_biome(
        biomes,
        FROZEN_RANGE,
        FULL_RANGE,
        ClimateParameter::join(INLAND_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
        EROSIONS[6],
        weirdness,
        keys::FROZEN_RIVER,
    );

    for (temperature_index, temperature) in TEMPERATURES.into_iter().enumerate() {
        for (humidity_index, humidity) in HUMIDITIES.into_iter().enumerate() {
            let middle_or_badlands =
                pick_middle_or_badlands(temperature_index, humidity_index, weirdness);
            add_surface_biome(
                biomes,
                temperature,
                humidity,
                ClimateParameter::join(MID_INLAND_CONTINENTALNESS, FAR_INLAND_CONTINENTALNESS),
                ClimateParameter::join(EROSIONS[0], EROSIONS[1]),
                weirdness,
                middle_or_badlands,
            );
        }
    }
}

fn add_underground_biomes(biomes: &mut impl FnMut(ClimatePoint)) {
    add_underground_biome(
        biomes,
        FULL_RANGE,
        FULL_RANGE,
        ClimateParameter::span(0.8, 1.0),
        FULL_RANGE,
        FULL_RANGE,
        keys::DRIPSTONE_CAVES,
    );
    add_underground_biome(
        biomes,
        FULL_RANGE,
        ClimateParameter::span(0.7, 1.0),
        FULL_RANGE,
        FULL_RANGE,
        FULL_RANGE,
        keys::LUSH_CAVES,
    );
    add_underground_biome(
        biomes,
        FULL_RANGE,
        FULL_RANGE,
        ClimateParameter::join(COAST_CONTINENTALNESS, INLAND_CONTINENTALNESS),
        ClimateParameter::join(EROSIONS[5], EROSIONS[6]),
        ClimateParameter::span(-1.1, -0.85),
        keys::SULFUR_CAVES,
    );
    add_bottom_biome(
        biomes,
        FULL_RANGE,
        FULL_RANGE,
        FULL_RANGE,
        ClimateParameter::join(EROSIONS[0], EROSIONS[1]),
        FULL_RANGE,
        keys::DEEP_DARK,
    );
}

fn variant_or(variant: &'static str, fallback: &'static str) -> &'static str {
    if variant.is_empty() {
        fallback
    } else {
        variant
    }
}

fn pick_middle_biome(t: usize, h: usize, weirdness: ClimateParameter) -> &'static str {
    let base = MIDDLE_BIOMES[t][h];
    if weirdness.max < 0 {
        base
    } else {
        variant_or(MIDDLE_BIOMES_VARIANT[t][h], base)
    }
}

fn pick_middle_or_badlands(t: usize, h: usize, weirdness: ClimateParameter) -> &'static str {
    if t == 4 {
        pick_badlands_biome(h, weirdness)
    } else {
        pick_middle_biome(t, h, weirdness)
    }
}

fn pick_middle_hot_or_cold(t: usize, h: usize, weirdness: ClimateParameter) -> &'static str {
    if t == 0 {
        pick_slope_biome(t, h, weirdness)
    } else {
        pick_middle_or_badlands(t, h, weirdness)
    }
}

fn maybe_pick_windswept_savanna_biome(
    t: usize,
    h: usize,
    weirdness: ClimateParameter,
    underlying: &'static str,
) -> &'static str {
    if t > 1 && h < 4 && weirdness.max >= 0 {
        keys::WINDSWEPT_SAVANNA
    } else {
        underlying
    }
}

fn pick_shattered_coast_biome(t: usize, h: usize, weirdness: ClimateParameter) -> &'static str {
    let base = if weirdness.max < 0 {
        pick_beach_biome(t, h)
    } else {
        pick_middle_biome(t, h, weirdness)
    };
    maybe_pick_windswept_savanna_biome(t, h, weirdness, base)
}

fn pick_beach_biome(t: usize, _h: usize) -> &'static str {
    match t {
        0 => keys::SNOWY_BEACH,
        4 => keys::DESERT,
        _ => keys::BEACH,
    }
}

fn pick_badlands_biome(h: usize, weirdness: ClimateParameter) -> &'static str {
    if h < 2 && weirdness.max >= 0 {
        keys::ERODED_BADLANDS
    } else if h < 3 {
        keys::BADLANDS
    } else {
        keys::WOODED_BADLANDS
    }
}

fn pick_plateau_biome(t: usize, h: usize, weirdness: ClimateParameter) -> &'static str {
    let base = PLATEAU_BIOMES[t][h];
    if weirdness.max < 0 {
        base
    } else {
        variant_or(PLATEAU_BIOMES_VARIANT[t][h], base)
    }
}

fn pick_peak_biome(t: usize, h: usize, weirdness: ClimateParameter) -> &'static str {
    match t {
        0..=2 if weirdness.max < 0 => keys::JAGGED_PEAKS,
        0..=2 => keys::FROZEN_PEAKS,
        3 => keys::STONY_PEAKS,
        _ => pick_badlands_biome(h, weirdness),
    }
}

fn pick_slope_biome(t: usize, h: usize, weirdness: ClimateParameter) -> &'static str {
    if t >= 3 {
        pick_plateau_biome(t, h, weirdness)
    } else if h <= 1 {
        keys::SNOWY_SLOPES
    } else {
        keys::GROVE
    }
}

fn pick_shattered_biome(t: usize, h: usize, weirdness: ClimateParameter) -> &'static str {
    let variant = SHATTERED_BIOMES[t][h];
    if variant.is_empty() {
        pick_middle_biome(t, h, weirdness)
    } else {
        variant
    }
}

fn add_surface_biome(
    accept: &mut impl FnMut(ClimatePoint),
    t: ClimateParameter,
    h: ClimateParameter,
    c: ClimateParameter,
    e: ClimateParameter,
    w: ClimateParameter,
    biome: &'static str,
) {
    for depth in [ClimateParameter::point(0.0), ClimateParameter::point(1.0)] {
        accept(ClimatePoint {
            axes: [t, h, c, e, depth, w],
            offset: 0,
            biome,
        });
    }
}

fn add_underground_biome(
    accept: &mut impl FnMut(ClimatePoint),
    t: ClimateParameter,
    h: ClimateParameter,
    c: ClimateParameter,
    e: ClimateParameter,
    w: ClimateParameter,
    biome: &'static str,
) {
    accept(ClimatePoint {
        axes: [t, h, c, e, ClimateParameter::span(0.2, 0.9), w],
        offset: 0,
        biome,
    });
}

fn add_bottom_biome(
    accept: &mut impl FnMut(ClimatePoint),
    t: ClimateParameter,
    h: ClimateParameter,
    c: ClimateParameter,
    e: ClimateParameter,
    w: ClimateParameter,
    biome: &'static str,
) {
    accept(ClimatePoint {
        axes: [t, h, c, e, ClimateParameter::point(1.1), w],
        offset: 0,
        biome,
    });
}
