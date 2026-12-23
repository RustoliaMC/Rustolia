//! Initial EnderDragonFight scan. Check persisted and currently published
//! arena columns and recover or install the exit podium in one transaction.
use super::*;
use crate::nbt::Tag;
use crate::play::world::dragon::Scan;
use crate::portal::podium;
use crate::ticket::{FULL_CHUNK_LEVEL, MAX_TICKET_LEVEL};

impl World {
    pub(in crate::play::world) fn scan_end_arena(
        &self,
        saved: Option<Pos>,
        recover_killed: bool,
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
            let mut active = recover_killed;
            let mut exits = Vec::new();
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
                if !find_exits(chunk, |pos| {
                    active = true;
                    if saved.is_none() {
                        exits.push(pos);
                    }
                }) {
                    return defer();
                }
            }
            let bedrock = |pos @ [x, y, z]: [i32; 3]| {
                let key = cell(pos);
                patch
                    .terrain
                    .get(&key)
                    .or_else(|| prior.get(&key))
                    .and_then(|chunk| chunk.block(x, y, z))
                    .is_some_and(|s| *s.name() == "minecraft:bedrock")
            };
            let found = active
                .then_some(saved)
                .flatten()
                .or_else(|| exits.into_iter().find_map(|pos| near_exit(pos, &bedrock)))
                .or_else(|| existing(bedrock));
            if let Some(pos) = found {
                let scan = if active {
                    Scan::Active(pos)
                } else {
                    Scan::Podium(pos)
                };
                return Ok(Decision::Return(Some(scan)));
            }
            let Ok(at) = podium::location(saved, patch.registry, |p| patch.block(p)) else {
                return defer();
            };
            if at[1] > 252 {
                return defer();
            }
            if active {
                if !super::defeat::place_podium(patch, at)? {
                    return defer();
                }
                return Ok(Decision::Publish(Some(Scan::Active(at))));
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

fn find_exits(chunk: &ChunkData, mut visit: impl FnMut(Pos)) -> bool {
    let Ok(entries) = chunk.block_entities() else {
        return false;
    };
    for tag in entries {
        let Tag::Compound(entity) = tag else {
            return false;
        };
        let Some(Tag::String(id)) = entity.get("id") else {
            return false;
        };
        // TheEndGatewayBlockEntity extends TheEndPortalBlockEntity.
        if *id == "minecraft:end_portal" || *id == "minecraft:end_gateway" {
            let (Some(Tag::Int(x)), Some(Tag::Int(y)), Some(Tag::Int(z))) =
                (entity.get("x"), entity.get("y"), entity.get("z"))
            else {
                return false;
            };
            visit([*x, *y, *z]);
        }
    }
    true
}

fn near_exit([x, y, z]: Pos, bedrock: &impl Fn(Pos) -> bool) -> Option<Pos> {
    for y in y.saturating_sub(3).max(1)..=y.saturating_add(1).min(252) {
        for dx in -3..=3 {
            for dz in -3..=3 {
                let at = [x.saturating_add(dx), y, z.saturating_add(dz)];
                if matches_podium(at, bedrock) {
                    return Some(at);
                }
            }
        }
    }
    None
}

// Find the canonical, upright pattern in the origin column. As in the
// fight's BlockPattern, only the bedrock cells constrain a match.
fn existing(bedrock: impl Fn(Pos) -> bool) -> Option<Pos> {
    (1..=252)
        .rev()
        .map(|y| [0, y, 0])
        .find(|&at| matches_podium(at, &bedrock))
}

fn matches_podium(at @ [x, y, z]: Pos, bedrock: &impl Fn(Pos) -> bool) -> bool {
    x.unsigned_abs() <= 29_999_996
        && z.unsigned_abs() <= 29_999_996
        && bedrock(at)
        && (1..4).all(|n| bedrock([x, y + n, z]))
        && podium::plan(at, false, |_| None).is_ok_and(|steps| {
            steps.iter()
                .filter(|step| *step.state.name() == "minecraft:bedrock")
                .all(|step| bedrock(step.pos))
        })
}

#[test]
fn active_pattern_search_finds_the_podium_from_an_exit_cell() {
    let anchor = [-14, 72, 3];
    let bedrock: HashSet<_> = podium::plan(anchor, false, |_| None)
        .unwrap()
        .into_iter()
        .filter(|step| *step.state.name() == "minecraft:bedrock")
        .map(|step| step.pos)
        .collect();
    let portal = [-16, 72, 4];
    assert_eq!(near_exit(portal, &|pos| bedrock.contains(&pos)), Some(anchor));
    assert_eq!(near_exit([5, 70, 3], &|pos| bedrock.contains(&pos)), None);
}
