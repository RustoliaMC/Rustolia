//! MobEffectUtil.addEffectToPlayersAround, using the current dimension's
//! player inbox. The player checks the refresh limit on its own tick.
use super::*;
use std::sync::atomic::Ordering;

impl PlayerEntities {
    pub(in crate::play) fn darkness(
        &self,
        live: &TickWorld,
        point: [f64; 3],
        radius: f64,
        source: Option<&str>,
        clock: &crate::play::time::Time,
    ) {
        let Some(peers) = self.peers.upgrade() else {
            return;
        };
        let teams = clock.teams();
        let team = source.and_then(|name| teams.by_member(name));
        for (_, peer) in self.iter(&peers.lock().unwrap()) {
            if !peer.mob_active
                || peer.quitting
                || peer.kick.get().is_some()
                || !matches!(peer.mode, GameMode::Survival | GameMode::Adventure)
                || !peer
                    .entity
                    .attached_chunk()
                    .is_some_and(|key| live.owns(key))
                || team.is_some_and(|a| {
                    teams
                        .by_member(&peer.profile.name)
                        .is_some_and(|b| std::ptr::eq(a, b))
                })
            {
                continue;
            }
            let Some((pose, _)) = peer.pose else { continue };
            if (0..3)
                .map(|i| (pose.pos[i] - point[i]).powi(2))
                .sum::<f64>()
                < radius * radius
            {
                peer.effects.1.darkness.store(true, Ordering::Release);
            }
        }
    }
}

impl Receiver {
    pub(in crate::play) fn take_darkness(&self) -> bool {
        self.0.borrow().1.darkness.swap(false, Ordering::AcqRel)
    }
}
