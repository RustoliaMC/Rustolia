// SPDX-License-Identifier: GPL-3.0-only
use super::{
    live_imports::{component_tag, encode_component},
    *,
};
use crate::{
    commands::{TEAM_COLLISION, TEAM_COLORS, TEAM_VISIBILITY},
    play::ViewerChange,
    protocol::{
        boss::{self, Bar, Color, Overlay},
        put_string, put_varint,
    },
};
use abi::{scoreboard::TeamOptions, text::TextComponent};
use std::sync::atomic::AtomicU64;

type HudKey = (String, String);

#[derive(Default)]
pub(super) struct HudState {
    bars: Mutex<BTreeMap<HudKey, Boss>>,
    boards: Mutex<BTreeMap<HudKey, Board>>,
}

pub(super) trait Sink {
    fn send(&self, login: i32, change: ViewerChange) -> Result<(), Error>;
}

impl Sink for LiveServer {
    fn send(&self, login: i32, change: ViewerChange) -> Result<(), Error> {
        if self.players.send_view_change(login, &self.registry, change) {
            Ok(())
        } else if self.players.plugin_player_uuid(login).is_none() {
            Err(Error::Retired)
        } else {
            Err(unavailable())
        }
    }
}

fn serial() -> Result<u64, Error> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
        .map_err(|_| unavailable())
}

fn name(value: &str) -> Result<(), Error> {
    if value.is_empty() || value.len() > 256 {
        return Err(invalid("invalid HUD name"));
    }
    Ok(())
}

fn capacity<T>(map: &BTreeMap<HudKey, T>, key: &HudKey) -> Result<(), Error> {
    name(&key.1)?;
    if map.len() >= MAX_REGISTRATIONS && !map.contains_key(key) {
        return Err(unavailable());
    }
    Ok(())
}

// A login ID expires on disconnect. A new login must receive a fresh add.
fn broadcast<T>(
    viewers: &mut BTreeMap<i32, T>,
    remove: bool,
    mut send: impl FnMut(i32, &mut T) -> Result<(), Error>,
) -> Result<(), Error> {
    let mut result = Ok(());
    viewers.retain(|&login, state| match send(login, state) {
        Ok(()) => !remove,
        Err(Error::Retired) => false,
        Err(error) => {
            result = Err(error);
            true
        }
    });
    result
}

struct Boss {
    bar: Arc<Bar>,
    viewers: BTreeMap<i32, Arc<Bar>>,
}

impl Boss {
    fn hide_all(&mut self, sink: &impl Sink) -> Result<(), Error> {
        let bytes = boss::remove_packet(self.bar.id);
        broadcast(&mut self.viewers, true, |login, _| {
            sink.send(login, boss_packet(&bytes)?)
        })
    }
}

fn boss_packet(bytes: &[u8]) -> Result<ViewerChange, Error> {
    ViewerChange::boss_event(bytes).ok_or_else(|| invalid("invalid boss bar"))
}

impl HudState {
    pub(super) fn cleanup_plugin(&self, plugin: &str, live: &LiveServer) {
        self.cleanup(plugin, live);
    }

