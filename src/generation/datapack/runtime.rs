use super::*;
use crate::chunk_wire::ChunkIds;
use crate::level::BuiltinDimension;
use crate::worldgen_core::{
    aquifer::{Aquifer, AquiferSamplers, NoiseBasedAquifer},
    heightmap::{Heightmap, LIVE_TYPES, Opacity},
};
use crate::{
    assets_path::resolve,
    climate::{
        BiomePreset, Climate, ClimateSampler, OwnedClimateSampler, QuartBiomeSource, TargetPoint,
        VANILLA_CLIMATE,
    },
    noise::{EndIslands, Noise, NoiseStack},
    random::{PositionalRandomFactory, RandomSource, XoroshiroRandomSource},
    terrain::{SurfaceSampler, Terrain, VANILLA_TERRAIN},
    worldgen_core::settings::SpawnTargetPoint,
    worldgen_density::{
        DensityVolume, SamplerContext,
        blending::Blender,
        material::{MaterialEnvironment, MaterialRuleContext},
        sampler::Sampler,
        synth::NoiseHolder,
    },
};

const BIOME: &str = "minecraft:worldgen/biome";

pub(super) fn builtin_dimension(preset: BiomePreset) -> BuiltinDimension {
    match preset {
        BiomePreset::Nether => BuiltinDimension::Nether,
        BiomePreset::End => BuiltinDimension::End,
        _ => BuiltinDimension::Overworld,
    }
}

pub(super) enum Source {
    Fixed(String),
    Checker(Vec<String>, u32),
    Multi(Vec<(String, SpawnTargetPoint)>),
    Preset(BiomePreset),
    End,
}

pub(super) fn source(
    v: &Value,
    pack: &DataPackWorldgen,
    reg: &RegistrySnapshot,
) -> io::Result<Source> {
    let biome = |v: &Value| -> io::Result<String> {
        let k = key(v)?;
        pack.check_biome(&k, reg)?;
        Ok(k)
    };
    let list = || {
        v["biomes"]
            .as_array()
            .filter(|a| !a.is_empty())
            .ok_or_else(|| invalid("expected nonempty biomes"))
    };
    Ok(match key(&v["type"])?.as_str() {
        "minecraft:fixed" => Source::Fixed(biome(&v["biome"])?),
        "minecraft:checkerboard" => {
            let scale: i32 = v.get("scale").map(decode).transpose()?.unwrap_or(2);
            if !(-2..=5).contains(&scale) {
                return Err(invalid("invalid checkerboard scale"));
            }
            Source::Checker(
                list()?.iter().map(biome).collect::<io::Result<_>>()?,
                (scale + 4) as u32,
            )
        }
        "minecraft:the_end" => Source::End,
        "minecraft:multi_noise" if v.get("preset").is_some() => {
            let preset = match key(&v["preset"])?.as_str() {
                "minecraft:overworld" => BiomePreset::Overworld,
                "minecraft:nether" => BiomePreset::Nether,
                _ => return Err(invalid("unknown climate preset")),
            };
            if let Some([only]) = reg.entries(BIOME) {
                Source::Fixed(only.clone())
            } else {
                Source::Preset(preset)
            }
        }
        "minecraft:multi_noise" => Source::Multi(
            list()?
                .iter()
                .map(|entry| Ok((biome(&entry["biome"])?, decode(&entry["parameters"])?)))
                .collect::<io::Result<_>>()?,
        ),
        _ => return Err(invalid("unknown biome source")),
    })
}

pub(super) struct Router {
    climate: [Sampler; 6],
    aquifers: Option<AquiferSamplers>,
    surface: Sampler,
    density: Sampler,
}

pub(super) fn router(
    c: &mut DensityFunctionCompiler,
    s: &NoiseGeneratorSettings,
) -> io::Result<Router> {
    let r = &s.noise_router;
    let aquifers = s
        .aquifers
        .as_ref()
        .map(|a| a.bind(c))
        .transpose()
        .map_err(invalid)?;
    let mut get = |f: &DensityFunction| c.get_sampler(f).map_err(invalid);
    Ok(Router {
        aquifers,
        density: get(&r.final_density)?,
        surface: get(&r.chunk_surface_level)?,
        climate: [
            get(&r.temperature)?,
            get(&r.vegetation)?,
            get(&r.continents)?,
            get(&r.erosion)?,
            get(&r.depth)?,
            get(&r.ridges)?,
        ],
    })
}

