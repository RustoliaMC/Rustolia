use super::*;
use crate::terrain::read::{float, int, list, normal, text};
use serde_json::Value;

struct Compiler<'a> {
    source: &'a Value,
    registry: &'a RegistrySnapshot,
    sampler: &'a TerrainSampler,
    world: Family,
    names: Vec<String>,
    noises: Vec<NoiseStack>,
    remaining: usize,
}

fn flag(v: &Value) -> io::Result<bool> {
    v.as_bool().ok_or_else(|| invalid("expected material flag"))
}

fn number(v: &Value) -> io::Result<i32> {
    let n = int(v)?;
    if !(-4096..=4096).contains(&n) {
        return Err(invalid("material height out of range"));
    }
    Ok(n)
}

fn threshold(v: &Value) -> io::Result<f64> {
    v.as_f64()
        .filter(|x| x.is_finite())
        .ok_or_else(|| invalid("invalid material threshold"))
}

impl Compiler<'_> {
    fn block(&self, name: &str) -> io::Result<u32> {
        self.registry
            .default_block_state(name)
            .ok_or_else(|| invalid(format!("missing material {name}")))
    }

    fn biome(&self, name: &str) -> io::Result<u32> {
        self.registry
            .id(BIOMES, name)
            .ok_or_else(|| invalid(format!("missing biome {name}")))
    }

    fn noise(&mut self, name: &str) -> io::Result<usize> {
        if let Some(i) = self.names.iter().position(|n| n == name) {
            return Ok(i);
        }
        if self.noises.len() >= 128 {
            return Err(invalid("too many material noises"));
        }
        let params = normal(&self.source["noises"][name])?;
        self.noises.push(match self.world {
            Family::Legacy(factory) => params.create(&mut factory.from_hash_of(name)),
            Family::Modern(factory) => params.create(&mut factory.from_hash_of(name)),
        });
        self.names.push(name.into());
        Ok(self.names.len() - 1)
    }

    fn anchor(&self, v: &Value) -> io::Result<i32> {
        let settings = self.sampler.settings();
        if let Some(y) = v.get("absolute") {
            return number(y);
        }
        if let Some(y) = v.get("above_bottom") {
            return Ok(settings.min_y + number(y)?);
        }
        if let Some(y) = v.get("below_top") {
            return Ok(settings.min_y + settings.height as i32 - 1 - number(y)?);
        }
        Err(invalid("unsupported vertical anchor"))
    }

    fn visit(&mut self, depth: usize) -> io::Result<()> {
        if depth > 48 || self.remaining == 0 {
            return Err(invalid("material rules are cyclic or too large"));
        }
        self.remaining -= 1;
        Ok(())
    }

    fn condition(&mut self, v: &Value, depth: usize) -> io::Result<Condition> {
        self.visit(depth)?;
        if v.is_string() {
            let source = self.source;
            return self.condition(&source["conditions"][text(v)?], depth + 1);
        }
        Ok(match text(&v["type"])? {
            "minecraft:above_preliminary_surface" => Condition::Preliminary,
            "minecraft:hole" => Condition::Hole,
            "minecraft:steep" => Condition::Steep,
            "minecraft:not" => Condition::Not(Box::new(self.condition(&v["invert"], depth + 1)?)),
            "minecraft:biome" => {
                let target = &v["biome_is"];
                let values = if target.is_string() {
                    vec![self.biome(text(target)?)?]
                } else {
                    list(target)?
                        .iter()
                        .map(|v| self.biome(text(v)?))
                        .collect::<io::Result<Vec<_>>>()?
                };
                Condition::Biome(values)
            }
            "minecraft:stone_depth" => Condition::Stone {
                ceiling: match v["surface_type"].as_str() {
                    Some("floor") => false,
                    Some("ceiling") => true,
                    _ => return Err(invalid("unknown cave surface")),
                },
                add: flag(&v["add_surface_depth"])?,
                offset: number(&v["offset"])?,
                secondary: number(&v["secondary_depth_range"])?,
            },
            "minecraft:water" | "minecraft:y_above" => Condition::Above {
                anchor: if v["type"] == "minecraft:water" {
                    Anchor::Water(number(&v["offset"])?)
                } else {
                    Anchor::Height(self.anchor(&v["anchor"])?)
                },
                add: flag(&v["add_stone_depth"])?,
                multiplier: number(&v["surface_depth_multiplier"])?,
            },
            "minecraft:noise_threshold" => Condition::Noise {
                noise: self.noise(text(&v["noise"])?)?,
                min: threshold(&v["min_threshold"])?,
                max: threshold(&v["max_threshold"])?,
                three: v.get("is_3d").map(flag).transpose()?.unwrap_or(false),
            },
            "minecraft:vertical_gradient" | "paper:optionally_flat_bedrock_material_condition" => {
                let name = text(&v["random_name"])?;
                let bedrock_roof =
                    if v["type"] == "paper:optionally_flat_bedrock_material_condition" {
                        Some(flag(&v["is_roof"])?)
                    } else {
                        match name {
                            "minecraft:bedrock_floor" | "bedrock_floor" => Some(false),
                            "minecraft:bedrock_roof" | "bedrock_roof" => Some(true),
                            _ => None,
                        }
                    };
                Condition::Gradient {
                    random: self.world.derive(name),
                    low: self.anchor(&v["true_at_and_below"])?,
                    high: self.anchor(&v["false_at_and_above"])?,
                    bedrock_roof,
                }
            }
            other => return Err(invalid(format!("unsupported material condition {other}"))),
        })
    }

    fn rule(&mut self, v: &Value, depth: usize) -> io::Result<Rule> {
        self.visit(depth)?;
        let source = self.source;
        let name = v.as_str();
        let v = if v.is_string() {
            &source["rules"][text(v)?]
        } else {
            v
        };
        if v.is_string() {
            return self.rule(v, depth + 1);
        }
        Ok(match text(&v["type"])? {
            "minecraft:sequence" => Rule::Sequence(
                list(&v["sequence"])?
                    .iter()
                    .map(|v| self.rule(v, depth + 1))
                    .collect::<io::Result<Vec<_>>>()?,
            ),
            "minecraft:condition" => Rule::When(
                self.condition(&v["if_true"], depth + 1)?,
                Box::new(self.rule(&v["then_run"], depth + 1)?),
            ),
            "minecraft:block" => Rule::Block(self.block(text(&v["result_state"])?)?),
            "minecraft:bandlands" => Rule::Bands,
            "minecraft:ore_vein" => {
                let index = match name {
                    Some("minecraft:overworld/copper_ore_vein") => 0,
                    Some("minecraft:overworld/iron_ore_vein") => 1,
                    _ => return Err(invalid("unsupported ore vein")),
                };
                Rule::Ore {
                    functions: self
                        .sampler
                        .program
                        .ores
                        .ok_or_else(|| invalid("missing ore functions"))?[index],
                    ore: self.block(text(&v["ore_block"])?)?,
                    raw: self.block(text(&v["raw_ore_block"])?)?,
                    filler: self.block(text(&v["filler_block"])?)?,
                    chance: float(&v["raw_ore_chance"])?,
                }
            }
            other => return Err(invalid(format!("unsupported material rule {other}"))),
        })
    }
}

