//! Cartographer and buried treasure maps share the map ID checkpoint. Native locate does not
//! generate or ticket structure chunks, so keep the claimed starts with
//! that checkpoint, keyed by structure ID and packed start chunk.
use super::*;
use crate::nbt::Tag;
use crate::region::ChunkPos;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

const CLAIMS: &str = "rustolia:cartographer_starts";
pub(crate) type Discovered = BTreeMap<&'static str, BTreeSet<i64>>;

pub(super) fn read(root: Option<&Compound>) -> Option<Discovered> {
    let mut result = Discovered::new();
    let Some(tag) = root.and_then(|r| r.get(CLAIMS)) else {
        return Some(result);
    };
    let Tag::Compound(fields) = tag else {
        return None;
    };
    for (key, tag) in fields.iter() {
        let name = String::from_utf16(key.as_utf16()).ok()?;
        let id = crate::play::StructuresLocateEvent::structure(&name)?;
        let Tag::LongArray(entries) = tag else {
            return None;
        };
        let starts = entries.iter().copied().collect::<BTreeSet<_>>();
        if entries.len() != starts.len() || result.insert(id, starts).is_some() {
            return None;
        }
    }
    Some(result)
}

pub(super) fn write(root: &mut Compound, discovered: &Discovered) {
    if !discovered.is_empty() {
        let mut fields = Compound::new();
        for (&name, positions) in discovered {
            fields.insert(name, Tag::LongArray(positions.iter().copied().collect()));
        }
        root.insert(CLAIMS, Tag::Compound(fields));
    }
}

/// An immutable seed and an outline palette suffice to paint the entire
/// preview. All chests in a dimension can share the same renderer.
pub(crate) struct MapPreview {
    source: crate::generation::locate::BiomeSource,
    water: Vec<bool>,
}

impl std::fmt::Debug for MapPreview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MapPreview").finish_non_exhaustive()
    }
}

impl MapPreview {
    pub(crate) fn new(
        generator: &crate::generation::Generator,
        registry: &crate::registry::RegistrySnapshot,
    ) -> io::Result<Option<Arc<Self>>> {
        const BIOMES: &str = "minecraft:worldgen/biome";
        let Some(ids) = registry.tag_ids(BIOMES, "minecraft:water_on_map_outlines")? else {
            return Ok(None);
        };
        let mut water = vec![false; registry.entries(BIOMES).map_or(0, <[String]>::len)];
        for id in ids {
            *water
                .get_mut(id as usize)
                .ok_or_else(|| invalid("invalid map outline biome"))? = true;
        }
        Ok(Some(Arc::new(Self {
            source: generator.biome_source(),
            water,
        })))
    }
}

impl MapStore {
    pub(crate) fn claimed_starts(&self) -> Option<Arc<Discovered>> {
        self.state.lock().unwrap().discovered.clone()
    }

    pub(crate) fn claim_structure(&self, name: &'static str, pos: ChunkPos) -> Option<bool> {
        let mut state = self.state.lock().unwrap();
        let starts = state.discovered.as_mut()?;
        if starts.get(name).is_some_and(|keys| keys.contains(&pos.packed())) {
            return Some(false);
        }
        Arc::make_mut(starts).entry(name).or_default().insert(pos.packed());
        state.index_dirty = true;
        Some(true)
    }

    /// Publish the preview task with the new map under one lock. Two owners
    /// racing for the same unexplored destination cannot both acquire it.
    pub(crate) fn exploration(
        &self,
        [x, _, z]: [i32; 3],
        scale: u8,
        claim: Option<(&'static str, ChunkPos)>,
        preview: &Arc<MapPreview>,
    ) -> io::Result<Option<i32>> {
        let mut state = self.state.lock().unwrap();
        if let Some((name, key)) = claim {
            let Some(starts) = &state.discovered else {
                return Ok(None);
            };
            if starts
                .get(name)
                .is_some_and(|set| set.contains(&key.packed()))
            {
                return Ok(None);
            }
        }
        let map = MapData::fresh(x, z, scale, true, true, "minecraft:overworld".into());
        let id = Self::insert_locked(&mut state, map, None, Default::default())?;
        if let Some((name, key)) = claim {
            Arc::make_mut(state.discovered.as_mut().unwrap())
                .entry(name)
                .or_default()
                .insert(key.packed());
        }
        state.loaded.get_mut(&id).unwrap().preview = Some(preview.clone());
        drop(state);
        self.notify_initialized(id, "minecraft:overworld");
        Ok(Some(id))
    }

    /// Resolve the lazy preview on a connection or the save worker. A
    /// concurrent reader may have finished and painted further pixels.
    pub(super) fn render_preview(&self, id: i32, entry: &mut Cached) {
        let Some(preview) = entry.preview.take() else {
            return;
        };
        let colors = preview.source.explorer_preview(&entry.map, &preview.water);
        Arc::make_mut(&mut entry.map).colors = colors;
        let mut state = self.state.lock().unwrap();
        if let Some(current) = state.loaded.get_mut(&id) {
            if current.preview.take().is_some() {
                current.map = entry.map.clone();
            } else {
                entry.map = current.map.clone();
            }
        }
    }
}

#[test]
fn a_plugin_structure_claim_survives_saving_without_allocating_a_map() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    std::fs::write(root.path().join("rustolia.terrain"), crate::generation::MARKER)?;
    let maps = MapStore::open(root.path())?;
    let name = "minecraft:village_plains";
    let pos = ChunkPos::new(-4, 12);
    assert_eq!(maps.claim_structure(name, pos), Some(true));
    assert_eq!(maps.claim_structure(name, pos), Some(false));
    maps.save()?;
    let reopened = MapStore::open(root.path())?;
    assert_eq!(reopened.claim_structure(name, pos), Some(false));
    Ok(())
}