enum Engine {
    Flat(Vec<u32>),
    Debug(u32),
    Noise {
        settings: Box<NoiseGeneratorSettings>,
        router: Box<Router>,
        solid: u32,
        fluid: u32,
    },
    Vanilla(Box<SurfaceSampler>),
}

pub struct CustomGenerator {
    pub id: String,
    pub dimension_type: CustomDimensionType,
    pub(crate) dimension_type_key: String,
    pub(super) pack: Arc<DataPackWorldgen>,
    pub(super) seed: i64,
    pub(super) registry: Arc<RegistrySnapshot>,
    pub(super) bounds: GenerationHeight,
    pub(super) air: u32,
    source: Source,
    engine: Engine,
    climate: Option<Climate>,
    climate_noise: Option<OwnedClimateSampler>,
    islands: Option<EndIslands>,
    noises: HashMap<String, Arc<NoiseStack>>,
    decorate: bool,
    flat_bedrock: std::sync::atomic::AtomicBool,
    staged: std::sync::OnceLock<io::Result<Generator>>,
}

impl CustomGenerator {
    pub(super) fn new(
        pack: Arc<DataPackWorldgen>,
        name: &str,
        seed: i64,
        registry: Arc<RegistrySnapshot>,
    ) -> io::Result<Self> {
        let name = id(name)?;
        let dim = pack
            .dimensions
            .get(&name)
            .ok_or_else(|| invalid(format!("missing dimension {name}")))?;
        let ty = pack
            .dimension_types
            .get(&key(&dim.dimension_type)?)
            .ok_or_else(|| invalid("unknown dimension type"))?
            .clone();
        let air = block(&registry, "minecraft:air")?;
        let mut bounds = GenerationHeight {
            min_y: ty.min_y,
            height: ty.height,
            sea_level: 0,
        };
        let mut noises = HashMap::new();
        let (engine, source, decorate) = match &dim.generator {
            ChunkGenerator::Flat { settings } => {
                let mut column = Vec::new();
                for l in &settings.layers {
                    column.extend(std::iter::repeat_n(
                        block(&registry, &l.block)?,
                        l.height as usize,
                    ));
                }
                column.resize(ty.height as usize, air);
                (
                    Engine::Flat(column),
                    Source::Fixed(key(&settings.biome)?),
                    settings.features,
                )
            }
            ChunkGenerator::Debug => (
                Engine::Debug(block(&registry, "minecraft:barrier")?),
                Source::Fixed("minecraft:plains".into()),
                false,
            ),
            ChunkGenerator::Noise {
                settings,
                biome_source,
            } => {
                let k = key(settings)?;
                let source = source(biome_source, &pack, &registry)?;
                let engine = if let Some(s) = pack.noise_settings.get(&k) {
                    bounds.sea_level = s.sea_level;
                    let mut compiler = pack.compiler(seed, s.legacy_random_source);
                    let router = router(&mut compiler, s)?;
                    for id in pack.noises.keys() {
                        noises.insert(
                            id.clone(),
                            compiler
                                .noise(&NoiseHolder::Reference(id.clone()))
                                .map_err(invalid)?,
                        );
                    }
                    Engine::Noise {
                        router: Box::new(router),
                        settings: Box::new(s.clone()),
                        solid: state(&registry, &s.default_block)?,
                        fluid: state(&registry, &s.default_fluid)?,
                    }
                } else {
                    let preset = match k.as_str() {
                        "minecraft:nether" => BiomePreset::Nether,
                        "minecraft:end" => BiomePreset::End,
                        "minecraft:overworld" => BiomePreset::Overworld,
                        "minecraft:amplified" => BiomePreset::Amplified,
                        "minecraft:large_biomes" => BiomePreset::LargeBiomes,
                        _ => return Err(invalid(format!("missing terrain program {k}"))),
                    };
                    let terrain = Terrain::load(resolve(VANILLA_TERRAIN))?.sampler(preset, seed);
                    bounds.sea_level = terrain.settings().sea_level;
                    Engine::Vanilla(Box::new(SurfaceSampler::new(terrain, &registry)?))
                };
                (engine, source, true)
            }
        };
        let climate_preset = match source {
            Source::Preset(preset) => Some(preset),
            Source::End if matches!(engine, Engine::Vanilla(_)) => Some(BiomePreset::End),
            _ => None,
        };
        let climate = if climate_preset.is_some() {
            Some(Climate::load(resolve(VANILLA_CLIMATE), &registry)?)
        } else {
            None
        };
        let islands = matches!(source, Source::End).then(|| EndIslands::new(seed));
        Ok(Self {
            id: name,
            dimension_type: ty,
            dimension_type_key: key(&dim.dimension_type)?,
            pack,
            seed,
            registry,
            bounds,
            air,
            source,
            engine,
            climate,
            climate_noise: climate_preset.map(|preset| OwnedClimateSampler::new(preset, seed)),
            islands,
            noises,
            decorate,
            flat_bedrock: Default::default(),
            staged: std::sync::OnceLock::new(),
        })
    }

