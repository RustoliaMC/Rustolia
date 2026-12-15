//! RecipeManager uses one display ID sequence across crafting and cooking.
//! The player file stores parent recipe keys, including unknown types.
use super::*;
use crate::crafting::{
    CraftingDisplay, RECIPE_BOOK_ADD, RECIPE_BOOK_REMOVE, book_add, book_award, book_remove,
};
mod triggers;
pub(super) use triggers::Watch;

pub(super) const SETTINGS: u32 = 47;
pub(super) const SEEN: u32 = 48;
const RECIPE_BOOK_SETTINGS: u32 = 77;

pub(super) fn displays<'a>(world: &'a World, name: &str) -> &'a [CraftingDisplay] {
    if let Some(book) = &world.recipes {
        let entries = book.displays_for(name);
        if !entries.is_empty() {
            return entries;
        }
        let stations = book.station_displays_for(name);
        if !stations.is_empty() {
            return stations;
        }
    }
    world
        .furnaces()
        .map_or(&[], |tables| tables.displays_for(name))
}

impl Player {
    pub(super) fn send_recipe_book(&self, session: &mut Session<'_>) -> io::Result<()> {
        let Some(state) = &self.recipe_book else {
            return Ok(());
        };
        session
            .conn
            .send(RECIPE_BOOK_SETTINGS, &state.settings.map(u8::from))?;
        let mut entries: Vec<_> = state
            .known
            .iter()
            .flat_map(|key| {
                let highlight = state.highlight.contains(key);
                displays(session.world, key)
                    .iter()
                    .map(move |display| (display, highlight))
            })
            .collect();
        entries.sort_unstable_by_key(|(entry, _)| entry.id);
        session
            .conn
            .send(RECIPE_BOOK_ADD, &book_add(&entries, true))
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
        let world = session.world;
        let mut entries = Vec::new();
        for name in names {
            if self
                .recipe_book
                .as_ref()
                .is_none_or(|state| state.known.contains(name))
            {
                continue;
            }
            let variants = displays(world, name);
            let Some(first) = variants.first() else {
                continue;
            };
            // One event per parent in ServerRecipeBook.addRecipes. A veto
            // suppresses just this unlock, never the paid item or accrued XP.
            let mut notify = first.show_notification;
            if session.controls.is_some() {
                let reply = self.life_event(
                    session,
                    PlayerControl::DiscoverRecipe {
                        recipe: name.to_owned(),
                        notify,
                    },
                )?;
                if reply.cancelled {
                    continue;
                }
                if let Some(LifeChange::RecipeNotification(show)) = reply.life {
                    notify = show;
                }
            }
            let state = self.recipe_book.as_mut().expect("enabled recipe book");
            state.known.insert(name.to_owned());
            state.highlight.insert(name.to_owned());
            entries.extend(variants.iter().map(|display| (display, notify)));
            self.advance_recipe(session, name)?;
        }
        if !entries.is_empty() {
            session.conn.send(RECIPE_BOOK_ADD, &book_award(&entries))?;
        }
        Ok(entries.len())
    }

    pub(super) fn take_displays(
        &mut self,
        session: &mut Session<'_>,
        names: &[String],
    ) -> io::Result<usize> {
        let Some(state) = &mut self.recipe_book else {
            return Ok(0);
        };
        let mut entries = Vec::new();
        for name in names {
            if state.known.remove(name) {
                state.highlight.remove(name);
                entries.extend(displays(session.world, name));
            }
        }
        if !entries.is_empty() {
            session
                .conn
                .send(RECIPE_BOOK_REMOVE, &book_remove(&entries))?;
        }
        Ok(entries.len())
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
            return Err(invalid("invalid recipe book type"));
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
        if let Some(state) = &mut self.recipe_book {
            state.settings[2 * kind] = open != 0;
            state.settings[2 * kind + 1] = filter != 0;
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
        if let Some(state) = &mut self.recipe_book
            && let Some(display) = session
                .world
                .recipes
                .as_ref()
                .and_then(|book| book.display(id).or_else(|| book.station_display(id)))
                .or_else(|| session.world.furnaces()?.display(id))
        {
            // A single map-cloning variant clears the parent recipe's highlight.
            state.highlight.remove(&display.recipe);
        }
        Ok(())
    }
}
