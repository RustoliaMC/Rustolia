//! Difficulty is per level. Serialize command checks and notifications on
//! the global owner. Each connection drains updates on its own network thread.
use super::{Cursor, Difficulty, Time, World};
use crate::nbt::{Compound, Tag};
use std::collections::VecDeque;
use std::io;

#[derive(Default)]
pub(super) struct Changes {
    revision: u64,
    history: VecDeque<(Difficulty, bool)>,
}

impl Changes {
    fn push(&mut self, value: (Difficulty, bool)) {
        // Bound history even if a stalled client stops reading. Its next
        // poll can still recover the latest level state.
        if self.history.len() == 128 {
            self.history.pop_front();
        }
        self.history.push_back(value);
        self.revision = self.revision.wrapping_add(1);
    }

    pub(super) fn poll(&self, cursor: &mut Cursor) {
        if cursor.difficulty_revision == self.revision {
            return;
        }
        let count = self
            .revision
            .wrapping_sub(cursor.difficulty_revision)
            .min(self.history.len() as u64);
        cursor.difficulty.extend(
            self.history
                .range(self.history.len() - count as usize..)
                .copied(),
        );
        cursor.difficulty_revision = self.revision;
    }
}

pub(in crate::play) enum Reply {
    Query(Difficulty),
    Changed(Difficulty),
    Unchanged(Difficulty),
}

impl super::GameRuleAccess {
    /// Change this level's saved difficulty synchronously on its global owner.
    pub fn plugin_set_difficulty(&self, requested: Difficulty) -> Result<(), super::PluginBlockError> {
        self.plugin_set_difficulty_from_global(requested, self)
    }

    /// The Bukkit global scheduler runs on the primary world's global owner.
    pub fn plugin_set_difficulty_from_global(
        &self,
        requested: Difficulty,
        primary: &Self,
    ) -> Result<(), super::PluginBlockError> {
        use super::PluginBlockError::{Unavailable, WrongOwner};

        let owner = self.live.upgrade().ok_or(Unavailable)?;
        if owner.is_stopped() {
            return Err(Unavailable);
        }
        if !owner.owns_global()
            && !primary
                .live
                .upgrade()
                .is_some_and(|live| live.owns_global())
        {
            return Err(WrongOwner);
        }
        let saved = self.difficulty.upgrade().ok_or(Unavailable)?;
        let state = self.state.upgrade().ok_or(Unavailable)?;
        Time(state).apply_difficulty(
            self.dimension,
            &saved,
            self.difficulty_events.as_ref(),
            None,
            requested,
        );
        Ok(())
    }
}

impl Time {
    pub(in crate::play) fn moon(&self) -> (i64, f32) {
        let ticks = self
            .0
            .lock()
            .unwrap()
            .clocks
            .state(crate::clocks::OVERWORLD)
            .expect("validated overworld clock")
            .total_ticks;
        let phase = ticks.div_euclid(24_000).rem_euclid(8) as usize;
        (ticks, [1., 0.75, 0.5, 0.25, 0., 0.25, 0.5, 0.75][phase])
    }

    /// ServerLevel.getCurrentDifficultyAt for native overworld columns,
    /// which currently carry zero inhabited ticks. Use the full clock
    /// here, before TimeCommand wraps its result for command feedback.
    pub(in crate::play) fn effective_difficulty(&self, difficulty: Difficulty) -> f32 {
        let (ticks, brightness) = self.moon();
        let global = ((ticks as f32 - 72_000.) / 1_440_000.).clamp(0., 1.) * 0.25;
        let mut local = (brightness * 0.25f32).min(global);
        if difficulty == Difficulty::Easy {
            local *= 0.5;
        }
        difficulty as u8 as f32 * (0.75 + global + local)
    }

    pub(in crate::play) fn initial_difficulty(
        &self,
        world: &World,
        cursor: &mut Cursor,
        default: Difficulty,
    ) -> (Difficulty, bool) {
        let state = self.0.lock().unwrap();
        cursor.difficulty_revision = state.difficulty.revision;
        world.difficulty(default)
    }

    pub(in crate::play) fn poll_difficulty(&self, cursor: &mut Cursor) {
        self.0.lock().unwrap().difficulty.poll(cursor);
    }

    pub(in crate::play) fn lock_difficulty(&self, world: &World, locked: bool) -> io::Result<()> {
        let Some(saved) = world.difficulty.clone() else {
            return Ok(());
        };
        self.on_global(world, move |time| {
            let mut state = time.0.lock().unwrap();
            saved.set_locked(locked);
            state.difficulty.push(saved.get());
            Ok(())
        })
    }

    fn apply_difficulty(
        &self,
        dimension: crate::level::BuiltinDimension,
        saved: &crate::difficulty::SavedDifficulty,
        events: Option<&super::DifficultyEvents>,
        sender: Option<i32>,
        requested: Difficulty,
    ) {
        // Listeners may read the prior value. Never hold the global lock across the event.
        if let Some(handler) = events {
            handler(dimension, sender, saved.get().0, requested);
        }
        let mut state = self.0.lock().unwrap();
        saved.set(requested);
        state.difficulty.push(saved.get());
    }