    pub(in crate::generation) fn set_flat_bedrock(&self, enabled: bool) {
        self.flat_bedrock
            .store(enabled, std::sync::atomic::Ordering::Relaxed);
        if let Engine::Vanilla(sampler) = &self.engine {
            sampler.set_flat_bedrock(enabled);
        }
    }

    pub(super) fn staged_preset(&self) -> Option<BiomePreset> {
        let Engine::Vanilla(sampler) = &self.engine else {
            return None;
        };
        let registered = |id: &str| self.registry.id(BIOME, id).is_some();
        let bound = match &self.source {
            Source::Fixed(id) => registered(id),
            Source::Checker(ids, _) => ids.iter().all(|id| registered(id)),
            Source::Multi(ids) => ids.iter().all(|(id, _)| registered(id)),
            _ => true,
        };
        let preset = sampler.inner().preset();
        let range = builtin_dimension(preset).build_range();
        (bound && range.start == self.bounds.min_y && range.end - range.start == self.bounds.height)
            .then_some(preset)
    }

    pub(in crate::generation) fn uses_noise(&self) -> bool {
        matches!(self.engine, Engine::Noise { .. } | Engine::Vanilla(_))
    }

    fn staged_generator(&self) -> io::Result<Option<&Generator>> {
        let Some(preset) = self.staged_preset() else {
            return Ok(None);
        };
        self.staged
            .get_or_init(|| {
                let custom = Self::new(
                    self.pack.clone(),
                    &self.id,
                    self.seed,
                    self.registry.clone(),
                )?;
                let generator = Generator::load(self.registry.clone(), preset, self.seed)?
                    .bind_custom(custom)?;
                if generator.dimension() == BuiltinDimension::Overworld {
                    generator.fresh_preview(true)
                } else {
                    generator.dimension_profile(true)
                }
            })
            .as_ref()
            .map(Some)
            .map_err(|error| io::Error::new(error.kind(), error.to_string()))
    }

