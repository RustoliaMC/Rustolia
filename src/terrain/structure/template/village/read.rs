use super::super::read::{compound, field, int, list, string};
use super::jigsaw::{array, chance, text};
use super::*;
use crate::nbt::{Limits, read_network};
use crate::terrain::read::{bounded_payload, read_bounded};
use std::path::Path;

const LIMIT: usize = 8 * 1024 * 1024;

fn rules(
    t: &Compound,
    registry: &RegistrySnapshot,
    family: Family,
) -> io::Result<(Vec<Rule>, Option<f32>)> {
    let mut integrity = None;
    let mut rules = Vec::new();
    for processor in list(field(t, "processors")?)? {
        let p = compound(processor)?;
        if family == Family::Trail && text(p, "processor_type")? == "minecraft:capped" {
            // CappedProcessor runs during whole-piece finalization.
            continue;
        }
        if family == Family::AncientCity
            && text(p, "processor_type")? == "minecraft:block_rot"
            && text(p, "rottable_blocks")? == "#minecraft:ancient_city_replaceable"
            && integrity.is_none()
            && rules.is_empty()
        {
            integrity = Some(chance(p, "integrity")?);
            continue;
        }
        if matches!(family, Family::Trial | Family::AncientCity)
            && text(p, "processor_type")? == "minecraft:protected_blocks"
            && text(p, "value")? == "#minecraft:features_cannot_replace"
        {
            continue;
        }
        if text(p, "processor_type")? != "minecraft:rule" || !rules.is_empty() {
            return Err(invalid("unexpected village processor sequence"));
        }
        for rule in list(field(p, "rules")?)? {
            let r = compound(rule)?;
            let input = compound(field(r, "input_predicate")?)?;
            let loc = compound(field(r, "location_predicate")?)?;
            let predicate = match text(input, "predicate_type")?.as_str() {
                "minecraft:tag_match" if text(input, "tag")? == "minecraft:doors" => {
                    Predicate::Door
                }
                "minecraft:block_match" => Predicate::Name(text(input, "block")?, None),
                "minecraft:random_block_match" => {
                    Predicate::Name(text(input, "block")?, Some(chance(input, "probability")?))
                }
                "minecraft:blockstate_match" => {
                    Predicate::State(int(field(input, "state_id")?)? as u32)
                }
                _ => return Err(invalid("unsupported village input predicate")),
            };
            let location = match text(loc, "predicate_type")?.as_str() {
                "minecraft:always_true" => None,
                "minecraft:block_match" => Some(text(loc, "block")?),
                _ => return Err(invalid("unsupported village location predicate")),
            };
            let output = array::<4>(r, "output_ids")?.map(|v| v as u32);
            if output.iter().any(|&id| registry.block_state(id).is_none())
                || r.get("position_predicate").is_some()
                || r.get("block_entity_modifier").is_some()
            {
                return Err(invalid("invalid village block replacement"));
            }
            rules.push(Rule {
                predicate,
                location,
                output,
            });
        }
    }
    Ok((rules, integrity))
}

impl Shape {
    fn read(t: &Compound, states: &jigsaw::States) -> io::Result<Self> {
        // Entity-only templates (residents and animal pens) have zero cells.
        let (size, ports, cells) = jigsaw::decode(t, states, true)?;
        let mut containers = HashMap::new();
        for (k, v) in compound(field(t, "containers")?)?.iter() {
            let index = k
                .to_string_lossy()
                .parse::<usize>()
                .ok()
                .filter(|&i| i < cells.len())
                .ok_or_else(|| invalid("village block entity outside template"))?;
            let data = compound(v)?;
            text(data, "id")?;
            containers.insert(index, data.clone());
        }
        let mut entities = vec![];
        let raw_entities = list(field(t, "entities")?)?;
        if size == [0; 3] && !raw_entities.is_empty() {
            return Err(invalid("entity in empty pool template"));
        }
        for raw in raw_entities {
            // Some one-block baby and cat templates store a fractional
            // position just outside their own bounding box.
            let entity = Entity::read_with_margin(raw, size, 1)?;
            match text(&entity.tag, "id")?.as_str() {
                "minecraft:allay"
                | "minecraft:armor_stand"
                | "minecraft:iron_golem"
                | "minecraft:villager"
                | "minecraft:zombie_villager"
                | "minecraft:cat"
                | "minecraft:camel"
                | "minecraft:pig"
                | "minecraft:horse"
                | "minecraft:cow"
                | "minecraft:chicken"
                | "minecraft:sheep" => entities.push(entity),
                _ => {}
            }
        }
        Ok(Self {
            size,
            ports,
            cells,
            containers,
            entities,
            expand: 0,
            feature: None,
        })
    }

