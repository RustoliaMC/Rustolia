use super::*;
use crate::play::PluginBlockError::Unavailable;
use game::advancements::LiveProgress;

impl Slot {
    pub(in crate::play) fn attach_advancements(&self, progress: Arc<LiveProgress>) {
        self.roster
            .peers
            .lock()
            .unwrap()
            .get_mut(&self.id)
            .unwrap()
            .advancements = Some(progress);
    }
}

impl PlayerEntities {
    fn plugin_advancements(&self, id: i32) -> Result<Arc<LiveProgress>, PluginBlockError> {
        self.check_plugin_owner(id)?;
        let peers = self.peers.upgrade().ok_or(Unavailable)?;
        self.peer(&peers.lock().unwrap(), id)
            .and_then(|peer| peer.advancements.clone())
            .ok_or(Unavailable)
    }

    pub fn plugin_advancement_progress(
        &self,
        id: i32,
        key: &str,
    ) -> Result<(bool, Vec<Option<i64>>), PluginBlockError> {
        self.plugin_advancements(id)?
            .snapshot(key)
            .ok_or(Unavailable)
    }

    pub fn plugin_change_advancement(
        &self,
        id: i32,
        key: &str,
        criterion: &str,
        grant: bool,
    ) -> Result<bool, PluginBlockError> {
        Ok(self
            .plugin_advancements(id)?
            .plugin_change(id, key, criterion, grant))
    }
}
