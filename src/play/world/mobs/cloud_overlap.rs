use super::*;

impl Simulation {
    /// AreaEffectCloud.serverTick fires the apply event if the initial
    /// LivingEntity query was nonempty, even with an empty affected list.
    pub(super) fn cloud_overlap(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        source: &CloudSnapshot,
    ) -> bool {
        let chunk =
            |[x, _, z]: [f64; 3]| ChunkPos::new(x.floor() as i32 >> 4, z.floor() as i32 >> 4);
        let local =
            |pos| chunks.get(&pos).is_some_and(|c| c.editable && !c.copied) && live.owns(pos);
        let center = chunk(source.pos);
        if source.waiting || !local(center) {
            return false;
        }

        let bounds = crate::effects::cloud::bounds(source.pos, source.radius);
        // The initial query can intersect bodies whose centers are outside the cloud.
        let found = self
            .cloud_mob_groups(chunks, live, source.pos, source.radius, 1)
            .into_iter()
            .any(|(_, group)| {
                group.iter().any(|mob| {
                    mob.health > 0. && bounds.intersects_entity(&mob.body(mob.pose.pos))
                })
            });
        // mob_targets excludes inactive and spectator sessions. Recheck
        // owner attachment after releasing the roster snapshot lock.
        found
            || self.players.mob_targets().into_iter().any(|player| {
                bounds.intersects_entity(&player.body)
                    && local(chunk(player.pos))
                    && self.players.shot_player(player.id, live).is_some()
            })
    }
}
