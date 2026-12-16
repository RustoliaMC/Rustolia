use super::*;

pub(in crate::play::world) enum Group {
    Mob,
    Stand,
    Boat,
    Shot,
}

fn locate<T>(groups: &HashMap<ChunkPos, T>, matches: impl Fn(&T) -> bool) -> Option<ChunkPos> {
    groups
        .iter()
        .find_map(|(&key, group)| matches(group).then_some(key))
}

fn discard<T>(group: &mut Vec<T>, matches: impl Fn(&T) -> bool) -> Option<T> {
    let index = group.iter().position(matches)?;
    Some(group.remove(index))
}

impl Simulation {
    pub(in crate::play::world) fn plugin_entity(&self, id: i32) -> Option<(ChunkPos, Group)> {
        // Release each group lock before checking chunk ownership or locking
        // another group. Mutation later rechecks the ID in the owned column.
        let mob = locate(&self.state.lock().unwrap().by_chunk, |group| {
            group.iter().any(|mob| mob.id == id)
        });
        if let Some(key) = mob {
            return Some((key, Group::Mob));
        }
        let stand = locate(&self.stands.lock().unwrap(), |group| {
            group.iter().any(|stand| stand.id == id)
        });
        if let Some(key) = stand {
            return Some((key, Group::Stand));
        }
        let boat = locate(&self.boats.lock().unwrap(), |group| {
            group.iter().any(|boat| boat.id == id)
        });
        if let Some(key) = boat {
            return Some((key, Group::Boat));
        }
        locate(&self.shots.lock().unwrap(), |group| {
            group.iter().any(|flight| flight.shot.id == id)
        })
        .map(|key| (key, Group::Shot))
    }

    pub(in crate::play::world) fn plugin_discard(
        &self,
        key: ChunkPos,
        group: Group,
        id: i32,
    ) -> bool {
        match group {
            Group::Mob => {
                let mut state = self.state.lock().unwrap();
                let Some(mobs) = state.by_chunk.get_mut(&key) else {
                    return false;
                };
                let Some(mut mob) = discard(Arc::make_mut(mobs), |mob| mob.id == id) else {
                    return false;
                };
                if mobs.is_empty() {
                    state.by_chunk.remove(&key);
                }
                state
                    .waypoints
                    .changed(mob.attributes.has(crate::attributes::Key::Transmit));
                if let Some(copper) = &mut mob.copper {
                    copper.stop();
                }
                true
            }
            Group::Stand => self
                .stands
                .lock()
                .unwrap()
                .get_mut(&key)
                .and_then(|stands| discard(stands, |stand| stand.id == id))
                .is_some(),
            Group::Boat => self
                .boats
                .lock()
                .unwrap()
                .get_mut(&key)
                .and_then(|boats| discard(boats, |boat| boat.id == id))
                .is_some(),
            Group::Shot => self
                .shots
                .lock()
                .unwrap()
                .get_mut(&key)
                .and_then(|shots| discard(Arc::make_mut(shots), |flight| flight.shot.id == id))
                .is_some(),
        }
    }
}