    pub(super) fn cleanup(&self, plugin: &str, sink: &impl Sink) {
        // Shutdown retires all registrations even if a viewer has disconnected.
        self.bars
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|(owner, _), boss| {
                if owner != plugin {
                    return true;
                }
                let _ = boss.hide_all(sink);
                false
            });
        self.boards
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|(owner, _), board| {
                if owner != plugin {
                    return true;
                }
                let _ = board.flush(sink, true);
                false
            });
    }

    pub(super) fn update(
        &self,
        sink: &impl Sink,
        id: HudKey,
        title: TextComponent,
        progress: f32,
        color: &str,
        overlay: &str,
    ) -> Result<(), Error> {
        if !(0.0..=1.0).contains(&progress) {
            return Err(invalid("invalid boss progress"));
        }
        let color = Color::from_name(color).ok_or_else(|| invalid("invalid boss color"))?;
        let overlay = Overlay::from_name(overlay).ok_or_else(|| invalid("invalid boss overlay"))?;
        let title = component_tag(&title)?;
        encode_component(&title)?;
        let mut bars = self.bars.lock().map_err(|_| unavailable())?;
        capacity(&bars, &id)?;
        let uuid = match bars.get(&id) {
            Some(old) => old.bar.id,
            None => uuid_bytes((0x5275737448554000, 0x8000000000000000 | serial()?)),
        };
        let mut bar = Bar::new(uuid, title);
        bar.color = color;
        bar.overlay = overlay;
        bar.progress = progress;
        boss_packet(
            &bar.add_packet()
                .map_err(|_| invalid("invalid boss title"))?,
        )?;
        let bar = Arc::new(bar);
        let boss = bars.entry(id).or_insert_with(|| Boss {
            bar: bar.clone(),
            viewers: BTreeMap::new(),
        });
        boss.bar = bar.clone();
        broadcast(&mut boss.viewers, false, |login, previous| {
            if previous.name != bar.name {
                sink.send(
                    login,
                    boss_packet(&bar.name_packet().map_err(|_| unavailable())?)?,
                )?;
                Arc::make_mut(previous).name.clone_from(&bar.name);
            }
            if previous.progress != bar.progress {
                sink.send(login, boss_packet(&bar.progress_packet())?)?;
                Arc::make_mut(previous).progress = bar.progress;
            }
            if previous.color != bar.color || previous.overlay != bar.overlay {
                sink.send(login, boss_packet(&bar.style_packet())?)?;
            }
            *previous = bar.clone();
            Ok(())
        })
    }

    pub(super) fn display(
        &self,
        sink: &impl Sink,
        id: HudKey,
        login: i32,
        show: bool,
    ) -> Result<(), Error> {
        let mut bars = self.bars.lock().map_err(|_| unavailable())?;
        let boss = bars.get_mut(&id).ok_or(Error::Retired)?;
        if boss.viewers.contains_key(&login) == show {
            return Ok(());
        }
        if show {
            sink.send(
                login,
                boss_packet(&boss.bar.add_packet().map_err(|_| unavailable())?)?,
            )?;
            boss.viewers.insert(login, boss.bar.clone());
        } else {
            sink.send(login, boss_packet(&boss::remove_packet(boss.bar.id))?)?;
            boss.viewers.remove(&login);
        }
        Ok(())
    }

    pub(super) fn remove_bar(&self, sink: &impl Sink, id: HudKey) -> Result<(), Error> {
        let mut bars = self.bars.lock().map_err(|_| unavailable())?;
        let boss = bars.get_mut(&id).ok_or(Error::Retired)?;
        boss.hide_all(sink)?;
        bars.remove(&id);
        Ok(())
    }
}

impl abi::boss_bar::Host for Backend {
    fn update(
        &mut self,
        id: String,
        title: TextComponent,
        progress: f32,
        color: String,
    ) -> Result<(), Error> {
        self.update_styled(id, title, progress, color, "progress".into())
    }
    fn update_styled(
        &mut self,
        id: String,
        title: TextComponent,
        progress: f32,
        color: String,
        overlay: String,
    ) -> Result<(), Error> {
        self.hud.update(
            self.live.as_ref(),
            (self.name.clone(), id),
            title,
            progress,
            &color,
            &overlay,
        )
    }
    fn show(&mut self, id: String, player: Uuid) -> Result<(), Error> {
        self.hud.display(
            self.live.as_ref(),
            (self.name.clone(), id),
            self.live.player(player)?,
            true,
        )
    }
    fn hide(&mut self, id: String, player: Uuid) -> Result<(), Error> {
        self.hud.display(
            self.live.as_ref(),
            (self.name.clone(), id),
            self.live.player(player)?,
            false,
        )
    }
    fn remove(&mut self, id: String) -> Result<(), Error> {
        self.hud
            .remove_bar(self.live.as_ref(), (self.name.clone(), id))
    }
}

// Key order creates objectives before their displays and scores. Reverse order
// retires dependent entries first. Values are shared with each viewer's cache.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Objective(String),
    Display(u8),
    Score(String, String),
    Team(String),
}

