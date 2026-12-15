use super::*;
use crate::advancements::Event;

// Only cache the last reconstructed layout. A stored start takes precedence
// even if it enters active simulation after the player first saw a reference.
pub(super) struct Start {
    id: String,
    pos: ChunkPos,
    pieces: Vec<[i32; 6]>,
}

fn contains(boxes: &[[i32; 6]], pos: [i32; 3]) -> bool {
    boxes
        .iter()
        .any(|bounds| (0..3).all(|i| (bounds[i]..=bounds[i + 3]).contains(&pos[i])))
}

impl Progress {
    fn inside(&mut self, world: &World, source: ChunkPos, id: &str, point: [i32; 3]) -> bool {
        if let Some(origin) = world.resident_column(source) {
            return origin
                .structure_start_boxes(id)
                .is_some_and(|boxes| contains(&boxes, point));
        }
        let Some(seed) = world.seed().filter(|_| !world.copied()) else {
            return false;
        };
        if self
            .structure
            .as_ref()
            .is_none_or(|start| start.pos != source || start.id != id)
        {
            use crate::terrain::structure::{fortress_boxes, stronghold_boxes};
            let pieces = match (world.dimension(), id) {
                (BuiltinDimension::Overworld, "minecraft:stronghold") => {
                    stronghold_boxes(seed, source, world.flat())
                }
                (BuiltinDimension::Nether, "minecraft:fortress") => fortress_boxes(seed, source),
                _ => return false,
            };
            self.structure = Some(Start {
                id: id.to_owned(),
                pos: source,
                pieces,
            });
        }
        contains(&self.structure.as_ref().unwrap().pieces, point)
    }
}

impl Player {
    pub(super) fn advance_structures(
        &mut self,
        session: &mut Session<'_>,
        point: [i32; 3],
    ) -> io::Result<()> {
        let pos = ChunkPos::new(point[0] >> 4, point[2] >> 4);
        let Some(chunk) = session.view.chunk(pos) else {
            return Ok(());
        };
        let Some(tree) = self.advancements.as_ref().map(|p| p.tree.clone()) else {
            return Ok(());
        };
        let Some(entries) = tree.events.get(&Event::Structure) else {
            return Ok(());
        };
        for (id, targets) in entries {
            let progress = self.advancements.as_mut().unwrap();
            if targets
                .iter()
                .all(|&target| progress.completed.contains(&target.0) || progress.granted(target))
            {
                continue;
            }
            // StructureManager.getStructureWithPieceAt tests individual pieces,
            // not the hull around the start or the mere presence of a reference.
            let trial = id == "minecraft:trial_chambers"
                && !session.world.copied()
                && session.world.dimension() == BuiltinDimension::Overworld
                && chunk.trial_piece_contains(point);
            if trial
                || chunk.structure_references(id).iter().any(|&key| {
                    let source = ChunkPos::from_packed(key);
                    source.x.abs_diff(pos.x) <= 8
                        && source.z.abs_diff(pos.z) <= 8
                        && progress.inside(session.world, source, id, point)
                })
            {
                self.trigger_advancements(session, targets.iter().copied())?;
            }
        }
        Ok(())
    }
}
