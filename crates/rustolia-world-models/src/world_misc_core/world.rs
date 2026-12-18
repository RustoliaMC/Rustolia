use super::containers::ItemStack;
use std::{
    collections::{BTreeMap, btree_map::Entry},
    sync::RwLock,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Difficulty {
    Peaceful,
    Easy,
    Normal,
    Hard,
}
impl Difficulty {
    pub const VALUES: [Self; 4] = [Self::Peaceful, Self::Easy, Self::Normal, Self::Hard];
    pub fn by_id(id: i32) -> Self {
        Self::VALUES[id.rem_euclid(4) as usize]
    }
    pub fn name(self) -> &'static str {
        ["peaceful", "easy", "normal", "hard"][self as usize]
    }
    pub fn by_name(name: &str) -> Option<Self> {
        Self::VALUES.into_iter().find(|value| value.name() == name)
    }
    pub fn display_key(self) -> String {
        format!("options.difficulty.{}", self.name())
    }
    pub fn info_key(self) -> String {
        format!("{}.info", self.display_key())
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DifficultyInstance {
    pub base: Difficulty,
    effective: f32,
}
impl DifficultyInstance {
    pub fn new(base: Difficulty, total_time: i64, local_time: i64, moon: f32) -> Self {
        if base == Difficulty::Peaceful {
            return Self {
                base,
                effective: 0.0,
            };
        }
        let global = ((total_time as f32 - 72_000.0) / 1_440_000.0).clamp(0.0, 1.0) * 0.25;
        let local_cap = if base == Difficulty::Hard { 1.0 } else { 0.75 };
        let mut local = (local_time as f32 / 3_600_000.0).clamp(0.0, 1.0) * local_cap;
        local += (moon * 0.25).clamp(0.0, global);
        if base == Difficulty::Easy {
            local *= 0.5;
        }
        Self {
            base,
            effective: base as u8 as f32 * ((0.75 + global) + local),
        }
    }
    pub fn effective_difficulty(self) -> f32 {
        self.effective
    }
    pub fn is_hard(self) -> bool {
        self.effective >= 3.0
    }
    pub fn is_harder_than(self, threshold: f32) -> bool {
        self.effective > threshold
    }
    pub fn special_multiplier(self) -> f32 {
        ((self.effective - 2.0) / 2.0).clamp(0.0, 1.0)
    }
}

#[derive(Debug)]
pub struct TickRateManager {
    tickrate: f32,
    nanoseconds: i64,
    frozen: bool,
    run_game_elements: bool,
    steps_remaining: i32,
    sprint: Option<Sprint>,
}
#[derive(Debug)]
struct Sprint {
    scheduled: i32,
    remaining: i32,
    elapsed: Duration,
    started: Option<Instant>,
    previously_frozen: bool,
}
#[derive(Debug, PartialEq)]
pub struct SprintResult {
    pub completed_ticks: i32,
    pub ticks_per_second: i32,
    pub milliseconds_per_tick: f64,
}
impl Default for TickRateManager {
    fn default() -> Self {
        Self {
            tickrate: 20.0,
            nanoseconds: 50_000_000,
            frozen: false,
            run_game_elements: true,
            steps_remaining: 0,
            sprint: None,
        }
    }
}
impl TickRateManager {
    pub const MIN_TICKRATE: f32 = 1.0;
    pub fn set_tick_rate(&mut self, rate: f32) {
        self.tickrate = if rate.is_nan() {
            rate
        } else {
            rate.max(Self::MIN_TICKRATE)
        };
        self.nanoseconds = (1_000_000_000.0 / f64::from(self.tickrate)) as i64;
    }
    pub fn tickrate(&self) -> f32 {
        self.tickrate
    }
    pub fn nanoseconds_per_tick(&self) -> i64 {
        self.nanoseconds
    }
    pub fn milliseconds_per_tick(&self) -> f32 {
        self.nanoseconds as f32 / 1_000_000.0
    }
    pub fn set_frozen(&mut self, frozen: bool) {
        self.frozen = frozen;
    }
    pub fn is_frozen(&self) -> bool {
        self.frozen
    }
    pub fn runs_normally(&self) -> bool {
        self.run_game_elements
    }
    pub fn set_frozen_ticks_to_run(&mut self, ticks: i32) {
        self.steps_remaining = ticks;
    }
    pub fn frozen_ticks_to_run(&self) -> i32 {
        self.steps_remaining
    }
    pub fn is_stepping_forward(&self) -> bool {
        self.steps_remaining > 0
    }
    pub fn tick(&mut self) {
        self.run_game_elements = !self.frozen || self.is_stepping_forward();
        if self.is_stepping_forward() {
            self.steps_remaining -= 1;
        }
    }
    pub fn is_entity_frozen(&self, is_player: bool, player_passengers: usize) -> bool {
        !self.runs_normally() && !is_player && player_passengers == 0
    }
    pub fn step_game_if_paused(&mut self, ticks: i32) -> bool {
        if !self.frozen {
            return false;
        }
        self.set_frozen_ticks_to_run(ticks);
        true
    }
    pub fn stop_stepping(&mut self) -> bool {
        if !self.is_stepping_forward() {
            return false;
        }
        self.steps_remaining = 0;
        true
    }
    pub fn request_sprint(&mut self, ticks: i32) -> bool {
        let interrupted = self
            .sprint
            .as_ref()
            .is_some_and(|sprint| sprint.remaining > 0);
        self.sprint = Some(Sprint {
            scheduled: ticks,
            remaining: ticks,
            elapsed: Duration::ZERO,
            started: None,
            previously_frozen: self.frozen,
        });
        self.set_frozen(false);
        interrupted
    }
    pub fn is_sprinting(&self) -> bool {
        self.sprint
            .as_ref()
            .is_some_and(|sprint| sprint.scheduled > 0)
    }
    /// Returns whether to accelerate this tick and, after the final tick, the sprint result.
    pub fn check_should_sprint(&mut self, now: Instant) -> (bool, Option<SprintResult>) {
        if self.run_game_elements
            && let Some(sprint) = &mut self.sprint
        {
            if sprint.remaining <= 0 {
                return (false, self.finish_sprint());
            }
            sprint.started = Some(now);
            sprint.remaining -= 1;
            return (true, None);
        }
        (false, None)
    }
    pub fn end_tick_work(&mut self, now: Instant) {
        if let Some(sprint) = &mut self.sprint
            && let Some(start) = sprint.started.take()
        {
            sprint.elapsed += now.saturating_duration_since(start);
        }
    }
    pub fn stop_sprinting(&mut self) -> Option<SprintResult> {
        if !self
            .sprint
            .as_ref()
            .is_some_and(|sprint| sprint.remaining > 0)
        {
            return None;
        }
        self.finish_sprint()
    }
    fn finish_sprint(&mut self) -> Option<SprintResult> {
        let sprint = self.sprint.take()?;
        self.set_frozen(sprint.previously_frozen);
        let completed_ticks = sprint.scheduled - sprint.remaining;
        let elapsed_ms = sprint.elapsed.as_nanos().max(1) as f64 / 1_000_000.0;
        Some(SprintResult {
            completed_ticks,
            ticks_per_second: (1000.0 * f64::from(completed_ticks) / elapsed_ms) as i32,
            milliseconds_per_tick: if completed_ticks == 0 {
                f64::from(self.milliseconds_per_tick())
            } else {
                elapsed_ms / f64::from(completed_ticks)
            },
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InteractionHand {
    MainHand,
    OffHand,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwingSource {
    None,
    Predicted,
    ServerOnly,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Success<T = ItemStack> {
    pub swing_source: SwingSource,
    pub was_item_interaction: bool,
    pub transformed_item: Option<T>,
    pub placed_pos: Option<[i32; 3]>,
}
impl<T> Success<T> {
    pub const fn new(swing_source: SwingSource) -> Self {
        Self {
            swing_source,
            was_item_interaction: true,
            transformed_item: None,
            placed_pos: None,
        }
    }
    pub fn should_swing(&self) -> bool {
        self.swing_source != SwingSource::None
    }
    pub fn without_item(mut self) -> Self {
        self.was_item_interaction = false;
        self.transformed_item = None;
        self
    }
    pub fn held_item_transformed_to(mut self, item: T) -> Self {
        self.was_item_interaction = true;
        self.transformed_item = Some(item);
        self
    }
    pub fn placed_block_at(mut self, pos: [i32; 3]) -> Self {
        self.placed_pos = Some(pos);
        self
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InteractionResult<T = ItemStack> {
    Success(Success<T>),
    Fail,
    Pass,
    TryWithEmptyHand,
}
impl<T> InteractionResult<T> {
    pub const SUCCESS: Self = Self::Success(Success::new(SwingSource::Predicted));
    pub const SUCCESS_SERVER: Self = Self::Success(Success::new(SwingSource::ServerOnly));
    pub const CONSUME: Self = Self::Success(Success::new(SwingSource::None));
    pub fn consumes_action(&self) -> bool {
        matches!(self, Self::Success(_))
    }
}

/// A caller-supplied item predicate, with absent lock data representing NO_LOCK.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LockCode<P>(pub Option<P>);
impl<P> LockCode<P> {
    pub const TAG_LOCK: &'static str = "lock";
    pub const NO_LOCK: Self = Self(None);
    pub fn from_tag(tag: &BTreeMap<String, P>) -> Self
    where
        P: Clone,
    {
        Self(tag.get(Self::TAG_LOCK).cloned())
    }
    pub fn add_to_tag(&self, tag: &mut BTreeMap<String, P>)
    where
        P: Clone,
    {
        if let Some(predicate) = &self.0 {
            tag.insert(Self::TAG_LOCK.into(), predicate.clone());
        }
    }
    pub fn unlocks_with<T>(&self, item: &T, test: impl FnOnce(&P, &T) -> bool) -> bool {
        self.0
            .as_ref()
            .is_none_or(|predicate| test(predicate, item))
    }
    pub fn can_unlock<T>(
        &self,
        spectator: bool,
        item: &T,
        test: impl FnOnce(&P, &T) -> bool,
    ) -> bool {
        spectator || self.unlocks_with(item, test)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stopwatch {
    pub creation_time: i64,
    pub accumulated_elapsed_time: i64,
}
impl Stopwatch {
    pub fn new(now: i64) -> Self {
        Self {
            creation_time: now,
            accumulated_elapsed_time: 0,
        }
    }
    pub fn elapsed_milliseconds(self, now: i64) -> i64 {
        self.accumulated_elapsed_time
            .wrapping_add(now.wrapping_sub(self.creation_time))
    }
    pub fn elapsed_seconds(self, now: i64) -> f64 {
        self.elapsed_milliseconds(now) as f64 / 1000.0
    }
}
#[derive(Debug, Default)]
pub struct Stopwatches {
    entries: BTreeMap<String, Stopwatch>,
    dirty: bool,
}
static STOPWATCH_EPOCH: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);
impl Stopwatches {
    pub fn current_time() -> i64 {
        STOPWATCH_EPOCH.elapsed().as_millis() as i64
    }
    pub fn unpack(data: BTreeMap<String, i64>, now: i64) -> Self {
        Self {
            entries: data
                .into_iter()
                .map(|(id, accumulated_elapsed_time)| {
                    (
                        id,
                        Stopwatch {
                            creation_time: now,
                            accumulated_elapsed_time,
                        },
                    )
                })
                .collect(),
            dirty: false,
        }
    }
    pub fn pack(&self, now: i64) -> BTreeMap<String, i64> {
        self.entries
            .iter()
            .map(|(id, stopwatch)| (id.clone(), stopwatch.elapsed_milliseconds(now)))
            .collect()
    }
    pub fn get(&self, id: &str) -> Option<Stopwatch> {
        self.entries.get(id).copied()
    }
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }
    pub fn add(&mut self, id: String, value: Stopwatch) -> bool {
        if let Entry::Vacant(entry) = self.entries.entry(id) {
            entry.insert(value);
            self.dirty = true;
            true
        } else {
            false
        }
    }
    pub fn update(&mut self, id: &str, update: impl FnOnce(Stopwatch) -> Stopwatch) -> bool {
        let Some(value) = self.entries.get_mut(id) else {
            return false;
        };
        *value = update(*value);
        self.dirty = true;
        true
    }
    pub fn remove(&mut self, id: &str) -> bool {
        let removed = self.entries.remove(id).is_some();
        self.dirty |= removed;
        removed
    }
    pub fn is_dirty(&self) -> bool {
        self.dirty || !self.entries.is_empty()
    }
    pub fn clear_dirty(&mut self) {
        self.dirty = false;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BossBarColor {
    Pink,
    Blue,
    Red,
    Green,
    Yellow,
    Purple,
    White,
}
impl BossBarColor {
    pub fn name(self) -> &'static str {
        ["pink", "blue", "red", "green", "yellow", "purple", "white"][self as usize]
    }
    pub fn formatting(self) -> &'static str {
        [
            "red",
            "blue",
            "dark_red",
            "green",
            "yellow",
            "dark_blue",
            "white",
        ][self as usize]
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BossBarOverlay {
    Progress,
    Notched6,
    Notched10,
    Notched12,
    Notched20,
}
impl BossBarOverlay {
    pub fn name(self) -> &'static str {
        [
            "progress",
            "notched_6",
            "notched_10",
            "notched_12",
            "notched_20",
        ][self as usize]
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct VanillaBossData<C> {
    pub name: C,
    pub progress: f32,
    pub color: BossBarColor,
    pub overlay: BossBarOverlay,
    pub darken_screen: bool,
    pub play_boss_music: bool,
    pub create_world_fog: bool,
}
#[derive(Debug)]
pub struct BossEvent<C = String> {
    pub id: [u8; 16],
    data: RwLock<VanillaBossData<C>>,
}
macro_rules! boss_field {
    ($field:ident, $get:ident, $set:ident, $compare:ident, $ty:ty) => {
        pub fn $get(&self) -> $ty {
            Clone::clone(
                &self
                    .data
                    .read()
                    .unwrap_or_else(|error| error.into_inner())
                    .$field,
            )
        }
        pub fn $set(&self, value: $ty) -> &Self {
            self.data
                .write()
                .unwrap_or_else(|error| error.into_inner())
                .$field = value;
            self
        }
        pub fn $compare(&self, value: $ty) -> bool {
            let mut data = self.data.write().unwrap_or_else(|error| error.into_inner());
            if data.$field == value {
                return false;
            }
            data.$field = value;
            true
        }
    };
}
impl<C: Clone + PartialEq> BossEvent<C> {
    pub fn new(id: [u8; 16], name: C, color: BossBarColor, overlay: BossBarOverlay) -> Self {
        Self {
            id,
            data: RwLock::new(VanillaBossData {
                name,
                progress: 1.0,
                color,
                overlay,
                darken_screen: false,
                play_boss_music: false,
                create_world_fog: false,
            }),
        }
    }
    pub fn snapshot(&self) -> VanillaBossData<C> {
        self.data
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }
    boss_field!(name, name, set_name, compare_and_set_name, C);
    boss_field!(
        progress,
        progress,
        set_progress,
        compare_and_set_progress,
        f32
    );
    boss_field!(color, color, set_color, compare_and_set_color, BossBarColor);
    boss_field!(
        overlay,
        overlay,
        set_overlay,
        compare_and_set_overlay,
        BossBarOverlay
    );
    boss_field!(
        darken_screen,
        should_darken_screen,
        set_darken_screen,
        compare_and_set_darken_screen,
        bool
    );
    boss_field!(
        play_boss_music,
        should_play_boss_music,
        set_play_boss_music,
        compare_and_set_play_boss_music,
        bool
    );
    boss_field!(
        create_world_fog,
        should_create_world_fog,
        set_create_world_fog,
        compare_and_set_create_world_fog,
        bool
    );

    pub fn update(&self, update: impl FnOnce(&mut VanillaBossData<C>)) -> bool {
        let mut data = self.data.write().unwrap_or_else(|error| error.into_inner());
        let mut next = data.clone();
        update(&mut next);
        let changed = *data != next;
        *data = next;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn regional_difficulty_canvas_formula() {
        let effective = |base, time, local, moon| DifficultyInstance::new(base, time, local, moon);
        assert_eq!(
            effective(Difficulty::Peaceful, i64::MAX, i64::MAX, 1.0).effective_difficulty(),
            0.0
        );
        assert_eq!(
            effective(Difficulty::Normal, i64::MIN, i64::MIN, 1.0).effective_difficulty(),
            1.5
        );
        assert_eq!(
            effective(Difficulty::Easy, i64::MAX, i64::MAX, 1.0).effective_difficulty(),
            1.5
        );
        assert_eq!(
            effective(Difficulty::Hard, i64::MAX, i64::MAX, 1.0).effective_difficulty(),
            6.75
        );
        assert_eq!(
            effective(Difficulty::Normal, 792_000, 1_800_000, 1.0).effective_difficulty(),
            2.75
        );
        assert_eq!(
            effective(Difficulty::Normal, 792_000, 1_800_000, 1.0).special_multiplier(),
            0.375
        );
        assert_eq!(
            effective(Difficulty::Hard, i64::MAX, i64::MAX, 1.0).special_multiplier(),
            1.0
        );
    }
    #[test]
    fn canvas_freeze_step_and_sprint() {
        let mut rate = TickRateManager::default();
        rate.set_tick_rate(0.0);
        assert_eq!(rate.nanoseconds_per_tick(), 1_000_000_000);
        rate.set_frozen(true);
        assert!(rate.runs_normally());
        rate.tick();
        assert!(rate.is_entity_frozen(false, 0));
        assert!(!rate.is_entity_frozen(true, 0));
        assert!(!rate.is_entity_frozen(false, 1));
        assert!(rate.step_game_if_paused(1));
        rate.tick();
        assert!(rate.runs_normally());
        assert!(!rate.is_stepping_forward());
        rate.tick();
        assert!(!rate.runs_normally());
        assert!(!rate.request_sprint(2));
        let now = Instant::now();
        assert_eq!(rate.check_should_sprint(now), (false, None));
        rate.tick();
        for _ in 0..2 {
            assert_eq!(rate.check_should_sprint(now), (true, None));
            rate.end_tick_work(now + Duration::from_millis(5));
        }
        assert_eq!(
            rate.check_should_sprint(now),
            (
                false,
                Some(SprintResult {
                    completed_ticks: 2,
                    ticks_per_second: 200,
                    milliseconds_per_tick: 5.0
                })
            )
        );
        assert!(rate.is_frozen());
        assert!(!rate.is_sprinting());
        rate.tick();
        assert!(!rate.runs_normally());
    }
    #[test]
    fn canvas_sprint_stop_and_replacement_capture_the_current_freeze_state() {
        let mut rate = TickRateManager::default();
        let now = Instant::now();
        rate.set_frozen(true);
        assert!(!rate.request_sprint(3));
        assert_eq!(rate.stop_sprinting().unwrap().completed_ticks, 0);
        assert!(rate.is_frozen());
        assert!(!rate.is_sprinting());
        assert!(!rate.request_sprint(3));
        assert_eq!(rate.check_should_sprint(now), (true, None));
        assert!(rate.request_sprint(2));
        assert_eq!(rate.stop_sprinting().unwrap().completed_ticks, 0);
        assert!(!rate.is_frozen());
    }
}
