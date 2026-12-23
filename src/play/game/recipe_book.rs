//! RecipeManager uses one display ID sequence across crafting and cooking.
//! The player file stores parent recipe keys, including unknown types.
use super::*;
use crate::crafting::{
    CraftingDisplay, RECIPE_BOOK_ADD, RECIPE_BOOK_REMOVE, book_add, book_award, book_remove,
};
use crate::player_data::RecipeBookState;
use std::collections::{BTreeSet, HashSet};

mod triggers;
pub(super) use triggers::Watch;

pub(super) const SETTINGS: u32 = 47;
pub(super) const SEEN: u32 = 48;
const RECIPE_BOOK_SETTINGS: u32 = 77;

use crate::play::world::RecipeTables;

impl RecipeTables {
    pub(in crate::play::game) fn displays(&self, name: &str) -> &[CraftingDisplay] {
        if let Some(book) = &self.crafting {
            let entries = book.displays_for(name);
            if !entries.is_empty() {
                return entries;
            }
            let stations = book.station_displays_for(name);
            if !stations.is_empty() {
                return stations;
            }
        }
        self.cooking.as_ref().map_or(&[], |tables| tables.displays_for(name))
    }

    pub(in crate::play::game) fn names(&self) -> Vec<&str> {
        let mut entries: Vec<_> = self.crafting.iter()
            .flat_map(|book| book.displays().iter().chain(book.station_displays()))
            .chain(self.cooking.iter().flat_map(|tables| tables.displays()))
            .collect();
        entries.sort_unstable_by_key(|entry| entry.id);
        entries.dedup_by(|a, b| a.recipe == b.recipe);
        entries.into_iter().map(|entry| entry.recipe.as_str()).collect()
    }
}

// Shared by the login owner and its connection. The connection drains edits
// in mutation order, including edits made by reentrant plugin listeners.
pub(in crate::play) struct LiveBook {
    live: crate::play::ActivePackTable<RecipeTables>,
    pub(super) state: Mutex<State>,
}

pub(super) struct State {
    pub(super) saved: RecipeBookState,
    sent: Arc<RecipeTables>,
    discovering: HashSet<String>,
    edits: Vec<Edit>,
}

struct Edit {
    key: String,
    notify: Option<bool>,
}

struct Discovery<'a>(&'a LiveBook, &'a str);

impl Drop for Discovery<'_> {
    fn drop(&mut self) {
        self.0.state.lock().unwrap().discovering.remove(self.1);
    }
}

impl LiveBook {
    pub(super) fn new(world: &World, state: RecipeBookState) -> Arc<Self> {
        Arc::new(Self {
            live: world.live_recipes(),
            state: Mutex::new(State {
                sent: world.active_recipes(),
                saved: state,
                discovering: HashSet::new(),
                edits: Vec::new(),
            }),
        })
    }

    fn current(&self) -> Arc<RecipeTables> {
        self.live.get().unwrap_or_else(|| self.state.lock().unwrap().sent.clone())
    }

    // Incoming numeric IDs belong to the last book this connection received.
    // Ignore placements during the gap between publication and resync.
    pub(super) fn placement_tables(&self) -> Option<Arc<RecipeTables>> {
        let current = self.current();
        let state = self.state.lock().unwrap();
        Arc::ptr_eq(&current, &state.sent).then_some(current)
    }

    pub(in crate::play) fn contains(&self, key: &str) -> bool {
        !self.current().displays(key).is_empty()
            && self.state.lock().unwrap().saved.known.contains(key)
    }

    pub(in crate::play) fn keys(&self) -> BTreeSet<String> {
        let tables = self.current();
        self.state.lock().unwrap().saved.known.iter()
            .filter(|key| !tables.displays(key).is_empty()).cloned().collect()
    }

    pub(in crate::play) fn discover<E>(
        &self,
        key: &str,
        decide: impl FnOnce(bool) -> Result<Option<bool>, E>,
    ) -> Result<usize, E> {
        let tables = self.current();
        let displays = tables.displays(key);
        let Some(first) = displays.first() else {
            return Ok(0);
        };
        {
            let mut state = self.state.lock().unwrap();
            if state.saved.known.contains(key) || !state.discovering.insert(key.to_owned()) {
                return Ok(0);
            }
        }
        let _reservation = Discovery(self, key);
        let Some(notify) = decide(first.show_notification)? else {
            return Ok(0);
        };
        let current = self.current();
        let count = current.displays(key).len();
        if count == 0 {
            return Ok(0);
        }
        let mut state = self.state.lock().unwrap();
        state.saved.known.insert(key.to_owned());
        state.saved.highlight.insert(key.to_owned());
        state.edits.push(Edit {
            key: key.to_owned(),
            notify: Some(notify),
        });
        Ok(count)
    }

    pub(in crate::play) fn undiscover(&self, key: &str) -> usize {
        let count = self.current().displays(key).len();
        let mut state = self.state.lock().unwrap();
        if count == 0 || !state.saved.known.remove(key) {
            return 0;
        }
        state.saved.highlight.remove(key);
        state.edits.push(Edit {
            key: key.to_owned(),
            notify: None,
        });
        count
    }
}

impl Player {
    pub(super) fn send_recipe_book(
        &self,
        session: &mut Session<'_>,
        tables: &Arc<RecipeTables>,
    ) -> io::Result<()> {
        let Some(book) = &self.recipe_book else {
            return Ok(());
        };
        let (settings, packet) = {
            let mut state = book.state.lock().unwrap();
            state.sent = tables.clone();
            let saved = &state.saved;
            let mut entries: Vec<_> = saved
                .known
                .iter()
                .flat_map(|key| {
                    let highlight = saved.highlight.contains(key);
                    tables.displays(key)
                        .iter()
                        .map(move |display| (display, highlight))
                })
                .collect();
            entries.sort_unstable_by_key(|(entry, _)| entry.id);
            (saved.settings.map(u8::from), book_add(&entries, true))
        };
        session.conn.send(RECIPE_BOOK_SETTINGS, &settings)?;
        session.conn.send(RECIPE_BOOK_ADD, &packet)
    }