impl SurfaceSampler {
    /// Bind all referenced block states, biomes and noises once at startup.
    /// Older density-only snapshots must be regenerated for this stage.
    pub fn new(sampler: TerrainSampler, registry: &RegistrySnapshot) -> io::Result<Self> {
        if !sampler.has_material_rules() {
            return Err(invalid(
                "terrain snapshot lacks material metadata, rerun rustoliaTerrainDump",
            ));
        }
        let seed = sampler.seed();
        let legacy = sampler.program.aquifer.is_none();
        let world = if legacy {
            Family::Legacy(LegacyRandomSource::new(seed).fork_positional())
        } else {
            Family::Modern(XoroshiroRandomSource::new(seed).fork_positional())
        };
        let source = &sampler.source;
        let mut compiler = Compiler {
            source,
            registry,
            sampler: &sampler,
            world,
            names: Vec::new(),
            noises: Vec::new(),
            remaining: 8192,
        };
        let rule = compiler.rule(
            &source["settings"][if sampler.islands.is_some() {
                "minecraft:end"
            } else if legacy {
                "minecraft:nether"
            } else {
                "minecraft:overworld"
            }]["material_rule"],
            0,
        )?;
        let mut blocks = [0; 6];
        for kind in [
            BaseBlock::Air,
            BaseBlock::Stone,
            BaseBlock::Netherrack,
            BaseBlock::Water,
            BaseBlock::Lava,
            BaseBlock::EndStone,
        ] {
            blocks[kind as usize] = compiler.block(kind.name())?;
        }
        let surface = compiler.noise("minecraft:surface")?;
        let secondary = compiler.noise("minecraft:surface_secondary")?;
        let clay_offset = compiler.noise("minecraft:clay_bands_offset")?;
        let pillars = [
            compiler.noise("minecraft:badlands_surface")?,
            compiler.noise("minecraft:badlands_pillar")?,
            compiler.noise("minecraft:badlands_pillar_roof")?,
        ];
        let iceberg = [
            compiler.noise("minecraft:iceberg_surface")?,
            compiler.noise("minecraft:iceberg_pillar")?,
            compiler.noise("minecraft:iceberg_pillar_roof")?,
        ];
        let colors = [
            compiler.block("minecraft:terracotta")?,
            compiler.block("minecraft:orange_terracotta")?,
            compiler.block("minecraft:yellow_terracotta")?,
            compiler.block("minecraft:brown_terracotta")?,
            compiler.block("minecraft:red_terracotta")?,
            compiler.block("minecraft:white_terracotta")?,
            compiler.block("minecraft:light_gray_terracotta")?,
        ];
        let bands = match world {
            Family::Legacy(factory) => {
                extensions::bands(factory.from_hash_of("minecraft:clay_bands"), colors)
            }
            Family::Modern(factory) => {
                extensions::bands(factory.from_hash_of("minecraft:clay_bands"), colors)
            }
        };
        let mut biomes = Vec::new();
        for name in registry
            .entries(BIOMES)
            .ok_or_else(|| invalid("missing biome registry"))?
        {
            let meta = &source["temperatures"][name];
            biomes.push(Weather::read(meta)?);
        }
        Ok(Self {
            flat_bedrock: Default::default(),
            aquifer_surface: crate::generation::InputCache::with_capacity(2048),
            rule,
            world,
            blocks,
            biomes,
            bands,
            surface,
            secondary,
            clay_offset,
            pillars,
            iceberg,
            ore_random: XoroshiroRandomSource::new(seed)
                .fork_positional()
                .from_hash_of("minecraft:ore")
                .fork_positional(),
            zoom: BiomeZoom::new(seed),
            eroded: compiler.biome("minecraft:eroded_badlands")?,
            oceans: [
                compiler.biome("minecraft:frozen_ocean")?,
                compiler.biome("minecraft:deep_frozen_ocean")?,
            ],
            ice: compiler.block("minecraft:packed_ice")?,
            snow: compiler.block("minecraft:snow_block")?,
            temperature: Temperature::new(),
            catalog: source
                .get("carvers")
                .map(|_| carve::Catalog::load(&sampler, registry))
                .transpose()?,
            noises: compiler.noises,
            sampler,
        })
    }
}
