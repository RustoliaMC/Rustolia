//! Bind saved dimension stems to generators supported by the terrain snapshots.
use super::*;
use crate::climate::BiomePreset;
use crate::datapack::DataPackOverlay;
use crate::generation::DataPackWorldgen;
use crate::nbt::{Compound, Tag};
use serde_json::{Map, Value, json};

fn unsupported() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "unsupported saved Java generator",
    )
}

fn compound(value: Option<&Tag>) -> io::Result<&Compound> {
    match value {
        Some(Tag::Compound(fields)) => Ok(fields),
        _ => Err(unsupported()),
    }
}

fn key(value: Option<&Tag>) -> io::Result<String> {
    let Some(Tag::String(value)) = value else {
        return Err(unsupported());
    };
    let id = crate::commands::stopwatch_id(&value.to_string_lossy()).ok_or_else(unsupported)?;
    if !id.starts_with("minecraft:") || id == "minecraft:" {
        return Err(unsupported());
    }
    Ok(id)
}

// The properties parser defaults absent layers and unknown biomes. Neither
// fallback is safe for a saved FlatLevelGeneratorSettings.
fn flat(fields: &Compound) -> io::Result<Map<String, Value>> {
    let Some(Tag::List(layers)) = fields.get("layers") else {
        return Err(unsupported());
    };
    let mut result = Map::new();
    let mut total = 0;
    let mut column = Vec::new();
    for layer in layers {
        let layer = compound(Some(layer))?;
        let Some(Tag::Int(height)) = layer.get("height") else {
            return Err(unsupported());
        };
        if !(0..=4064 - total).contains(height) || layer.len() != 2 {
            return Err(unsupported());
        }
        total += height;
        column.push(json!({"block": key(layer.get("block"))?, "height": height}));
    }
    result.insert("layers".into(), Value::Array(column));
    for (name, value) in fields.iter() {
        let name = name.to_string_lossy();
        let value = match (name.as_str(), value) {
            ("layers", _) => continue,
            ("biome" | "structure_overrides", Tag::String(_)) => Value::String(key(Some(value))?),
            ("structure_overrides", Tag::List(ids)) => Value::Array(
                ids.iter()
                    .map(|v| key(Some(v)).map(Value::String))
                    .collect::<io::Result<_>>()?,
            ),
            ("lakes" | "features", Tag::Byte(flag)) => Value::Bool(*flag != 0),
            _ => return Err(unsupported()),
        };
        result.insert(name, value);
    }
    Ok(result)
}

#[derive(Debug)]
struct Profile {
    preset: BiomePreset,
    flat: Option<Map<String, Value>>,
}

fn profile(id: BuiltinDimension, stem: Option<&Compound>) -> io::Result<Profile> {
    let preset = match id {
        BuiltinDimension::Overworld => BiomePreset::Overworld,
        BuiltinDimension::Nether => BiomePreset::Nether,
        BuiltinDimension::End => BiomePreset::End,
    };
    let Some(stem) = stem else {
        return Ok(Profile { preset, flat: None });
    };
    if key(stem.get("type"))? != id.id() {
        return Err(unsupported());
    }
    let generator = compound(stem.get("generator"))?;
    match key(generator.get("type"))?.as_str() {
        "minecraft:flat" if id == BuiltinDimension::Overworld && generator.len() == 2 => {
            return Ok(Profile {
                preset,
                flat: Some(flat(compound(generator.get("settings"))?)?),
            });
        }
        "minecraft:noise" if generator.len() == 3 => {}
        _ => return Err(unsupported()),
    }
    let source = compound(generator.get("biome_source"))?;
    let settings = key(generator.get("settings"))?;
    let preset = match id {
        BuiltinDimension::End
            if settings == "minecraft:end"
                && source.len() == 1
                && key(source.get("type"))? == "minecraft:the_end" =>
        {
            BiomePreset::End
        }
        _ if source.len() == 2 && key(source.get("type"))? == "minecraft:multi_noise" => {
            match (id, key(source.get("preset"))?.as_str(), settings.as_str()) {
                (BuiltinDimension::Overworld, "minecraft:overworld", "minecraft:overworld") => {
                    BiomePreset::Overworld
                }
                (BuiltinDimension::Overworld, "minecraft:overworld", "minecraft:amplified") => {
                    BiomePreset::Amplified
                }
                (BuiltinDimension::Overworld, "minecraft:overworld", "minecraft:large_biomes") => {
                    BiomePreset::LargeBiomes
                }
                (BuiltinDimension::Nether, "minecraft:nether", "minecraft:nether") => {
                    BiomePreset::Nether
                }
                _ => return Err(unsupported()),
            }
        }
        _ => return Err(unsupported()),
    };
    Ok(Profile { preset, flat: None })
}

