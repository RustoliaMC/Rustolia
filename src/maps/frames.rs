//! MapItemSavedData frame markers are keyed by block position, not by
//! transient runtime entity id. A restored entity replaces its old id.
use super::{Arc, Compound, MapStore};
use crate::nbt::Tag;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MapFrame {
    pub pos: [i32; 3],
    pub rotation: i32,
    pub entity: i32,
}

impl MapFrame {
    pub(crate) fn new(pos: [i32; 3], face: u8, entity: i32) -> Self {
        // Direction.get2DDataValue, including the -1 for floor and ceiling.
        let rotation = [-90, -90, 180, 0, 90, 270][face as usize];
        Self {
            pos,
            rotation,
            entity,
        }
    }

    fn read(tag: &Tag) -> Option<Self> {
        let Tag::Compound(row) = tag else { return None };
        let Tag::IntArray(pos) = row.get("pos")? else {
            return None;
        };
        let Tag::Int(rotation) = row.get("rotation")? else {
            return None;
        };
        let Tag::Int(entity) = row.get("entity_id")? else {
            return None;
        };
        Some(Self {
            pos: pos.as_slice().try_into().ok()?,
            rotation: *rotation,
            entity: *entity,
        })
    }

    fn write(self, original: Option<&Tag>) -> Tag {
        let mut row = match original {
            Some(Tag::Compound(fields)) => fields.clone(),
            _ => Compound::new(),
        };
        row.insert("pos", Tag::IntArray(self.pos.to_vec()));
        row.insert("rotation", Tag::Int(self.rotation));
        row.insert("entity_id", Tag::Int(self.entity));
        Tag::Compound(row)
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Frames {
    pub(super) rows: Arc<Vec<MapFrame>>,
    pub(super) dirty: bool,
}

impl Frames {
    pub(super) fn load(original: Option<&Compound>) -> Self {
        let Some(Tag::Compound(fields)) = original.and_then(|root| root.get("data")) else {
            return Self::default();
        };
        let rows = match fields.get("frames") {
            Some(Tag::List(rows)) => rows.iter().filter_map(MapFrame::read).collect(),
            _ => Vec::new(),
        };
        Self {
            rows: Arc::new(rows),
            dirty: false,
        }
    }

    pub(super) fn save(&self, root: &mut Compound) {
        if !self.dirty {
            return;
        }
        let Some(Tag::Compound(fields)) = root.get_mut("data") else {
            return;
        };
        let old = match fields.get("frames") {
            Some(Tag::List(rows)) => rows.as_slice(),
            None => &[],
            _ => return,
        };
        // Preserve extensions on known rows and opaque rows from other writers.
        let mut rows: Vec<_> = old
            .iter()
            .filter(|row| MapFrame::read(row).is_none())
            .cloned()
            .collect();
        for &frame in self.rows.iter() {
            let previous = old
                .iter()
                .find(|tag| MapFrame::read(tag).is_some_and(|f| f.pos == frame.pos));
            rows.push(frame.write(previous));
        }
        if rows.is_empty() {
            fields.remove("frames");
        } else {
            fields.insert("frames", Tag::List(rows));
        }
    }
}

impl super::Cached {
    // Only projected icons count towards the vanilla tracked decoration
    // limit. MapItemSavedData also retains out-of-range frames by position.
    pub(super) fn tracked_markers(&self) -> usize {
        let map = &self.map;
        let scale = (1 << map.scale) as f32;
        let visible = |[x, z]: [f32; 2]| map.unlimited || x.abs().max(z.abs()) <= 63.;
        let delta = |v: i32, c: i32| (f64::from(v) - f64::from(c)) as f32 / scale;
        self.frames
            .rows
            .iter()
            .filter(|f| visible([delta(f.pos[0], map.x), delta(f.pos[2], map.z)]))
            .count()
            + self
                .banners
                .rows
                .iter()
                .filter(|b| visible(b.offset(map)))
                .count()
    }
}

impl MapStore {
    pub(crate) fn frame_markers(&self, id: i32) -> Arc<Vec<MapFrame>> {
        self.state
            .lock()
            .unwrap()
            .loaded
            .get(&id)
            .map(|cache| cache.frames.rows.clone())
            .unwrap_or_default()
    }

    // ItemFrame.interact checks this before the place event. A missing
    // MapItemSavedData does not prevent a stack from being framed.
    pub(crate) fn allows_frame(&self, id: i32, players: usize) -> bool {
        self.state
            .lock()
            .unwrap()
            .loaded
            .get(&id)
            .is_none_or(|cache| players + cache.tracked_markers() <= 256)
    }

    // MapItemSavedData.tickFrame. A cursor limit only prevents a new
    // decoration. Loading residents rebinds saved entity ids with zero
    // new slots, without registering unseen maps as viewed.
    pub(crate) fn tick_frame(&self, id: i32, marker: MapFrame, slots: usize) {
        let mut state = self.state.lock().unwrap();
        let Some(cache) = state.loaded.get_mut(&id) else {
            return;
        };
        if !cache.map.tracking {
            return;
        }
        let index = cache
            .frames
            .rows
            .iter()
            .position(|row| row.pos == marker.pos);
        if let Some(i) = index {
            if cache.frames.rows[i] == marker {
                return;
            }
            Arc::make_mut(&mut cache.frames.rows)[i] = marker;
        } else {
            if slots == 0 || cache.tracked_markers() >= slots {
                return;
            }
            Arc::make_mut(&mut cache.frames.rows).push(marker);
        }
        cache.frames.dirty = true;
        cache.dirty = true;
    }

    pub(crate) fn remove_frame(&self, id: i32, marker: MapFrame) {
        let mut state = self.state.lock().unwrap();
        if let Some(cache) = state.loaded.get_mut(&id) {
            let frames = &mut cache.frames;
            if let Some(i) = frames
                .rows
                .iter()
                .position(|row| row.pos == marker.pos && row.entity == marker.entity)
            {
                Arc::make_mut(&mut frames.rows).remove(i);
                frames.dirty = true;
                cache.dirty = true;
            }
        }
    }
}
