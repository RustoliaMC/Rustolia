mod adapters;
mod chunk_snapshot;
mod offline_player;
mod particle;
mod tree;

pub use adapters::*;
pub use chunk_snapshot::*;
pub use offline_player::*;
pub use particle::*;
pub use tree::*;

use super::{
    Holder, ItemStack, Key, Location, Uuid, boss::CraftBossBar,
    persistence::CraftPersistentDataContainer,
};
use std::{collections::BTreeSet, fmt::Write};

#[derive(Clone, Debug)]
pub struct Art {
    pub width: u32,
    pub height: u32,
    pub title: Option<String>,
    pub author: Option<String>,
    pub asset: Key,
    pub registry_id: u32,
}
pub type CraftArt = Holder<Art>;

#[derive(Clone, Debug)]
pub struct JukeboxSong {
    pub sound: Key,
    pub description: String,
    pub translation_key: Option<String>,
    pub length_seconds: f32,
    pub comparator_output: i32,
}
pub type CraftJukeboxSong = Holder<JukeboxSong>;
impl CraftJukeboxSong {
    pub fn translation_key(&self) -> Option<&str> {
        self.value.translation_key.as_deref()
    }
}

#[derive(Clone, Debug)]
pub struct MusicInstrument {
    pub sound: Key,
    pub description: String,
    pub duration: f32,
    pub range: f32,
    pub translation_key: Option<String>,
}
pub type CraftMusicInstrument = Holder<MusicInstrument>;