    fn feature(name: String) -> Self {
        // FeaturePoolElement has a point bounding box and one unnamed
        // rollable connector facing downward at its origin.
        Self {
            size: [1; 3],
            ports: vec![Port {
                local: [0; 3],
                front: [0, -1, 0],
                top: [0, 0, 1],
                rollable: true,
                placement: 0,
                selection: 0,
                name: String::new(),
                target: String::new(),
                pool: EMPTY.to_owned(),
            }],
            cells: vec![],
            containers: HashMap::new(),
            entities: vec![],
            expand: 0,
            feature: Some(name),
        }
    }
}

fn processor(data: &Compound) -> io::Result<String> {
    match field(data, "processors")? {
        Tag::Compound(p) if list(field(p, "processors")?)?.is_empty() => Ok(EMPTY.into()),
        tag => string(tag),
    }
}

const ROT: &str = "minecraft:outpost_rot";

// PillagerOutpostPools.towers is a rigid ListPoolElement. Both templates
// have the same origin and rotation. The connector set comes exclusively
// from the first, while the reservation covers the union of the two.
fn tower(
    data: &Compound,
    shapes: &mut HashMap<String, Shape>,
    integrity: Option<f32>,
) -> io::Result<(String, (String, f32))> {
    let [first, second] = list(field(data, "elements")?)? else {
        return Err(invalid("outpost tower layer count"));
    };
    let (base, extra) = (compound(first)?, compound(second)?);
    for layer in [base, extra] {
        if text(layer, "element_type")? != "minecraft:legacy_single_pool_element"
            || text(layer, "projection")? != "rigid"
        {
            return Err(invalid("unexpected outpost tower layer"));
        }
    }
    if text(data, "projection")? != "rigid" || processor(base)? != EMPTY || processor(extra)? != ROT
    {
        return Err(invalid("unexpected outpost tower processor"));
    }
    let (base, extra) = (text(base, "location")?, text(extra, "location")?);
    let size = shapes
        .get(&extra)
        .ok_or_else(|| invalid("missing outpost overlay"))?
        .size;
    let shape = shapes
        .get_mut(&base)
        .ok_or_else(|| invalid("missing outpost tower"))?;
    for (dimension, other) in shape.size.iter_mut().zip(size) {
        *dimension = (*dimension).max(other);
    }
    Ok((
        base,
        (
            extra,
            integrity.ok_or_else(|| invalid("missing outpost rot"))?,
        ),
    ))
}

// A city pool list uses the first layer’s connectors and reserves the
// union of the layers. The ice box has one layer with no processor.
fn ancient_city_layers(
    data: &Compound,
    shapes: &mut HashMap<String, Shape>,
    overlays: &mut Vec<(String, Option<f32>)>,
) -> io::Result<(String, String)> {
    let layers = list(field(data, "elements")?)?;
    if !matches!(layers.len(), 1 | 3) || text(data, "projection")? != "rigid" {
        return Err(invalid("invalid ancient city layer count or projection"));
    }
    let primary = text(compound(&layers[0])?, "location")?;
    let mut size = [0; 3];
    let rules = if layers.len() == 1 {
        EMPTY
    } else {
        "minecraft:ancient_city_generic_degradation"
    };
    for (i, entry) in layers.iter().enumerate() {
        let child = compound(entry)?;
        let name = text(child, "location")?;
        if text(child, "element_type")? != "minecraft:single_pool_element"
            || text(child, "projection")? != "rigid"
            || processor(child)? != rules
        {
            return Err(invalid("invalid ancient city camp layer"));
        }
        let shape = shapes
            .get(&name)
            .ok_or_else(|| invalid("missing ancient city camp layer"))?;
        size = std::array::from_fn(|axis| size[axis].max(shape.size[axis]));
        if i != 0 {
            overlays.push((name, None));
        }
    }
    shapes.get_mut(&primary).unwrap().size = size;
    Ok((primary, rules.into()))
}

impl VillageCatalog {
    pub fn load(path: impl AsRef<Path>, registry: &RegistrySnapshot) -> io::Result<Self> {
        Self::load_family(path, registry, Family::Village)
    }

