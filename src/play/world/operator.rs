use super::*;
use crate::chunk::operator::{Edit, STRUCTURE, StructureArea};
use crate::nbt::Tag;
use crate::protocol_game::{StructureMode, StructureUpdateType};

pub(in crate::play) enum OperatorUpdate {
    Ignored,
    Updated,
    SizeDetected,
}

impl World {
    pub(in crate::play) fn edit_operator_block(
        &self,
        view: &View,
        edit: Edit,
    ) -> io::Result<OperatorUpdate> {
        let [x, y, z] = edit.pos();
        let key = ChunkPos::new(x >> 4, z >> 4);
        if self.copied()
            || !self.dimension().build_range().contains(&y)
            || view.chunk(key).is_none()
        {
            return Ok(OperatorUpdate::Ignored);
        }
        let center = view.center;
        let live = self.live.clone();
        let dirty = self.dirty.clone();
        self.dispatch(center, RequestMode::Resident, move |chunks| {
            if !live.owns(key) {
                return Ok(OperatorUpdate::Ignored);
            }
            if !chunks.get(&key).is_some_and(|loaded| {
                !loaded.copied && loaded.editable && loaded.writing.strong_count() == 0
            }) {
                return Ok(OperatorUpdate::Ignored);
            }
            let scanned = match &edit {
                Edit::Structure(packet)
                    if packet.mode == StructureMode::Save
                        && packet.update_type == StructureUpdateType::ScanArea
                        && !packet.name.is_empty() =>
                {
                    scan(chunks, &live, packet.pos, &packet.name)
                }
                _ => None,
            };
            let Some(loaded) = chunks.get_mut(&key) else {
                return Ok(OperatorUpdate::Ignored);
            };
            let mut snapshot = loaded.chunk.read().unwrap().as_ref().clone();
            let pos = edit.pos();
            let Some((old, state)) = snapshot.edit_operator_block(edit, scanned)? else {
                return Ok(OperatorUpdate::Ignored);
            };
            loaded.replace(Arc::new(snapshot));
            dirty.mark(key, loaded);
            loaded.publish(pos, &old, &state);
            Ok(if scanned.is_some() {
                OperatorUpdate::SizeDetected
            } else {
                OperatorUpdate::Updated
            })
        })?
    }
}

fn scan(chunks: &Chunks, live: &TickWorld, origin: [i32; 3], name: &str) -> Option<StructureArea> {
    let [x, _, z] = origin;
    let xmin = x - 80;
    let xmax = x + 80;
    let zmin = z - 80;
    let zmax = z + 80;
    let mut corners = 0;
    let mut min = [i32::MAX; 3];
    let mut max = [i32::MIN; 3];
    // Inspect only resident columns owned by this region. A scan cannot
    // acquire chunks or read block entities on a different region thread.
    for cx in (xmin >> 4)..=(xmax >> 4) {
        for cz in (zmin >> 4)..=(zmax >> 4) {
            let key = ChunkPos::new(cx, cz);
            let Some(loaded) = chunks.get(&key).filter(|_| live.owns(key)) else {
                continue;
            };
            let chunk = loaded.chunk.read().unwrap();
            for record in chunk.block_entities().ok()? {
                let Tag::Compound(fields) = record else {
                    continue;
                };
                if !matches!(fields.get("id"), Some(Tag::String(id)) if *id == STRUCTURE)
                    || !matches!(fields.get("mode"), Some(Tag::String(mode)) if *mode == "CORNER")
                    || !matches!(fields.get("name"), Some(Tag::String(value)) if *value == name)
                {
                    continue;
                }
                let (Some(&Tag::Int(x)), Some(&Tag::Int(y)), Some(&Tag::Int(z))) =
                    (fields.get("x"), fields.get("y"), fields.get("z"))
                else {
                    continue;
                };
                if !(xmin..=xmax).contains(&x)
                    || !(zmin..=zmax).contains(&z)
                    || [x, y, z] == origin
                    || !chunk
                        .block(x, y, z)
                        .is_some_and(|state| *state.name() == STRUCTURE)
                {
                    continue;
                }
                corners += 1;
                for (axis, point) in [x, y, z].into_iter().enumerate() {
                    min[axis] = min[axis].min(point);
                    max[axis] = max[axis].max(point);
                }
            }
        }
    }
    if corners == 0 {
        return None;
    }
    if corners == 1 {
        for (axis, point) in origin.into_iter().enumerate() {
            min[axis] = min[axis].min(point);
            max[axis] = max[axis].max(point);
        }
    }
    let offset = std::array::from_fn(|axis| min[axis] - origin[axis] + 1);
    let size = std::array::from_fn(|axis| max[axis] - min[axis] - 1);
    size.into_iter()
        .all(|length| length > 0)
        .then_some((offset, size))
}
