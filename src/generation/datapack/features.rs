//! Chunk-local placement adapter. Feature ordering follows the biome step lists.
use super::*;
use crate::{
    phys::{BlockPos, Direction},
    random::{RandomSource, WorldgenRandom, XoroshiroRandomSource},
    worldgen_core::state_providers::{BlockStateProvider, ProviderWorld},
    worldgen_placement::{
        BlockSample, FeatureExecutor, FeaturePlacer, Heightmap, PlacedFeature, PlacementGenerator,
        PlacementWorld, PredicateWorld,
    },
    worldgen_templates::rule_tests::{RuleTest, RuleWorld},
};

mod pale_moss;

enum Action {
    PaleOak(Box<pale_moss::Oak>),
    Simple(BlockStateProvider),
    Replace(Vec<(RuleTest, u32)>),
    Ore(crate::terrain::OreShape, f32, Vec<(RuleTest, u32)>),
    NoOp,
}

fn action(holder: &FeatureHolder, reg: &RegistrySnapshot) -> io::Result<Action> {
    let FeatureHolder::Inline { type_id, fields } = holder else {
        return Err(invalid("expected configured feature object"));
    };
    let config = fields
        .get("config")
        .cloned()
        .unwrap_or_else(|| Value::Object(fields.clone()));
    match type_id.as_str() {
        "minecraft:tree" => Ok(Action::PaleOak(Box::new(pale_moss::Oak::read(
            &config, reg,
        )?))),
        "minecraft:simple_block" => {
            let mut v = &config["to_place"];
            if v["type"] == "minecraft:simple_state_provider" {
                v = &v["state"]
            }
            let provider = if v.is_string() {
                BlockStateProvider::Simple(decode::<Block>(v)?.0)
            } else {
                decode(v)?
            };
            if let BlockStateProvider::Simple(b) = &provider {
                state(reg, b)?;
            }
            Ok(Action::Simple(provider))
        }
        "minecraft:replace_single_block"
        | "minecraft:replace_block"
        | "minecraft:ore"
        | "minecraft:scattered_ore" => {
            let mut targets = Vec::new();
            for t in config["targets"]
                .as_array()
                .ok_or_else(|| invalid("missing targets"))?
            {
                targets.push((
                    RuleTest::from_json(&t["target"])?,
                    state(reg, &decode::<Block>(&t["state"])?.0)?,
                ));
            }
            if targets.is_empty() {
                return Err(invalid("empty replacement targets"));
            }
            if matches!(
                type_id.as_str(),
                "minecraft:ore" | "minecraft:scattered_ore"
            ) {
                let size: i32 = decode(&config["size"])?;
                let discard: f32 = config
                    .get("discard_chance_on_air_exposure")
                    .map(decode)
                    .transpose()?
                    .unwrap_or(0.);
                if !(1..=64).contains(&size) || !(0.0..=1.).contains(&discard) {
                    return Err(invalid("invalid ore size or discard chance"));
                }
                return Ok(Action::Ore(
                    crate::terrain::OreShape {
                        size,
                        scattered: type_id == "minecraft:scattered_ore",
                    },
                    discard,
                    targets,
                ));
            }
            Ok(Action::Replace(targets))
        }
        "minecraft:no_op" => Ok(Action::NoOp),
        _ => Err(invalid(format!("unsupported configured feature {type_id}"))),
    }
}

pub(super) fn validate(holder: &FeatureHolder, reg: &RegistrySnapshot) -> io::Result<()> {
    action(holder, reg).map(drop)
}

fn resolve(
    pack: &DataPackWorldgen,
    holder: &FeatureHolder,
    reg: &RegistrySnapshot,
) -> io::Result<Action> {
    match holder {
        FeatureHolder::Inline { .. } => action(holder, reg),
        FeatureHolder::Reference(name) => {
            if let Some(f) = pack.configured_features.get(name) {
                return action(f, reg);
            }
            let v = BASE
                .get(&R::Feature.key(name).map_err(invalid)?)
                .ok_or_else(|| invalid(format!("missing configured feature {name}")))?;
            action(
                &FeatureHolder::from_json_with(v, &crate::components::NbtValues)?,
                reg,
            )
        }
    }
}

fn placed<'a>(pack: &'a DataPackWorldgen, name: &str) -> io::Result<&'a PlacedFeature> {
    let mut name = name;
    for _ in 0..=pack.placed_features.len() {
        match pack.placed_features.get(name) {
            Some(PlacedFeatureHolder::Reference(next)) => name = next,
            Some(PlacedFeatureHolder::Inline(f)) => return Ok(f),
            None => return Err(invalid(format!("missing placed feature {name}"))),
        }
    }
    Err(invalid(format!("cyclic placed feature {name}")))
}