    pub(in crate::generation) fn staged_biomes<'a>(
        &'a self,
        mut fallback: ClimateSampler<'a>,
    ) -> ClimateSampler<'a> {
        match &self.source {
            Source::Preset(_) | Source::End => self
                .climate_noise
                .as_ref()
                .unwrap()
                .bind(self.climate.as_ref().unwrap()),
            Source::Fixed(id) => {
                fallback.fixed = self.registry.id(BIOME, id);
                fallback
            }
            _ => {
                fallback.custom = Some(self);
                fallback
            }
        }
    }

    pub(in crate::generation) fn source_biomes(&self) -> Vec<String> {
        let names: Vec<&str> = match &self.source {
            Source::Fixed(name) => vec![name],
            Source::Checker(names, _) => names.iter().map(String::as_str).collect(),
            Source::Multi(entries) => entries.iter().map(|(name, _)| name.as_str()).collect(),
            Source::Preset(preset) => self.climate.as_ref().unwrap().sampler(*preset, self.seed)
                .possible_biomes().into_iter().filter_map(|id| self.registry.name(BIOME, id)).collect(),
            Source::End => vec![
                "minecraft:the_end", "minecraft:end_highlands", "minecraft:end_midlands",
                "minecraft:small_end_islands", "minecraft:end_barrens",
            ],
        };
        names.into_iter().collect::<std::collections::BTreeSet<_>>()
            .into_iter().map(str::to_owned).collect()
    }

    pub fn biome(&self, [x, y, z]: [i32; 3]) -> &str {
        let point = || {
            if let Engine::Noise { router, .. } = &self.engine {
                let mut cx = SamplerContext::default();
                TargetPoint::new(std::array::from_fn(|i| {
                    router.climate[i].sample_value(&mut cx, [x & !3, y & !3, z & !3])
                }))
            } else {
                TargetPoint::new([0.; 6])
            }
        };
        match &self.source {
            Source::Fixed(k) => k,
            Source::Checker(ids, shift) => {
                &ids[((x >> *shift) + (z >> *shift)).rem_euclid(ids.len() as i32) as usize]
            }
            Source::Preset(preset) => {
                let climate = self.climate.as_ref().unwrap();
                let id = if matches!(self.engine, Engine::Noise { .. }) {
                    let list = if *preset == BiomePreset::Nether {
                        &climate.nether
                    } else {
                        &climate.overworld
                    };
                    list.searcher().find(point())
                } else {
                    self.climate_noise
                        .as_ref()
                        .unwrap()
                        .bind(climate)
                        .resolver()
                        .biome_quart([x >> 2, y >> 2, z >> 2])
                };
                self.registry.name(BIOME, id).unwrap()
            }
            Source::Multi(entries) => {
                let target = point();
                entries
                    .iter()
                    .min_by_key(|(_, params)| {
                        params
                            .0
                            .iter()
                            .map(|(key, p)| {
                                let val = match key.as_str() {
                                    "minecraft:temperature" => target.0[0],
                                    "minecraft:humidity" | "minecraft:vegetation" => target.0[1],
                                    "minecraft:continentalness" | "minecraft:continents" => {
                                        target.0[2]
                                    }
                                    "minecraft:erosion" => target.0[3],
                                    "minecraft:depth" => target.0[4],
                                    "minecraft:weirdness" | "minecraft:ridges" => target.0[5],
                                    _ => 0,
                                };
                                i128::from(p.distance(val)).pow(2)
                            })
                            .sum::<i128>()
                    })
                    .unwrap()
                    .0
                    .as_str()
            }
            Source::End => {
                let (cx, cz) = (x >> 4, z >> 4);
                if i64::from(cx).pow(2) + i64::from(cz).pow(2) <= 4096 {
                    return "minecraft:the_end";
                }
                let erosion = self
                    .islands
                    .as_ref()
                    .unwrap()
                    .erosion((x & !15) + 8, (z & !15) + 8);
                if erosion > 0.25 {
                    "minecraft:end_highlands"
                } else if erosion >= -0.0625 {
                    "minecraft:end_midlands"
                } else if erosion < -0.21875 {
                    "minecraft:small_end_islands"
                } else {
                    "minecraft:end_barrens"
                }
            }
        }
    }

    pub(crate) fn flat(&self) -> bool {
        matches!(self.engine, Engine::Flat(_))
    }

    pub(crate) fn sea_level(&self) -> i32 {
        match &self.engine {
            Engine::Noise { settings, .. } => settings.sea_level,
            Engine::Vanilla(sampler) => builtin_dimension(sampler.inner().preset()).sea_level(),
            _ => 0,
        }
    }

    pub fn generate(&self, pos: ChunkPos) -> io::Result<ChunkData> {
        self.generate_with_blending(pos, None)
    }

    pub fn generate_with_blending(
        &self,
        pos: ChunkPos,
        blender: Option<&Blender>,
    ) -> io::Result<ChunkData> {
        if let Some(generator) = self.staged_generator()? {
            let mut chunk = generator.generate_with_blending(pos, blender)?;
            chunk
                .prepare_preview(generator.stage())
                .map_err(io::Error::other)?;
            let maps = self.live_heightmaps(|[x, y, z]| {
                chunk
                    .block(pos.x * 16 + x, y, pos.z * 16 + z)
                    .and_then(|block| self.registry.block_id(block))
                    .unwrap_or(self.air)
            });
            let mut nbt = chunk.into_nbt();
            nbt.remove("rustolia:terrain");
            nbt.insert("Heightmaps", crate::nbt::Tag::Compound(maps));
            return ChunkData::from_nbt(nbt).map_err(io::Error::other);
        }
        self.build(pos, None, blender.filter(|b| !b.is_empty()))
    }

    pub(in crate::generation) fn generate_preview(
        &self,
        pos: ChunkPos,
        stage: &str,
    ) -> io::Result<ChunkData> {
        self.build(pos, Some(stage), None)
    }

    pub(in crate::generation) fn generate_preview_with_blending(
        &self,
        pos: ChunkPos,
        stage: &str,
        blender: &Blender,
    ) -> io::Result<ChunkData> {
        self.build(pos, Some(stage), Some(blender))
    }

    fn build(
        &self,
        pos: ChunkPos,
        stage: Option<&str>,
        blender: Option<&Blender>,
    ) -> io::Result<ChunkData> {
        Generator::validate(pos)?;
        let (x, z) = (pos.x * 16, pos.z * 16);
        let min = self.bounds.min_y;
        let h = self.bounds.height as usize;
        let mut states = vec![self.air; 256 * h];
        let mut biomes = vec![[0; 64]; h / 16];
        let mut missing = Vec::new();
        let blended_biome = |quart| {
            blender
                .and_then(|b| b.blend_biome(quart))
                .and_then(|name| self.registry.id(BIOME, name))
        };
        let preset = if let (Engine::Vanilla(_), Source::Preset(p)) = (&self.engine, &self.source) {
            Some(self.climate.as_ref().unwrap().sampler(*p, self.seed))
        } else {
            None
        };
        if let Some(climate) = &preset {
            climate
                .resolver()
                .fill_chunk(pos.x, pos.z, min / 16, &mut biomes);
            if let Some(blender) = blender {
                blender.blend_quart_biomes([pos.x, pos.z], min / 16, &mut biomes, &self.registry);
            }
        } else {
            for (i, section) in biomes.iter_mut().enumerate() {
                for (j, cell) in section.iter_mut().enumerate() {
                    let j = j as i32;
                    let p = [
                        x + 4 * (j & 3),
                        min + i as i32 * 16 + (j >> 4) * 4,
                        z + (j & 12),
                    ];
                    if let Some(old) = blended_biome(p.map(|v| v >> 2)) {
                        *cell = old;
                    } else {
                        let name = self.biome(p);
                        if let Some(n) = self.registry.id(BIOME, name) {
                            *cell = n
                        } else {
                            missing.push((p, name));
                        }
                    }
                }
            }
        }
        match &self.engine {
            Engine::Flat(column) => {
                for out in states.chunks_mut(h) {
                    out.copy_from_slice(column)
                }
            }
            Engine::Debug(barrier) => {
                let size = self.registry.block_states().len();
                let width = (size as f64).sqrt().ceil() as usize;
                for (i, col) in states.chunks_mut(h).enumerate() {
                    let (x, z) = (x + (i % 16) as i32, z + (i / 16) as i32);
                    if let Some(slot) = col.get_mut((60 - min) as usize) {
                        *slot = *barrier
                    }
                    if x > 0
                        && z > 0
                        && x % 2 == 1
                        && z % 2 == 1
                        && (x as usize / 2) < width
                        && let Some(slot) = col.get_mut((70 - min) as usize)
                    {
                        let index = z as usize / 2 * width + x as usize / 2;
                        if index < size {
                            *slot = index as u32
                        }
                    }
                }
            }
            Engine::Vanilla(s) => {
                let mut resolver = preset.as_ref().map(|c| c.resolver());
                let base = s.chunk_with_quarts_and_blending(
                    pos.x,
                    pos.z,
                    |q| {
                        let id = if let Some(climate) = &mut resolver {
                            climate.biome_quart(q)
                        } else {
                            self.registry
                                .id(BIOME, self.biome(q.map(|v| v * 4)))
                                .unwrap_or(0)
                        };
                        blended_biome(q).unwrap_or(id)
                    },
                    blender,
                )?;
                let b = s.settings();
                for (out, input) in states.chunks_mut(h).zip(base.states.chunks(b.height)) {
                    for (i, slot) in out.iter_mut().enumerate() {
                        if let Some(v) = input.get((min + i as i32 - b.min_y) as usize) {
                            *slot = *v
                        }
                    }
                }
            }
            Engine::Noise {
                settings,
                router,
                solid,
                fluid,
            } => {
                let volume = DensityVolume::new([16, h, 16], [x, min, z], [1; 3]).unwrap();
                let mut cx = SamplerContext::default();
                if let Some(blender) = blender {
                    cx.install_blending(Arc::new(blender.clone()), volume);
                }
                let mut density = cx.acquire_buffer(volume);
                router.density.sample_volume(&mut cx, &mut density, volume);
                let mut water_cx = SamplerContext::default();
                let mut aquifer = router
                    .aquifers
                    .as_ref()
                    .filter(|_| settings.aquifers_enabled)
                    .map(|samplers| {
                        let factory = XoroshiroRandomSource::new(self.seed)
                            .fork_positional()
                            .from_hash_of("minecraft:aquifer")
                            .fork_positional();
                        NoiseBasedAquifer::new(
                            samplers.clone(),
                            &mut water_cx,
                            factory,
                            volume,
                            settings.fluid_picker(),
                        )
                    });
                let mut env =
                    MaterialRuleContext::new(self.bounds, volume, cx, self, router.surface.clone());
                let mut compiler = self.pack.compiler(self.seed, settings.legacy_random_source);
                let mut rule = settings
                    .material_rule
                    .compile(&self.pack.materials, &mut compiler, &mut env)
                    .map_err(|e| invalid(format!("material rule {e:?}")))?;
                let mut cache = Vec::<(Value, u32)>::new();
                let mut depths = vec![0; h];
                for (i, col) in states.chunks_mut(h).enumerate() {
                    let (bx, bz) = (x + (i % 16) as i32, z + (i / 16) as i32);
                    env.update_xz(bx, bz, 0, 0);
                    let mut below = 0;
                    for (j, d) in depths.iter_mut().enumerate() {
                        let y = min + j as i32;
                        let inside = (settings.noise.min_y
                            ..settings.noise.min_y + settings.noise.height)
                            .contains(&y);
                        let value = density.get(i * h + j);
                        let is_stone = if !inside {
                            false
                        } else if let Some(a) = &mut aquifer {
                            if let Some(b) = a.compute_substance([bx, y, bz], f64::from(value)) {
                                col[j] = state(&self.registry, &b)?;
                                false
                            } else {
                                true
                            }
                        } else if value > 0. {
                            true
                        } else {
                            if y < settings.sea_level {
                                col[j] = *fluid
                            }
                            false
                        };
                        below = if is_stone { below + 1 } else { 0 };
                        *d = below;
                    }
                    let (mut above, mut water) = (0, i32::MIN);
                    for j in (0..h).rev() {
                        let y = min + j as i32;
                        if depths[j] == 0 {
                            above = 0;
                            if col[j] == self.air {
                                water = i32::MIN
                            } else if water == i32::MIN {
                                water = y + 1
                            }
                            continue;
                        }
                        above += 1;
                        env.update_y(above, depths[j], water, y);
                        col[j] = if let Some(v) = rule.try_apply(&mut env, [bx, y, bz]) {
                            if let Some((_, n)) = cache.iter().find(|(value, _)| value == &v) {
                                *n
                            } else {
                                let n = state(&self.registry, &decode::<Block>(&v)?.0)?;
                                cache.push((v, n));
                                n
                            }
                        } else {
                            *solid
                        };
                    }
                }
            }
        }
        if self.decorate {
            features::place(self, [x, min, z], &mut states, &biomes, |_| false)?
        }
        let updates: Vec<_> = states
            .iter()
            .map(|n| {
                self.registry
                    .block_metadata(*n)
                    .is_some_and(|m| m.has_fluid)
            })
            .collect();
        let mut chunk =
            ChunkData::from_noise(pos, min / 16, &states, &updates, &biomes, &self.registry)
                .map_err(io::Error::other)?;
        for ([x, y, z], name) in missing {
            chunk.set_biome(x, y, z, name).map_err(io::Error::other)?;
        }
        let mut nbt = chunk.into_nbt();
        if let Some(stage) = stage {
            nbt.insert("rustolia:terrain", crate::nbt::Tag::String(stage.into()));
            return ChunkData::from_nbt(nbt).map_err(io::Error::other);
        }
        nbt.remove("rustolia:terrain");
        let maps = self
            .live_heightmaps(|[x, y, z]| states[(z * 16 + x) as usize * h + (y - min) as usize]);
        nbt.insert("Heightmaps", crate::nbt::Tag::Compound(maps));
        nbt.insert("Status", crate::nbt::Tag::String("minecraft:full".into()));
        ChunkData::from_nbt(nbt).map_err(io::Error::other)
    }

    fn live_heightmaps(&self, state: impl Fn([i32; 3]) -> u32) -> crate::nbt::Compound {
        let min = self.bounds.min_y;
        let mut maps = crate::nbt::Compound::new();
        for kind in LIVE_TYPES {
            let mut map = Heightmap::new(kind, min, self.bounds.height);
            map.prime(min + self.bounds.height - 16, |kind, pos| {
                let m = self.registry.block_metadata(state(pos)).unwrap();
                Opacity {
                    non_air: !m.is_air,
                    fluid: m.has_fluid,
                    blocks_motion: m.blocks_motion,
                    blocks_motion_no_leaves: m.blocks_motion_no_leaves,
                }
                .matches(kind)
            });
            maps.insert(
                kind.name(),
                crate::nbt::Tag::LongArray(map.raw_data().iter().map(|&n| n as i64).collect()),
            );
        }
        maps
    }
}

