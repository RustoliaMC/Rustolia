//! Resolve world features from level metadata and the selected data packs at startup.
use super::*;
use crate::nbt::Tag;
use crate::packs::{
    PackLocationInfo, PackType,
    repository::{Pack, PackDetector, PackSource},
};

pub(super) fn experimental(id: &str) -> bool {
    matches!(
        id,
        "minecraft:redstone_experiments" | "redstone_experiments"
    )
}

pub(in crate::play::world) fn requested_by_pack(root: &Path, id: &str, matches_feature: impl Fn(&str) -> bool) -> Option<bool> {
    // Only inspect packs accepted by the world's data pack loader. Use the
    // same metadata decoder for directory packs and archives.
    let path = root.join("datapacks").join(id.strip_prefix("file/")?);
    let supplier = PackDetector::default()
        .detect_pack_resources(&path.into())
        .ok()??;
    let location = PackLocationInfo {
        id: id.into(),
        title: id.into(),
        source: PackSource::World,
        known_pack_info: None,
    };
    let kind = PackType::ServerData;
    let metadata = Pack::read_pack_metadata(&location, &*supplier, kind.format(), kind).ok()??;
    Some(
        metadata
            .requested_features
            .iter()
            .any(|id| matches_feature(&id.to_string())),
    )
}

pub(in crate::play::world) fn redstone_experiments(
    metadata_root: &Path,
    pack_root: &Path,
    selected: &[String],
) -> bool {
    enabled(metadata_root, pack_root, selected, experimental)
}

fn minecart_improvements(id: &str) -> bool {
    matches!(
        id,
        "minecraft:minecart_improvements" | "minecart_improvements"
    )
}

impl World {
    pub(in crate::play) fn minecart_experiment(&self) -> bool {
        let pack_root = Self::datapack_root(&self.save);
        let copied = self.save.root().join("world");
        let metadata_root = if self.staged_copy() {
            &copied
        } else {
            pack_root
        };
        let selected = self.datapacks.read().unwrap().selection.enabled.clone();
        enabled(metadata_root, pack_root, &selected, minecart_improvements)
    }
}

fn enabled(
    metadata_root: &Path,
    pack_root: &Path,
    selected: &[String],
    matches_feature: fn(&str) -> bool,
) -> bool {
    if let Ok(save) = crate::level::LevelSave::inspect(metadata_root) {
        let data = save.metadata.fields();
        let includes = |tag: Option<&Tag>| {
            matches!(tag, Some(Tag::List(ids)) if ids.iter().any(
                |id| matches!(id, Tag::String(name) if matches_feature(&name.to_string_lossy()))
            ))
        };
        if includes(data.get("enabled_features"))
            || matches!(data.get("DataPacks"), Some(Tag::Compound(packs)) if includes(packs.get("Enabled")))
        {
            return true;
        }
    }
    selected
        .iter()
        .any(|id| requested_by_pack(pack_root, id, matches_feature) == Some(true))
}

#[test]
fn minecart_feature_reads_level_metadata_and_only_selected_world_packs() -> io::Result<()> {
    use crate::nbt::Compound;
    let root = tempfile::tempdir()?;
    let packs = tempfile::tempdir()?;
    let selected = ["file/rails".to_owned()];
    let pack = packs.path().join("datapacks/rails");
    std::fs::create_dir_all(&pack)?;
    std::fs::write(
        pack.join("pack.mcmeta"),
        r#"{"pack":{"description":"rails","min_format":[121,0],"max_format":[121,1]},"features":{"enabled":["minecraft:minecart_improvements"]}}"#,
    )?;
    let active = |ids: &[String]| enabled(root.path(), packs.path(), ids, minecart_improvements);
    assert!(!active(&[]));
    assert!(active(&selected));
    assert!(!redstone_experiments(root.path(), packs.path(), &selected));
    let mut data = Compound::new();
    data.insert("version", Tag::Int(19133));
    data.insert("DataVersion", Tag::Int(crate::chunk::DATA_VERSION));
    let mut version = Compound::new();
    version.insert("Id", Tag::Int(crate::chunk::DATA_VERSION));
    data.insert("Version", Tag::Compound(version));
    data.insert(
        "enabled_features",
        Tag::List(vec![Tag::String("minecraft:minecart_improvements".into())]),
    );
    let mut document = Compound::new();
    document.insert("Data", Tag::Compound(data));
    crate::level::LevelMetadata::from_nbt(document)?.write_new(root.path().join("level.dat"))?;
    assert!(active(&[]));
    assert!(!redstone_experiments(root.path(), packs.path(), &[]));
    Ok(())
}
