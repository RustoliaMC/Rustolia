use super::*;
use crate::play::PluginBlockError::Unavailable;
use game::recipe_book::LiveBook;
use std::collections::BTreeSet;

impl Slot {
    pub(in crate::play) fn attach_recipe_book(&self, book: Option<Arc<LiveBook>>) {
        self.roster
            .peers
            .lock()
            .unwrap()
            .get_mut(&self.id)
            .unwrap()
            .recipe_book = book;
    }
}

impl PlayerEntities {
    fn plugin_recipe_book(&self, id: i32) -> Result<Option<Arc<LiveBook>>, PluginBlockError> {
        self.check_plugin_owner(id)?;
        let peers = self.peers.upgrade().ok_or(Unavailable)?;
        let peers = peers.lock().unwrap();
        Ok(self
            .peer(&peers, id)
            .ok_or(Unavailable)?
            .recipe_book
            .clone())
    }

    pub fn plugin_discovered_recipes(&self, id: i32) -> Result<BTreeSet<String>, PluginBlockError> {
        Ok(self
            .plugin_recipe_book(id)?
            .map_or_else(BTreeSet::new, |book| book.keys()))
    }

    pub fn plugin_has_discovered_recipe(
        &self,
        id: i32,
        key: &str,
    ) -> Result<bool, PluginBlockError> {
        Ok(self
            .plugin_recipe_book(id)?
            .is_some_and(|book| book.contains(key)))
    }

    pub fn plugin_change_recipe(
        &self,
        id: i32,
        key: &str,
        discover: bool,
        decide: impl FnOnce(bool) -> Option<bool>,
    ) -> Result<bool, PluginBlockError> {
        let Some(book) = self.plugin_recipe_book(id)? else {
            return Ok(false);
        };
        let displays = if discover {
            book.discover(key, |notify| Ok(decide(notify)))?
        } else {
            book.undiscover(key)
        };
        Ok(displays != 0)
    }
}
