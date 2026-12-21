//! Resolve the world's feature set once, before any region starts evaluating dust.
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

fn requested_by_pack(root: &Path, id: &str) -> Option<bool> {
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
            .any(|id| experimental(&id.to_string())),
    )
}

pub(in crate::play::world) fn redstone_experiments(
    metadata_root: &Path,
    pack_root: &Path,
    selected: &[String],
) -> bool {
    if let Ok(save) = crate::level::LevelSave::inspect(metadata_root) {
        let data = save.metadata.fields();
        let includes = |tag: Option<&Tag>| {
            matches!(tag, Some(Tag::List(ids)) if ids.iter().any(
                |id| matches!(id, Tag::String(name) if experimental(&name.to_string_lossy()))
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
        .any(|id| requested_by_pack(pack_root, id) == Some(true))
}
