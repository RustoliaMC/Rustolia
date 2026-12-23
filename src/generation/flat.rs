//! Dedicated FlatLevelSource worlds use the ordinary generated-world
//! journals. The canonical layer and structure settings travel with the seed.
use super::*;
use crate::terrain::{BaseCell, SurfaceChunk};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub(crate) const PROFILE_LIMIT: u64 = 65536;
const PREFIX: &str = "overworld superflat v1 ";
const PLAINS: &str = "minecraft:plains";
const VOID: &str = "minecraft:the_void";
const DEPTH: usize = 384;

pub(crate) fn is_superflat(record: &[u8]) -> bool {
    record.starts_with(PREFIX.as_bytes())
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Layer {
    height: usize,
    block: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Settings {
    layers: Vec<Layer>,
    biome: String,
    lakes: bool,
    features: bool,
    structure_overrides: Option<Vec<String>>,
    generate_structures: bool,
}

fn key(value: &str) -> io::Result<String> {
    let path = value.strip_prefix("minecraft:").unwrap_or(value);
    if path.is_empty()
        || !path.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-' | b'.' | b'/')
        })
    {
        return Err(invalid("invalid flat resource identifier"));
    }
    Ok(format!("minecraft:{path}"))
}

impl Settings {
    fn from_properties(input: &Map<String, Value>, generate_structures: bool) -> io::Result<Self> {
        let Some(raw) = input.get("layers") else {
            // With no layer list DedicatedServerProperties retains the
            // built-in world preset. Explicit [] instead means an empty world.
            return Ok(Self {
                layers: [
                    (1, "minecraft:bedrock"),
                    (2, "minecraft:dirt"),
                    (1, "minecraft:grass_block"),
                ]
                .map(|(height, block)| Layer {
                    height,
                    block: block.into(),
                })
                .into(),
                biome: PLAINS.into(),
                lakes: false,
                features: false,
                structure_overrides: Some(vec![
                    "minecraft:strongholds".into(),
                    "minecraft:villages".into(),
                ]),
                generate_structures,
            });
        };
        let mut layers: Vec<Layer> = serde_json::from_value(raw.clone())?;
        for layer in &mut layers {
            layer.block = key(&layer.block)?;
        }
        let structure_overrides = match input.get("structure_overrides") {
            None => None,
            Some(Value::String(s)) => Some(vec![key(s)?]),
            Some(Value::Array(entries)) => Some(
                entries
                    .iter()
                    .map(|entry| {
                        key(entry
                            .as_str()
                            .ok_or_else(|| invalid("invalid structure set"))?)
                    })
                    .collect::<io::Result<_>>()?,
            ),
            _ => return Err(invalid("unsupported structure overrides")),
        };
        let flag = |name: &str| match input.get(name) {
            None => Ok(false),
            Some(Value::Bool(b)) => Ok(*b),
            _ => Err(invalid("expected boolean flat generator option")),
        };
        Ok(Self {
            layers,
            structure_overrides,
            generate_structures,
            biome: input
                .get("biome")
                .and_then(Value::as_str)
                .and_then(|id| key(id).ok())
                .unwrap_or_else(|| PLAINS.into()),
            lakes: flag("lakes")?,
            features: flag("features")?,
        })
    }

    fn marker(&self, seed: i64) -> io::Result<String> {
        if self.layers.len() > 4064
            || self
                .layers
                .iter()
                .try_fold(0usize, |sum, l| sum.checked_add(l.height))
                .is_none_or(|sum| sum > 4064)
            || self
                .layers
                .iter()
                .map(|l| &l.block)
                .chain(self.structure_overrides.iter().flatten())
                .any(|id| !key(id).is_ok_and(|canonical| canonical == *id))
            || key(&self.biome)? != self.biome
        {
            return Err(invalid("invalid flat layers or biome"));
        }
        let json = serde_json::to_string(self)?;
        let marker = format!("{PREFIX}{DATA_VERSION} {json} {seed}\n");
        if marker.len() as u64 > PROFILE_LIMIT {
            return Err(invalid("oversized flat profile"));
        }
        Ok(marker)
    }

    pub(super) fn decode(record: &[u8], seed: i64) -> io::Result<Self> {
        if record.len() as u64 > PROFILE_LIMIT {
            return Err(invalid("oversized flat profile"));
        }
        let json = std::str::from_utf8(record)
            .ok()
            .and_then(|s| s.strip_prefix(&format!("{PREFIX}{DATA_VERSION} ")))
            .and_then(|s| s.strip_suffix(&format!(" {seed}\n")))
            .ok_or_else(|| invalid("flat generator version or seed mismatch"))?;
        let settings: Self = serde_json::from_str(json)?;
        if settings.marker(seed)?.as_bytes() != record {
            return Err(invalid("noncanonical flat generation settings"));
        }
        Ok(settings)
    }
}

pub(super) struct Flat {
    pub(super) original_features: Vec<(i32, i32)>,
    pub(super) marker: String,
    pub(super) biome: u32,
    settings: Settings,
    height: i32,
    column: Vec<u32>,
    deferred: Vec<(i32, u32)>,
    base: Vec<BaseCell>,
}