#[derive(Clone, Debug, PartialEq)]
pub struct CraftSoundGroup {
    pub volume: f32,
    pub pitch: f32,
    pub break_sound: Key,
    pub step_sound: Key,
    pub place_sound: Key,
    pub hit_sound: Key,
    pub fall_sound: Key,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CraftExplosionResult {
    Keep,
    Destroy,
    DestroyWithDecay,
    TriggerBlock,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CraftHeightMap {
    MotionBlocking,
    MotionBlockingNoLeaves,
    OceanFloor,
    OceanFloorWg,
    WorldSurface,
    WorldSurfaceWg,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CraftFluidCollisionMode {
    Always,
    SourceOnly,
    Never,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FluidPredicate {
    Any,
    SourceOnly,
    None,
}

impl From<CraftFluidCollisionMode> for FluidPredicate {
    fn from(mode: CraftFluidCollisionMode) -> Self {
        match mode {
            CraftFluidCollisionMode::Always => Self::Any,
            CraftFluidCollisionMode::SourceOnly => Self::SourceOnly,
            CraftFluidCollisionMode::Never => Self::None,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct CraftInventoryArmoredSaddledMount {
    pub storage: Vec<Option<ItemStack>>,
    pub body_armor: Option<ItemStack>,
    pub saddle: Option<ItemStack>,
}

/// Canvas disables all global tick-manager operations under region threading.
#[derive(Clone, Copy, Debug, Default)]
pub struct CraftServerTickManager;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnsupportedInRegionThreading;

impl CraftServerTickManager {
    pub fn is_running_normally(self) -> Result<bool, UnsupportedInRegionThreading> {
        Err(UnsupportedInRegionThreading)
    }
    pub fn is_stepping(self) -> Result<bool, UnsupportedInRegionThreading> {
        Err(UnsupportedInRegionThreading)
    }
    pub fn is_sprinting(self) -> Result<bool, UnsupportedInRegionThreading> {
        Err(UnsupportedInRegionThreading)
    }
    pub fn is_frozen(self) -> Result<bool, UnsupportedInRegionThreading> {
        Err(UnsupportedInRegionThreading)
    }
    pub fn tick_rate(self) -> Result<f32, UnsupportedInRegionThreading> {
        Err(UnsupportedInRegionThreading)
    }
    pub fn set_tick_rate(self, _: f32) -> Result<(), UnsupportedInRegionThreading> {
        Err(UnsupportedInRegionThreading)
    }
    pub fn set_frozen(self, _: bool) -> Result<(), UnsupportedInRegionThreading> {
        Err(UnsupportedInRegionThreading)
    }
    pub fn step_if_frozen(self, _: i32) -> Result<bool, UnsupportedInRegionThreading> {
        Err(UnsupportedInRegionThreading)
    }
    pub fn stop_stepping(self) -> Result<bool, UnsupportedInRegionThreading> {
        Err(UnsupportedInRegionThreading)
    }
    pub fn request_sprint(self, _: i32) -> Result<bool, UnsupportedInRegionThreading> {
        Err(UnsupportedInRegionThreading)
    }
    pub fn stop_sprinting(self) -> Result<bool, UnsupportedInRegionThreading> {
        Err(UnsupportedInRegionThreading)
    }
    pub fn is_entity_frozen(self, _: Uuid) -> Result<bool, UnsupportedInRegionThreading> {
        Err(UnsupportedInRegionThreading)
    }
    pub fn frozen_ticks_to_run(self) -> Result<i32, UnsupportedInRegionThreading> {
        Err(UnsupportedInRegionThreading)
    }
}

/// A required implementation is expressed as a trait method in Rust.
pub trait Overridden {
    type Input;
    type Output;
    fn invoke(&self, input: Self::Input) -> Self::Output;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RaidStatus {
    Ongoing,
    Victory,
    Loss,
    Stopped,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RaidError {
    BadOmen,
    WaveCount,
}

#[derive(Clone, Debug)]
pub struct CraftRaid {
    pub id: i32,
    pub location: Location,
    pub started: bool,
    pub active_ticks: i64,
    pub max_bad_omen: i32,
    pub status: RaidStatus,
    pub spawned_groups: u8,
    pub total_health: f32,
    pub heroes: BTreeSet<Uuid>,
    pub raiders: Vec<Uuid>,
    pub boss_bar: CraftBossBar,
    pub persistent_data: CraftPersistentDataContainer,
    bad_omen: i32,
    waves: u8,
}
impl CraftRaid {
    pub fn new(id: i32, location: Location, max_bad_omen: i32, boss_bar: CraftBossBar) -> Self {
        Self {
            id,
            location,
            started: false,
            active_ticks: 0,
            max_bad_omen,
            status: RaidStatus::Ongoing,
            spawned_groups: 0,
            total_health: 0.0,
            heroes: BTreeSet::new(),
            raiders: Vec::new(),
            boss_bar,
            persistent_data: CraftPersistentDataContainer::default(),
            bad_omen: 0,
            waves: 0,
        }
    }
    pub fn bad_omen(&self) -> i32 {
        self.bad_omen
    }
    pub fn set_bad_omen(&mut self, level: i32) -> Result<(), RaidError> {
        if !(0..=self.max_bad_omen).contains(&level) {
            return Err(RaidError::BadOmen);
        }
        self.bad_omen = level;
        Ok(())
    }
    pub fn total_groups(&self) -> u8 {
        self.waves + u8::from(self.bad_omen > 1)
    }
    pub fn total_waves(&self) -> u8 {
        self.waves
    }
    pub fn set_total_waves(&mut self, waves: u8) -> Result<(), RaidError> {
        if !(1..=7).contains(&waves) || waves < self.spawned_groups {
            return Err(RaidError::WaveCount);
        }
        self.waves = waves;
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct CrashPlugin {
    pub full_name: String,
    pub legacy: bool,
    pub main: String,
    pub authors: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct CraftCrashReport {
    pub brand: String,
    pub brand_id: String,
    pub full_version: String,
    pub server: String,
    pub server_version: String,
    pub api_version: String,
    pub authentication: bool,
    pub plugins: Vec<CrashPlugin>,
    pub warnings: String,
    pub reload_count: u32,
    pub threads: Vec<(String, String, Vec<String>)>,
    pub scheduler: String,
    pub forced_chunks: Vec<(Key, Vec<(String, usize)>)>,
}
impl CraftCrashReport {
    pub fn render(&self) -> String {
        let mut out = format!(
            "\n   BrandInfo: {} ({}) version {}\n   Running: {} version {} (Implementing API version {}) {}\n   Plugins: {{",
            self.brand,
            self.brand_id,
            self.full_version,
            self.server,
            self.server_version,
            self.api_version,
            self.authentication
        );
        for plugin in &self.plugins {
            let legacy = if plugin.legacy { "*" } else { "" };
            let _ = write!(
                out,
                " {}{} {} [{}],",
                plugin.full_name,
                legacy,
                plugin.main,
                plugin.authors.join(", ")
            );
        }
        let _ = write!(
            out,
            "}}\n   Warnings: {}\n   Reload Count: {}\n   Threads: {{",
            self.warnings, self.reload_count
        );
        for (state, name, frames) in &self.threads {
            let _ = write!(out, " {state} {name}: [{}],", frames.join(", "));
        }
        let _ = write!(out, "}}\n   {}\n   Force Loaded Chunks: {{", self.scheduler);
        for (world, tickets) in &self.forced_chunks {
            let _ = write!(out, " {world}: {{");
            for (plugin, count) in tickets {
                let _ = write!(out, " {plugin}: {count},");
            }
            out.push_str("},");
        }
        out.push('}');
        out
    }
}