    pub(in crate::play) fn difficulty_command(
        &self,
        world: &World,
        sender: Option<i32>,
        requested: Option<Difficulty>,
    ) -> io::Result<Reply> {
        let saved = world
            .difficulty
            .clone()
            .ok_or_else(|| io::Error::other("level difficulty unavailable"))?;
        let events = world.difficulty_events.clone();
        let dimension = world.dimension();
        let apply = move |time: &Time| {
            let (current, _) = saved.get();
            let Some(requested) = requested else {
                return Ok(Reply::Query(current));
            };
            if requested == current {
                return Ok(Reply::Unchanged(current));
            }
            time.apply_difficulty(dimension, &saved, events.as_ref(), sender, requested);
            // Hardcore can force the effective value to Hard. The command
            // still acknowledges the requested argument.
            Ok(Reply::Changed(requested))
        };
        if world.live.owns_global() && !world.live.is_stopped() {
            return apply(self);
        }
        self.on_global(world, apply)
    }
}

impl Reply {
    pub(in crate::play) fn changed(&self) -> bool {
        matches!(self, Self::Changed(_))
    }

    pub(in crate::play) fn failed(&self) -> bool {
        matches!(self, Self::Unchanged(_))
    }

    fn failure(level: Difficulty) -> String {
        format!("The difficulty did not change; it is already set to {level:?}")
    }

    pub(super) fn console_result(self, result: &mut Option<i32>) -> io::Result<String> {
        *result = match &self {
            Self::Query(level) => Some(*level as i32),
            Self::Changed(_) => Some(0),
            Self::Unchanged(_) => None,
        };
        self.console()
    }

    pub(super) fn console(self) -> io::Result<String> {
        match self {
            Self::Query(level) => Ok(format!("The difficulty is {level:?}")),
            Self::Changed(level) => Ok(format!("The difficulty has been set to {level:?}")),
            Self::Unchanged(level) => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                Self::failure(level),
            )),
        }
    }

    pub(in crate::play) fn component(self) -> Tag {
        let (key, level) = match self {
            Self::Query(level) => ("commands.difficulty.query", level),
            Self::Changed(level) => ("commands.difficulty.success", level),
            Self::Unchanged(level) => return super::global_failure(Self::failure(level)),
        };
        let mut name = Compound::new();
        name.insert(
            "translate",
            Tag::String(
                format!("options.difficulty.{level:?}")
                    .to_ascii_lowercase()
                    .into(),
            ),
        );
        let mut component = Compound::new();
        component.insert("translate", Tag::String(key.into()));
        component.insert("with", Tag::List(vec![Tag::Compound(name)]));
        Tag::Compound(component)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::difficulty::SavedDifficulty;
    use crate::level::{BuiltinDimension, COPY_MARKER};
    use std::sync::{Arc, Mutex};

    #[test]
    fn difficulty_changes_keep_dimension_previous_value_and_packet_cursor() -> io::Result<()> {
        use BuiltinDimension::{End, Nether};
        use Difficulty::{Easy, Hard, Normal, Peaceful};

        let lab = tempfile::tempdir()?;
        std::fs::write(lab.path().join("rustolia.copy"), COPY_MARKER)?;
        let nether = Arc::new(SavedDifficulty::open_level(
            lab.path(),
            Nether,
            (Normal, false),
            false,
        )?);
        let end = Arc::new(SavedDifficulty::open_level(
            lab.path(),
            End,
            (Easy, true),
            false,
        )?);
        let nether_time = super::super::tests::test_time();
        let end_time = super::super::tests::test_time();
        let mut nether_cursor = Cursor::default();
        let mut end_cursor = Cursor::default();
        let events = Arc::new(Mutex::new(Vec::new()));
        let handler: super::super::DifficultyEvents = Arc::new({
            let events = events.clone();
            let nether = nether.clone();
            let end = end.clone();
            move |dimension, sender, old, requested| {
                events.lock().unwrap().push((
                    dimension,
                    sender,
                    old,
                    requested,
                    nether.get().0,
                    end.get().0,
                ));
            }
        });
        nether_time.apply_difficulty(Nether, &nether, Some(&handler), Some(7), Hard);
        end_time.apply_difficulty(End, &end, Some(&handler), None, Peaceful);
        assert_eq!(
            *events.lock().unwrap(),
            [
                (Nether, Some(7), Normal, Hard, Normal, Easy),
                (End, None, Easy, Peaceful, Hard, Easy),
            ]
        );
        nether_time.poll_difficulty(&mut nether_cursor);
        end_time.poll_difficulty(&mut end_cursor);
        assert_eq!(nether_cursor.difficulty, [(Hard, false)]);
        assert_eq!(end_cursor.difficulty, [(Peaceful, true)]);
        nether.save()?;
        end.save()?;
        assert_eq!(
            SavedDifficulty::open_level(lab.path(), Nether, (Easy, true), false)?.get(),
            (Hard, false)
        );
        assert_eq!(
            SavedDifficulty::open_level(lab.path(), End, (Normal, false), false)?.get(),
            (Peaceful, true)
        );
        Ok(())
    }
}