impl Flat {
    fn new(registry: &RegistrySnapshot, seed: i64, settings: Settings) -> io::Result<Self> {
        let marker = settings.marker(seed)?;
        let biome = registry
            .id("minecraft:worldgen/biome", &settings.biome)
            .ok_or_else(|| invalid("unknown flat biome"))?;
        let air = registry
            .default_block_state("minecraft:air")
            .ok_or_else(|| invalid("missing air"))?;
        let mut column = vec![air; DEPTH];
        let mut deferred = Vec::new();
        let mut base = vec![
            BaseCell {
                block: BaseBlock::Air,
                schedule_fluid_update: false
            };
            DEPTH
        ];
        let mut count = 0usize;
        for layer in &settings.layers {
            let id = registry
                .default_block_state(&layer.block)
                .ok_or_else(|| invalid("unknown flat layer block"))?;
            let meta = registry
                .block_metadata(id)
                .ok_or_else(|| invalid("unknown flat layer state"))?;
            let end = (count + layer.height).min(DEPTH);
            for y in count..end {
                if meta.motion_blocking {
                    column[y] = id;
                    base[y].block = match (meta.blocks_motion, layer.block.as_str()) {
                        (false, "minecraft:lava") => BaseBlock::Lava,
                        (false, _) => BaseBlock::Water,
                        (true, _) => BaseBlock::Stone,
                    };
                } else if id != air {
                    deferred.push((y as i32, id));
                }
            }
            count = end;
        }
        Ok(Self {
            marker,
            original_features: vec![],
            settings,
            biome,
            column,
            height: count as i32 - 64,
            deferred,
            base,
        })
    }

    pub(super) fn carve(&self) -> CarvedVolume {
        CarvedVolume {
            cells: SurfaceChunk {
                states: self.column.repeat(256),
                updates: vec![false; DEPTH * 256],
            },
            biomes: vec![[self.biome; 64]; DEPTH / 16],
        }
    }
}

impl Generator {
    /// The world marker determines whether to consult generator-settings.
    /// An existing world always reuses its original canonical settings.
    pub(crate) fn request_superflat(mut self, input: &Map<String, Value>) -> Self {
        self.requested_flat = Some(Box::new(input.clone()));
        self
    }

    pub(super) fn fresh_superflat(
        mut self,
        input: &Map<String, Value>,
        structures: bool,
    ) -> io::Result<Self> {
        let mut settings = Settings::from_properties(input, structures)?;
        if self
            .registry
            .id("minecraft:worldgen/biome", &settings.biome)
            .is_none()
        {
            settings.biome = PLAINS.into();
        }
        self.flat = Some(Flat::new(&self.registry, self.seed, settings)?);
        self.configure_superflat()
    }

    pub(super) fn resume_superflat(mut self, bytes: &[u8]) -> io::Result<Self> {
        let settings = Settings::decode(bytes, self.seed)?;
        self.flat = Some(Flat::new(&self.registry, self.seed, settings)?);
        self.configure_superflat()
    }

    pub(crate) fn generates_structures(&self) -> bool {
        self.flat.as_ref().map_or_else(|| self.has_structures(), |flat| flat.settings.generate_structures)
    }

    pub(crate) fn flat_height(&self) -> Option<i32> {
        self.flat.as_ref().map(|flat| flat.height)
    }

    pub(super) fn biome_sampler(&self) -> crate::climate::ClimateSampler<'_> {
        let mut sampler = self.climate_noise.bind(&self.climate);
        sampler.fixed = self.flat.as_ref().map(|flat| flat.biome);
        if self.custom_staged
            && let Some(custom) = &self.custom
        {
            return custom.staged_biomes(sampler);
        }
        sampler
    }

    fn configure_superflat(mut self) -> io::Result<Self> {
        let settings = &self
            .flat
            .as_ref()
            .ok_or_else(|| invalid("missing flat settings"))?
            .settings;
        let stage = if settings.generate_structures
            && !settings
                .structure_overrides
                .as_ref()
                .is_some_and(Vec::is_empty)
        {
            Stage::TrialChambers
        } else {
            Stage::BiomeFeatures
        };
        self = self.with_stage(stage)?;
        let flat = self.flat.as_mut().expect("validated flat generator");
        let settings = &flat.settings;
        let features = match &mut self.decoration {
            Decoration::Structures(features, catalog) => {
                catalog.restrict_flat(flat.biome, settings.structure_overrides.as_deref())?;
                features
            }
            Decoration::Features(features) => features,
            _ => return Err(invalid("missing flat decorator")),
        };
        let empty = settings
            .layers
            .iter()
            .all(|l| l.height == 0 || l.block == "minecraft:air");
        let platform = settings.biome == VOID && settings.features;
        flat.original_features = features.command_indices();
        features.adjust_flat(
            flat.biome,
            settings.features && !empty,
            settings.lakes,
            &flat.deferred,
            platform,
            &self.registry,
        )?;
        self.sampler.set_flat_column(std::mem::take(&mut flat.base));
        Ok(self)
    }
}
