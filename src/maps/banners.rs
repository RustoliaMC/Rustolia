//! MapBanner.CODEC and the dimension-independent marker set of a saved map.
use super::{Arc, Compound, MapData, MapStore};
use crate::chunk::Banner;
use crate::nbt::Tag;
use crate::player_data::DYE_COLORS;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug)]
pub(crate) struct MapBanner {
    pub pos: [i32; 3],
    pub color: &'static str,
    pub name: Option<Arc<Tag>>,
    // toggleBanner adds at the block center with a level for rotation.
    // The SavedData constructor restores at integer X/Z without a level.
    pub placed: Option<i64>,
}

impl MapBanner {
    fn position(row: &Tag) -> Option<[i32; 3]> {
        let Tag::Compound(row) = row else { return None };
        let Tag::IntArray(pos) = row.get("pos")? else {
            return None;
        };
        pos.as_slice().try_into().ok()
    }

    fn read(row: &Tag) -> Option<Self> {
        let pos = Self::position(row)?;
        let Tag::Compound(row) = row else { return None };
        let color = match row.get("color") {
            Some(Tag::String(color)) => DYE_COLORS.into_iter().find(|&s| *color == s),
            _ => None,
        }
        .unwrap_or("white");
        let name = row
            .get("name")
            .filter(|v| matches!(v, Tag::String(_) | Tag::Compound(_) | Tag::List(_)))
            .map(|value| {
                // ComponentSerialization reduces an unstyled literal to its string.
                if let Tag::Compound(fields) = value
                    && fields.len() == 1
                    && let Some(text @ Tag::String(_)) = fields.get("text")
                {
                    return Arc::new(text.clone());
                }
                Arc::new(value.clone())
            });
        Some(Self {
            pos,
            color,
            name,
            placed: None,
        })
    }

    pub(crate) fn matches(&self, banner: &Banner) -> bool {
        self.color == banner.color && self.name.as_deref() == banner.name.as_ref()
    }

    pub(crate) fn offset(&self, map: &MapData) -> [f32; 2] {
        let center = if self.placed.is_some() { 0.5 } else { 0. };
        let scale = (1 << map.scale) as f32;
        let delta = |coord: i32, origin: i32| {
            (f64::from(coord) + center - f64::from(origin)) as f32 / scale
        };
        [delta(self.pos[0], map.x), delta(self.pos[2], map.z)]
    }

