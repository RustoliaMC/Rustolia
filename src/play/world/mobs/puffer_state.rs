use super::*;

impl Simulation {
    pub(super) fn puffer_change(&self, chunks: &Chunks, mob: &Mob, next: u8) -> bool {
        let Some(callback) = &self.puffer_state_events else {
            return true;
        };
        let key = mob.pose.chunk();
        let (Some(owner), Some(entry)) = (self.owner.upgrade(), chunks.get(&key)) else {
            return false;
        };
        if !owner.owns(key) || mob.kind.id() != "minecraft:pufferfish" || next > 2 {
            return false;
        }
        let chunk = entry.chunk.read().unwrap().clone();
        callback(events::PufferStateEvent {
            entity: mob.id,
            mob: events::HitMob {
                uuid: mob.uuid,
                pose: mob.pose,
                kind: mob.kind.id(),
                health: mob.health,
            },
            puff: mob.fish.puff,
            next,
            chunk,
            owner,
        })
    }
}
