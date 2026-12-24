//! Resolve pack holders once, then bind immutable samplers to each world seed.
use super::{
    ChunkData, ChunkPos, Generator, RegistrySnapshot, SurfaceSampler, Terrain,
    VANILLA_TERRAIN, resolve,
};
use crate::{
    data_worldgen_loot::{self as data, Registries, Registry as R},
    datapack::DataPackOverlay,
    registry::BlockState,
    worldgen_core::{
        settings::{ChunkGenerator, NoiseGeneratorSettings, NoiseSettings},
        structures::StructureSettings,
    },
    worldgen_density::{
        CompileContext, DensityFunction, DensityFunctionCompiler,
        material::MaterialRegistry,
        presets::{LevelStem, WorldPresets},
        synth::NoiseParameters,
    },
    worldgen_placement::{FeatureHolder, GenerationHeight, PlacedFeatureHolder},
    worldgen_templates::{
        TemplateCodec, pools::StructureTemplatePool, processors::StructureProcessorList,
    },
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io,
    sync::{Arc, LazyLock},
};

mod features;
mod holders;
mod runtime;
pub use runtime::CustomGenerator;

type Entries<T> = BTreeMap<String, T>;
pub type CustomDimension = LevelStem;

#[derive(Clone, Debug, Deserialize)]
pub struct CustomDimensionType {
    pub min_y: i32,
    pub height: i32,
    pub logical_height: i32,
    pub coordinate_scale: f64,
    #[serde(default)]
    pub has_skylight: bool,
    #[serde(default)]
    pub has_ceiling: bool,
    #[serde(default)]
    pub ultrawarm: bool,
    #[serde(default)]
    pub natural: bool,
    #[serde(default)]
    pub ambient_light: f32,
    #[serde(default)]
    pub effects: Option<String>,
    #[serde(default)]
    pub infiniburn: Option<String>,
    #[serde(default)]
    pub monster_spawn_block_light_limit: u8,
    #[serde(default)]
    pub monster_spawn_light_level: Value,
    #[serde(flatten)]
    pub attributes: Entries<Value>,
}

#[derive(Debug, Deserialize)]
pub struct CustomBiome {
    pub temperature: f32,
    pub downfall: f32,
    pub has_precipitation: bool,
    #[serde(default)]
    pub carvers: Vec<String>,
    #[serde(default)]
    pub features: Vec<Vec<String>>,
}

#[derive(Deserialize)]
pub struct Structure {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(flatten)]
    pub settings: StructureSettings,
    #[serde(flatten)]
    pub config: Entries<Value>,
}
#[derive(Deserialize)]
pub struct StructureSet {
    pub structures: Vec<WeightedStructure>,
    pub placement: Value,
}
#[derive(Deserialize)]
pub struct WeightedStructure {
    pub structure: String,
    pub weight: u32,
}

#[derive(Default)]
pub struct DataPackWorldgen {
    pub dimension_types: Entries<CustomDimensionType>,
    pub dimensions: Entries<CustomDimension>,
    pub biomes: Entries<CustomBiome>,
    pub noise_settings: Entries<NoiseGeneratorSettings>,
    pub noises: HashMap<String, NoiseParameters>,
    pub densities: HashMap<String, DensityFunction>,
    pub configured_features: Entries<FeatureHolder>,
    pub placed_features: Entries<PlacedFeatureHolder>,
    inherited_feature_overrides: Entries<Vec<Vec<String>>>,
    replaced_placed_features: HashSet<String>,
    pub structures: Entries<Structure>,
    pub structure_sets: Entries<StructureSet>,
    pub template_pools: Entries<StructureTemplatePool>,
    pub processor_lists: Entries<StructureProcessorList>,
    materials: MaterialRegistry,
}

