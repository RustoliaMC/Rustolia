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

pub(super) fn displays<'a>(world: &'a World, name: &str) -> &'a [CraftingDisplay] {
    recipe_displays(
        world.recipes.as_deref(),
        world.furnaces().map(Arc::as_ref),
        name,
    )
}

fn recipe_displays<'a>(
    crafting: Option<&'a crate::crafting::RecipeBook>,
    furnaces: Option<&'a crate::furnace::Furnaces>,
    name: &str,
) -> &'a [CraftingDisplay] {
    if let Some(book) = crafting {
        let entries = book.displays_for(name);
        if !entries.is_empty() {
            return entries;
        }
        let stations = book.station_displays_for(name);
        if !stations.is_empty() {
            return stations;
        }
    }
    furnaces.map_or(&[], |tables| tables.displays_for(name))
}

// Shared by the login owner and its connection. The connection drains edits
// in mutation order, including edits made by reentrant plugin listeners.
pub(in crate::play) struct LiveBook {
    crafting: Option<Arc<crate::crafting::RecipeBook>>,
    furnaces: Option<Arc<crate::furnace::Furnaces>>,
    pub(super) state: Mutex<State>,
}

pub(super) struct State {
    pub(super) saved: RecipeBookState,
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
            crafting: world.recipes.clone(),
            furnaces: world.furnaces().cloned(),
            state: Mutex::new(State {
                saved: state,
                discovering: HashSet::new(),
                edits: Vec::new(),
            }),
        })
    }

    fn displays(&self, key: &str) -> &[CraftingDisplay] {
        recipe_displays(self.crafting.as_deref(), self.furnaces.as_deref(), key)
    }

    pub(in crate::play) fn contains(&self, key: &str) -> bool {
        self.state.lock().unwrap().saved.known.contains(key)
    }

    pub(in crate::play) fn keys(&self) -> BTreeSet<String> {
        self.state.lock().unwrap().saved.known.clone()
    }

    pub(in crate::play) fn discover<E>(
        &self,
        key: &str,
        decide: impl FnOnce(bool) -> Result<Option<bool>, E>,
    ) -> Result<usize, E> {
        let displays = self.displays(key);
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
        let mut state = self.state.lock().unwrap();
        state.saved.known.insert(key.to_owned());
        state.saved.highlight.insert(key.to_owned());
        state.edits.push(Edit {
            key: key.to_owned(),
            notify: Some(notify),
        });
        Ok(displays.len())
    }

    pub(in crate::play) fn undiscover(&self, key: &str) -> usize {
        let count = self.displays(key).len();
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
    pub(super) fn send_recipe_book(&self, session: &mut Session<'_>) -> io::Result<()> {
        let Some(book) = &self.recipe_book else {
            return Ok(());
        };
        let (settings, packet) = {
            let state = book.state.lock().unwrap();
            let saved = &state.saved;
            let mut entries: Vec<_> = saved
                .known
                .iter()
                .flat_map(|key| {
                    let highlight = saved.highlight.contains(key);
                    book.displays(key)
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
        let edits = std::mem::take(&mut book.state.lock().unwrap().edits);
        for batch in edits.chunk_by(|a, b| a.notify.is_some() == b.notify.is_some()) {
            if batch[0].notify.is_some() {
                let entries = batch
                    .iter()
                    .flat_map(|edit| {
                        book.displays(&edit.key)
                            .iter()
                            .map(|entry| (entry, edit.notify.unwrap()))
                    })
                    .collect::<Vec<_>>();
                session.conn.send(RECIPE_BOOK_ADD, &book_award(&entries))?;
            } else {
                let entries = batch
                    .iter()
                    .flat_map(|edit| book.displays(&edit.key))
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
        session: &Session<'_>,
        mut data: &[u8],
    ) -> io::Result<()> {
        let id = varint(&mut data, 5)?;
        end(data)?;
        if let Some(book) = &self.recipe_book
            && let Some(display) = session
                .world
                .recipes
                .as_ref()
                .and_then(|book| book.display(id).or_else(|| book.station_display(id)))
                .or_else(|| session.world.furnaces()?.display(id))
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
