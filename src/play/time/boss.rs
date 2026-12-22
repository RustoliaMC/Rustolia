//! CustomBossEvents keeps assigned UUIDs across disconnects. The connection
//! owns only a view of the visible subset, never a second membership list.
mod saved;
#[cfg(test)]
mod tests;

use super::scoreboard::display::component;
use crate::commands::stopwatch_id as identifier;
use crate::nbt::Tag;
use crate::protocol::boss::{Bar, Color, Overlay, Tracker};
use crate::protocol::invalid;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

type Uuid = [u8; 16];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BossBar {
    pub id: String,
    /// A new network UUID is assigned each time CustomBossEvents is loaded.
    pub uuid: Uuid,
    pub name: Tag,
    pub visible: bool,
    pub value: i32,
    pub max: i32,
    pub color: Color,
    pub overlay: Overlay,
    pub darken: bool,
    pub music: bool,
    pub fog: bool,
    pub players: BTreeSet<Uuid>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Name(Tag),
    Visible(bool),
    Value(i32),
    Max(i32),
    Color(Color),
    Overlay(Overlay),
    Players(BTreeSet<Uuid>),
}

fn uuid() -> io::Result<Uuid> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|_| io::Error::other("boss UUID unavailable"))?;
    bytes[6] = (bytes[6] & 15) | 64;
    bytes[8] = (bytes[8] & 63) | 128;
    Ok(bytes)
}

fn label(tag: &Tag) -> io::Result<Tag> {
    let name = component(tag).ok_or_else(|| invalid("unsupported boss bar name"))?;
    crate::nbt::write_network(&name).map_err(|_| invalid("invalid boss bar name"))?;
    Ok(name)
}

impl BossBar {
    pub fn progress(&self) -> f32 {
        (self.value as f32 / self.max as f32).max(0.).min(1.)
    }

    fn view(&self, player: Uuid) -> Option<Bar> {
        (self.visible && self.players.contains(&player)).then(|| Bar {
            id: self.uuid,
            name: self.name.clone(),
            progress: self.progress(),
            color: self.color,
            overlay: self.overlay,
            darken: self.darken,
            music: self.music,
            fog: self.fog,
        })
    }
}

const HISTORY: usize = 256;
type Update = (Uuid, Option<Arc<BossBar>>);

#[derive(Default)]
struct State {
    bars: BTreeMap<String, Arc<BossBar>>,
    journal: VecDeque<Update>,
    dirty: bool,
}

impl State {
    fn record(&mut self, revision: &AtomicU64, uuid: Uuid, bar: Option<Arc<BossBar>>) {
        self.dirty = true;
        if self.journal.len() == HISTORY {
            self.journal.pop_front();
        }
        self.journal.push_back((uuid, bar));
        revision.fetch_add(1, Ordering::Release);
    }

    fn publish(&mut self, revision: &AtomicU64, bar: BossBar) -> BossBar {
        let current = Arc::new(bar.clone());
        self.bars.insert(bar.id.clone(), current.clone());
        self.record(revision, bar.uuid, Some(current));
        bar
    }
}

pub struct BossEvents {
    source: saved::Source,
    state: Mutex<State>,
    // Writers advance this inside the state lock after recording an edit.
    // An idle connection has no reason to take the shared journal lock.
    revision: AtomicU64,
    saving: Mutex<()>,
}

#[derive(Default)]
pub struct Cursor {
    player: Option<Uuid>,
    revision: u64,
    visible: Vec<Bar>,
    tracker: Tracker,
}

impl BossEvents {
    pub fn get(&self, id: &str) -> Option<BossBar> {
        let id = identifier(id)?;
        self.state
            .lock()
            .unwrap()
            .bars
            .get(&id)
            .map(|b| (**b).clone())
    }

    pub(in crate::play) fn ids(&self) -> Vec<String> {
        self.state.lock().unwrap().bars.keys().cloned().collect()
    }

    pub fn list(&self) -> Vec<BossBar> {
        self.state
            .lock()
            .unwrap()
            .bars
            .values()
            .map(|b| (**b).clone())
            .collect()
    }

