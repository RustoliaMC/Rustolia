//! AttributeCommand's selector is a snapshot. Recheck ownership, entity ID
//! and UUID before reading or replacing its attribute instance.
use super::*;
use crate::commands::data::Candidate;
use crate::play::roster::Slot;

impl World {
    pub(in crate::play) fn access_attributes<T: Send + 'static>(
        &self,
        target: Candidate,
        write: bool,
        access: impl FnOnce(&mut Mob) -> io::Result<T> + Send + 'static,
    ) -> io::Result<T> {
        self.access_living(target, write, move |mob| {
            let response = access(mob)?;
            if write {
                if mob.kind == Kind::Shulker && mob.attributes.take_covered()? {
                    return Err(invalid("Shulker cover is controlled by its peek state"));
                }
                mob.health = mob.health.min(mob.max_health());
                mob.attributes.cap_absorption(&mut mob.effects);
            }
            Ok(response)
        })
    }

    pub(in crate::play) fn access_living<T: Send + 'static>(
        &self,
        target: Candidate,
        write: bool,
        access: impl FnOnce(&mut Mob) -> io::Result<T> + Send + 'static,
    ) -> io::Result<T> {
        const LOST: &str = "No entity was found";
        if write && self.staged_copy() {
            return Err(invalid("Cannot edit attributes on a copied world"));
        }
        let key = EntityPose {
            pos: target.pos,
            ..Default::default()
        }
        .chunk();
        let live = self.live.clone();
        let mobs = self.mobs.clone();
        Slot::on_region(&self.live, key, move || {
            if !live.owns(key)
                || !live
                    .chunk_state(key)
                    .is_some_and(|s| s.status == FullChunkStatus::EntityTicking)
            {
                return Err(invalid(LOST));
            }
            let sim = mobs.get().ok_or_else(|| invalid(LOST))?;
            let _guard = sim.rewards.read().unwrap();
            let mut state = sim.state.lock().unwrap();
            let group = state.by_chunk.get_mut(&key).ok_or_else(|| invalid(LOST))?;
            let index = group
                .iter()
                .position(|m| m.id == target.id && m.uuid == target.uuid && m.health > 0.)
                .ok_or_else(|| invalid(LOST))?;
            let mut mob = group[index].clone();
            let response = access(&mut mob)?;
            if write {
                let transmitter = mob.attributes.has(crate::attributes::Key::Transmit);
                Arc::make_mut(group)[index] = mob;
                state.waypoints.changed(transmitter);
            }
            Ok(response)
        })?
    }
}
