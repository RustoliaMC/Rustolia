use super::*;

impl Session<'_> {
    /// RegionizedPlayerChunkLoader.canGenerateChunks permits a spectator
    /// to enter existing terrain. Keep the player on its real owner even
    /// when a missing outer row prevents centering the entire subscription.
    pub(in crate::play::game) fn follow_spectator(&mut self, at: ChunkPos) -> io::Result<bool> {
        if !self.world.staged_loading() || self.slot.can_generate(self.world) {
            return Ok(true);
        }
        let old = self.view.anchor();
        // The foreground anchor has a level-31 ticket of its own. Even
        // with a per-player tick override of zero or one, never move that
        // ticket outside the requested simulation area.
        let maximum = self
            .slot
            .simulation_distance(self.world)
            .min(world::VIEW_RADIUS);
        if at == self.view.center
            && at.x.abs_diff(old.x).max(at.z.abs_diff(old.z)) <= u32::from(maximum)
        {
            return Ok(true);
        }
        for offset in 0..=i32::from(maximum) {
            let anchor = ChunkPos::new(
                at.x + (old.x - at.x).clamp(-offset, offset),
                at.z + (old.z - at.z).clamp(-offset, offset),
            );
            if anchor == old {
                // The ticket already covers this column, including the
                // case where the camera is returning to its old center.
                self.slot.move_to(at)?;
                self.view.center = at;
                self.view.sync_simulation(
                    self.world,
                    self.slot
                        .distances_for(self.world, self.delivery.auto_distance),
                    false,
                    &self.load_budget,
                )?;
                return Ok(true);
            }
            if let Some((next, chunks)) = self.world.spectator_window(anchor, &self.view)? {
                self.install_view(next, chunks, at)?;
                return Ok(true);
            }
        }
        Ok(false)
    }
}

impl Player {
    // A plugin can shrink the tick radius while the spectator is idle.
    // Try a closer loaded anchor first. If none exists, move only as far
    // as needed to put the current subscription back inside that radius.
    pub(in crate::play::game) fn fit_spectator_view(
        &mut self,
        session: &mut Session<'_>,
    ) -> io::Result<()> {
        let anchor = session.view.anchor();
        if self.waiting
            || anchor == session.view.center
            || self.abilities.mode != GameMode::Spectator
            || session.follow_spectator(self.pose.chunk())?
        {
            return Ok(());
        }
        let radius = i32::from(session.slot.simulation_distance(session.world));
        let mut pos = self.pose.pos;
        for (i, c) in [(0, anchor.x), (2, anchor.z)] {
            let min = f64::from((c - radius) * 16);
            let max = f64::from((c + radius + 1) * 16);
            pos[i] = pos[i].clamp(min, max.next_down());
        }
        let mut target = self.pose;
        target.pos = pos;
        session.slot.move_to(target.chunk())?;
        session.view.center = target.chunk();
        self.begin_teleport(pos);
        session
            .conn
            .send(73, &position_packet(self.teleport, self.pose))
    }

    pub(in crate::play::game) fn blocked_spectator_move(
        &mut self,
        session: &mut Session<'_>,
        old: Pose,
    ) -> io::Result<bool> {
        if self.abilities.mode != GameMode::Spectator
            || self.waiting
            || session.follow_spectator(self.pose.chunk())?
        {
            return Ok(false);
        }
        self.pose = old;
        self.begin_teleport(old.pos);
        Ok(true)
    }
}