fn registry_for_mount(
    root: &Path,
    id: BuiltinDimension,
    base: Arc<RegistrySnapshot>,
) -> io::Result<(Arc<RegistrySnapshot>, Option<Arc<DataPackWorldgen>>)> {
    let summary = level::saved::LevelSummary::read(root)?;
    let (enabled, disabled) = summary.datapacks();
    let packs = DataPackOverlay::discover(root, enabled, disabled)?;
    packs
        .ensure_atomic()
        .map_err(|e| io::Error::new(io::ErrorKind::Unsupported, e))?;
    if packs.enabled.len() == 1 {
        return Ok((base, None));
    }
    // Vanilla terrain tables are baked. Applying a synchronized registry
    // overlay alone cannot reproduce changes to those tables.
    let overlay = &packs.overlay;
    if overlay.resource_json("dimension", id.id()).is_some()
        || overlay
            .resource_json("dimension_type", id.id())
            .is_some()
        || overlay.has_tag_changes()
        || [
            "noise_settings",
            "noise",
            "density_function",
            "multi_noise_biome_source_parameter_list",
            "block_state_provider",
            "carver",
            "material_condition",
            "material_rule",
            "configured_carver",
            "structure",
            "processor_list",
            "template_pool",
        ]
        .iter()
        .any(|kind| {
            !overlay
                .registry_entries(&format!("minecraft:worldgen/{kind}"), |_| false)
                .is_empty()
        })
    {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "terrain data pack overrides require custom generation",
        ));
    }
    // Child mounts inherit the primary's already resolved snapshot.
    let registry = if id == BuiltinDimension::Overworld {
        Arc::new(base.with_datapacks(overlay)?)
    } else {
        base
    };
    let pack = DataPackWorldgen::from_overlay(overlay, &registry)?;
    Ok((registry, Some(Arc::new(pack))))
}

pub(in crate::play::world::save) fn build(
    root: &Path,
    id: BuiltinDimension,
    registry: Option<&Arc<RegistrySnapshot>>,
    seed: i64,
    structures: bool,
    stem: Option<&Compound>,
) -> io::Result<(Arc<Generator>, Arc<RegistrySnapshot>)> {
    let profile = profile(id, stem)?;
    let registry = match registry {
        Some(registry) => registry.clone(),
        None => Arc::new(RegistrySnapshot::load(crate::assets_path::resolve(
            VANILLA_SNAPSHOT,
        ))?),
    };
    if registry.data_version() != DATA_VERSION as u32 {
        return Err(invalid("registry version does not match the Java world"));
    }
    let (registry, pack) = registry_for_mount(root, id, registry)?;
    let generator = load_generator(&registry, profile, seed)?;
    let generator = match pack {
        Some(pack) => Box::new((*generator).with_datapack_overrides(&pack)?),
        None => generator,
    };
    let configure = match id {
        BuiltinDimension::Overworld => Generator::fresh_preview,
        BuiltinDimension::Nether | BuiltinDimension::End => Generator::dimension_profile,
    };
    Ok((Arc::new(configure(*generator, structures)?), registry))
}