    pub(super) fn award_recipes<'a>(
        &mut self,
        session: &mut Session<'_>,
        names: impl IntoIterator<Item = &'a str>,
    ) -> io::Result<()> {
        self.award_displays(session, names).map(|_| ())
    }

    pub(super) fn award_displays<'a>(
        &mut self,
        session: &mut Session<'_>,
        names: impl IntoIterator<Item = &'a str>,
    ) -> io::Result<usize> {
        let Some(book) = self.recipe_book.clone() else {
            return Ok(0);
        };
        let mut count = 0;
        for name in names {
            count += book.discover(name, |notify| -> io::Result<_> {
                if session.controls.is_none() {
                    return Ok(Some(notify));
                }
                let reply = self.life_event(
                    session,
                    PlayerControl::DiscoverRecipe {
                        recipe: name.to_owned(),
                        notify,
                    },
                )?;
                Ok((!reply.cancelled).then_some(match reply.life {
                    Some(LifeChange::RecipeNotification(show)) => show,
                    _ => notify,
                }))
            })?;
        }
        self.flush_recipe_edits(session)?;
        Ok(count)
    }

    pub(super) fn take_displays(
        &mut self,
        session: &mut Session<'_>,
        names: &[String],
    ) -> io::Result<usize> {
        let Some(book) = &self.recipe_book else {
            return Ok(0);
        };
        let count = names.iter().map(|name| book.undiscover(name)).sum();
        self.flush_recipe_edits(session)?;
        Ok(count)
    }

    pub(super) fn flush_recipe_edits(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        let Some(book) = self.recipe_book.clone() else {
            return Ok(());
        };
        let tables = book.current();
        let (reload, edits) = {
            let mut state = book.state.lock().unwrap();
            (!Arc::ptr_eq(&tables, &state.sent), std::mem::take(&mut state.edits))
        };
        if reload {
            // Named holder sets in the book refer to the new tag packet.
            if let Some(tags) = tables.registry.as_ref()
                .and_then(|registry| registry.configuration_packets().last())
                .filter(|packet| packet.id == 14)
            {
                session.conn.send(137, &tags.payload)?;
            }
            if let Some(stone) = &tables.stonecutting {
                session.conn.send(crate::stonecutter::UPDATE_RECIPES, stone.update_packet())?;
            }
            self.send_recipe_book(session, &tables)?;
            self.refresh_recipe_menu(session, &tables)?;
        }
        // A full replacement already included the pending mutations.
        let incremental = if reload { &[][..] } else { edits.as_slice() };
        for batch in incremental.chunk_by(|a, b| a.notify.is_some() == b.notify.is_some()) {
            if batch[0].notify.is_some() {
                let entries = batch
                    .iter()
                    .flat_map(|edit| {
                        tables.displays(&edit.key)
                            .iter()
                            .map(|entry| (entry, edit.notify.unwrap()))
                    })
                    .collect::<Vec<_>>();
                session.conn.send(RECIPE_BOOK_ADD, &book_award(&entries))?;
            } else {
                let entries = batch
                    .iter()
                    .flat_map(|edit| tables.displays(&edit.key))
                    .collect::<Vec<_>>();
                session
                    .conn
                    .send(RECIPE_BOOK_REMOVE, &book_remove(&entries))?;
            }
        }
        if !edits.is_empty() {
            self.refresh_crafting_limit(session)?;
        }
        for edit in edits.into_iter().filter(|edit| edit.notify.is_some()) {
            self.advance_recipe(session, &edit.key)?;
        }
        Ok(())
    }

    pub(super) fn change_book_settings(
        &mut self,
        session: &mut Session<'_>,
        mut data: &[u8],
    ) -> io::Result<()> {
        let kind = varint(&mut data, 5)? as usize;
        let [open, filter] = read(&mut data)?;
        end(data)?;
        if kind >= 4 {
            session
                .packet_diagnostics
                .rejected(PacketOutcome::Ignored, "unknown recipe book category");
            return Ok(());
        }
        if session.controls.is_some() {
            // PlayerRecipeBookSettingsChangeEvent is a notification only.
            self.life_event(
                session,
                PlayerControl::RecipeSettings {
                    kind: kind as u8,
                    open: open != 0,
                    filter: filter != 0,
                },
            )?;
        }
        if let Some(book) = &self.recipe_book {
            let mut state = book.state.lock().unwrap();
            state.saved.settings[2 * kind] = open != 0;
            state.saved.settings[2 * kind + 1] = filter != 0;
        }
        Ok(())
    }

    pub(super) fn mark_recipe_seen(
        &mut self,
        _session: &Session<'_>,
        mut data: &[u8],
    ) -> io::Result<()> {
        let id = varint(&mut data, 5)?;
        end(data)?;
        let Some(book) = &self.recipe_book else {
            return Ok(());
        };
        let tables = book.state.lock().unwrap().sent.clone();
        if let Some(display) = tables
            .crafting
            .as_ref()
            .and_then(|book| book.display(id).or_else(|| book.station_display(id)))
            .or_else(|| tables.cooking.as_ref()?.display(id))
        {
            // A single map-cloning variant clears the parent recipe's highlight.
            book.state
                .lock()
                .unwrap()
                .saved
                .highlight
                .remove(&display.recipe);
        }
        Ok(())
    }
}
