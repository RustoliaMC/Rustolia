use super::{
    Arc, Item, MapData, Player, RegistrySnapshot, Session, coordinate, invalid, io, put_varint,
    rotation,
};
use crate::maps::MapBanner;
use crate::region::ChunkPos;

impl Player {
    pub(in crate::play::game) fn use_map_banner(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
        slot: usize,
    ) -> io::Result<bool> {
        if let Some(store) = &session.world.maps
            && let Some(id) = self.inventory[slot].as_ref().and_then(Item::map_id)
            && let Some(map) = store.get(id)?
        {
            let store = store.clone();
            let world = session.world.access();
            let time = session.level_time.game_time();
            let carriers = session.world.carriers.clone();
            let limit = session.world.map_settings.cursor_limit;
            let key = ChunkPos::new(pos[0] >> 4, pos[2] >> 4);
            if !session.slot.on_owner(&session.world.live, move || {
                // All disk reads happen before owner dispatch. Keep the
                // map resident until the authoritative block has been read.
                let _resident = map;
                let Some(chunk) = world.owned_chunk(key) else {
                    return false;
                };
                let Ok(Some(banner)) = chunk.banner_at(pos) else {
                    return false;
                };
                store.toggle_banner(id, pos, banner, time, carriers.count(id), limit)
            })? {
                return Ok(false);
            }
        }
        // MapItem.useOn still succeeds for a filled map without saved data.
        self.swing_interaction(session, slot == 40, true)?;
        Ok(true)
    }
}

impl super::super::map_paint::Painter {
    pub(in crate::play::game) fn check_banners(
        session: &Session<'_>,
        id: i32,
        map: &MapData,
        banners: Arc<Vec<MapBanner>>,
        sampled: &[u128; 129],
    ) -> io::Result<()> {
        let scale = 1i64 << map.scale;
        let pixel =
            |v: i32, center: i32| i64::from(v).div_euclid(scale) - i64::from(center) / scale + 64;
        let stale = |row: &MapBanner, chunk: &crate::chunk::ChunkData| {
            chunk
                .banner_at(row.pos)
                .is_ok_and(|banner| banner.is_none_or(|b| !row.matches(&b)))
        };
        // Only enqueue owner work for a mismatch in a visible publication.
        let mut candidates = Vec::new();
        for (index, row) in banners.iter().enumerate() {
            let [x, _, z] = row.pos;
            let i = pixel(x, map.x);
            let j = pixel(z, map.z);
            if !(0..128).contains(&i)
                || !(-1..128).contains(&j)
                || sampled[(j + 1) as usize] & (1u128 << i) == 0
            {
                continue;
            }
            let key = ChunkPos::new(x >> 4, z >> 4);
            if session
                .view
                .chunk(key)
                .is_some_and(|chunk| stale(row, &chunk))
            {
                candidates.push((index, key));
            }
        }
        if candidates.is_empty() {
            return Ok(());
        }
        let Some(store) = session.world.maps.clone() else {
            return Ok(());
        };
        let world = session.world.access();
        session.slot.on_owner(&session.world.live, move || {
            let removed = candidates
                .into_iter()
                .filter_map(|(index, key)| {
                    let chunk = world.owned_chunk(key)?;
                    let row = &banners[index];
                    stale(row, &chunk).then_some(row.pos)
                })
                .collect();
            store.clear_banners(id, &banners, &removed);
        })
    }
}

// Saved banners precede the player decorations when a map is restored.
// Retain the wire data until the shared marker set actually changes.
#[derive(Default)]
pub(super) struct Icons {
    rows: Arc<Vec<MapBanner>>,
    pub(super) restored: Vec<u8>,
    pub(super) placed: Vec<u8>,
    pub(super) count: usize,
}

impl Icons {
    pub(super) fn sync(
        &mut self,
        map: &MapData,
        rows: Arc<Vec<MapBanner>>,
        registry: &RegistrySnapshot,
    ) -> io::Result<bool> {
        if Arc::ptr_eq(&self.rows, &rows) {
            return Ok(false);
        }
        let changed = !(rows.is_empty() && self.rows.is_empty());
        self.restored.clear();
        self.placed.clear();
        self.count = 0;
        for row in rows.iter() {
            let [dx, dz] = row.offset(map);
            if !map.unlimited && dx.abs().max(dz.abs()) > 63. {
                continue;
            }
            let kind = registry
                .id(
                    "minecraft:map_decoration_type",
                    &format!("minecraft:banner_{}", row.color),
                )
                .ok_or_else(|| invalid("unknown banner map decoration"))?;
            let rot = row.placed.map_or(8, |time| rotation(map, 180., time));
            let caption = row
                .name
                .as_deref()
                .and_then(crate::play::time::literal_component)
                .and_then(|tag| crate::nbt::write_network(&tag).ok())
                // Unusually large imported labels must not crowd out the
                // pixel patch or other decorations in a VarInt21 frame.
                .filter(|name| self.restored.len() + self.placed.len() + name.len() <= 1 << 20);
            let bytes = if row.placed.is_some() {
                &mut self.placed
            } else {
                &mut self.restored
            };
            put_varint(bytes, kind as usize);
            bytes.extend([
                coordinate(dx) as u8,
                coordinate(dz) as u8,
                rot,
                caption.is_some() as u8,
            ]);
            if let Some(caption) = caption {
                bytes.extend_from_slice(&caption);
            }
            self.count += 1;
        }
        self.rows = rows;
        Ok(changed)
    }
}
