use super::*;

impl Simulation {
    /// Called immediately before changing the pose, never when merely
    /// updating the owner's order to sit or stand.
    pub(super) fn wolf_sit(&self, chunks: &Chunks, mob: &Mob) -> bool {
        let Some(callback) = &self.wolf_sit_events else {
            return true;
        };
        self.wolf_event_snapshot(chunks, mob, None)
            .is_some_and(|event| callback(event))
    }

    pub(super) fn wolf_event_snapshot(
        &self,
        chunks: &Chunks,
        mob: &Mob,
        player: Option<[u8; 16]>,
    ) -> Option<WolfEvent> {
        let key = mob.pose.chunk();
        let owner = self.owner.upgrade()?;
        let loaded = chunks.get(&key)?;
        if loaded.copied || !loaded.editable || !owner.owns(key) {
            return None;
        }
        let chunk = loaded.chunk.read().unwrap().clone();
        Some(WolfEvent {
            player,
            entity: mob.id,
            mob: HitMob {
                uuid: mob.uuid,
                kind: mob.kind.id(),
                pose: mob.pose,
                health: mob.health,
            },
            owner_uuid: mob.wolf.owner,
            collar: mob.wolf.collar,
            baby: mob.baby(),
            seated: mob.wolf.seated,
            chunk,
            owner,
        })
    }
}