#[derive(PartialEq, Eq)]
enum Value {
    Title(Tag),
    Display(String),
    Score(i32),
    Team {
        options: Vec<u8>,
        members: BTreeSet<String>,
    },
}

type Entries = BTreeMap<Key, Arc<Value>>;

pub(super) struct Board {
    prefix: String,
    entries: Entries,
    viewers: BTreeMap<i32, Entries>,
}

fn ordinal(options: &[&str], value: &str) -> Result<u8, Error> {
    options
        .iter()
        .position(|&item| item == value)
        .map(|i| i as u8)
        .ok_or_else(|| invalid("invalid scoreboard option"))
}

fn team_options(name: &str, options: TeamOptions) -> Result<Vec<u8>, Error> {
    let mut bytes = encode_component(&Tag::String(name.into()))?;
    for part in [options.prefix, options.suffix] {
        bytes.extend(encode_component(&component_tag(
            &part.unwrap_or_default(),
        )?)?);
    }
    bytes.push(ordinal(&TEAM_VISIBILITY, &options.nametag_visibility)?);
    bytes.push(ordinal(&TEAM_COLLISION, &options.collision_rule)?);
    if let Some(color) = options.color {
        bytes.extend([1, ordinal(&TEAM_COLORS, &color)?]);
    } else {
        bytes.push(0);
    }
    bytes.push(u8::from(options.friendly_fire) | (u8::from(options.see_friendly_invisibles) << 1));
    Ok(bytes)
}

impl Board {
    fn new() -> Result<Self, Error> {
        Ok(Self {
            prefix: format!("rp{:x}.", serial()?),
            entries: BTreeMap::new(),
            viewers: BTreeMap::new(),
        })
    }

    fn packet(
        &self,
        key: &Key,
        value: Option<&Value>,
        update: bool,
    ) -> Result<ViewerChange, Error> {
        let mut bytes = Vec::new();
        let wire = |s: &str| format!("{}{s}", self.prefix);
        let mode = match (key, value) {
            (Key::Objective(obj), value) => {
                put_string(&mut bytes, &wire(obj));
                if let Some(Value::Title(title)) = value {
                    bytes.push(if update { 2 } else { 0 });
                    bytes.extend(encode_component(title)?);
                    bytes.extend([0, 0]);
                } else {
                    bytes.push(1);
                }
                24
            }
            (Key::Display(slot), value) => {
                bytes.push(*slot);
                let obj = if let Some(Value::Display(obj)) = value {
                    wire(obj)
                } else {
                    String::new()
                };
                put_string(&mut bytes, &obj);
                25
            }
            (Key::Score(obj, entry), Some(Value::Score(score))) => {
                put_string(&mut bytes, entry);
                put_string(&mut bytes, &wire(obj));
                put_varint(&mut bytes, *score as u32 as usize);
                bytes.extend([0, 0]);
                26
            }
            (Key::Score(obj, entry), None) => {
                put_string(&mut bytes, entry);
                bytes.push(1);
                put_string(&mut bytes, &wire(obj));
                27
            }
            (Key::Team(team), value) => {
                put_string(&mut bytes, &wire(team));
                if let Some(Value::Team { options, members }) = value {
                    bytes.push(0);
                    bytes.extend(options);
                    put_varint(&mut bytes, members.len());
                    for member in members {
                        put_string(&mut bytes, member);
                    }
                } else {
                    bytes.push(1);
                }
                28
            }
            _ => return Err(invalid("invalid scoreboard entry")),
        };
        ViewerChange::scoreboard(mode, &bytes).ok_or_else(|| invalid("invalid scoreboard packet"))
    }

    fn put(&mut self, key: Key, value: Value) -> Result<(), Error> {
        if self.entries.len() >= MAX_REGISTRATIONS && !self.entries.contains_key(&key) {
            return Err(unavailable());
        }
        self.packet(&key, Some(&value), false)?;
        self.entries.insert(key, Arc::new(value));
        Ok(())
    }

    pub(super) fn objective(&mut self, obj: String, title: TextComponent) -> Result<(), Error> {
        name(&obj)?;
        self.put(Key::Objective(obj), Value::Title(component_tag(&title)?))
    }

