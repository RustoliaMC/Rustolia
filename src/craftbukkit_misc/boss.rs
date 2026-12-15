use super::{Key, Location, Uuid};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarColor {
    Pink,
    Blue,
    Red,
    Green,
    Yellow,
    Purple,
    White,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarStyle {
    Solid,
    Segmented6,
    Segmented10,
    Segmented12,
    Segmented20,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum BarFlag {
    DarkenSky,
    PlayBossMusic,
    CreateFog,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BossBarError {
    InvalidProgress,
    UnconnectedPlayer,
}

#[derive(Clone, Debug)]
pub struct CraftBossBar {
    pub title: String,
    pub color: BarColor,
    pub style: BarStyle,
    pub visible: bool,
    progress: f32,
    flags: BTreeSet<BarFlag>,
    players: BTreeSet<Uuid>,
}

impl CraftBossBar {
    pub fn new(
        title: impl Into<String>,
        color: BarColor,
        style: BarStyle,
        flags: impl IntoIterator<Item = BarFlag>,
    ) -> Self {
        Self {
            title: title.into(),
            color,
            style,
            visible: true,
            progress: 1.0,
            flags: flags.into_iter().collect(),
            players: BTreeSet::new(),
        }
    }
    pub fn set_progress(&mut self, progress: f64) -> Result<(), BossBarError> {
        if !(0.0..=1.0).contains(&progress) {
            return Err(BossBarError::InvalidProgress);
        }
        self.progress = progress as f32;
        Ok(())
    }
    pub fn set_clamped_progress(&mut self, progress: f64) -> Result<(), BossBarError> {
        self.set_progress(progress.clamp(0.0, 1.0))
    }
    pub fn progress(&self) -> f64 {
        f64::from(self.progress)
    }
    pub fn add_flag(&mut self, flag: BarFlag) -> bool {
        self.flags.insert(flag)
    }
    pub fn remove_flag(&mut self, flag: BarFlag) -> bool {
        self.flags.remove(&flag)
    }
    pub fn has_flag(&self, flag: BarFlag) -> bool {
        self.flags.contains(&flag)
    }
    pub fn add_player(&mut self, player: Uuid, connected: bool) -> Result<bool, BossBarError> {
        if !connected {
            return Err(BossBarError::UnconnectedPlayer);
        }
        Ok(self.players.insert(player))
    }
    pub fn remove_player(&mut self, player: Uuid) -> bool {
        self.players.remove(&player)
    }
    pub fn players(&self) -> &BTreeSet<Uuid> {
        &self.players
    }
    pub fn remove_all(&mut self) {
        self.players.clear();
    }
}

#[derive(Clone, Debug)]
pub struct CraftKeyedBossBar {
    pub key: Key,
    pub bar: CraftBossBar,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RespawnPhase {
    Start,
    PreparingToSummonPillars,
    SummoningPillars,
    SummoningDragon,
    End,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crystal {
    pub id: Uuid,
    pub world: Uuid,
    pub removed: bool,
    pub alive: bool,
    pub valid: bool,
}

pub struct CraftDragonBattle {
    pub world: Uuid,
    pub dragon_killed: bool,
    pub empty_crystal_respawn_allowed: bool,
    pub dragon: Option<Uuid>,
    pub boss_bar: CraftBossBar,
    pub portal: Option<Location>,
    pub previously_killed: bool,
    pub phase: Option<RespawnPhase>,
    pub remaining_gateways: Vec<u8>,
    pub respawn_crystals: Vec<Crystal>,
    pub healing_crystals: Vec<Crystal>,
}

impl CraftDragonBattle {
    pub fn set_respawn_phase(&mut self, phase: RespawnPhase) -> bool {
        if self.phase.is_none() {
            return false;
        }
        self.phase = (phase != RespawnPhase::End).then_some(phase);
        true
    }
    pub fn initiate_respawn(&mut self, crystals: impl IntoIterator<Item = Crystal>) -> bool {
        if !self.previously_killed || !self.dragon_killed || self.phase.is_some() {
            return false;
        }
        self.phase = Some(RespawnPhase::Start);
        self.respawn_crystals = crystals
            .into_iter()
            .filter(|crystal| crystal.world == self.world)
            .collect();
        self.empty_crystal_respawn_allowed = self.respawn_crystals.is_empty();
        true
    }
    pub fn generate_end_portal(
        &mut self,
        with_portals: bool,
        find: impl FnOnce() -> Option<Location>,
        generate: impl FnOnce(bool) -> Location,
    ) -> bool {
        if self.portal.is_some() {
            return false;
        }
        self.portal = find();
        if self.portal.is_some() {
            return false;
        }
        self.portal = Some(generate(with_portals));
        true
    }
    pub fn gateway_count(&self) -> usize {
        20usize.saturating_sub(self.remaining_gateways.len())
    }
    pub fn spawn_gateway(&mut self, spawn: impl FnOnce(u8)) -> bool {
        if let Some(gateway) = self.remaining_gateways.pop() {
            spawn(gateway);
            true
        } else {
            false
        }
    }
    pub fn active_crystals(crystals: &[Crystal]) -> impl Iterator<Item = Uuid> + '_ {
        crystals
            .iter()
            .filter(|c| !c.removed && c.alive && c.valid)
            .map(|c| c.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn progress_and_viewer_bounds() {
        let mut bar = CraftBossBar::new(
            "Fight",
            BarColor::Purple,
            BarStyle::Solid,
            [BarFlag::CreateFog],
        );
        assert!(bar.has_flag(BarFlag::CreateFog));
        assert_eq!(
            bar.set_progress(f64::NAN),
            Err(BossBarError::InvalidProgress)
        );
        assert_eq!(bar.set_progress(1.01), Err(BossBarError::InvalidProgress));
        bar.set_clamped_progress(-1.0).unwrap();
        assert_eq!(bar.progress(), 0.0);
        assert!(bar.add_player(7, false).is_err());
        assert_eq!(bar.add_player(7, true), Ok(true));
        assert_eq!(bar.add_player(7, true), Ok(false));
    }
}
