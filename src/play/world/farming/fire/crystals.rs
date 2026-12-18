//! EndCrystal.tick checks its own air cell every tick in a world with a
//! dragon fight. This applies even after victory and independently of spread.
use super::*;

impl mobs::Simulation {
    pub(in crate::play::world) fn tick_crystals(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
    ) -> io::Result<()> {
        if self.dimension != crate::level::BuiltinDimension::End {
            return Ok(());
        }
        let mut pending = None;
        for crystal in self.local_crystals(chunks) {
            let key = crystal.pose.chunk();
            let pos @ [x, y, z] = crystal.pose.pos.map(|n| n.floor() as i32);
            // Don't snapshot the region on ticks where the fire is still lit.
            if !live.owns(key)
                || !live
                    .chunk_state(key)
                    .is_some_and(|s| s.status == FullChunkStatus::EntityTicking)
                || !chunks.get(&key).is_some_and(|loaded| {
                    loaded.editable
                        && (!loaded.copied || ground.in_place_java)
                        && loaded.writing.strong_count() == 0
                        && loaded
                            .chunk
                            .read()
                            .unwrap()
                            .block(x, y, z)
                            .is_some_and(|state| self.registry.is_air(state))
                })
            {
                continue;
            }
            let patch = pending.get_or_insert_with(|| Patch::new(self, chunks, ground));
            if !available(patch, pos, 1)
                || !patch
                    .block(pos)
                    .is_some_and(|state| patch.registry.is_air(&state))
                || !patch.terrain[&key].bed_space(pos)
            {
                continue;
            }
            let source = FireAction::Crystal {
                id: crystal.id,
                uuid: crystal.uuid,
                center: crystal.pose.pos,
                showing_base: crystal.showing_base,
            };
            if matches!(events::dispatch(patch, pos, pos, source), FireReply::Allow) {
                write::<true>(patch, pos, placement(patch, pos, 0))?;
            }
        }
        if let Some(patch) = pending
            && !patch.batch.edits.is_empty()
        {
            patch
                .finish(chunks)?
                .publish(self, chunks, ground, flow, None)?;
        }
        Ok(())
    }
}
