//! Tick-local block IDs. Each slot borrows the exact section from the
//! immutable terrain snapshot, so neither edits nor registry changes can
//! leave an ID attached to a replacement palette.
use super::*;
use crate::chunk::ChunkSection;
use std::cell::RefCell;

struct Section<'a> {
    key: [i32; 3],
    blocks: Option<&'a ChunkSection>,
    ids: Vec<Option<u32>>,
}

pub(super) fn reader<'a>(
    terrain: &'a HashMap<ChunkPos, Arc<ChunkData>>,
    registry: &'a RegistrySnapshot,
) -> impl Fn(i32, i32, i32) -> Option<u32> + 'a {
    // Direct mapping avoids another hash lookup on the common path.
    // Keep the two layers straddling the floor in separate slots.
    let slots = [const { RefCell::<Option<Section<'_>>>::new(None) }; 128];
    move |x, y, z| {
        let key @ [cx, sy, cz] = [x >> 4, y >> 4, z >> 4];
        let index = (cx & 7) | ((cz & 7) << 3) | ((sy & 1) << 6);
        let mut slot = slots[index as usize].borrow_mut();
        if slot.as_ref().is_none_or(|s| s.key != key) {
            let chunk = terrain.get(&ChunkPos::new(cx, cz))?;
            let section = chunk.section(sy);
            let mut ids = slot.take().map_or_else(Vec::new, |s| s.ids);
            ids.clear();
            let blocks = if let Some(palette) = section.and_then(ChunkSection::block_palette) {
                ids.extend(palette.iter().map(|state| registry.block_id(state)));
                section
            } else {
                // A sparse live section may be implicit air, whereas an
                // offline or out-of-height probe may be absent.
                ids.push(
                    chunk
                        .block(x, y, z)
                        .and_then(|state| registry.block_id(state)),
                );
                None
            };
            *slot = Some(Section { key, blocks, ids });
        }
        let entry = slot.as_ref()?;
        let palette_index = match entry.blocks {
            Some(section) if entry.ids.len() > 1 => {
                let index = ((y & 15) << 8) | ((z & 15) << 4) | (x & 15);
                section.block_index(index as usize)?
            }
            _ => 0,
        };
        entry.ids[palette_index]
    }
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn palette_ids_follow_the_snapshot_and_handle_aliases() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let mut terrain = HashMap::new();
    for cx in [-1, 7] {
        let key = ChunkPos::new(cx, -1);
        let mut chunk = ChunkData::new_flat(key, -1, 3, &[], "minecraft:plains").unwrap();
        chunk
            .set_block(cx * 16, -1, -1, BlockState::new("minecraft:stone"))
            .unwrap();
        terrain.insert(key, Arc::new(chunk));
    }
    let old = terrain.clone();
    Arc::make_mut(terrain.get_mut(&ChunkPos::new(-1, -1)).unwrap())
        .set_block(-16, -1, -1, BlockState::new("minecraft:dirt"))
        .unwrap();
    for view in [&old, &terrain] {
        let read = reader(view, &registry);
        for x in [-16, -1, 112, -16, 0] {
            for y in [-17, -1, 0, 16, 32, -1] {
                let expected = view
                    .get(&ChunkPos::new(x >> 4, -1))
                    .and_then(|c| c.block(x, y, -1))
                    .and_then(|s| registry.block_id(s));
                assert_eq!(read(x, y, -1), expected);
            }
        }
    }
    Ok(())
}
