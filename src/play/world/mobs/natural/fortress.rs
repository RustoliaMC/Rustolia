//! ChunkGenerator.getMobsAt tests individual pieces. NaturalSpawner
//! additionally accepts any Nether-brick floor within the whole start.
use super::*;

type Bounds = [i32; 6];

pub(in crate::play::world) struct Fortress {
    outer: Bounds,
    pieces: Vec<Bounds>,
}

impl Fortress {
    fn new(pieces: Vec<Bounds>) -> Option<Self> {
        let mut outer = *pieces.first()?;
        for piece in &pieces[1..] {
            for i in 0..3 {
                outer[i] = outer[i].min(piece[i]);
                outer[i + 3] = outer[i + 3].max(piece[i + 3]);
            }
        }
        Some(Self { outer, pieces })
    }

    pub(super) fn contains(&self, point: [i32; 3], bricks: bool) -> bool {
        let inside = |bb: &Bounds| (0..3).all(|i| (bb[i]..=bb[i + 3]).contains(&point[i]));
        inside(&self.outer) && (bricks || self.pieces.iter().any(inside))
    }
}

// Resolve the existing reference list off the tick worker. No structure
// lookup may force an out-of-view chunk load or retain its owner.
pub(in crate::play::world) fn fortresses(
    prepared: &[save::Prepared],
    seed: i64,
) -> HashMap<ChunkPos, Vec<Arc<Fortress>>> {
    let mut seen = HashMap::new();
    let mut result = HashMap::<ChunkPos, Vec<Arc<Fortress>>>::new();
    for entry in prepared.iter().filter(|entry| entry.editable) {
        let pos = entry.data.pos();
        for &key in entry.data.fortress_references() {
            let start = ChunkPos::from_packed(key);
            if pos.x.abs_diff(start.x) > 8 || pos.z.abs_diff(start.z) > 8 {
                continue;
            }
            let cached = seen.entry(start).or_insert_with(|| {
                let pieces = match prepared.iter().find(|e| e.data.pos() == start) {
                    Some(origin) => origin.data.fortress_start_boxes()?,
                    None => crate::terrain::structure::fortress_boxes(seed, start),
                };
                Fortress::new(pieces).map(Arc::new)
            });
            if let Some(structure) = cached {
                result.entry(pos).or_default().push(structure.clone());
            }
        }
    }
    result
}
