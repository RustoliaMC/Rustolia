//! Load world data packs using the pinned server data format and pack order.

mod archive;
mod overlay;

pub use overlay::DataPackOverlay;

use crate::packs::{
    FilePackResources, PackHandle, PackLocationInfo, PackType, PathPackResources,
    metadata::pack::PackMetadataSection, repository::PackSource, resources::ResourceFilterSection,
};
use overlay::Layer;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::Arc,
};

const KIND: PackType = PackType::ServerData;
pub const MAX_ENTRY_BYTES: u64 = 8 * 1024 * 1024;
const MAX_PACK_BYTES: u64 = 64 * 1024 * 1024;
const MAX_OVERLAY_BYTES: u64 = 256 * 1024 * 1024;
const MAX_RESOURCES: usize = 65_535;
// RegistryDataLoader's root-level registries, plus gameplay resources.
// Listing worldgen once also picks up its nested registry directories.
const RESOURCE_DIRECTORIES: &[&str] = &[
    "advancement",
    "banner_pattern",
    "block_transformer",
    "cat_sound_variant",
    "cat_variant",
    "chat_type",
    "chicken_sound_variant",
    "chicken_variant",
    "context_float_provider",
    "context_int_provider",
    "cow_sound_variant",
    "cow_variant",
    "damage_type",
    "decorated_pot_pattern",
    "dialog",
    "dimension",
    "dimension_type",
    "enchantment",
    "enchantment_provider",
    "frog_variant",
    "function",
    "instrument",
    "item_modifier",
    "jukebox_song",
    "loot_table",
    "painting_variant",
    "pig_sound_variant",
    "pig_variant",
    "predicate",
    "recipe",
    "slot_source",
    "sulfur_cube_archetype",
    "tags",
    "test_environment",
    "test_instance",
    "timeline",
    "trade_set",
    "trial_spawner",
    "trim_material",
    "trim_pattern",
    "villager_trade",
    "wolf_sound_variant",
    "wolf_variant",
    "world_clock",
    "worldgen",
    "zombie_nautilus_variant",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackDiagnosticKind {
    Missing,
    InvalidArchive,
    InvalidMetadata,
    IncompatibleFormat,
    InvalidResource,
}

#[derive(Debug)]
pub struct PackDiagnostic {
    pub pack_id: String,
    pub kind: PackDiagnosticKind,
    pub resource: Option<String>,
    pub error: io::Error,
}

#[derive(Debug)]
pub struct DataPackLoad {
    pub overlay: DataPackOverlay,
    /// Low to high priority, using the IDs stored in the world's data pack settings.
    pub enabled: Vec<String>,
    pub available: Vec<String>,
    pub diagnostics: Vec<PackDiagnostic>,
}

impl DataPackLoad {
    pub(crate) fn summary(&self) -> String {
        let mut message = format!(
            "{}\n{}\nOverlay: {}",
            pack_list("Enabled", &self.enabled),
            pack_list("Available", &self.available),
            self.overlay.summary()
        );
        for diagnostic in &self.diagnostics {
            use std::fmt::Write;
            let resource = diagnostic.resource.as_deref().unwrap_or("pack");
            let _ = write!(
                message,
                "\nRejected {:?} ({:?}, {resource}): {}",
                diagnostic.pack_id, diagnostic.kind, diagnostic.error
            );
        }
        message
    }
}

impl DataPackLoad {
    /// Fails when any pack was rejected, so a reload can keep the previous
    /// working data instead of applying a partial result.
    pub(crate) fn ensure_atomic(&self) -> io::Result<()> {
        let Some(first) = self.diagnostics.first() else {
            return Ok(());
        };
        let resource = first.resource.as_deref().unwrap_or("pack");
        Err(io::Error::other(format!(
            "Data pack {:?} is invalid ({resource}): {}; {} problem(s) found, keeping the previous data packs",
            first.pack_id,
            first.error,
            self.diagnostics.len()
        )))
    }
}

/// Where a newly enabled pack goes in the low-to-high priority list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Placement<'a> {
    First,
    Last,
    Before(&'a str),
    After(&'a str),
}

/// Insert `id` into `enabled` at `placement`. Rejects duplicates and unknown anchors.
pub(crate) fn place_pack(
    enabled: &mut Vec<String>,
    id: &str,
    placement: Placement<'_>,
) -> io::Result<()> {
    if enabled.iter().any(|pack| pack == id) {
        return Err(io::Error::other(format!(
            "Data pack {id:?} is already enabled"
        )));
    }
    let index = match placement {
        Placement::First => 0,
        Placement::Last => enabled.len(),
        Placement::Before(anchor) | Placement::After(anchor) => {
            let anchor = pack_id(anchor);
            let at = enabled
                .iter()
                .position(|pack| *pack == anchor)
                .ok_or_else(|| io::Error::other(format!("Data pack {anchor:?} is not enabled")))?;
            at + usize::from(matches!(placement, Placement::After(_)))
        }
    };
    enabled.insert(index, id.to_owned());
    Ok(())
}

pub(crate) fn pack_list(label: &str, packs: &[String]) -> String {
    format!("{label} data packs ({}): {}", packs.len(), packs.join(", "))
}

pub(crate) fn pack_id(id: &str) -> String {
    if id == "vanilla" || id.starts_with("file/") {
        id.to_owned()
    } else {
        format!("file/{id}")
    }
}

pub(crate) fn available_packs(world: &Path, enabled: &[String]) -> io::Result<Vec<String>> {
    let enabled: BTreeSet<_> = enabled.iter().collect();
    Ok(pack_files(world)?
        .into_keys()
        .filter(|id| !enabled.contains(id))
        .collect())
}

fn pack_files(world: &Path) -> io::Result<BTreeMap<String, (PathBuf, bool)>> {
    let mut packs = BTreeMap::new();
    let entries = match fs::read_dir(world.join("datapacks")) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(packs),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let entry = entry?;
        let kind = entry.file_type()?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if kind.is_dir() || (kind.is_file() && name.ends_with(".zip")) {
            packs.insert(format!("file/{name}"), (entry.path(), kind.is_file()));
        }
    }
    Ok(packs)
}

impl DataPackOverlay {
    /// Load the selected packs in order, inserting vanilla first if omitted. Newly
    /// discovered world packs follow in ID order unless listed as disabled.
    /// Disabled takes precedence if the same ID appears in both lists.
    pub fn discover(
        world: impl AsRef<Path>,
        enabled: &[String],
        disabled: &[String],
    ) -> io::Result<DataPackLoad> {
        let mut overlay = Self::vanilla();
        let available = pack_files(world.as_ref())?;

        let disabled = disabled
            .iter()
            .map(|id| pack_id(id))
            .collect::<BTreeSet<_>>();
        let mut seen = BTreeSet::new();
        let mut selected = Vec::new();
        let mut diagnostics = Vec::new();
        let mut remaining = MAX_OVERLAY_BYTES;
        let mut after_vanilla = false;
        let vanilla = (!enabled.iter().any(|id| id == "vanilla")).then(|| "vanilla".to_owned());
        for id in vanilla
            .into_iter()
            .chain(enabled.iter().map(|id| pack_id(id)))
            .chain(available.keys().cloned())
        {
            if !seen.insert(id.clone()) {
                continue;
            }
            if id == "vanilla" {
                after_vanilla = true;
                selected.push(id);
                continue;
            }
            if disabled.contains(&id) {
                continue;
            }
            let result = if let Some((path, zip)) = available.get(&id) {
                read_pack(&id, path, *zip, remaining)
            } else {
                Err(diagnostic(
                    &id,
                    PackDiagnosticKind::Missing,
                    None,
                    io::Error::new(io::ErrorKind::NotFound, "enabled data pack was not found"),
                ))
            };
            match result {
                Ok((layer, filter, bytes)) => {
                    remaining -= bytes;
                    overlay.apply(layer, filter, after_vanilla);
                    selected.push(id);
                }
                Err(error) => diagnostics.push(error),
            }
        }
        let selected_ids: BTreeSet<_> = selected.iter().collect();
        let available = available
            .into_keys()
            .filter(|id| !selected_ids.contains(id))
            .collect();
        Ok(DataPackLoad {
            overlay,
            available,
            enabled: selected,
            diagnostics,
        })
    }
}

fn read_pack(
    id: &str,
    path: &Path,
    zip: bool,
    budget: u64,
) -> Result<(Layer, ResourceFilterSection, u64), PackDiagnostic> {
    let location = PackLocationInfo {
        id: id.to_owned(),
        title: Value::String(id.to_owned()),
        source: PackSource::World,
        known_pack_info: None,
    };
    let pack: PackHandle = if zip {
        let result = archive::audit(path).and_then(|()| FilePackResources::new(location, path));
        Arc::new(
            result
                .map_err(|error| diagnostic(id, PackDiagnosticKind::InvalidArchive, None, error))?,
        )
    } else {
        let check = || {
            if !path.join("pack.mcmeta").symlink_metadata()?.is_file() {
                return Err(invalid("pack.mcmeta must be a regular file"));
            }
            Ok(())
        };
        check().map_err(|error| {
            diagnostic(
                id,
                PackDiagnosticKind::InvalidMetadata,
                Some("pack.mcmeta".into()),
                error,
            )
        })?;
        check_data_directory(path).map_err(|error| {
            diagnostic(
                id,
                PackDiagnosticKind::InvalidResource,
                Some("data".into()),
                error,
            )
        })?;
        Arc::new(PathPackResources::new(location, path.to_owned()))
    };

    let limit = budget.min(MAX_PACK_BYTES);
    let metadata = || {
        let supplier = pack
            .get_root_resource(&["pack.mcmeta"])
            .ok_or_else(|| invalid("missing pack.mcmeta"))?;
        let bytes = read_bounded(supplier.get()?, limit.min(MAX_ENTRY_BYTES))?;
        let value: Value = serde_json::from_slice(&bytes)?;
        let section = PackMetadataSection::parse(&value["pack"], KIND)?;
        let filter = value
            .get("filter")
            .map(parse_filter)
            .transpose()?
            .unwrap_or_default();
        Ok((section, filter, bytes.len() as u64))
    };
    let (metadata, filter, mut bytes) = metadata().map_err(|error| {
        diagnostic(
            id,
            PackDiagnosticKind::InvalidMetadata,
            Some("pack.mcmeta".into()),
            error,
        )
    })?;
    if !metadata.supported_formats.contains(KIND.format()) {
        return Err(diagnostic(
            id,
            PackDiagnosticKind::IncompatibleFormat,
            Some("pack.mcmeta".into()),
            invalid(format!(
                "pack format {} is outside {} through {}",
                KIND.format(),
                metadata.supported_formats.min,
                metadata.supported_formats.max
            )),
        ));
    }

    let mut layer = Layer::default();
    let mut count = 0;
    for namespace in pack.namespaces(KIND) {
        for &directory in RESOURCE_DIRECTORIES {
            let mut result = Ok(());
            pack.list_resources(KIND, &namespace, directory, &mut |resource, supplier| {
                if result.is_err() {
                    return;
                }
                let path = resource.path();
                let extension = if directory == "function" {
                    ".mcfunction"
                } else {
                    ".json"
                };
                if !path.ends_with(extension) {
                    return;
                }
                count += 1;
                let mut load = || {
                    if count > MAX_RESOURCES {
                        return Err(invalid("too many resources in data pack"));
                    }
                    let data = read_bounded(supplier.get()?, MAX_ENTRY_BYTES.min(limit - bytes))?;
                    bytes += data.len() as u64;
                    layer.insert(resource.namespace(), path, &data)
                };
                result = load().map_err(|error| {
                    diagnostic(
                        id,
                        PackDiagnosticKind::InvalidResource,
                        Some(resource.to_string()),
                        error,
                    )
                });
            });
            result?;
        }
    }
    Ok((layer, filter, bytes))
}

fn parse_filter(value: &Value) -> io::Result<ResourceFilterSection> {
    if let Some(block) = value.get("block").and_then(Value::as_array)
        && (block.len() > 256
            || block.iter().any(|entry| {
                ["namespace", "path"].iter().any(|key| {
                    entry
                        .get(*key)
                        .and_then(Value::as_str)
                        .is_some_and(|pattern| pattern.len() > 256)
                })
            }))
    {
        return Err(invalid("data pack filter exceeds pattern limits"));
    }
    ResourceFilterSection::parse(value)
}

fn check_data_directory(root: &Path) -> io::Result<()> {
    let data = root.join(KIND.directory());
    match data.symlink_metadata() {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => return Err(invalid("pack data must be a regular directory")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    }
    for entry in fs::read_dir(data)? {
        if entry?.file_type()?.is_symlink() {
            return Err(invalid("symlink in pack namespace directory"));
        }
    }
    Ok(())
}

fn read_bounded(reader: impl Read, limit: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(invalid("data pack decompressed size limit exceeded"));
    }
    Ok(bytes)
}

fn diagnostic(
    pack_id: &str,
    kind: PackDiagnosticKind,
    resource: Option<String>,
    error: io::Error,
) -> PackDiagnostic {
    PackDiagnostic {
        pack_id: pack_id.to_owned(),
        kind,
        resource,
        error,
    }
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::nbt::{Compound, Tag};
    use serde_json::json;

    pub(crate) fn write_pack(
        world: &Path,
        id: &str,
        filter: Option<Value>,
        files: &[(&str, &str)],
    ) -> io::Result<()> {
        let path = world.join("datapacks").join(id);
        fs::create_dir_all(&path)?;
        let mut metadata = json!({
            "pack": {"description": id, "min_format": [121, 0], "max_format": [121, 1]}
        });
        if let Some(filter) = filter {
            metadata["filter"] = filter;
        }
        fs::write(path.join("pack.mcmeta"), metadata.to_string())?;
        for (name, body) in files {
            let file = path.join("data").join(name);
            fs::create_dir_all(file.parent().unwrap())?;
            fs::write(file, body)?;
        }
        Ok(())
    }

    #[test]
    fn directory_and_archive_predicates_follow_pack_order_and_reload() -> io::Result<()> {
        let world = tempfile::tempdir()?;
        let single = r#"{"type":"minecraft:random_chance","chance":1}"#;
        let array = r#"[{"condition":"minecraft:random_chance","chance":0}]"#;
        write_pack(
            world.path(),
            "directory",
            None,
            &[("example/predicate/nested/check.json", single)],
        )?;
        let archive = world.path().join("datapacks/predicates.zip");
        write_predicate_zip(&archive, [
            ("pack.mcmeta", br#"{"pack":{"description":"Predicates","min_format":[121,0],"max_format":[121,1]}}"#.as_slice()),
            ("data/example/predicate/nested/check.json", array.as_bytes()),
        ]);
        let order = [
            "vanilla".into(),
            "file/directory".into(),
            "file/predicates.zip".into(),
        ];
        let first = DataPackOverlay::discover(world.path(), &order, &[])?;
        first.ensure_atomic()?;
        assert_eq!(
            first.overlay.predicate_json("example:nested/check"),
            Some(&serde_json::from_str(array)?)
        );
        let second = DataPackOverlay::discover(world.path(), &order[..2], &order[2..])?;
        second.ensure_atomic()?;
        assert_eq!(
            second.overlay.predicate_json("example:nested/check"),
            Some(&serde_json::from_str(single)?)
        );
        assert!(
            first
                .overlay
                .predicate_json("example:nested/check")
                .unwrap()
                .is_array()
        );

        let reversed = [order[0].clone(), order[2].clone(), order[1].clone()];
        let reversed = DataPackOverlay::discover(world.path(), &reversed, &[])?;
        reversed.ensure_atomic()?;
        assert_eq!(
            reversed
                .overlay
                .predicate_json("example:nested/check")
                .unwrap()["chance"],
            1
        );
        Ok(())
    }

    fn write_predicate_zip<'a>(
        path: &Path,
        entries: impl IntoIterator<Item = (&'a str, &'a [u8])>,
    ) {
        fn words(buffer: &mut Vec<u8>, words: &[u16]) {
            for word in words {
                buffer.extend(word.to_le_bytes());
            }
        }
        fn dwords(buffer: &mut Vec<u8>, words: &[u32]) {
            for word in words {
                buffer.extend(word.to_le_bytes());
            }
        }
        let mut file = Vec::new();
        let mut central = Vec::new();
        let mut count = 0;
        for (name, bytes) in entries {
            count += 1;
            let offset = file.len() as u32;
            let mut crc = flate2::Crc::new();
            crc.update(bytes);
            let sizes = [crc.sum(), bytes.len() as u32, bytes.len() as u32];
            let name_length = name.len() as u16;
            dwords(&mut file, &[0x0403_4b50]);
            words(&mut file, &[20, 0, 0, 0, 0]);
            dwords(&mut file, &sizes);
            words(&mut file, &[name_length, 0]);
            file.extend(name.as_bytes());
            file.extend(bytes);
            dwords(&mut central, &[0x0201_4b50]);
            words(&mut central, &[20, 20, 0, 0, 0, 0]);
            dwords(&mut central, &sizes);
            words(&mut central, &[name_length, 0, 0, 0, 0]);
            dwords(&mut central, &[0, offset]);
            central.extend(name.as_bytes());
        }
        let directory = [central.len() as u32, file.len() as u32];
        file.extend(central);
        dwords(&mut file, &[0x0605_4b50]);
        words(&mut file, &[0, 0, count, count]);
        dwords(&mut file, &directory);
        words(&mut file, &[0]);
        fs::write(path, file).unwrap();
    }

    #[test]
    fn bounded_reads_probe_one_byte_beyond_the_limit() {
        assert_eq!(read_bounded(&b"abc"[..], 3).unwrap(), b"abc");
        assert!(read_bounded(&b"abcd"[..], 3).is_err());
    }

    #[test]
    fn level_dat_pack_lists_are_used_in_saved_order() -> io::Result<()> {
        let world = tempfile::tempdir()?;
        let list = |names: &[&str]| {
            Tag::List(
                names
                    .iter()
                    .map(|name| Tag::String((*name).into()))
                    .collect(),
            )
        };
        let packs: Compound = [
            ("Enabled", list(&["vanilla", "file/z", "file/a"])),
            ("Disabled", list(&["file/d"])),
        ]
        .into_iter()
        .collect();
        let data: Compound = [
            ("version", Tag::Int(crate::level::ANVIL_VERSION)),
            ("DataVersion", Tag::Int(crate::chunk::DATA_VERSION)),
            ("DataPacks", Tag::Compound(packs)),
        ]
        .into_iter()
        .collect();
        let root = [("Data", Tag::Compound(data))].into_iter().collect();
        fs::write(
            world.path().join("level.dat"),
            crate::nbt::encode_gzip_save(&root)?,
        )?;
        let summary = crate::level::saved::LevelSummary::read(world.path())?;
        for id in ["a", "z", "d", "new"] {
            write_pack(world.path(), id, None, &[])?;
        }
        let (enabled, disabled) = summary.datapacks();
        let load = DataPackOverlay::discover(world.path(), enabled, disabled)?;
        assert_eq!(load.enabled, ["vanilla", "file/z", "file/a", "file/new"]);
        assert_eq!(load.available, ["file/d"]);
        let empty_world = tempfile::tempdir()?;
        let summary = crate::level::saved::LevelSummary::read(empty_world.path())?;
        let (enabled, disabled) = summary.datapacks();
        assert!(enabled.is_empty() && disabled.is_empty());
        Ok(())
    }

    #[test]
    fn filters_apply_to_lower_layers_and_keep_same_pack_resources() -> io::Result<()> {
        let world = tempfile::tempdir()?;
        write_pack(
            world.path(),
            "low",
            None,
            &[
                ("demo/recipe/drop.json", "{}"),
                ("demo/recipe/keep.json", "{}"),
                ("other/recipe/drop.json", "{}"),
                (
                    "demo/tags/item/shared.json",
                    r#"{"values":["minecraft:stone"]}"#,
                ),
                ("demo/painting_variant/drop.json", "{}"),
            ],
        )?;
        write_pack(
            world.path(),
            "high",
            Some(json!({"block": [{
                "namespace": "^demo$", "path": "^(recipe/drop|tags/item/shared|painting_variant/drop)\\.json$"
            }]})),
            &[
                (
                    "demo/tags/item/shared.json",
                    r#"{"values":["minecraft:dirt"]}"#,
                ),
                ("demo/worldgen/biome/custom.json", "{}"),
                ("demo/advancement/sample.json", "{}"),
            ],
        )?;
        let enabled = ["file/low".into(), "file/high".into()];
        let load = DataPackOverlay::discover(world.path(), &enabled, &[])?;
        assert!(load.diagnostics.is_empty(), "{:?}", load.diagnostics);
        assert!(load.overlay.recipe_json("demo:drop").is_none());
        assert!(load.overlay.recipe_json("other:drop").is_some());
        assert!(load.overlay.recipe_json("demo:keep").is_some());
        assert!(
            load.overlay
                .resource_json("painting_variant", "demo:drop")
                .is_none()
        );
        assert!(
            load.overlay
                .resource_json("worldgen/biome", "demo:custom")
                .is_some()
        );
        assert!(
            load.overlay
                .resource_json("advancement", "demo:sample")
                .is_some()
        );
        assert_eq!(
            load.overlay.resolve_tag("item", "demo:shared")?.unwrap(),
            [crate::data_core::Identifier::parse("minecraft:dirt")?]
        );
        Ok(())
    }

    #[test]
    fn placement_orders_packs_first_last_before_and_after() -> io::Result<()> {
        let base = || {
            vec![
                "vanilla".to_owned(),
                "file/a".to_owned(),
                "file/b".to_owned(),
            ]
        };
        let place = |id: &str, placement| {
            let mut enabled = base();
            place_pack(&mut enabled, id, placement).map(|()| enabled)
        };
        assert_eq!(
            place("file/n", Placement::First)?,
            ["file/n", "vanilla", "file/a", "file/b"]
        );
        assert_eq!(
            place("file/n", Placement::Last)?,
            ["vanilla", "file/a", "file/b", "file/n"]
        );
        assert_eq!(
            place("file/n", Placement::Before("a"))?,
            ["vanilla", "file/n", "file/a", "file/b"]
        );
        assert_eq!(
            place("file/n", Placement::After("file/a"))?,
            ["vanilla", "file/a", "file/n", "file/b"]
        );
        assert!(place("file/a", Placement::Last).is_err());
        assert!(place("file/n", Placement::After("file/zzz")).is_err());
        Ok(())
    }

    #[test]
    fn placement_order_sets_overlay_priority() -> io::Result<()> {
        let world = tempfile::tempdir()?;
        for (id, value) in [("low", "stone"), ("high", "dirt")] {
            write_pack(
                world.path(),
                id,
                None,
                &[(
                    "demo/tags/item/shared.json",
                    &format!(r#"{{"replace":true,"values":["minecraft:{value}"]}}"#),
                )],
            )?;
        }
        let tag = |order: &[&str]| -> io::Result<_> {
            let enabled: Vec<String> = order.iter().map(|id| (*id).to_owned()).collect();
            let load = DataPackOverlay::discover(world.path(), &enabled, &[])?;
            Ok(load.overlay.resolve_tag("item", "demo:shared")?.unwrap())
        };
        let dirt = crate::data_core::Identifier::parse("minecraft:dirt")?;
        let stone = crate::data_core::Identifier::parse("minecraft:stone")?;
        assert_eq!(tag(&["vanilla", "file/low", "file/high"])?, [dirt]);
        assert_eq!(tag(&["vanilla", "file/high", "file/low"])?, [stone]);
        Ok(())
    }

    #[test]
    fn invalid_pack_fails_atomic_reload_check() -> io::Result<()> {
        let world = tempfile::tempdir()?;
        write_pack(world.path(), "good", None, &[("demo/recipe/ok.json", "{}")])?;
        let enabled = ["file/good".to_owned()];
        let load = DataPackOverlay::discover(world.path(), &enabled, &[])?;
        load.ensure_atomic()?;
        write_pack(
            world.path(),
            "broken",
            None,
            &[("demo/tags/item/bad.json", "{not json")],
        )?;
        let enabled = ["file/good".to_owned(), "file/broken".to_owned()];
        let load = DataPackOverlay::discover(world.path(), &enabled, &[])?;
        let error = load.ensure_atomic().unwrap_err().to_string();
        assert!(error.contains("file/broken"), "{error}");
        assert!(error.contains("keeping the previous"), "{error}");
        Ok(())
    }
}
