//! Player scoreboard tags belong to a login. Read snapshots follow the
//! player between worlds. Writes also require a current entity owner.
use super::PlayerEntities;

impl PlayerEntities {
    pub fn scoreboard_tags(&self, id: i32) -> Option<Vec<String>> {
        let tags = {
            let peers = self.peers.upgrade()?;
            let peers = peers.lock().ok()?;
            self.peer(&peers, id)?.scoreboard_tags.clone()
        };
        Some(tags.lock().ok()?.names().to_vec())
    }

    /// Serialize with the same tag set used by commands and player saving.
    /// Only hold the entity queue across the local update, never a Java call.
    pub fn change_scoreboard_tag(&self, id: i32, name: &str, add: bool) -> Option<bool> {
        let (entity, live, revision, tags) = {
            let peers = self.peers.upgrade()?;
            let peers = peers.lock().ok()?;
            let peer = self.peer(&peers, id)?;
            (
                peer.entity.clone(),
                peer.live.upgrade()?,
                peer.owner_revision,
                peer.scoreboard_tags.clone(),
            )
        };
        let chunk = entity.attached_chunk()?;
        if !live.owns(chunk) || !self.current_owner(id, revision) {
            return None;
        }
        entity.while_attached(chunk, || {
            let mut tags = tags.lock().ok()?;
            Some(if add {
                tags.add(name)
            } else {
                tags.remove(name)
            })
        })?
    }
}
