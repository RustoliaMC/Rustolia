//! Restricted codecs for the height and numeric providers referenced by
//! vanilla cave and canyon carvers. Unsupported providers fail at startup.
use super::*;
use crate::terrain::read::{anchor, float, int, list, text};
use serde_json::Value;

#[derive(Clone, Copy)]
pub(super) enum Float {
    Constant(f32),
    Uniform(f32, f32),
    Trapezoid(f32, f32, f32),
}

impl Float {
    fn read(v: &Value) -> io::Result<Self> {
        if v.is_number() {
            return Ok(Self::Constant(bounded(v)?));
        }
        match text(&v["type"])? {
            "minecraft:uniform" => {
                let min = bounded(&v["min_inclusive"])?;
                let max = bounded(&v["max_exclusive"])?;
                if max <= min {
                    return Err(invalid("reversed uniform range"));
                }
                Ok(Self::Uniform(min, max - min))
            }
            "minecraft:trapezoid" => {
                let min = bounded(&v["min"])?;
                let range = bounded(&v["max"])? - min;
                let plateau = bounded(&v["plateau"])?;
                if !(0.0..=range).contains(&plateau) {
                    return Err(invalid("invalid trapezoid"));
                }
                let start = (range - plateau) * 0.5;
                Ok(Self::Trapezoid(min, range - start, start))
            }
            _ => Err(invalid("unsupported carver number provider")),
        }
    }

    pub fn sample(self, rng: &mut impl RandomSource) -> f32 {
        match self {
            Self::Constant(value) => value,
            Self::Uniform(min, width) => rng.next_float() * width + min,
            Self::Trapezoid(min, end, start) => {
                min + rng.next_float() * end + rng.next_float() * start
            }
        }
    }
}

fn bounded(v: &Value) -> io::Result<f32> {
    let value = float(v)?;
    if !(-8.0..=8.0).contains(&value) {
        return Err(invalid("invalid carver parameter"));
    }
    Ok(value)
}

pub(super) struct Cave {
    pub count: i32,
    pub thickness: Float,
    pub bias: bool,
    pub room: Float,
    pub horizontal: Float,
    pub vertical: Float,
    pub initial: Float,
    pub floor: Float,
}

pub(super) struct Canyon {
    pub rotation: Float,
    pub y_scale: Float,
    pub distance: Float,
    pub thickness: Float,
    pub smooth: i32,
    pub radius: Float,
    pub default: f32,
    pub center: f32,
}

pub(super) enum Kind {
    Cave(Cave),
    Canyon(Canyon),
}

pub(super) struct Carver {
    pub chance: f32,
    pub min_y: i32,
    pub max_y: i32,
    pub kind: Kind,
}

impl Carver {
    fn read(v: &Value, settings: TerrainSettings) -> io::Result<Self> {
        let chance = float(&v["probability"])?;
        let y = &v["y"];
        if y["type"] != "minecraft:uniform" || !(0.0..=1.0).contains(&chance) {
            return Err(invalid("invalid carver configuration"));
        }
        let min_y = anchor(&y["min_inclusive"], settings)?;
        let max_y = anchor(&y["max_inclusive"], settings)?;
        if min_y > max_y {
            return Err(invalid("inverted carver heights"));
        }
        let kind = match text(&v["type"])? {
            "minecraft:cave" => {
                let count = &v["count"];
                let max = int(&count["max_inclusive"])?;
                if count["type"] != "minecraft:very_biased_to_bottom"
                    || count["min_inclusive"] != 0
                    || !(0..=32).contains(&max)
                {
                    return Err(invalid("unsupported cave count"));
                }
                Kind::Cave(Cave {
                    count: max + 1,
                    thickness: Float::read(&v["thickness"])?,
                    bias: match v.get("weird_thickness_bias") {
                        None => false,
                        Some(value) => value
                            .as_bool()
                            .ok_or_else(|| invalid("invalid cave thickness bias"))?,
                    },
                    room: Float::read(&v["room_vertical_radius_multiplier"])?,
                    horizontal: Float::read(&v["horizontal_radius_multiplier"])?,
                    vertical: Float::read(&v["vertical_radius_multiplier"])?,
                    initial: v
                        .get("start_vertical_radius_multiplier")
                        .map(Float::read)
                        .transpose()?
                        .unwrap_or(Float::Constant(1.)),
                    floor: Float::read(&v["floor_level"])?,
                })
            }
            "minecraft:canyon" => {
                let shape = &v["shape"];
                let smooth = int(&shape["width_smoothness"])?;
                if smooth <= 0 {
                    return Err(invalid("invalid canyon smoothness"));
                }
                Kind::Canyon(Canyon {
                    rotation: Float::read(&v["vertical_rotation"])?,
                    y_scale: Float::read(&shape["y_scale"])?,
                    distance: Float::read(&shape["distance_factor"])?,
                    thickness: Float::read(&shape["thickness"])?,
                    smooth,
                    radius: Float::read(&shape["horizontal_radius_factor"])?,
                    default: bounded(&shape["vertical_radius_default_factor"])?,
                    center: bounded(&shape["vertical_radius_center_factor"])?,
                })
            }
            _ => return Err(invalid("unknown vanilla carver")),
        };
        Ok(Self {
            chance,
            min_y,
            max_y,
            kind,
        })
    }
}

pub(in crate::terrain::surface) struct Catalog {
    pub(super) ordered: Vec<Vec<usize>>,
    pub(super) carvers: Vec<Carver>,
    pub(super) protected: Vec<bool>,
    pub(super) grass: [u32; 2],
    pub(super) dirt: u32,
}

impl Catalog {
    pub(in crate::terrain::surface) fn load(
        sampler: &TerrainSampler,
        registry: &RegistrySnapshot,
    ) -> io::Result<Self> {
        let source = &sampler.source;
        let definitions = source["carvers"]
            .as_object()
            .ok_or_else(|| invalid("missing carver registry"))?;
        if definitions.len() != 4 {
            return Err(invalid("incomplete vanilla carver registry"));
        }
        let mut carvers = Vec::new();
        for v in definitions.values() {
            carvers.push(Carver::read(v, sampler.settings())?);
        }
        let mut ordered = Vec::new();
        for biome in registry
            .entries(BIOMES)
            .ok_or_else(|| invalid("missing biome registry"))?
        {
            let refs = list(&source["temperatures"][biome]["carvers"])?;
            if refs.len() > 4 {
                return Err(invalid("too many biome carvers"));
            }
            let mut order = Vec::new();
            for v in refs {
                let key = text(v)?;
                let id = definitions
                    .keys()
                    .position(|name| name == key)
                    .ok_or_else(|| invalid("missing biome carver"))?;
                order.push(id);
            }
            ordered.push(order);
        }
        let uncarvable = list(&source["uncarvable"])?
            .iter()
            .map(text)
            .collect::<io::Result<Vec<_>>>()?;
        let protected = registry
            .block_states()
            .iter()
            .map(|state| uncarvable.contains(&state.name.as_str()))
            .collect();
        let block = |name: &str| {
            registry
                .default_block_state(name)
                .ok_or_else(|| invalid("missing carver material"))
        };
        Ok(Self {
            ordered,
            carvers,
            protected,
            grass: [
                block("minecraft:grass_block")?,
                block("minecraft:mycelium")?,
            ],
            dirt: block("minecraft:dirt")?,
        })
    }
}