    fn load_family(
        path: impl AsRef<Path>,
        registry: &RegistrySnapshot,
        family: Family,
    ) -> io::Result<Self> {
        let trial = family == Family::Trial;
        let magic = match family {
            Family::Trial => b"RTRI",
            Family::Village => b"RVIL",
            Family::Outpost => b"ROUT",
            Family::AncientCity => b"RANC",
            Family::Trail => b"RTRU",
            Family::Camp => b"RCMP",
        };
        // City centers retain explicit air cells and complete sensor
        // payloads, unlike the compact surface village snapshots.
        let limit = if family == Family::AncientCity {
            32 * 1024 * 1024
        } else {
            LIMIT
        };
        let bytes = read_bounded(path, limit)?;
        let tag = read_network(
            bounded_payload(&bytes, magic, 1, limit)?,
            Limits {
                max_bytes: if family == Family::AncientCity {
                    64 * 1024 * 1024
                } else {
                    32 * 1024 * 1024
                },
                max_depth: 48,
                max_tags: 400_000,
            },
        )
        .map_err(|e| invalid(e.to_string()))?;
        let root = compound(&tag)?;
        let mut camp_features = HashMap::new();
        if family == Family::Camp {
            let Tag::String(config) = field(root, "camp_features")? else {
                return Err(invalid("invalid camp feature definitions"));
            };
            if config.as_utf16().len() > 128 * 1024 {
                return Err(invalid("oversized camp feature definitions"));
            }
            let config: serde_json::Value = serde_json::from_str(&config.to_string_lossy())
                .map_err(|e| invalid(e.to_string()))?;
            let entries = config["features"]
                .as_object()
                .ok_or_else(|| invalid("missing camp tree definitions"))?;
            for (id, definition) in entries {
                let feature =
                    crate::terrain::ore::CampFeature::read(id, definition, &config, registry)?;
                camp_features.insert(id.clone(), feature);
            }
        }
        let states = jigsaw::rotations(root, registry)?;
        let archaeology = if family == Family::Trail {
            Some(trail::Archaeology::read(
                registry,
                compound(field(root, "rules")?)?,
            )?)
        } else {
            None
        };
        let sculk = if family == Family::AncientCity {
            Some(Arc::new(Sculk::read(
                registry,
                compound(field(root, "sculk")?)?,
            )?))
        } else {
            None
        };
        let mut degradation = HashMap::new();
        let mut processors = HashMap::new();
        let mut integrity = None;
        for (k, v) in compound(field(root, "rules")?)?.iter() {
            if family == Family::Outpost && *k == ROT {
                let [raw] = list(field(compound(v)?, "processors")?)? else {
                    return Err(invalid("invalid outpost rot list"));
                };
                let rot = compound(raw)?;
                if text(rot, "processor_type")? != "minecraft:block_rot"
                    || rot.get("rottable_blocks").is_some()
                {
                    return Err(invalid("unexpected outpost rot processor"));
                }
                integrity = Some(chance(rot, "integrity")?);
            } else {
                let (list, rot) = rules(compound(v)?, registry, family)?;
                if family == Family::Trail && list.iter().any(|rule| rule.location.is_some()) {
                    return Err(invalid("unexpected terrain-dependent trail ruin processor"));
                }
                if let Some(chance) = rot {
                    degradation.insert(k.to_string_lossy(), chance);
                }
                processors.insert(k.to_string_lossy(), list);
            }
        }
        // Feature elements have no template processor. An ancient-city
        // snapshot can otherwise contain only named degradation lists.
        if family == Family::AncientCity {
            processors.entry(EMPTY.into()).or_default();
        }
        let mut shapes = HashMap::new();
        for (k, v) in compound(field(root, "shapes")?)?.iter() {
            shapes.insert(k.to_string_lossy(), Shape::read(compound(v)?, &states)?);
        }
        let mut pools = HashMap::new();
        let mut elements = Vec::new();
        for (k, v) in compound(field(root, "pools")?)?.iter() {
            let p = compound(v)?;
            let mut pool = Pool {
                fallback: text(p, "fallback")?,
                ids: Vec::new(),
                height: 0,
            };
            for entry in list(field(p, "entries")?)? {
                let entry = compound(entry)?;
                let weight = int(field(entry, "weight")?)?;
                if !(1..=150).contains(&weight) || pool.ids.len() + weight as usize > 4096 {
                    return Err(invalid("invalid village pool weight"));
                }
                let data = compound(field(entry, "element")?)?;
                let mut overlays = Vec::new();
                let (name, processor) = match text(data, "element_type")?.as_str() {
                    "minecraft:list_pool_element" if family == Family::AncientCity => {
                        ancient_city_layers(data, &mut shapes, &mut overlays)?
                    }
                    "minecraft:list_pool_element" if family == Family::Outpost => {
                        let (name, over) = tower(data, &mut shapes, integrity)?;
                        overlays.push((over.0, Some(over.1)));
                        (name, EMPTY.into())
                    }
                    "minecraft:empty_pool_element" => {
                        pool.ids.extend(std::iter::repeat_n(None, weight as usize));
                        continue;
                    }
                    name if name
                        == if family.underground() {
                            "minecraft:single_pool_element"
                        } else {
                            "minecraft:legacy_single_pool_element"
                        } =>
                    {
                        (text(data, "location")?, processor(data)?)
                    }
                    "minecraft:feature_pool_element"
                        if matches!(
                            family,
                            Family::Village | Family::AncientCity | Family::Camp
                        ) =>
                    {
                        let name = text(data, "feature")?;
                        if family == Family::Camp && !camp_features.contains_key(&name) {
                            return Err(invalid("unresolved camp feature"));
                        }
                        if family == Family::AncientCity
                            && name != "minecraft:sculk_patch_ancient_city"
                        {
                            return Err(invalid("unexpected ancient city feature"));
                        }
                        shapes
                            .entry(name.clone())
                            .or_insert_with(|| Shape::feature(name.clone()));
                        (name, EMPTY.into())
                    }
                    _ => return Err(invalid("unexpected village element")),
                };
                let rigid = match text(data, "projection")?.as_str() {
                    "rigid" => true,
                    "terrain_matching" => false,
                    _ => return Err(invalid("unexpected village projection")),
                };
                if !processors.contains_key(&processor) {
                    return Err(invalid("missing village processor"));
                }
                let shape = shapes
                    .get(&name)
                    .ok_or_else(|| invalid("missing village template"))?;
                pool.height = pool.height.max(shape.size[1]);
                pool.ids
                    .extend(std::iter::repeat_n(Some(elements.len()), weight as usize));
                elements.push(Element {
                    name,
                    processor,
                    overlays,
                    rigid,
                    data: data.clone(),
                });
            }
            pools.insert(k.to_string_lossy(), pool);
        }
        for pool in pools.values() {
            if !pools.contains_key(&pool.fallback) {
                return Err(invalid("unknown village fallback pool"));
            }
        }
        for shape in shapes.values_mut() {
            for port in &shape.ports {
                if trial && layout::is_alias(&port.pool) {
                    continue;
                }
                let pool = pools
                    .get(&port.pool)
                    .ok_or_else(|| invalid("unknown village connector pool"))?;
                // Expansion uses only the unrotated box and whether this
                // connector points inward, both invariant under rotation.
                if !family.underground()
                    && shape.size[1] <= 16
                    && jigsaw::add(port.local, port.front)
                        .into_iter()
                        .zip(shape.size)
                        .all(|(v, n)| (0..n).contains(&v))
                {
                    shape.expand = shape
                        .expand
                        .max(pool.height)
                        .max(pools[&pool.fallback].height);
                }
            }
        }
        for kind in family.kinds() {
            if pools
                .get(&start_pool(kind))
                .is_none_or(|p| p.ids.is_empty())
            {
                return Err(invalid("missing village town center"));
            }
        }
        Ok(Self {
            family,
            camp_features,
            cache: Default::default(),
            pools,
            elements,
            shapes,
            processors,
            sculk,
            archaeology,
            degradation,
        })
    }
}