    fn require(&self, obj: &str) -> Result<(), Error> {
        self.entries
            .contains_key(&Key::Objective(obj.into()))
            .then_some(())
            .ok_or(Error::Retired)
    }

    pub(super) fn slot(&mut self, obj: String, slot: &str) -> Result<(), Error> {
        self.require(&obj)?;
        self.put(
            Key::Display(ordinal(&["list", "sidebar", "below_name"], slot)?),
            Value::Display(obj),
        )
    }

    pub(super) fn score(
        &mut self,
        obj: String,
        entry: String,
        score: Option<i32>,
    ) -> Result<(), Error> {
        self.require(&obj)?;
        name(&entry)?;
        let key = Key::Score(obj, entry);
        if let Some(score) = score {
            self.put(key, Value::Score(score))
        } else {
            self.entries.remove(&key);
            Ok(())
        }
    }

    pub(super) fn clear(&mut self, obj: &str) -> Result<(), Error> {
        self.entries.retain(|key, value| match key {
            Key::Objective(id) | Key::Score(id, _) => id != obj,
            Key::Display(_) => !matches!(value.as_ref(), Value::Display(id) if id == obj),
            Key::Team(_) => true,
        });
        Ok(())
    }

    pub(super) fn team(
        &mut self,
        team: String,
        options: TeamOptions,
        members: Vec<String>,
    ) -> Result<(), Error> {
        name(&team)?;
        if members.len() > MAX_REGISTRATIONS {
            return Err(invalid("too many team members"));
        }
        for member in &members {
            name(member)?;
        }
        let options = team_options(&team, options)?;
        let members: BTreeSet<_> = members.into_iter().collect();
        for (key, value) in &self.entries {
            if let Key::Team(other) = key
                && other != &team
                && let Value::Team {
                    members: existing, ..
                } = value.as_ref()
                && !existing.is_disjoint(&members)
            {
                return Err(invalid("member already belongs to another team"));
            }
        }
        self.put(Key::Team(team), Value::Team { options, members })
    }

    fn sync(
        &self,
        sink: &impl Sink,
        login: i32,
        sent: &mut Entries,
        remove: bool,
    ) -> Result<(), Error> {
        let obsolete: Vec<_> = sent
            .keys()
            .rev()
            .filter(|key| remove || !self.entries.contains_key(*key))
            .cloned()
            .collect();
        for key in obsolete {
            // Removing an objective also clears its scores and display slots.
            let implicit = match (&key, sent[&key].as_ref()) {
                (Key::Score(obj, _), _) | (_, Value::Display(obj)) => {
                    remove || self.require(obj).is_err()
                }
                _ => false,
            };
            if implicit {
                continue;
            }
            sink.send(login, self.packet(&key, None, false)?)?;
            sent.remove(&key);
            if let Key::Objective(obj) = &key {
                sent.retain(|entry, value| {
                    !matches!(entry, Key::Score(id, _) if id == obj)
                        && !matches!(value.as_ref(), Value::Display(id) if id == obj)
                });
            }
        }
        if remove {
            return Ok(());
        }
        for (key, value) in &self.entries {
            if sent.get(key) == Some(value) {
                continue;
            }
            if matches!(key, Key::Team(_)) && sent.contains_key(key) {
                sink.send(login, self.packet(key, None, false)?)?;
                sent.remove(key);
            }
            sink.send(
                login,
                self.packet(key, Some(value), sent.contains_key(key))?,
            )?;
            sent.insert(key.clone(), value.clone());
        }
        Ok(())
    }

    fn flush(&mut self, sink: &impl Sink, remove: bool) -> Result<(), Error> {
        let mut viewers = std::mem::take(&mut self.viewers);
        let result = broadcast(&mut viewers, remove, |login, sent| {
            self.sync(sink, login, sent, remove)
        });
        self.viewers = viewers;
        result
    }
}

impl HudState {
    pub(super) fn edit(
        &self,
        sink: &impl Sink,
        id: HudKey,
        create: bool,
        edit: impl FnOnce(&mut Board) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let mut boards = self.boards.lock().map_err(|_| unavailable())?;
        capacity(&boards, &id)?;
        if let Some(board) = boards.get_mut(&id) {
            edit(board)?;
            return board.flush(sink, false);
        }
        if !create {
            return Err(Error::Retired);
        }
        let mut board = Board::new()?;
        edit(&mut board)?;
        boards.insert(id, board);
        Ok(())
    }

