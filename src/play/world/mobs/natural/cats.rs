//! CatSpawner is a regional custom spawner, independent of the creature
//! cap and the 400-tick animal pass. Only occupied POIs define a village.
//! An ordinary bed, including one slept in by a player, is not a claim.
use super::*;
use crate::auxiliary::{Auxiliary, PoiType};

pub(in crate::play::world) struct Claim {
    pub(in crate::play::world::mobs) pos: [i32; 3],
    pub(in crate::play::world::mobs) kind: PoiType,
    pub(in crate::play::world::mobs) count: i32,
}

/// Read side records off the tick worker, using the same dimension directory
/// as the native terrain. No access to copied POIs or speculative loads.
pub(in crate::play::world) fn claims(
    prepared: &[save::Prepared],
    save: &save::Save,
) -> io::Result<HashMap<ChunkPos, Vec<Claim>>> {
    let mut by_chunk = HashMap::new();
    let dimension = crate::level::Dimension {
        id: BuiltinDimension::Overworld.id().into(),
        path: save.root().to_owned(),
    };
    let mut columns = prepared
        .iter()
        .filter(|p| p.editable && !p.generated)
        .peekable();
    if columns.peek().is_none() {
        return Ok(by_chunk);
    }
    let poi = Auxiliary::inspect(&dimension)?.poi_batch(columns.clone().map(|p| p.data.pos()))?;
    for (entry, chunk) in columns.zip(poi) {
        let key = entry.data.pos();
        save.track_poi(
            &entry.data,
            chunk.as_ref().is_some_and(|chunk| !chunk.is_empty()),
        );
        let Some(chunk) = chunk else { continue };
        let occupied: Vec<_> = chunk
            .sections()
            .values()
            .filter(|section| section.valid)
            .flat_map(|section| &section.records)
            .filter_map(|record| {
                // Our own snapshot is only a mirror. Resident memories
                // release these tickets even between two checkpoints.
                if chunk.managed(record.pos) {
                    return None;
                }
                let kind = record.kind()?;
                // All of the registered job sites, meeting and home are the
                // only ticket-bearing POIs in the pinned village tag.
                (kind.max_tickets > 0 && record.is_occupied() == Some(true)).then_some(Claim {
                    count: kind.max_tickets - record.free_tickets,
                    pos: record.pos,
                    kind,
                })
            })
            .collect();
        if !occupied.is_empty() {
            by_chunk.insert(key, occupied);
        }
    }
    Ok(by_chunk)
}

impl Simulation {
    pub(super) fn finalize_cat(&self, mob: &mut Mob, hut: bool, rng: &mut impl RandomSource) {
        if hut {
            mob.cat.initialize_in_hut(rng);
        } else {
            mob.cat.initialize(rng, self.clock.moon().1 >= 0.9);
        }
    }

    fn nearby_cats(&self, chunks: &Chunks, [x, y, z]: [i32; 3], r: i32) -> usize {
        let bounds = CollisionBox {
            min: [f64::from(x - r), f64::from(y - 8), f64::from(z - r)],
            max: [f64::from(x + r + 1), f64::from(y + 9), f64::from(z + r + 1)],
        };
        let state = self.state.lock().unwrap();
        let mut count = 0;
        for cx in (x - r - 1) >> 4..=(x + r + 1) >> 4 {
            for cz in (z - r - 1) >> 4..=(z + r + 1) >> 4 {
                let key = ChunkPos::new(cx, cz);
                if chunks.contains_key(&key)
                    && let Some(group) = state.by_chunk.get(&key)
                {
                    count += group
                        .iter()
                        .filter(|m| {
                            m.kind == Kind::Cat && bounds.intersects_entity(&m.body(m.pose.pos))
                        })
                        .count();
                }
            }
        }
        count
    }

    pub(in crate::play::world) fn tick_cat_spawner(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
    ) -> io::Result<()> {
        if !self.populate
            || self.dimension != BuiltinDimension::Overworld
            || !self.clock.rules().spawn_mobs
        {
            return Ok(());
        }
        chunks.cat_spawn_delay -= 1;
        if chunks.cat_spawn_delay > 0 {
            return Ok(());
        }
        chunks.cat_spawn_delay = 1200;
        let local = self.players.spawner_players(live);
        if local.is_empty() {
            return Ok(());
        }
        // RegionizedWorldData selects a local player with its own generator;
        // the two signed offsets and variant selection use level.random.
        let index = reward_random()?.next_bounded(local.len() as i32) as usize;
        let [px, y, pz] = local[index];
        let point @ [x, _, z] = farming::precipitation::with_level_random(|rng| {
            let mut offset =
                || (8 + rng.next_bounded(24)) * if rng.next_boolean() { -1 } else { 1 };
            Ok([px + offset(), y, pz + offset()])
        })?;
        let border = self.border.at(self.clock.game_time());
        let half = border.size * 0.5;
        let pos = [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5];
        if !game::allowed(pos)
            || !(border.center_x - half..border.center_x + half).contains(&f64::from(x))
            || !(border.center_z - half..border.center_z + half).contains(&f64::from(z))
        {
            return Ok(());
        }
        for cx in (x - 10) >> 4..=(x + 10) >> 4 {
            for cz in (z - 10) >> 4..=(z + 10) >> 4 {
                let key = ChunkPos::new(cx, cz);
                if !live.owns(key) || !chunks.contains_key(&key) {
                    return Ok(());
                }
            }
        }
        let key = ChunkPos::new(x >> 4, z >> 4);
        let loaded = &chunks[&key];
        if !loaded.editable || loaded.copied || loaded.writing.strong_count() != 0 {
            return Ok(());
        }
        let chunk = loaded.chunk.read().unwrap().clone();
        if !population::valid_ground(&chunk, &self.registry, "cat", point)? {
            return Ok(());
        }
        let hut = chunk.hut_contains(point)
            || loaded.spawn_bounds.iter().any(|bounds| {
                bounds.kind == SpawnStructure::SwampHut && bounds.contains(point, false)
            });
        let (close, homes) = village::population(self, chunks, point);
        if close {
            if homes < 5 || self.nearby_cats(chunks, point, 48) >= 5 {
                return Ok(());
            }
        } else if !hut || self.nearby_cats(chunks, point, 16) != 0 {
            return Ok(());
        }
        // Village priority controls persistence. The variant selector
        // independently checks for a structure at the actual spawn cell.
        let mut cat = self.spawn(Kind::Cat, pos, !close)?;
        farming::precipitation::with_level_random(|rng| {
            self.finalize_cat(&mut cat, hut, rng);
            Ok(())
        })?;
        if self.approve_creature(&cat, events::CreatureSpawnReason::Default, || chunk) {
            self.state.lock().unwrap().insert(cat);
        }
        Ok(())
    }
}