pub(super) fn check(pack: &mut DataPackWorldgen, reg: &RegistrySnapshot) -> io::Result<()> {
    pack.replaced_placed_features
        .extend(pack.placed_features.keys().cloned());
    if !pack.configured_features.is_empty() {
        for (_, name, value) in BASE
            .iter()
            .filter(|(registry, _, _)| registry.path() == R::PlacedFeature.path())
        {
            if let Some(feature) = value["feature"].as_str()
                && pack.configured_features.contains_key(&id(feature)?)
            {
                let name = name.to_string();
                if let std::collections::btree_map::Entry::Vacant(entry) =
                    pack.placed_features.entry(name.clone())
                {
                    entry.insert(PlacedFeatureHolder::from_json(value)?);
                }
                pack.replaced_placed_features.insert(name);
            }
        }
    }
    if !pack.replaced_placed_features.is_empty() {
        for (_, name, value) in BASE
            .iter()
            .filter(|(registry, _, _)| registry.path() == R::Biome.path())
        {
            let mut steps: Vec<Vec<String>> = decode(&value["features"])?;
            let mut changed = false;
            for step in &mut steps {
                step.retain(|feature| pack.replaced_placed_features.contains(feature));
                changed |= !step.is_empty();
            }
            if changed {
                steps.resize_with(11, Vec::new);
                pack.inherited_feature_overrides
                    .insert(name.to_string(), steps);
            }
        }
    }
    for (name, b) in &pack.biomes {
        for k in b.features.iter().flatten() {
            if !pack.placed_features.contains_key(k) {
                let v = BASE
                    .get(&R::PlacedFeature.key(k).map_err(invalid)?)
                    .ok_or_else(|| invalid(format!("biome/{name}: missing placed feature {k}")))?;
                pack.placed_features
                    .insert(k.clone(), PlacedFeatureHolder::from_json(v)?);
            }
        }
    }
    for name in &pack.replaced_placed_features {
        resolve(pack, &placed(pack, name)?.feature, reg)
            .map_err(|e| invalid(format!("placed_feature/{name}: {e}")))?;
    }
    Ok(())
}

fn feature_steps<'a>(pack: &'a DataPackWorldgen, biome: &str) -> Option<&'a [Vec<String>]> {
    pack.biomes
        .get(biome)
        .map(|biome| biome.features.as_slice())
        .or_else(|| {
            pack.inherited_feature_overrides
                .get(biome)
                .map(Vec::as_slice)
        })
}

struct Placement<'a> {
    pack: &'a DataPackWorldgen,
    registry: &'a RegistrySnapshot,
    seed: i64,
    bounds: GenerationHeight,
    air: u32,
    biome: &'a dyn Fn(BlockPos) -> &'a str,
}