    pub(super) fn assign(&self, sink: &impl Sink, login: i32, id: HudKey) -> Result<(), Error> {
        let mut boards = self.boards.lock().map_err(|_| unavailable())?;
        capacity(&boards, &id)?;
        if let std::collections::btree_map::Entry::Vacant(entry) = boards.entry(id.clone()) {
            entry.insert(Board::new()?);
        }
        for (other, board) in boards.iter_mut() {
            if other.0 == id.0
                && other.1 != id.1
                && let Some(mut sent) = board.viewers.remove(&login)
                && let Err(error) = board.sync(sink, login, &mut sent, true)
            {
                board.viewers.insert(login, sent);
                return Err(error);
            }
        }
        let board = boards.get_mut(&id).ok_or(Error::Retired)?;
        let mut sent = board.viewers.remove(&login).unwrap_or_default();
        let result = board.sync(sink, login, &mut sent, false);
        if !matches!(result, Err(Error::Retired)) {
            board.viewers.insert(login, sent);
        }
        result
    }

    pub(super) fn remove_board(&self, sink: &impl Sink, id: HudKey) -> Result<(), Error> {
        let mut boards = self.boards.lock().map_err(|_| unavailable())?;
        boards
            .get_mut(&id)
            .ok_or(Error::Retired)?
            .flush(sink, true)?;
        boards.remove(&id);
        Ok(())
    }
}

impl abi::scoreboard::Host for Backend {
    fn assign(&mut self, player: Uuid, board: String) -> Result<(), Error> {
        self.hud.assign(
            self.live.as_ref(),
            self.live.player(player)?,
            (self.name.clone(), board),
        )
    }
    fn objective(
        &mut self,
        board: String,
        name: String,
        title: TextComponent,
    ) -> Result<(), Error> {
        self.hud
            .edit(self.live.as_ref(), (self.name.clone(), board), true, |b| {
                b.objective(name, title)
            })
    }
    fn set_display_slot(
        &mut self,
        board: String,
        objective: String,
        slot: String,
    ) -> Result<(), Error> {
        self.hud
            .edit(self.live.as_ref(), (self.name.clone(), board), false, |b| {
                b.slot(objective, &slot)
            })
    }
    fn set_score(
        &mut self,
        board: String,
        objective: String,
        entry: String,
        score: i32,
    ) -> Result<(), Error> {
        self.hud
            .edit(self.live.as_ref(), (self.name.clone(), board), false, |b| {
                b.score(objective, entry, Some(score))
            })
    }
    fn reset_score(
        &mut self,
        board: String,
        objective: String,
        entry: String,
    ) -> Result<(), Error> {
        self.hud
            .edit(self.live.as_ref(), (self.name.clone(), board), false, |b| {
                b.score(objective, entry, None)
            })
    }
    fn clear_objective(&mut self, board: String, objective: String) -> Result<(), Error> {
        self.hud
            .edit(self.live.as_ref(), (self.name.clone(), board), false, |b| {
                b.clear(&objective)
            })
    }
    fn team(&mut self, board: String, name: String, members: Vec<String>) -> Result<(), Error> {
        self.configure_team(
            board,
            name,
            TeamOptions {
                color: None,
                prefix: None,
                suffix: None,
                friendly_fire: true,
                see_friendly_invisibles: true,
                nametag_visibility: "always".into(),
                collision_rule: "always".into(),
            },
            members,
        )
    }
    fn configure_team(
        &mut self,
        board: String,
        name: String,
        options: TeamOptions,
        members: Vec<String>,
    ) -> Result<(), Error> {
        self.hud
            .edit(self.live.as_ref(), (self.name.clone(), board), true, |b| {
                b.team(name, options, members)
            })
    }
    fn remove(&mut self, board: String) -> Result<(), Error> {
        self.hud
            .remove_board(self.live.as_ref(), (self.name.clone(), board))
    }
}
