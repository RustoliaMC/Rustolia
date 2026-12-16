//! Canvas per-world view and simulation distance overrides.

use crate::canvas_runtime::util::{LockedReference, codecs::Codec};
use crate::nbt::{Compound, Tag};
use crate::properties::ServerProperties;
use std::sync::{Arc, LazyLock};

const VIEW_DISTANCE: &str = "ViewDistance";
const SIMULATION_DISTANCE: &str = "SimulationDistance";

pub static DEFAULT: LazyLock<PerWorldDistanceConfig> =
    LazyLock::new(PerWorldDistanceConfig::default);

#[derive(Clone)]
pub struct PerWorldDistanceConfig {
    view_distance: Arc<LockedReference<i32>>,
    simulation_distance: Arc<LockedReference<i32>>,
}

impl Default for PerWorldDistanceConfig {
    fn default() -> Self {
        Self::new(None, None)
    }
}

impl PerWorldDistanceConfig {
    pub const CODEC: Codec<Compound, Self> = Codec {
        decode: Self::from_nbt,
        encode: Self::to_nbt,
    };

    pub fn new(view: Option<i32>, simulation: Option<i32>) -> Self {
        Self::from_references(
            Arc::new(LockedReference::new(view.map(Arc::new))),
            Arc::new(LockedReference::new(simulation.map(Arc::new))),
        )
    }

    pub fn from_references(
        view: Arc<LockedReference<i32>>,
        simulation: Arc<LockedReference<i32>>,
    ) -> Self {
        Self {
            view_distance: normalize_legacy(view),
            simulation_distance: normalize_legacy(simulation),
        }
    }

    pub fn view_distance(&self) -> &LockedReference<i32> {
        &self.view_distance
    }

    pub fn simulation_distance(&self) -> &LockedReference<i32> {
        &self.simulation_distance
    }

    pub fn snapshot_view_distance(&self) -> i32 {
        self.view_distance_as_optional().unwrap_or(-1)
    }

    pub fn snapshot_simulation_distance(&self) -> i32 {
        self.simulation_distance_as_optional().unwrap_or(-1)
    }

    pub fn view_distance_as_optional(&self) -> Option<i32> {
        self.view_distance.as_optional().as_deref().copied()
    }

    pub fn simulation_distance_as_optional(&self) -> Option<i32> {
        self.simulation_distance.as_optional().as_deref().copied()
    }

    pub fn view_distance_or_default(&self, properties: &ServerProperties) -> i32 {
        self.view_distance_or(properties.view_distance)
    }

    pub fn simulation_distance_or_default(&self, properties: &ServerProperties) -> i32 {
        self.simulation_distance_or(properties.simulation_distance)
    }

    pub(crate) fn view_distance_or(&self, server_value: i32) -> i32 {
        self.view_distance_as_optional()
            .filter(|&distance| distance > 0)
            .unwrap_or(server_value)
    }

    pub(crate) fn simulation_distance_or(&self, server_value: i32) -> i32 {
        self.simulation_distance_as_optional()
            .filter(|&distance| distance > 0)
            .unwrap_or(server_value)
    }

    pub fn is_view_distance_overridden(&self) -> bool {
        self.view_distance.is_set()
    }

    pub fn is_simulation_distance_overridden(&self) -> bool {
        self.simulation_distance.is_set()
    }

    pub fn set_view_distance(&self, distance: i32) {
        self.view_distance.swap_value(override_value(distance));
    }

    pub fn set_simulation_distance(&self, distance: i32) {
        self.simulation_distance
            .swap_value(override_value(distance));
    }

    pub fn from_nbt(tag: Compound) -> Self {
        Self::new(
            decode_int(tag.get(VIEW_DISTANCE)),
            decode_int(tag.get(SIMULATION_DISTANCE)),
        )
    }

    pub fn to_nbt(&self) -> Compound {
        [
            (VIEW_DISTANCE, self.view_distance_as_optional()),
            (SIMULATION_DISTANCE, self.simulation_distance_as_optional()),
        ]
        .into_iter()
        .filter_map(|(key, value)| value.map(|value| (key, Tag::Int(value))))
        .collect()
    }
}

fn override_value(distance: i32) -> Option<Arc<i32>> {
    (distance != -1).then(|| Arc::new(distance))
}

fn normalize_legacy(reference: Arc<LockedReference<i32>>) -> Arc<LockedReference<i32>> {
    if reference.get_value().as_deref() == Some(&-1) {
        Arc::new(LockedReference::default())
    } else {
        reference
    }
}

// Codec.INT sees NbtOps numeric tags as Java Numbers and calls intValue().
// The optional field codecs fall back to empty on malformed values.
fn decode_int(value: Option<&Tag>) -> Option<i32> {
    match *value? {
        Tag::Byte(value) => Some(i32::from(value)),
        Tag::Short(value) => Some(i32::from(value)),
        Tag::Int(value) => Some(value),
        Tag::Long(value) => Some(value as i32),
        Tag::Float(bits) => Some(f32::from_bits(bits) as i32),
        Tag::Double(bits) => Some(f64::from_bits(bits) as i32),
        _ => None,
    }
}