    fn write(&self, previous: Option<&Tag>) -> Tag {
        // Preserve the original spelling, explicit defaults and extensions
        // on imported rows when editing a different marker.
        if self.placed.is_none()
            && let Some(row) = previous
        {
            return row.clone();
        }
        let mut row = match previous {
            Some(Tag::Compound(fields)) => fields.clone(),
            _ => Compound::new(),
        };
        row.insert("pos", Tag::IntArray(self.pos.to_vec()));
        if self.color == "white" {
            row.remove("color");
        } else {
            row.insert("color", Tag::String(self.color.into()));
        }
        if let Some(name) = &self.name {
            row.insert("name", (**name).clone());
        } else {
            row.remove("name");
        }
        Tag::Compound(row)
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Banners {
    pub(super) rows: Arc<Vec<MapBanner>>,
    pub(super) dirty: bool,
    opaque: bool,
}

impl Banners {
    pub(super) fn load(root: &Compound) -> Self {
        let Some(Tag::Compound(data)) = root.get("data") else {
            return Self::default();
        };
        let Some(value) = data.get("banners") else {
            return Self::default();
        };
        let Tag::List(tags) = value else {
            return Self {
                opaque: true,
                ..Self::default()
            };
        };
        if tags
            .first()
            .is_some_and(|row| !matches!(row, Tag::Compound(_)))
        {
            return Self {
                opaque: true,
                ..Self::default()
            };
        }
        let mut indices = HashMap::new();
        let mut rows = Vec::new();
        for row in tags.iter().filter_map(MapBanner::read) {
            if let Some(&i) = indices.get(&row.pos) {
                rows[i] = row;
            } else {
                indices.insert(row.pos, rows.len());
                rows.push(row);
            }
        }
        Self {
            rows: Arc::new(rows),
            ..Self::default()
        }
    }

    pub(super) fn save(&self, root: &mut Compound) {
        if !self.dirty {
            return;
        }
        let Some(Tag::Compound(data)) = root.get_mut("data") else {
            return;
        };
        let mut previous = HashMap::new();
        let mut rows = Vec::new();
        if let Some(Tag::List(tags)) = data.get("banners") {
            for tag in tags {
                if let Some(pos) = MapBanner::position(tag) {
                    previous.insert(pos, tag);
                } else {
                    rows.push(tag.clone());
                }
            }
        }
        let capacity = (self.rows.len() * 4)
            .div_ceil(3)
            .next_power_of_two()
            .max(16);
        let mut ordered: Vec<_> = self.rows.iter().collect();
        ordered.sort_by_cached_key(|row| super::data::banner_hash(row.pos) & (capacity - 1));
        rows.extend(
            ordered
                .into_iter()
                .map(|row| row.write(previous.get(&row.pos).copied())),
        );
        if rows.is_empty() {
            data.remove("banners");
        } else {
            data.insert("banners", Tag::List(rows));
        }
    }
}

impl MapStore {
    pub(crate) fn banner_markers(&self, id: i32) -> Arc<Vec<MapBanner>> {
        self.state
            .lock()
            .unwrap()
            .loaded
            .get(&id)
            .map(|entry| entry.banners.rows.clone())
            .unwrap_or_default()
    }

    pub(crate) fn toggle_banner(
        &self,
        id: i32,
        pos: [i32; 3],
        banner: Banner,
        time: i64,
        players: usize,
        limit: usize,
    ) -> bool {
        let mut state = self.state.lock().unwrap();
        let Some(cache) = state.loaded.get_mut(&id) else {
            return false;
        };
        let map = &cache.map;
        let scale = f64::from(1 << map.scale);
        let in_range = |coord: i32, center: i32| {
            (f64::from(coord) + 0.5 - f64::from(center)).abs() <= 63. * scale
        };
        if cache.banners.opaque || !in_range(pos[0], map.x) || !in_range(pos[2], map.z) {
            return false;
        }
        let index = cache.banners.rows.iter().position(|row| row.pos == pos);
        if let Some(i) = index
            && cache.banners.rows[i].matches(&banner)
        {
            Arc::make_mut(&mut cache.banners.rows).remove(i);
        } else {
            // Paper counts actual tracked decorations. Removal always wins
            // and isTrackedCountOverLimit uses a strict greater-than test.
            if players + cache.tracked_markers() > limit {
                return false;
            }
            let Some(color) = DYE_COLORS.into_iter().find(|&s| banner.color == s) else {
                return false;
            };
            let next = MapBanner {
                pos,
                color,
                name: banner.name.map(Arc::new),
                placed: Some(time),
            };
            let rows = Arc::make_mut(&mut cache.banners.rows);
            if let Some(i) = index {
                rows[i] = next;
            } else {
                rows.push(next);
            }
        }
        cache.banners.dirty = true;
        cache.dirty = true;
        true
    }

    pub(crate) fn clear_banners(
        &self,
        id: i32,
        expected: &Arc<Vec<MapBanner>>,
        stale: &HashSet<[i32; 3]>,
    ) {
        let mut state = self.state.lock().unwrap();
        let Some(cache) = state.loaded.get_mut(&id) else {
            return;
        };
        // Another player may already have toggled a new banner at this
        // position. Defer to the next paint pass if the snapshot changed.
        if !stale.is_empty() && Arc::ptr_eq(expected, &cache.banners.rows) {
            Arc::make_mut(&mut cache.banners.rows).retain(|row| !stale.contains(&row.pos));
            cache.banners.dirty = true;
            cache.dirty = true;
        }
    }
}