fn invalid(e: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e.to_string())
}
fn id(s: &str) -> io::Result<String> {
    Ok(data::Identifier::parse(s).map_err(invalid)?.to_string())
}
fn key(v: &Value) -> io::Result<String> {
    id(v.as_str()
        .ok_or_else(|| invalid("expected holder identifier"))?)
}
fn decode<T: DeserializeOwned>(v: &Value) -> io::Result<T> {
    serde_json::from_value(v.clone()).map_err(invalid)
}
fn state(reg: &RegistrySnapshot, b: &BlockState) -> io::Result<u32> {
    let state = if b.properties.is_empty() {
        reg.default_block_state(&b.name)
    } else {
        reg.block_state_id(&b.name, &b.pairs().collect::<Vec<_>>())
    };
    state.ok_or_else(|| invalid(format!("unknown block state {b:?}")))
}
#[derive(Deserialize)]
struct Block(#[serde(with = "crate::worldgen_core::block_codec")] BlockState);

fn dimension_type(v: &Value) -> io::Result<CustomDimensionType> {
    let mut v = v.clone();
    let mut d: CustomDimensionType = {
        let height = v["height"].clone();
        let fields = v
            .as_object_mut()
            .ok_or_else(|| invalid("expected dimension type"))?;
        fields.entry("logical_height").or_insert(height);
        fields.entry("coordinate_scale").or_insert(json!(1));
        decode(&v)?
    };
    NoiseSettings::new(d.min_y, d.height).map_err(invalid)?;
    if d.height == 0
        || !(0..=d.height).contains(&d.logical_height)
        || !(0.00001..=30000000.).contains(&d.coordinate_scale)
        || !(0.0..=1.0).contains(&d.ambient_light)
        || d.monster_spawn_block_light_limit > 15
    {
        return Err(invalid("invalid dimension height, scale or lighting"));
    }
    if !d.monster_spawn_light_level.is_null() {
        let value = &d.monster_spawn_light_level;
        let (min, max) = if value.is_object() {
            (
                value["min_inclusive"].as_i64(),
                value["max_inclusive"].as_i64(),
            )
        } else {
            (value.as_i64(), value.as_i64())
        };
        if !matches!((min,max),(Some(a),Some(b)) if a>=0 && a<=b && b<=15) {
            return Err(invalid("invalid monster spawn light level"));
        }
    } else {
        d.monster_spawn_light_level = json!(0)
    }
    Ok(d)
}

fn noise(v: &Value) -> io::Result<NoiseParameters> {
    let params: NoiseParameters =
        if let Some(octave) = v.get("firstOctave").or_else(|| v.get("first_octave")) {
            let amps: Vec<f64> = decode(&v["amplitudes"])?;
            let parity =
                data::worldgen::NoiseParameters::parity(decode(octave)?, &amps).map_err(invalid)?;
            decode(&serde_json::to_value(parity)?)?
        } else {
            decode(v)?
        };
    params
        .build()
        .map_err(|e| invalid(format!("invalid noise {e:?}")))?;
    Ok(params)
}

fn settings(v: &Value, reg: &RegistrySnapshot) -> io::Result<NoiseGeneratorSettings> {
    let mut v = v.clone();
    let fields = v
        .as_object_mut()
        .ok_or_else(|| invalid("expected noise settings"))?;
    if let Some(rule) = fields.remove("surface_rule") {
        fields.entry("material_rule").or_insert(rule);
    }
    fields
        .entry("material_rule")
        .or_insert(json!({"type":"minecraft:sequence","sequence":[]}));
    fields.entry("spawn_target").or_insert(json!([]));
    let default_aquifers = fields.contains_key("aquifers");
    fields
        .entry("aquifers_enabled")
        .or_insert(json!(default_aquifers));
    for flag in ["legacy_random_source", "disable_mob_generation"] {
        if !fields.entry(flag).or_insert(json!(false)).is_boolean() {
            return Err(invalid(format!("expected boolean {flag}")));
        }
    }
    let router = v["noise_router"]
        .as_object_mut()
        .ok_or_else(|| invalid("missing noise_router"))?;
    for field in [
        "temperature",
        "vegetation",
        "continents",
        "erosion",
        "depth",
        "ridges",
        "chunk_surface_level",
    ] {
        router.entry(field).or_insert(json!(0));
    }
    if v["aquifers_enabled"] == true && v.get("aquifers").is_none() {
        let r = &v["noise_router"];
        let field = |k: &str, fallback: Value| r.get(k).cloned().unwrap_or(fallback);
        let aquifers = json!({
            "barrier":field("barrier",json!(0)),
            "fluid_level_floodedness":field("fluid_level_floodedness",json!(1)),
            "fluid_level_spread":field("fluid_level_spread",json!(0)),
            "lava":field("lava",json!(0)),
            "exclusion":field("exclusion",json!(0)),
            "surface_level":r["chunk_surface_level"]
        });
        v["aquifers"] = aquifers;
    }
    let settings: NoiseGeneratorSettings = decode(&v)?;
    if settings.noise.height == 0 {
        return Err(invalid("noise height must be positive"));
    }
    state(reg, &settings.default_block)?;
    state(reg, &settings.default_fluid)?;
    Ok(settings)
}

static BASE: LazyLock<Registries> =
    LazyLock::new(|| data::worldgen::vanilla().expect("embedded worldgen catalog"));

impl DataPackWorldgen {
    pub(super) fn configure_surface(&self, registry: &RegistrySnapshot, sampler: &mut SurfaceSampler) -> io::Result<()> {
        for (name, biome) in &self.biomes {
            if let Some(id) = registry.id("minecraft:worldgen/biome", name) {
                sampler.set_biome_carvers(id, &biome.carvers)?;
            }
        }
        Ok(())
    }

    pub(in crate::generation) fn configure_decoration(
        &self,
        registry: &RegistrySnapshot,
        decorator: &mut crate::terrain::TerrainDecorator,
    ) {
        decorator.update_feature_biomes(|feature, biome, inherited| {
            if self.replaced_placed_features.contains(feature) {
                return false;
            }
            let Some(biome) = registry.name("minecraft:worldgen/biome", biome as u32) else {
                return inherited;
            };
            self.biomes.get(biome).map_or(inherited, |biome| {
                biome.features.iter().flatten().any(|name| name == feature)
            })
        });
    }

    pub(super) fn decorate_staged(
        &self,
        generator: &Generator,
        pos: ChunkPos,
        volume: &mut crate::terrain::CarvedVolume,
        native: impl Fn(&str) -> bool,
    ) -> io::Result<()> {
        features::decorate(generator, self, pos, volume, native)
    }

    pub fn from_overlay(
        overlay: &DataPackOverlay,
        registry: &RegistrySnapshot,
    ) -> io::Result<Self> {
        // Keep vanilla-only servers on the existing generation path.
        if !R::WORLDGEN.into_iter().any(|kind| {
            !overlay
                .registry_entries(&format!("minecraft:{}", kind.path()), |_| false)
                .is_empty()
        }) {
            return Ok(Self::default());
        }
        let patch = BASE.worldgen_overlay(overlay).map_err(invalid)?;
        let mut result = Self::default();
        for (registry_id, name, v) in patch.iter() {
            let name = name.to_string();
            let kind = R::WORLDGEN
                .into_iter()
                .find(|k| k.path() == registry_id.path())
                .unwrap();
            result
                .insert(kind, &name, v, registry)
                .map_err(|e| invalid(format!("{registry_id}/{name}: {e}")))?;
        }
        for kind in [
            R::DimensionType,
            R::Noise,
            R::MaterialCondition,
            R::MaterialRule,
        ] {
            for def in data::definitions(data::Pack::Vanilla, kind) {
                let def = def.map_err(invalid)?;
                if patch.get(&def.key).is_none() {
                    result.insert(kind, &def.key.id.to_string(), &def.value, registry)?
                }
            }
        }
        for (name, mut stem) in WorldPresets::create_normal_world_dimensions().dimensions {
            if let ChunkGenerator::Noise { settings, .. } = &mut stem.generator {
                if result.noise_settings.contains_key(&name) {
                    *settings = json!(name)
                }
                if result.noise_settings.contains_key(&key(settings)?) {
                    result.dimensions.entry(name).or_insert(stem);
                }
            }
        }
        for dim in result.dimensions.values() {
            if let ChunkGenerator::Noise { settings, .. } = &dim.generator {
                let k = key(settings)?;
                if matches!(k.as_str(), "minecraft:caves" | "minecraft:floating_islands")
                    && !result.noise_settings.contains_key(&k)
                {
                    let builtin = NoiseGeneratorSettings::bootstrap()
                        .remove(k.as_str())
                        .unwrap();
                    result.noise_settings.insert(k, builtin);
                }
            }
        }
        result.check_templates()?;
        result.link_graphs(registry)?;
        result.validate(registry)?;
        Ok(result)
    }

    fn insert(
        &mut self,
        kind: R,
        name: &str,
        v: &Value,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        let name = name.to_owned();
        match kind {
            R::DimensionType => {
                self.dimension_types.insert(name, dimension_type(v)?);
            }
            R::Dimension => {
                self.dimensions.insert(name, decode(v)?);
            }
            R::Noise => {
                self.noises.insert(name, noise(v)?);
            }
            R::DensityFunction => {
                self.densities.insert(name, decode(v)?);
            }
            R::NoiseSettings => {
                self.noise_settings.insert(name, settings(v, registry)?);
            }
            R::MaterialRule => {
                self.materials.rules.insert(name, decode(v)?);
            }
            R::MaterialCondition => {
                self.materials.conditions.insert(name, decode(v)?);
            }
            R::Biome => {
                let mut b: CustomBiome = decode(v)?;
                if b.features.len() > 11 || !b.temperature.is_finite() || !b.downfall.is_finite() {
                    return Err(invalid("invalid climate or feature steps"));
                }
                for carver in &mut b.carvers {
                    *carver = id(carver)?;
                    if BASE.get(&R::Carver.key(carver).map_err(invalid)?).is_none() {
                        return Err(invalid(format!("missing carver {carver}")));
                    }
                }
                b.features.resize_with(11, Vec::new);
                for feature in b.features.iter_mut().flatten() {
                    *feature = id(feature)?
                }
                self.biomes.insert(name, b);
            }
            R::ConfiguredFeature | R::Feature => {
                let holder = FeatureHolder::from_json_with(v, &crate::components::NbtValues)?;
                features::validate(&holder, registry)?;
                self.configured_features.insert(name, holder);
            }
            R::PlacedFeature => {
                self.placed_features
                    .insert(name, PlacedFeatureHolder::from_json(v)?);
            }
            R::TemplatePool => {
                self.template_pools
                    .insert(name, StructureTemplatePool::from_json(v)?);
            }
            R::ProcessorList => {
                self.processor_lists
                    .insert(name, StructureProcessorList::from_json(v)?);
            }
            R::Structure => {
                let s: Structure = decode(v)?;
                id(&s.kind)?;
                self.structures.insert(name, s);
            }
            R::StructureSet => {
                let mut s: StructureSet = decode(v)?;
                for entry in &mut s.structures {
                    entry.structure = id(&entry.structure)?;
                }
                s.placement["type"] = json!(key(&s.placement["type"])?);
                let p = &s.placement;
                match key(&p["type"])?.as_str() {
                    "minecraft:random_spread" => {
                        let spacing: i32 = decode(&p["spacing"])?;
                        let separation: i32 = decode(&p["separation"])?;
                        if separation < 0 || spacing <= separation || spacing > 4096 {
                            return Err(invalid("require 4096 >= spacing > separation >= 0"));
                        }
                    }
                    "minecraft:concentric_rings" => {
                        for field in ["distance", "spread", "count"] {
                            if decode::<u32>(&p[field])? == 0 {
                                return Err(invalid(field));
                            }
                        }
                    }
                    _ => return Err(invalid("unknown structure placement")),
                }
                if s.structures.is_empty() || s.structures.iter().any(|e| e.weight == 0) {
                    return Err(invalid("expected positively weighted structures"));
                }
                self.structure_sets.insert(name, s);
            }
            _ => {}
        }
        Ok(())
    }

    fn compiler(&self, seed: i64, legacy_random: bool) -> DensityFunctionCompiler {
        DensityFunctionCompiler::new(CompileContext {
            seed,
            legacy_random,
            densities: self.densities.clone(),
            noises: self.noises.clone(),
        })
    }

    fn validate(&mut self, reg: &RegistrySnapshot) -> io::Result<()> {
        let mut compiler = self.compiler(0, false);
        for name in self.densities.keys() {
            compiler
                .get_sampler(&DensityFunction::Reference(name.clone()))
                .map_err(|e| invalid(format!("density_function/{name}: {e}")))?;
        }
        for (name, s) in &self.noise_settings {
            for f in &s.debug_functions {
                compiler
                    .get_sampler(&f.function)
                    .map_err(|e| invalid(format!("noise_settings/{name}: {e}")))?;
            }
            runtime::router(&mut compiler, s)
                .map_err(|e| invalid(format!("noise_settings/{name}: {e}")))?;
        }
        for (name, dim) in &self.dimensions {
            let ty = key(&dim.dimension_type)?;
            let t = self
                .dimension_types
                .get(&ty)
                .ok_or_else(|| invalid(format!("dimension/{name}: unknown dimension_type {ty}")))?;
            match &dim.generator {
                ChunkGenerator::Noise {
                    settings,
                    biome_source,
                } => {
                    let k = key(settings)?;
                    if !self.noise_settings.contains_key(&k)
                        && !NoiseGeneratorSettings::KEYS.contains(&k.as_str())
                    {
                        return Err(invalid(format!(
                            "dimension/{name}: missing noise_settings {k}"
                        )));
                    }
                    runtime::source(biome_source, self, reg)?;
                }
                ChunkGenerator::Flat { settings } => {
                    self.check_biome(&key(&settings.biome)?, reg)?;
                    if settings
                        .layers
                        .iter()
                        .map(|l| u64::from(l.height))
                        .sum::<u64>()
                        > t.height as u64
                    {
                        return Err(invalid(format!("{name}: layers exceed dimension height")));
                    }
                    for layer in &settings.layers {
                        block(reg, &layer.block)?;
                    }
                }
                ChunkGenerator::Debug => {}
            }
        }
        for (name, set) in &self.structure_sets {
            for item in &set.structures {
                let k = id(&item.structure)?;
                if !self.structures.contains_key(&k)
                    && BASE.get(&R::Structure.key(&k).map_err(invalid)?).is_none()
                {
                    return Err(invalid(format!("{name}: missing structure {k}")));
                }
            }
        }
        features::check(self, reg)
    }
    fn check_biome(&self, k: &str, reg: &RegistrySnapshot) -> io::Result<()> {
        if !self.biomes.contains_key(k) && reg.id("minecraft:worldgen/biome", k).is_none() {
            return Err(invalid(format!("missing biome {k}")));
        }
        Ok(())
    }
}

fn block(reg: &RegistrySnapshot, name: &str) -> io::Result<u32> {
    reg.default_block_state(name)
        .ok_or_else(|| invalid(format!("unknown block {name}")))
}

impl Generator {
    pub fn from_datapack_dimension(
        pack: &Arc<DataPackWorldgen>,
        dimension_id: &str,
        seed: i64,
        registry: Arc<RegistrySnapshot>,
    ) -> io::Result<CustomGenerator> {
        CustomGenerator::new(pack.clone(), dimension_id, seed, registry)
    }

    /// Bind the primary generator before spawn selection for a generated save.
    pub fn with_world_datapacks(self, root: &std::path::Path) -> io::Result<Self> {
        self.with_initial_world_datapacks(root, None)
    }

    pub(crate) fn with_initial_world_datapacks(
        self,
        root: &std::path::Path,
        initial: Option<&(Vec<String>, Vec<String>)>,
    ) -> io::Result<Self> {
        let summary = crate::level::saved::LevelSummary::read_datapacks(root, root)?;
        let (enabled, disabled, _) = summary.initial_datapacks(initial);
        let overlay = DataPackOverlay::discover(root, enabled, disabled)?.overlay;
        let pack = Arc::new(DataPackWorldgen::from_overlay(&overlay, &self.registry)?);
        self.with_datapack_overrides(&pack)
    }

    pub fn with_datapack_overrides(mut self, pack: &Arc<DataPackWorldgen>) -> io::Result<Self> {
        let name = self.dimension().id();
        if pack.dimensions.contains_key(name) {
            let custom =
                Self::from_datapack_dimension(pack, name, self.seed, self.registry.clone())?;
            let range = self.dimension().build_range();
            if custom.dimension_type.min_y != range.start
                || custom.dimension_type.height != range.end - range.start
            {
                return Err(invalid(format!(
                    "{name}: build range incompatible with built-in save"
                )));
            }
            self = self.bind_custom(custom)?;
        } else if !pack.biomes.is_empty()
            || !pack.inherited_feature_overrides.is_empty()
            || !pack.structure_sets.is_empty()
        {
            // Retain the saved preset, climate source and spawn selection.
            // Stage changes rebuild the catalogs from this same registry view.
            self.bind_registries(pack)?;
            let stage = self.stage;
            self = self.with_stage(stage)?;
        }
        Ok(self)
    }

    pub(super) fn bind_registries(&mut self, pack: &Arc<DataPackWorldgen>) -> io::Result<()> {
        if !pack.biomes.is_empty() {
            pack.configure_surface(&self.registry, &mut self.sampler)?;
            self.common_carvers = None;
        }
        self.registries = Some(pack.clone());
        Ok(())
    }

    pub(crate) fn mount_custom(custom: Arc<CustomGenerator>, structures: bool) -> io::Result<Self> {
        let preset = custom.staged_preset().unwrap_or(super::BiomePreset::Overworld);
        let mut generator = Self::load(custom.registry.clone(), preset, custom.seed)?;
        generator.custom = Some(custom);
        generator.with_stage(if structures { super::Stage::BiomeFeatures } else { super::Stage::Carved })
    }

    pub(crate) fn custom_dimension(&self) -> Option<&CustomGenerator> {
        self.custom.as_deref().filter(|custom| {
            !matches!(custom.id.as_str(), "minecraft:overworld" | "minecraft:the_nether" | "minecraft:the_end")
        })
    }

    fn bind_custom(mut self, custom: CustomGenerator) -> io::Result<Self> {
        self.custom_staged = false;
        if let Some(preset) = custom.staged_preset()
            && runtime::builtin_dimension(preset) == self.dimension()
        {
            if self.custom.is_some() || preset != self.sampler.inner().preset() {
                let terrain = Terrain::load(resolve(VANILLA_TERRAIN))?;
                self.sampler =
                    SurfaceSampler::new(terrain.sampler(preset, self.seed), &self.registry)?;
            }
            self.bind_registries(&custom.pack)?;
            self.common_carvers = None;
            self.custom_staged = true;
        }
        self.custom = Some(Arc::new(custom));
        let stage = self.stage;
        self.with_stage(stage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::climate::BiomePreset;
    use crate::{datapack::tests::write_pack, registry::terrain_registry};

    #[test]
    fn built_in_noise_dimension_override_keeps_carvers_features_and_structure_locate()
    -> io::Result<()> {
        use super::super::{Decoration, Stage};

        let registry = Arc::new(RegistrySnapshot::load(resolve(
            crate::registry::VANILLA_SNAPSHOT,
        ))?);
        let files = overlay(&[(
            "minecraft/dimension/overworld",
            json!({
                "type": "minecraft:overworld",
                "generator": {
                    "type": "minecraft:noise",
                    "settings": "minecraft:overworld",
                    "biome_source": {"type": "minecraft:multi_noise", "preset": "minecraft:overworld"}
                }
            }),
        )]);
        let pack = Arc::new(DataPackWorldgen::from_overlay(&files, &registry)?);
        let load = || Generator::load(Arc::clone(&registry), BiomePreset::Overworld, 0);
        let vanilla = load()?.with_stage(Stage::Treasure)?;
        let custom = load()?
            .with_datapack_overrides(&pack)?
            .with_stage(Stage::Treasure)?;
        assert!(custom.has_structures());
        let Decoration::Structures(_, catalog) = &custom.decoration else {
            unreachable!()
        };
        let plan = custom.structure_plan(catalog);
        let source = (-30..=30)
            .flat_map(|z| (-30..=30).map(move |x| ChunkPos::new(x, z)))
            .find(|&pos| {
                plan.buried_treasure_start(custom.sampler.inner(), pos)
                    .unwrap()
                    .is_some()
            })
            .expect("valid buried treasure");
        let structure = "minecraft:buried_treasure";
        let origin = [source.x * 16, 64, source.z * 16];
        let border = crate::level::WorldBorder::default().at(0);
        assert!(
            custom
                .locate_structure(&[structure], origin, border, false, 0)?
                .is_some()
        );
        let expected = vanilla.generate_on_worker(source)?;
        let actual = custom.generate_on_worker(source)?;
        assert!(actual.structure_start_boxes(structure).is_some());
        assert_eq!(actual.into_nbt(), expected.into_nbt());
        let standalone = Generator::from_datapack_dimension(&pack, "minecraft:overworld", 0, registry)?
            .generate(source)?;
        assert!(*standalone.status() == "minecraft:full");
        assert!(standalone.structure_start_boxes(structure).is_some());
        Ok(())
    }

    #[test]
    fn standalone_structure_set_rebuilds_placement_after_stage_selection() -> io::Result<()> {
        use super::super::{Decoration, Stage};
        let registry = Arc::new(RegistrySnapshot::load(resolve(crate::registry::VANILLA_SNAPSHOT))?);
        let files = overlay(&[("minecraft/worldgen/structure_set/villages", json!({
            "structures": [{"structure":"minecraft:village_plains","weight":7}],
            "placement": {"type":"minecraft:random_spread", "spacing":8,
                "separation":7, "salt":123, "locate_offset":[2,3,4]}
        }))]);
        let pack = Arc::new(DataPackWorldgen::from_overlay(&files, &registry)?);
        assert!(pack.dimensions.is_empty());
        let generator = Generator::load(registry, BiomePreset::Overworld, 42)?
            .with_datapack_overrides(&pack)?.with_stage(Stage::Treasure)?;
        assert!(generator.custom.is_none());
        let Decoration::Structures(_, catalog) = &generator.decoration else { unreachable!() };
        let plan = generator.structure_plan(catalog);
        let set = plan.set("minecraft:villages").unwrap();
        assert_eq!(set.entries.len(), 1);
        assert_eq!(set.entries[0].weight, 7);
        assert_eq!(set.locate_pos(ChunkPos::new(0, 0)), [2, 3, 4]);
        assert_eq!(plan.potential_chunk(&set.name, ChunkPos::new(-1, 15)), Some(ChunkPos::new(-8, 8)));
        Ok(())
    }

    #[test]
    fn standalone_biome_feature_runs_on_the_original_terrain_preset() -> io::Result<()> {
        use super::super::Stage;
        let registry = Arc::new(RegistrySnapshot::load(resolve(crate::registry::VANILLA_SNAPSHOT))?);
        let generator = Generator::load(registry.clone(), BiomePreset::LargeBiomes, 42)?;
        let biome = generator.generated_biome([0, 200, 0])?.to_owned();
        let path = format!("minecraft/worldgen/biome/{}", biome.strip_prefix("minecraft:").unwrap());
        let files = overlay(&[
            (&path, json!({"temperature":0.5, "downfall":0.5, "has_precipitation":true,
                "features":[["demo:marker"]]})),
            ("demo/worldgen/placed_feature/marker", json!({
                "feature":{"type":"minecraft:simple_block","config":{"to_place":{
                    "type":"minecraft:simple_state_provider","state":{"Name":"minecraft:gold_block"}
                }}},
                "placement":[{"type":"minecraft:height_range","height":{
                    "type":"minecraft:constant","value":{"absolute":200}
                }},{"type":"minecraft:biome"}]
            })),
        ]);
        let pack = Arc::new(DataPackWorldgen::from_overlay(&files, &registry)?);
        assert!(pack.dimensions.is_empty());
        let generator = generator.with_datapack_overrides(&pack)?.with_stage(Stage::BiomeFeatures)?;
        assert!(generator.custom.is_none());
        let chunk = generator.generate_on_worker(ChunkPos::new(0, 0))?;
        assert_eq!(chunk.biome(0, 200, 0).unwrap().to_string_lossy(), biome);
        assert!(*chunk.block(0, 200, 0).unwrap().name() == "minecraft:gold_block");
        Ok(())
    }

    #[test]
    fn placed_feature_override_alone_replaces_inherited_placement() -> io::Result<()> {
        use super::super::Stage;
        let registry = Arc::new(RegistrySnapshot::load(resolve(crate::registry::VANILLA_SNAPSHOT))?);
        let files = overlay(&[("minecraft/worldgen/placed_feature/ore_diamond", json!({
            "feature":{"type":"minecraft:simple_block","config":{"to_place":{
                "type":"minecraft:simple_state_provider","state":{"Name":"minecraft:gold_block"}
            }}},
            "placement":[{"type":"minecraft:height_range","height":{
                "type":"minecraft:constant","value":{"absolute":200}
            }},{"type":"minecraft:biome"}]
        }))]);
        let pack = Arc::new(DataPackWorldgen::from_overlay(&files, &registry)?);
        assert!(pack.dimensions.is_empty() && pack.biomes.is_empty());
        let generator = Generator::load(registry, BiomePreset::Overworld, 42)?
            .with_datapack_overrides(&pack)?
            .with_stage(Stage::BiomeFeatures)?;
        let biome = generator.generated_biome([0, 200, 0])?;
        assert!(pack.inherited_feature_overrides.contains_key(biome));
        let chunk = generator.generate_on_worker(ChunkPos::new(0, 0))?;
        assert!(*chunk.block(0, 200, 0).unwrap().name() == "minecraft:gold_block");
        Ok(())
    }

    #[test]
    fn inherited_plains_feature_uses_the_winning_datapack_placement() -> io::Result<()> {
        use super::super::Stage;

        let registry = Arc::new(RegistrySnapshot::load(resolve(crate::registry::VANILLA_SNAPSHOT))?);
        let files = overlay(&[
            ("minecraft/dimension/overworld", json!({
                "type": "minecraft:overworld",
                "generator": {
                    "type": "minecraft:noise",
                    "settings": "minecraft:overworld",
                    "biome_source": {"type": "minecraft:fixed", "biome": "minecraft:plains"}
                }
            })),
            ("demo/worldgen/configured_feature/marker", json!({
                "type": "minecraft:simple_block",
                "config": {"to_place": {"type": "minecraft:simple_state_provider", "state": {"Name": "minecraft:gold_block"}}}
            })),
            ("minecraft/worldgen/placed_feature/ore_diamond", json!({
                "feature": "demo:marker",
                "placement": [
                    {"type": "minecraft:height_range", "height": {"type": "minecraft:constant", "value": {"absolute": 200}}},
                    {"type": "minecraft:biome"}
                ]
            })),
        ]);
        let pack = Arc::new(DataPackWorldgen::from_overlay(&files, &registry)?);
        assert!(pack.biomes.is_empty());
        let generator = Generator::load(registry, BiomePreset::Overworld, 0)?
            .with_datapack_overrides(&pack)?
            .with_stage(Stage::BiomeFeatures)?;
        let chunk = generator.generate_on_worker(ChunkPos::new(0, 0))?;
        assert!(*chunk.biome(0, 200, 0).unwrap() == "minecraft:plains");
        assert!(*chunk.block(0, 200, 0).unwrap().name() == "minecraft:gold_block");
        Ok(())
    }

    fn registry() -> Arc<RegistrySnapshot> {
        Arc::new(terrain_registry(&[
            "minecraft:stone",
            "minecraft:water",
            "minecraft:gold_block",
            "minecraft:dirt",
        ]))
    }
    fn overlay(files: &[(&str, Value)]) -> DataPackOverlay {
        let tmp = tempfile::tempdir().unwrap();
        let entries: Vec<_> = files
            .iter()
            .map(|(k, v)| (format!("{k}.json"), v.to_string()))
            .collect();
        let files: Vec<_> = entries
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        write_pack(tmp.path(), "islands", None, &files).unwrap();
        let load = DataPackOverlay::discover(tmp.path(), &[], &[]).unwrap();
        assert!(load.diagnostics.is_empty());
        load.overlay
    }
    fn noise_settings(density: &str) -> Value {
        json!({
            "noise":{"min_y":-16,"height":32},"default_block":{"Name":"minecraft:stone"},
            "default_fluid":"minecraft:water","sea_level":5,"aquifers_enabled":false,
            "ore_veins_enabled":false,"legacy_random_source":false,
            "noise_router":{"final_density":density},
            "surface_rule":{"type":"minecraft:condition","if_true":{"type":"minecraft:biome","biome_is":["demo:sky"]},
                "then_run":{"type":"minecraft:block","result_state":{"Name":"minecraft:dirt"}}}
        })
    }

    #[test]
    fn seeded_sky_islands_and_placement() -> io::Result<()> {
        let mut steps = vec![Vec::<&str>::new(); 11];
        steps[9].push("demo:gold");
        let files = overlay(&[
            (
                "demo/dimension_type/sky",
                json!({"min_y":-16,"height":32,"logical_height":32,"coordinate_scale":1.0,"has_skylight":true}),
            ),
            (
                "demo/dimension/sky_islands",
                json!({"type":"demo:sky","generator":{"type":"minecraft:noise","settings":"demo:sky","biome_source":{"type":"minecraft:fixed","biome":"demo:sky"}}}),
            ),
            (
                "demo/worldgen/noise/cloud",
                json!({"firstOctave":-3,"amplitudes":[1,0.5]}),
            ),
            (
                "demo/worldgen/density_function/cloud",
                json!({"type":"minecraft:noise","noise":"demo:cloud","xz_scale":1,"y_scale":1}),
            ),
            (
                "demo/worldgen/density_function/sky",
                json!({"type":"minecraft:add","left":"demo:cloud","right":{"type":"minecraft:gradient","axis":"y","from_coordinate":-8,"to_coordinate":0,"from_value":100,"to_value":-100}}),
            ),
            (
                "demo/worldgen/noise_settings/sky",
                noise_settings("demo:sky"),
            ),
            (
                "demo/worldgen/biome/sky",
                json!({"temperature":0.5,"downfall":0.2,"has_precipitation":true,"features":steps,"carvers":[]}),
            ),
            (
                "demo/worldgen/configured_feature/ore",
                json!({"type":"minecraft:simple_block","config":{"to_place":{"type":"minecraft:simple_state_provider","state":{"Name":"minecraft:gold_block"}}}}),
            ),
            (
                "demo/worldgen/placed_feature/gold",
                json!({"feature":"demo:ore","placement":[{"type":"minecraft:heightmap","heightmap":"WORLD_SURFACE_WG"},{"type":"minecraft:biome"}]}),
            ),
            (
                "demo/worldgen/processor_list/empty",
                json!({"processors":[]}),
            ),
            (
                "demo/worldgen/template_pool/empty",
                json!({"fallback":"minecraft:empty","elements":[{"weight":1,"element":{"element_type":"minecraft:empty_pool_element"}}]}),
            ),
            (
                "demo/worldgen/structure/hut",
                json!({"type":"minecraft:jigsaw","biomes":"demo:sky","step":"surface_structures","spawn_overrides":{},"start_pool":"demo:empty"}),
            ),
            (
                "demo/worldgen/structure_set/huts",
                json!({"structures":[{"structure":"demo:hut","weight":1}],"placement":{"type":"minecraft:random_spread","spacing":8,"separation":3,"salt":123}}),
            ),
        ]);
        let reg = registry();
        let pack = Arc::new(DataPackWorldgen::from_overlay(&files, &reg)?);
        assert!(pack.template_pools.contains_key("demo:empty"));
        assert!(pack.processor_lists.contains_key("demo:empty"));
        assert!(pack.structure_sets.contains_key("demo:huts"));
        let generator = Generator::from_datapack_dimension(&pack, "demo:sky_islands", 42, reg)?;
        let pos = ChunkPos::new(-1, 2);
        let chunk = generator.generate(pos)?;
        assert_eq!(chunk.to_nbt(), generator.generate(pos)?.to_nbt());
        assert_eq!(chunk.min_section_y(), -1);
        assert_eq!(chunk.sections().len(), 2);
        assert_eq!(*chunk.status(), "minecraft:full");
        assert_eq!(*chunk.biome(-16, -16, 32).unwrap(), "demo:sky");
        for (x, y, block) in [
            (-16, -16, "minecraft:dirt"),
            (-16, 0, "minecraft:water"),
            (-16, 4, "minecraft:water"),
            (-16, 5, "minecraft:gold_block"),
            (-15, 5, "minecraft:air"),
            (-16, 15, "minecraft:air"),
        ] {
            assert_eq!(*chunk.block(x, y, 32).unwrap().name(), block);
        }
        Ok(())
    }

    #[test]
    fn flat_layers_and_builtin_override() -> io::Result<()> {
        let flat = json!({"type":"minecraft:overworld","generator":{"type":"minecraft:flat","settings":{"biome":"minecraft:plains","layers":[{"height":1,"block":"minecraft:stone"},{"height":2,"block":"minecraft:dirt"}]}}});
        let files = overlay(&[
            ("demo/dimension/flat", flat.clone()),
            ("minecraft/dimension/overworld", flat),
        ]);
        let reg = registry();
        let pack = Arc::new(DataPackWorldgen::from_overlay(&files, &reg)?);
        for name in ["demo:flat", "minecraft:overworld"] {
            let chunk = Generator::from_datapack_dimension(&pack, name, 7, reg.clone())?
                .generate(ChunkPos::new(0, 0))?;
            for (y, b) in [
                (-64, "minecraft:stone"),
                (-63, "minecraft:dirt"),
                (-62, "minecraft:dirt"),
                (-61, "minecraft:air"),
            ] {
                assert_eq!(*chunk.block(15, y, 15).unwrap().name(), b);
                assert_eq!(*chunk.biome(15, y, 15).unwrap(), "minecraft:plains");
            }
        }
        Ok(())
    }

    #[test]
    fn settings_override_and_preview_handoff() -> io::Result<()> {
        let mut settings = noise_settings("demo:one");
        settings["noise"] = json!({"min_y":-64,"height":384});
        let files = overlay(&[
            ("minecraft/worldgen/noise_settings/overworld", settings),
            (
                "demo/worldgen/density_function/one",
                json!({"type":"minecraft:constant","argument":1}),
            ),
        ]);
        let patch = Registries::default()
            .worldgen_overlay(&files)
            .map_err(invalid)?;
        let catalog = Registries::default().with_overlay(patch);
        let paths = catalog.datapack_files().map_err(invalid)?;
        assert!(paths.contains_key("data/minecraft/worldgen/noise_settings/overworld.json"));
        assert!(paths.contains_key("data/demo/worldgen/density_function/one.json"));
        let reg = registry();
        let pack = Arc::new(DataPackWorldgen::from_overlay(&files, &reg)?);
        let generator = Generator::from_datapack_dimension(&pack, "minecraft:overworld", 0, reg)?;
        let mut preview = generator.generate_preview(ChunkPos::new(0, 0), "biome_features")?;
        preview
            .prepare_preview("biome_features")
            .map_err(io::Error::other)?;
        assert_eq!(*preview.status(), "minecraft:full");
        assert_eq!(
            *preview.block(15, 319, 15).unwrap().name(),
            "minecraft:stone"
        );
        Ok(())
    }

    fn rejects(files: &[(&str, Value)], message: &str) {
        let err = DataPackWorldgen::from_overlay(&overlay(files), &registry())
            .err()
            .expect("pack should fail");
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert!(err.to_string().contains(message), "{err}");
    }

    #[test]
    fn rejects_cycles_and_missing_holders() {
        rejects(
            &[
                ("demo/worldgen/density_function/a", json!("demo:b")),
                (
                    "demo/worldgen/density_function/b",
                    json!({"type":"minecraft:add","left":"demo:a","right":1}),
                ),
            ],
            "cyclic",
        );
        rejects(
            &[(
                "demo/worldgen/noise_settings/sky",
                noise_settings("demo:absent"),
            )],
            "demo:absent",
        );
    }

    #[test]
    fn rejects_invalid_heights_and_pool_weights() {
        for (min_y, height) in [(-15, 32), (-16, 31), (-2048, 32), (2016, 32), (0, 0)] {
            let bounds = json!({"min_y":min_y,"height":height});
            let mut s = noise_settings("demo:absent");
            s["noise"] = bounds.clone();
            rejects(
                &[("demo/worldgen/noise_settings/sky", s)],
                "noise_settings/demo:sky",
            );
            rejects(
                &[("demo/dimension_type/sky", bounds)],
                "dimension_type/demo:sky",
            );
        }
        for weight in [0, 151] {
            rejects(
                &[(
                    "demo/worldgen/template_pool/sky",
                    json!({"fallback":"minecraft:empty","elements":[{"weight":weight,"element":{"element_type":"minecraft:empty_pool_element"}}]}),
                )],
                "template_pool/demo:sky",
            );
        }
    }
}
