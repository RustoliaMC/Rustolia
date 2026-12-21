//! ConduitBlockEntity.updateDestroyTarget. Water and the inflated cube
//! only matter during acquisition. A retained target must be alive and
//! strictly within eight blocks, even if it has since left the water.
use super::*;
use crate::random::RandomSource;
use crate::registry::CollisionBox;

impl Simulation {
    pub(in crate::play::world) fn conduit_attack(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        pos: [i32; 3],
        terrain: &HashMap<ChunkPos, Arc<ChunkData>>,
        previous: Option<[u8; 16]>,
    ) -> io::Result<Option<[u8; 16]>> {
        let _checkpoint = self.rewards.read().unwrap();
        let key = ChunkPos::new(pos[0] >> 4, pos[2] >> 4);
        let bounds = CollisionBox {
            min: pos.map(|x| f64::from(x) - 8.),
            max: pos.map(|x| f64::from(x) + 9.),
        };
        let climate = self.climate().with_neighbors(terrain);
        let block = |x: i32, y: i32, z: i32| {
            let data = terrain.get(&ChunkPos::new(x >> 4, z >> 4))?;
            self.registry.block_id(data.block(x, y, z)?)
        };
        let groups = self.mob_snapshot(key);
        let mut candidates = Vec::new();
        for group in &groups {
            for (index, mob) in group.iter().enumerate() {
                let cell = mob.pose.chunk();
                let Some(data) = terrain.get(&cell) else {
                    continue;
                };
                if mob.health <= 0.
                    || !live.owns(cell)
                    || !chunks
                        .get(&cell)
                        .is_some_and(|l| l.editable && !l.copied && l.writing.strong_count() == 0)
                {
                    continue;
                }
                if let Some(uuid) = previous {
                    if uuid != mob.uuid
                        || (0..3)
                            .map(|i| (mob.pose.pos[i].floor() - f64::from(pos[i])).powi(2))
                            .sum::<f64>()
                            >= 64.
                    {
                        continue;
                    }
                } else if !(mob.kind.hostile() || mob.kind == Kind::Shulker)
                    || !bounds.intersects_entity(&mob.body(mob.pose.pos))
                    || !(mob.immersion(&self.registry, &block)[0] > 0.
                        || climate.in_rain(mob, data, &self.registry))
                {
                    continue;
                }
                candidates.push((index, mob));
            }
        }
        if candidates.is_empty() {
            // A lost lock does not select a replacement until the next pulse.
            return Ok(None);
        }
        let pick = if previous.is_some() {
            0
        } else {
            farming::precipitation::with_level_random(|random| {
                Ok(random.next_bounded(candidates.len() as i32) as usize)
            })?
        };
        let (index, source) = candidates[pick];
        let mut mob = source.clone();
        if mob.hurt_by_conduit(&self.registry) {
            let impact = Impact {
                pos: source.pose.chunk(),
                index,
                mob,
                sequence: source.damage_sequence,
            };
            self.publish_area_impacts(chunks, ground, vec![impact])?;
            if let Some(sound) = self.registry.id(
                "minecraft:sound_event",
                "minecraft:block.conduit.attack.target",
            ) {
                chunks[&key].effects.sound_at(
                    source.pose.pos,
                    sound,
                    crate::protocol::sound::BLOCKS,
                    1.,
                    1.,
                    None,
                );
            }
        }
        Ok(Some(source.uuid))
    }
}