// Keep the by-value generator loading and flat-settings temporaries off the
// stack while the terrain profile loads its catalogs.
#[inline(never)]
fn load_generator(
    registry: &Arc<RegistrySnapshot>,
    profile: Profile,
    seed: i64,
) -> io::Result<Box<Generator>> {
    let mut generator = Generator::load(registry.clone(), profile.preset, seed)?;
    if let Some(settings) = profile.flat {
        if settings
            .get("biome")
            .and_then(Value::as_str)
            .is_some_and(|id| registry.id("minecraft:worldgen/biome", id).is_none())
        {
            return Err(unsupported());
        }
        generator = generator.request_superflat(&settings);
    }
    Ok(Box::new(generator))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(generator: &str) -> Compound {
        let mut root = nbt::snbt::compound(&format!(
            "{{data:{{seed:17L,generate_structures:0b,dimensions:{{overworld:{{type:overworld,generator:{generator}}}}}}}}}"
        )).unwrap();
        root.insert("DataVersion", Tag::Int(DATA_VERSION));
        root
    }

    #[test]
    fn saved_noise_requires_matching_biome_source() -> io::Result<()> {
        for (name, expected) in [
            ("amplified", BiomePreset::Amplified),
            ("large_biomes", BiomePreset::LargeBiomes),
        ] {
            let root = settings(&format!(
                "{{type:noise,settings:{name},biome_source:{{type:multi_noise,preset:overworld}}}}"
            ));
            let saved = level::WorldGenSettings::from_nbt(root)?;
            let id = BuiltinDimension::Overworld;
            let stem = saved.stem(id.id()).unwrap();
            assert_eq!(profile(id, Some(stem))?.preset, expected);
            assert!(profile(BuiltinDimension::Nether, Some(stem)).is_err());
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn saved_builtin_noise_with_overridden_tables_is_read_only() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        crate::datapack::tests::write_pack(
            root.path(),
            "custom",
            None,
            &[("minecraft/worldgen/noise_settings/amplified.json", "{}")],
        )?;
        let mount = MountedJava::primary(root.path())?;
        let base = Arc::new(crate::registry::terrain_registry(&[]));
        assert!(
            matches!(registry_for_mount(mount.primary_path(), mount.id, base), Err(error) if error.kind() == io::ErrorKind::Unsupported)
        );
        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn mount(generator: &str) -> io::Result<(tempfile::TempDir, Save)> {
        let root = tempfile::tempdir()?;
        let region = crate::play::world::tests::java_world(root.path());
        let path = region.parent().unwrap().join("data/minecraft");
        fs::create_dir_all(&path)?;
        fs::write(
            path.join("world_gen_settings.dat"),
            nbt::encode_gzip_save(&settings(generator))?,
        )?;
        let (save, _) = Save::open_java(MountedJava::primary(root.path())?, None, None)?;
        Ok((root, save))
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn saved_fixed_biome_never_publishes_default_terrain() -> io::Result<()> {
        let (_root, save) =
            mount("{type:noise,settings:overworld,biome_source:{type:fixed,biome:desert}}")?;
        assert_eq!(save.seed, Some(17));
        assert!(save.generator().is_none());
        let columns = save.load_columns(
            [ChunkPos::new(-1, 0), ChunkPos::new(0, 0)].into_iter(),
            None,
        )?;
        assert!(columns[0].editable);
        assert!(!columns[1].editable && !columns[1].generated);
        Ok(())
    }

    #[test]
    fn saved_flat_preserves_layer_order_and_options() -> io::Result<()> {
        let saved = level::WorldGenSettings::from_nbt(settings(FLAT))?;
        let id = BuiltinDimension::Overworld;
        let flat = profile(id, saved.stem(id.id()))?.flat.unwrap();
        assert_eq!(
            flat["layers"],
            json!([
                {"height":1,"block":"minecraft:bedrock"},
                {"height":3,"block":"minecraft:gold_block"}
            ])
        );
        assert_eq!(flat["biome"], "minecraft:desert");
        assert_eq!(flat["features"], false);
        assert_eq!(flat["structure_overrides"], json!([]));
        Ok(())
    }

    const FLAT: &str = "{type:flat,settings:{layers:[{height:1,block:bedrock},{height:3,block:gold_block}],biome:desert,features:0b,lakes:0b,structure_overrides:[]}}";

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires the terrain and registry snapshots"]
    fn saved_flat_fills_only_missing_columns() -> io::Result<()> {
        let (_root, save) = mount(FLAT)?;
        assert!(save.is_flat());
        let columns = save.load_columns(
            [ChunkPos::new(-1, 0), ChunkPos::new(0, 0)].into_iter(),
            None,
        )?;
        let fresh = columns.iter().find(|column| column.generated).unwrap();
        assert_eq!(fresh.data.pos(), ChunkPos::new(0, 0));
        assert!(fresh.editable);
        assert_eq!(
            *fresh.data.block(0, -61, 0).unwrap().name(),
            "minecraft:gold_block"
        );
        assert_eq!(
            *fresh.data.block(0, -60, 0).unwrap().name(),
            "minecraft:air"
        );
        assert_eq!(*fresh.data.biome(0, -61, 0).unwrap(), "minecraft:desert");
        let stored = columns.iter().find(|column| !column.generated).unwrap();
        assert_eq!(
            *stored.data.block(-6, 63, 8).unwrap().name(),
            "minecraft:gold_block"
        );
        Ok(())
    }
}
