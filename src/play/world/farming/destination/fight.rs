//! Initial EnderDragonFight scan. Check persisted and currently published
//! arena columns, then install an inactive podium in one owner transaction.
use super::*;
use crate::nbt::Tag;
use crate::play::world::dragon::Scan;
use crate::portal::podium;
use crate::ticket::{FULL_CHUNK_LEVEL, MAX_TICKET_LEVEL};

impl World {
    pub(in crate::play::world) fn scan_end_arena(
        &self,
        saved: Option<Pos>,
    ) -> io::Result<Option<Scan>> {
        let center = ChunkPos::new(0, 0);
        let mut columns = Vec::with_capacity(17 * 17);
        // hasActiveExitPortal examines the block entities of the entire
        // arena. Only the four central columns can receive podium writes.
        for x in -8..=8 {
            for z in -8..=8 {
                let level = if (-1..=0).contains(&x) && (-1..=0).contains(&z) {
                    FULL_CHUNK_LEVEL
                } else {
                    MAX_TICKET_LEVEL
                };
                columns.push((ChunkPos::new(x, z), level));
            }
        }
        let mut ready = self.portal_columns(center, columns)?;
        if ready
            .columns
            .iter()
            .any(|(key, _)| !ready.data.contains_key(key) && !ready.empty.contains(key))
        {
            return Ok(None);
        }
        let _window = self.open_window(center, None, Some(&ready))?;
        let area = ready.columns.clone();
        let columns = area.iter().map(|&(p, _)| p).collect();
        let owner = self.live.clone();
        let mut prior = std::mem::take(&mut ready.data);
        self.apply_player_patch(center, columns, None, move |patch, chunks| {
            let defer = || Ok(Decision::Return(None));
            if !owner.owns_portal_columns(&area) {
                return defer();
            }
            for &(key, _) in area.iter() {
                if patch.writing.contains(&key) {
                    return defer();
                }
                let chunk = if let Some(chunk) = patch.terrain.get(&key) {
                    chunk
                } else {
                    if chunks.contains_key(&key) {
                        return defer();
                    }
                    if let Some(pending) = patch.sim.dirty.pending(key) {
                        prior.insert(key, pending.read().unwrap().clone());
                    }
                    let Some(chunk) = prior.get(&key) else {
                        continue;
                    };
                    chunk
                };
                match has_exit(chunk) {
                    Some(true) => return Ok(Decision::Return(Some(Scan::Active))),
                    Some(false) => {}
                    None => return defer(),
                }
            }
            if let Some(pos) = existing(patch) {
                return Ok(Decision::Return(Some(Scan::Podium(pos))));
            }
            let Ok(at) = podium::location(saved, patch.registry, |p| patch.block(p)) else {
                return defer();
            };
            if at[1] > 252 {
                return defer();
            }
            let Ok(steps) = podium::plan(at, false, |p| patch.block(p)) else {
                return defer();
            };
            for step in steps {
                let pos = step.pos;
                let Some(old) = patch.block(pos) else {
                    return defer();
                };
                if old == step.state {
                    continue;
                }
                // Refuse the entire scan when a stale block entity or an
                // unsupported state would be lost in a replacement.
                if !patch.terrain[&cell(pos)].bed_space(pos) || !patch.set(pos, step.state)? {
                    return defer();
                }
            }
            Ok(Decision::Publish(Some(Scan::Podium(at))))
        })
    }
}

fn has_exit(chunk: &ChunkData) -> Option<bool> {
    for tag in chunk.block_entities().ok()? {
        let Tag::Compound(entity) = tag else {
            return None;
        };
        let Tag::String(id) = entity.get("id")? else {
            return None;
        };
        // TheEndGatewayBlockEntity extends TheEndPortalBlockEntity.
        if *id == "minecraft:end_portal" || *id == "minecraft:end_gateway" {
            return Some(true);
        }
    }
    Some(false)
}

// Find the canonical, upright pattern in the origin column. As in the
// fight's BlockPattern, only the bedrock cells constrain a match.
fn existing(patch: &Patch<'_>) -> Option<Pos> {
    let bedrock = |pos| {
        patch
            .block(pos)
            .is_some_and(|s| *s.name() == "minecraft:bedrock")
    };
    for y in (1..=252).rev() {
        let at = [0, y, 0];
        if bedrock(at)
            && (1..4).all(|n| bedrock([0, y + n, 0]))
            && podium::plan(at, false, |_| None)
                .ok()?
                .iter()
                .filter(|step| *step.state.name() == "minecraft:bedrock")
                .all(|step| bedrock(step.pos))
        {
            return Some(at);
        }
    }
    None
}