impl QuartBiomeSource for CustomGenerator {
    fn quart_biome(&self, quart: [i32; 3]) -> u32 {
        self.registry
            .id(BIOME, self.biome(quart.map(|axis| axis * 4)))
            .expect("staged biomes are registered")
    }
}

impl MaterialEnvironment for CustomGenerator {
    fn flat_bedrock(&self) -> bool {
        self.flat_bedrock.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn ore_veins_enabled(&self) -> bool {
        matches!(&self.engine,Engine::Noise{settings,..} if settings.ore_veins_enabled)
    }
    fn surface_depth(&self, x: i32, z: i32) -> i32 {
        (self.noise("minecraft:surface", [x, 0, z]) * 2.75
            + 3.
            + self.positional_random("minecraft:surface", [x, 0, z], 0) as f64 * 0.25)
            as i32
    }
    fn surface_secondary(&self, x: i32, z: i32) -> f64 {
        self.noise("minecraft:surface_secondary", [x, 0, z])
    }
    fn biome(&self, pos: [i32; 3]) -> String {
        CustomGenerator::biome(self, pos).to_owned()
    }
    fn cold_enough_to_snow(&self, biome: &str, mut pos: [i32; 3], sea_level: i32) -> bool {
        let vanilla = R::Biome.key(biome).ok().and_then(|k| BASE.get(&k));
        let temperature = self
            .pack
            .biomes
            .get(biome)
            .map(|b| b.temperature)
            .or_else(|| vanilla?.get("temperature")?.as_f64().map(|v| v as f32));
        pos[1] = pos[1].saturating_sub(sea_level).saturating_add(63);
        temperature.is_some_and(|t| {
            !crate::terrain::warm_enough_to_rain(
                pos,
                t,
                vanilla.is_some_and(|v| v["temperature_modifier"] == "frozen"),
            )
        })
    }
    fn noise(&self, id: &str, [x, y, z]: [i32; 3]) -> f64 {
        self.noises
            .get(id)
            .map_or(0., |n| n.get(x as f64, y as f64, z as f64) as f64)
    }
    fn positional_random(&self, id: &str, [x, y, z]: [i32; 3], draw: usize) -> f32 {
        let mut rng = XoroshiroRandomSource::new(self.seed)
            .fork_positional()
            .from_hash_of(id)
            .fork_positional()
            .at(x, y, z);
        for _ in 0..draw {
            rng.next_float();
        }
        rng.next_float()
    }
    fn band(&self, _: [i32; 3]) -> Value {
        json!("minecraft:terracotta")
    }
}