struct Volume<'a, 'g> {
    generator: &'a Placement<'g>,
    origin: BlockPos,
    states: &'a mut [u32],
    biomes: &'a [[u32; 64]],
}
impl<'g> Volume<'_, 'g> {
    fn index(&self, [x, y, z]: BlockPos) -> Option<usize> {
        let [a, b, c] = self.origin;
        let (dx, dy, dz) = (
            x.wrapping_sub(a) as usize,
            y.wrapping_sub(b) as usize,
            z.wrapping_sub(c) as usize,
        );
        let h = self.bounds().height as usize;
        (dx < 16 && dz < 16 && dy < h).then(|| (dz * 16 + dx) * h + dy)
    }

    fn placement_biome(&self, p: BlockPos) -> &'g str {
        let q = p.map(|axis| axis >> 2);
        let section = ((p[1] - self.origin[1]) >> 4) as usize;
        let slot = ((q[1] & 3) * 16 + (q[2] & 3) * 4 + (q[0] & 3)) as usize;
        let registry = self.generator.registry;
        let kind = "minecraft:worldgen/biome";
        if p[0] >> 4 == self.origin[0] >> 4
            && p[2] >> 4 == self.origin[2] >> 4
            && let Some(id) = self.biomes.get(section).map(|section| section[slot])
            && let Some(name) = registry.name(kind, id)
            && (id != 0 || registry.id(kind, (self.generator.biome)(p)).is_some())
        {
            return name;
        }
        (self.generator.biome)(p)
    }
}
impl RuleWorld for Volume<'_, '_> {
    fn registry(&self) -> &RegistrySnapshot {
        self.generator.registry
    }
    fn block_state(&self, p: BlockPos) -> u32 {
        self.index(p).map_or(self.generator.air, |i| self.states[i])
    }
    fn block_in_tag(&self, block: &str, tag: &crate::packs::ResourceId) -> bool {
        self.in_tag("minecraft:block", &tag.to_string(), block)
    }
}
impl PredicateWorld for Volume<'_, '_> {
    fn bounds(&self) -> GenerationHeight {
        self.generator.bounds
    }
    fn block_at(&self, p: BlockPos) -> BlockSample<'_> {
        let n = self.block_state(p);
        let reg = self.registry();
        let meta = reg.block_metadata(n).unwrap();
        BlockSample {
            block: &reg.block_state(n).unwrap().name,
            fluid: &reg.fluid_state(meta.fluid_state).unwrap().name,
            air: meta.is_air,
            solid: meta.blocks_motion,
            replaceable: meta.replaceable,
        }
    }
    fn biome_at(&self, p: BlockPos) -> &str {
        self.placement_biome(p)
    }
    fn in_tag(&self, r: &str, t: &str, id: &str) -> bool {
        self.registry().id(r, id).is_some_and(|n| {
            self.registry()
                .tag_ids(r, t)
                .ok()
                .flatten()
                .is_some_and(|ids| ids.contains(&n))
        })
    }
    fn has_sturdy_face(&self, p: BlockPos, face: Direction) -> bool {
        self.registry()
            .block_metadata(self.block_state(p))
            .unwrap()
            .sturdy_faces
            & (1 << face as u8)
            != 0
    }
    fn would_survive(&self, _: &BlockState, p: BlockPos) -> bool {
        self.index(p).is_some()
    }
    fn is_unobstructed(&self, p: BlockPos) -> bool {
        self.index(p).is_some()
    }
}
impl PlacementWorld for Volume<'_, '_> {
    fn heightmap(&self, map: Heightmap, x: i32, z: i32) -> i32 {
        let b = self.bounds();
        for y in (b.min_y..b.min_y + b.height).rev() {
            let m = self
                .registry()
                .block_metadata(self.block_state([x, y, z]))
                .unwrap();
            if match map {
                Heightmap::OceanFloor | Heightmap::OceanFloorWg => m.blocks_motion,
                Heightmap::MotionBlocking => m.motion_blocking,
                Heightmap::MotionBlockingNoLeaves => m.motion_blocking_no_leaves,
                _ => !m.is_air,
            } {
                return y + 1;
            }
        }
        b.min_y
    }
}
impl ProviderWorld for Volume<'_, '_> {
    fn current_state(&self, p: BlockPos) -> BlockState {
        self.registry()
            .block_state(self.block_state(p))
            .unwrap()
            .clone()
    }
    fn block_registry(&self) -> Option<&RegistrySnapshot> {
        Some(self.registry())
    }
}
fn biome_has_feature(pack: &DataPackWorldgen, biome: &str, f: &PlacedFeature) -> bool {
    feature_steps(pack, biome).is_some_and(|steps| {
        steps.iter().flatten().any(|k| placed(pack, k).is_ok_and(|p| std::ptr::eq(p, f)))
    })
}

impl PlacementGenerator for CustomGenerator {
    fn generation_bounds(&self) -> GenerationHeight {
        self.bounds
    }
    fn biome_has_feature(&self, biome: &str, f: &PlacedFeature) -> bool {
        biome_has_feature(&self.pack, biome, f)
    }
}

impl PlacementGenerator for Placement<'_> {
    fn generation_bounds(&self) -> GenerationHeight {
        self.bounds
    }
    fn biome_has_feature(&self, biome: &str, f: &PlacedFeature) -> bool {
        biome_has_feature(self.pack, biome, f)
    }
}

