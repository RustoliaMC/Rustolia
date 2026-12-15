//! TrialSpawner and Vault use the same committed per-world player poses.
//! An item effect cannot be edited by the block owner. Reserve one conversion
//! in this login's dimension-specific inbox for the player tick.
use super::*;
use std::sync::atomic::Ordering;

const NONE: u8 = 0;
const BAD: u8 = 1;
const TRIAL: u8 = 2;
const CONVERT: u8 = 3;

#[derive(Clone, Copy)]
pub(in crate::play) struct TrialPlayer {
    pub id: i32,
    pub uuid: [u8; 16],
    pub pos: [f64; 3],
    pub eyes: [f64; 3],
    pub body: crate::registry::CollisionBox,
    pub creative: bool,
    omen: u8,
}

impl TrialPlayer {
    pub(in crate::play) fn trial_omen(&self) -> bool {
        matches!(self.omen, TRIAL | CONVERT)
    }

    pub(in crate::play) fn bad_omen(&self) -> bool {
        self.omen == BAD
    }
}

impl PlayerEntities {
    pub(in crate::play) fn trial_all_players(&self) -> Vec<TrialPlayer> {
        let Some(players) = self.peers.upgrade() else {
            return Vec::new();
        };
        self.iter(&players.lock().unwrap())
            .filter_map(|(&id, p)| {
                if !p.mob_active
                    || p.quitting
                    || p.kick.get().is_some()
                    || p.mode == GameMode::Spectator
                {
                    return None;
                }
                let pos = p.pose?.0.pos;
                let stance = p.metadata.geometry();
                Some(TrialPlayer {
                    id,
                    uuid: p.profile.id,
                    pos,
                    eyes: [pos[0], pos[1] + stance.eye(), pos[2]],
                    body: stance.body(pos),
                    creative: p.mode == GameMode::Creative,
                    omen: p.effects.1.omen.load(Ordering::Acquire),
                })
            })
            .collect()
    }

    pub(in crate::play) fn convert_omen(&self, player: &TrialPlayer) -> bool {
        let Some(players) = self.peers.upgrade() else {
            return false;
        };
        let peers = players.lock().unwrap();
        let Some(p) = self.peer(&peers, player.id) else {
            return false;
        };
        if p.profile.id != player.uuid
            || p.quitting
            || !p.mob_active
            || !matches!(p.mode, GameMode::Survival | GameMode::Adventure)
            || p.pose.map(|(pose, _)| pose.pos) != Some(player.pos)
        {
            return false;
        }
        match player.omen {
            BAD => matches!(
                p.effects.1.omen.compare_exchange(
                    BAD,
                    CONVERT,
                    Ordering::AcqRel,
                    Ordering::Acquire
                ),
                Ok(_) | Err(CONVERT | TRIAL)
            ),
            CONVERT | TRIAL => matches!(p.effects.1.omen.load(Ordering::Acquire), TRIAL | CONVERT),
            _ => false,
        }
    }
}

impl Receiver {
    pub(in crate::play) fn sync_omen(&self, trial: bool, bad: bool) -> bool {
        let inbox = self.0.borrow();
        let state = &inbox.1.omen;
        let value = if trial {
            TRIAL
        } else if bad {
            BAD
        } else {
            NONE
        };
        if state.load(Ordering::Acquire) == value {
            return false;
        }
        // Expose the pending effect as Trial Omen while the connection owner
        // applies it, including to another spawner scanning this same tick.
        let previous = state
            .try_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                Some(if current == CONVERT && value == BAD {
                    TRIAL
                } else {
                    value
                })
            })
            .unwrap();
        previous == CONVERT && value == BAD
    }
}

impl PlayerEntities {
    /// Folia schedules victory rewards on the winning player's owner.
    /// A transfer replaces the inbox, so never resolve the old entity by id alone.
    pub(in crate::play) fn raid_hero(&self, uuid: [u8; 16], level: u8) -> Option<i32> {
        let players = self.peers.upgrade()?;
        let peers = players.lock().ok()?;
        let (&id, p) = self.iter(&peers).find(|(_, p)| {
            p.profile.id == uuid
                && p.mob_active
                && !p.quitting
                && p.kick.get().is_none()
                && p.mode != GameMode::Spectator
        })?;
        p.effects
            .1
            .hero
            .fetch_max(level.clamp(1, 5), Ordering::Release);
        Some(id)
    }
}

impl Receiver {
    pub(in crate::play) fn take_hero(&self) -> Option<u8> {
        self.0
            .borrow()
            .1
            .hero
            .swap(0, Ordering::AcqRel)
            .checked_sub(1)
    }
}