    /// A name already reserved by an unsupported saved event also counts as taken.
    pub fn add(&self, id: &str, name: Tag) -> io::Result<Option<BossBar>> {
        let id = identifier(id).ok_or_else(|| invalid("invalid boss bar id"))?;
        let mut state = self.state.lock().unwrap();
        if state.bars.contains_key(&id) || self.source.reserved.contains(&id) {
            return Ok(None);
        }
        Ok(Some(state.publish(
            &self.revision,
            BossBar {
                id,
                uuid: uuid()?,
                name: label(&name)?,
                visible: true,
                value: 0,
                max: 100,
                color: Color::White,
                overlay: Overlay::Progress,
                darken: false,
                music: false,
                fog: false,
                players: BTreeSet::new(),
            },
        )))
    }

    pub fn remove(&self, id: &str) -> Option<BossBar> {
        let id = identifier(id)?;
        let mut state = self.state.lock().unwrap();
        let old = state.bars.remove(&id)?;
        state.record(&self.revision, old.uuid, None);
        Some(Arc::unwrap_or_clone(old))
    }

    /// None means unchanged. A missing bar is a distinct error.
    pub fn set(&self, id: &str, change: Change) -> io::Result<Option<BossBar>> {
        self.change(id, change, false)
    }

    pub(in crate::play) fn store(&self, id: &str, change: Change) -> io::Result<Option<BossBar>> {
        self.change(id, change, true)
    }

    fn change(
        &self,
        id: &str,
        change: Change,
        from_command_result: bool,
    ) -> io::Result<Option<BossBar>> {
        let id = identifier(id).ok_or_else(|| invalid("invalid boss bar id"))?;
        let mut state = self.state.lock().unwrap();
        let old = state
            .bars
            .get(&id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "unknown boss bar"))?;
        let mut bar = (**old).clone();
        match change {
            Change::Name(name) => bar.name = label(&name)?,
            Change::Visible(visible) => bar.visible = visible,
            Change::Value(value) if value >= 0 || from_command_result => bar.value = value,
            Change::Max(max) if max >= 1 || from_command_result => bar.max = max,
            Change::Value(_) | Change::Max(_) => return Err(invalid("invalid boss bar range")),
            Change::Color(color) => bar.color = color,
            Change::Overlay(overlay) => bar.overlay = overlay,
            // Replace all assignments, including players currently offline.
            Change::Players(players) => bar.players = players,
        }
        if bar == **old {
            return Ok(None);
        }
        Ok(Some(state.publish(&self.revision, bar)))
    }

    /// Collect immutable revisions before sending any bytes. A new connection or
    /// a client behind the oldest revision gets one complete current view.
    pub fn sync(
        &self,
        cursor: &mut Cursor,
        player: Uuid,
        mut send: impl FnMut(u32, &[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        if cursor.player == Some(player) && cursor.revision == self.revision.load(Ordering::Acquire)
        {
            return Ok(());
        }
        let state = self.state.lock().unwrap();
        let revision = self.revision.load(Ordering::Relaxed);
        let pending = revision.wrapping_sub(cursor.revision);
        if cursor.player != Some(player) || pending > state.journal.len() as u64 {
            let bars: Vec<_> = state.bars.values().cloned().collect();
            drop(state);
            cursor.visible = bars.iter().filter_map(|b| b.view(player)).collect();
            cursor.tracker.sync(&cursor.visible, &mut send)?;
        } else {
            if pending == 0 {
                return Ok(());
            }
            let changes: Vec<_> = state
                .journal
                .range(state.journal.len() - pending as usize..)
                .cloned()
                .collect();
            drop(state);
            for (uuid, current) in changes {
                let index = cursor.visible.iter().position(|b| b.id == uuid);
                match (index, current.and_then(|b| b.view(player))) {
                    (None, None) => continue,
                    (Some(index), None) => {
                        cursor.visible.remove(index);
                    }
                    (None, Some(bar)) => cursor.visible.push(bar),
                    (Some(index), Some(bar)) => cursor.visible[index] = bar,
                }
                cursor.tracker.sync(&cursor.visible, &mut send)?;
            }
        }
        cursor.player = Some(player);
        cursor.revision = revision;
        Ok(())
    }
}