struct Executor<'a, 'g>(&'a Placement<'g>);
type Random = WorldgenRandom<XoroshiroRandomSource>;
impl FeatureExecutor<Volume<'_, '_>, Placement<'_>, Random> for Executor<'_, '_> {
    type Feature = Action;
    fn resolve(&self, holder: &FeatureHolder) -> io::Result<Action> {
        resolve(self.0.pack, holder, self.0.registry)
    }
    fn place(
        &mut self,
        f: &Action,
        w: &mut Volume<'_, '_>,
        g: &Placement<'_>,
        r: &mut Random,
        p: BlockPos,
    ) -> io::Result<bool> {
        let Some(i) = w.index(p) else {
            return Ok(false);
        };
        let n = match f {
            Action::PaleOak(oak) => return Ok(oak.place(w, r, p)),
            Action::NoOp => return Ok(false),
            Action::Simple(provider) => {
                let b = provider
                    .state(w, &HashMap::new(), r, p)
                    .map_err(|e| invalid(format!("{e:?}")))?;
                state(g.registry, &b)?
            }
            Action::Ore(shape, discard, targets) => {
                return Ok(shape.visit(
                    w,
                    r,
                    p,
                    |w, x, z| w.heightmap(Heightmap::OceanFloorWg, x, z),
                    |w, r, p| {
                        let Some(i) = w.index(p) else { return false };
                        for (test, n) in targets {
                            if !test.test_against_world_state(w, p, r) {
                                continue;
                            }
                            if *discard > 0.
                                && (*discard >= 1. || r.next_float() < *discard)
                                && Direction::ALL.iter().any(|face| {
                                    let [dx, dy, dz] = face.step();
                                    w.block_at([p[0] + dx, p[1] + dy, p[2] + dz]).air
                                })
                            {
                                continue;
                            }
                            w.states[i] = *n;
                            return true;
                        }
                        false
                    },
                ));
            }
            Action::Replace(targets) => {
                let Some((_, n)) = targets
                    .iter()
                    .find(|(test, _)| test.test_against_world_state(w, p, r))
                else {
                    return Ok(false);
                };
                *n
            }
        };
        w.states[i] = n;
        Ok(true)
    }
}

pub(super) fn place(
    g: &CustomGenerator,
    origin: BlockPos,
    states: &mut [u32],
    biomes: &[[u32; 64]],
    native: impl Fn(&str) -> bool,
) -> io::Result<()> {
    place_features(
        &Placement {
            pack: &g.pack,
            registry: &g.registry,
            bounds: g.bounds,
            air: g.air,
            seed: g.seed,
            biome: &|p| g.biome(p),
        },
        origin, states, biomes, native,
    )
}

pub(super) fn decorate(
    generator: &Generator,
    pack: &DataPackWorldgen,
    pos: ChunkPos,
    volume: &mut crate::terrain::CarvedVolume,
    native: impl Fn(&str) -> bool,
) -> io::Result<()> {
    let settings = generator.sampler.settings();
    let bounds = GenerationHeight {
        min_y: settings.min_y,
        height: (volume.cells.states.len() / 256) as i32,
        sea_level: settings.sea_level,
    };
    place_features(
        &Placement {
            pack,
            registry: &generator.registry,
            seed: generator.seed,
            air: block(&generator.registry, "minecraft:air")?,
            bounds,
            biome: &|p| generator.generated_biome(p).unwrap_or(""),
        },
        [pos.x * 16, bounds.min_y, pos.z * 16],
        &mut volume.cells.states,
        &volume.biomes,
        native,
    )
}

fn place_features(
    g: &Placement<'_>,
    origin: BlockPos,
    states: &mut [u32],
    biomes: &[[u32; 64]],
    native: impl Fn(&str) -> bool,
) -> io::Result<()> {
    if g.pack.biomes.is_empty() && g.pack.inherited_feature_overrides.is_empty() {
        return Ok(());
    }
    let [x, y, z] = origin;
    let mut world = Volume {
        generator: g,
        origin,
        states,
        biomes,
    };
    let mut selected = std::collections::BTreeSet::new();
    for dy in (0..g.bounds.height).step_by(4) {
        for dx in (0..16).step_by(4) {
            for dz in (0..16).step_by(4) {
                selected.insert(world.placement_biome([x + dx, y + dy, z + dz]));
            }
        }
    }
    let mut random = Random::new(XoroshiroRandomSource::new(g.seed));
    let seed = random.set_decoration_seed(g.seed, x, z);
    for step in 0..11 {
        let mut seen = std::collections::HashSet::new();
        for name in &selected {
            let Some(steps) = feature_steps(g.pack, name) else {
                continue;
            };
            for k in &steps[step] {
                if !seen.insert(k) || native(k) && !g.pack.replaced_placed_features.contains(k) {
                    continue;
                }
                random.set_feature_seed(seed, seen.len() as i32 - 1, step as i32);
                FeaturePlacer::new(&mut world, g, &mut Executor(g)).place_with_biome_check(
                    placed(g.pack, k)?,
                    &mut random,
                    origin,
                )?;
            }
        }
    }
    Ok(())
}
