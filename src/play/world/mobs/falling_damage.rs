//! FallingBlockEntity.causeFallDamage for a falling pointed dripstone tip.
//! The caller uses the landing pose before the block bounces or is discarded.
use super::*;

impl Simulation {
    pub(in crate::play::world) fn falling_hit(
        &self,
        chunks: &Chunks,
        ground: &ground::Ground,
        falling: &Falling,
        damage: f32,
    ) -> io::Result<()> {
        let Some(live) = self.owner.upgrade() else {
            return Ok(());
        };
        let center = falling.pose.chunk();
        if !live.owns(center)
            || !chunks
                .get(&center)
                .is_some_and(|entry| entry.editable && !entry.copied)
        {
            return Ok(());
        }
        let state = self
            .registry
            .block_id(&falling.state)
            .ok_or_else(|| invalid("unregistered falling block state"))?;
        let bounds = falling.body();
        let mut impacts = Vec::new();
        self.area_targets(chunks, &live, center, |pos, index, source| {
            if !bounds.intersects_entity(&source.body(source.pose.pos)) {
                return;
            }
            let mut mob = source.clone();
            let [x, _, z] = mob.pose.pos;
            let away = [x - falling.pose.pos[0], z - falling.pose.pos[2]];
            if mob.hurt_stalactite(damage, falling.id, |mob| sweep::push(mob, away)) {
                impacts.push(Impact {
                    pos,
                    index,
                    mob,
                    sequence: source.damage_sequence,
                });
            }
        });
        if !impacts.is_empty() {
            let _publication = self.rewards.read().unwrap();
            self.publish_area_impacts(chunks, ground, impacts, false)?;
        }
        self.players.falling_hit(&live, falling, state, damage);
        Ok(())
    }
}