impl TrialChamberCatalog {
    pub fn load(path: impl AsRef<Path>, registry: &RegistrySnapshot) -> io::Result<Self> {
        VillageCatalog::load_family(path, registry, Family::Trial).map(Self)
    }
}

impl AncientCityCatalog {
    pub(crate) fn install_sculk(
        &self,
        terrain: &mut crate::terrain::TerrainDecorator,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        self.0
            .sculk
            .as_ref()
            .ok_or_else(|| invalid("missing deep dark feature data"))?
            .install(terrain, registry)
    }

    pub fn load(path: impl AsRef<Path>, registry: &RegistrySnapshot) -> io::Result<Self> {
        VillageCatalog::load_family(path, registry, Family::AncientCity).map(Self)
    }
}

impl TrailRuinsCatalog {
    pub fn load(path: impl AsRef<Path>, registry: &RegistrySnapshot) -> io::Result<Self> {
        VillageCatalog::load_family(path, registry, Family::Trail).map(Self)
    }
}

impl CampCatalog {
    pub fn load(path: impl AsRef<Path>, registry: &RegistrySnapshot) -> io::Result<Self> {
        VillageCatalog::load_family(path, registry, Family::Camp).map(Self)
    }
}

impl OutpostCatalog {
    pub fn load(path: impl AsRef<Path>, registry: &RegistrySnapshot) -> io::Result<Self> {
        VillageCatalog::load_family(path, registry, Family::Outpost).map(Self)
    }
}
