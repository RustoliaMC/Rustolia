//! EntityDataAccessor for already materialized item stacks and XP orbs.
use super::*;
use crate::commands::data::{Candidate, Selector};
use crate::nbt::Compound;

impl Ground {
    pub(in crate::play::world) fn camera_ground(
        &self,
        center: Option<ChunkPos>,
        id: i32,
        uuid: Option<[u8; 16]>,
    ) -> Option<(&'static str, [u8; 16], crate::auxiliary::EntityPose)> {
        let center = center?;
        let state = self.state.lock().unwrap();
        for key in grid(center) {
            if let Some(item) = state.items.get(&key).and_then(|list| {
                list.iter()
                    .find(|i| !i.is_removed() && i.id() == id && uuid.is_none_or(|u| i.uuid() == u))
            }) {
                return Some(("minecraft:item", item.uuid(), item.tracking_pose().pose));
            }
            if let Some(orb) = state.orbs.get(&key).and_then(|list| {
                list.iter()
                    .find(|o| !o.is_removed() && o.id() == id && uuid.is_none_or(|u| o.uuid() == u))
            }) {
                return Some((
                    "minecraft:experience_orb",
                    orb.uuid(),
                    orb.tracking_pose().pose,
                ));
            }
        }
        None
    }

    pub(in crate::play::world) fn turn_ground(
        &self,
        key: ChunkPos,
        target: Candidate,
        turn: crate::commands::view::Turn,
    ) -> bool {
        let mut state = self.state.lock().unwrap();
        macro_rules! rotate {
            ($groups:ident) => {{
                let Some(list) = state.$groups.get_mut(&key) else {
                    return false;
                };
                let Some(index) = list.iter().position(|v| {
                    !v.is_removed() && v.id() == target.id && v.uuid() == target.uuid
                }) else {
                    return false;
                };
                Arc::make_mut(list)[index].rotate_command(turn);
                true
            }};
        }
        if target.kind == "minecraft:item" {
            rotate!(items)
        } else {
            rotate!(orbs)
        }
    }

    pub(in crate::play::world) fn data_candidates(
        &self,
        selector: &Selector,
        origin: [f64; 3],
        best: &mut impl crate::commands::data::CandidateSink,
    ) {
        let state = self.state.lock().unwrap();
        for group in state.items.values() {
            for item in group.iter().filter(|i| !i.is_removed()) {
                selector.consider(
                    best,
                    origin,
                    item.pos(),
                    item.id(),
                    item.uuid(),
                    "minecraft:item",
                    None,
                );
            }
        }
        for group in state.orbs.values() {
            for orb in group.iter().filter(|o| !o.is_removed()) {
                selector.consider(
                    best,
                    origin,
                    orb.pos(),
                    orb.id(),
                    orb.uuid(),
                    "minecraft:experience_orb",
                    None,
                );
            }
        }
    }

    pub(in crate::play::world) fn command_hurt(
        &self,
        chunks: &Chunks,
        sim: &mobs::Simulation,
        key: ChunkPos,
        target: Candidate,
        cause: &str,
        amount: f32,
    ) -> Option<bool> {
        if target.kind != "minecraft:item" {
            let _guard = sim.rewards.read().unwrap();
            let mut state = self.state.lock().unwrap();
            let list = state.orbs.get_mut(&key)?;
            let index = list.iter().position(|orb| {
                orb.id() == target.id && orb.uuid() == target.uuid && !orb.is_removed()
            })?;
            let list = Arc::make_mut(list);
            let result = list[index].command_hurt(cause, amount);
            if list[index].is_removed() {
                list.remove(index);
                state.slices.remove(target.id);
            }
            return Some(result);
        }
        let settings = self.drop_rules();
        if settings.explosion_immune && crate::armor::tags::is_explosion(cause)
            || settings.lightning_immune && cause == "minecraft:lightning_bolt"
        {
            return Some(false);
        }
        // A lethal command can unpack a container. Run drop listeners off
        // both locks, then recheck the exact source before publication.
        let source = self
            .state
            .lock()
            .unwrap()
            .items
            .get(&key)?
            .iter()
            .find(|item| {
                item.id() == target.id && item.uuid() == target.uuid && !item.is_removed()
            })?
            .clone();
        let mut item = source.clone();
        if !item.command_hurt(cause, amount) {
            return Some(false);
        }
        let drops =
            if item.is_removed() && source.item().is_some_and(|stack| stack.spills_contents()) {
                self.spill_container(&source, &item, Some(chunks)).ok()?
            } else {
                Vec::new()
            };
        let _guard = sim.rewards.read().unwrap();
        let mut state = self.state.lock().unwrap();
        let list = state.items.get_mut(&key)?;
        let index = list.iter().position(|old| old == &source)?;
        if item.is_removed() {
            Arc::make_mut(list).remove(index);
            state.publish(drops);
            state.slices.remove(target.id);
        } else {
            Arc::make_mut(list)[index] = item;
        }
        Some(true)
    }

    pub(in crate::play::world) fn plugin_tags(
        &self,
        live: &TickWorld,
        id: i32,
        hash: i32,
        next: Option<&crate::auxiliary::EntityTags>,
    ) -> Option<Result<crate::auxiliary::EntityTags, PluginBlockError>> {
        let mut state = self.state.try_lock().ok()?;
        for (&key, group) in &mut state.orbs {
            if let Some(i) = group.iter().position(|orb| {
                !orb.is_removed()
                    && orb.id() == id
                    && crate::auxiliary::EventData::key(id, orb.uuid()).1 == hash
            }) {
                if let Some(tags) = next {
                    if !live.owns(key) {
                        return Some(Err(PluginBlockError::WrongOwner));
                    }
                    Arc::make_mut(group)[i].scoreboard_tags.clone_from(tags);
                }
                return Some(Ok(group[i].scoreboard_tags.clone()));
            }
        }
        None
    }

    pub(in crate::play::world) fn actor_tags(
        &self,
        key: ChunkPos,
        actor: Candidate,
        next: Option<crate::auxiliary::EntityTags>,
    ) -> Option<crate::auxiliary::EntityTags> {
        let mut state = self.state.lock().unwrap();
        if actor.kind == "minecraft:item" {
            let item = state.items.get(&key)?.iter().find(|v| {
                !v.is_removed() && v.id() == actor.id && v.uuid() == actor.uuid
            })?;
            return Some(item.event_data.tags(next));
        }
        let list = state.orbs.get_mut(&key)?;
        let index = list.iter().position(|v| {
            !v.is_removed() && v.id() == actor.id && v.uuid() == actor.uuid
        })?;
        if let Some(tags) = next {
            Arc::make_mut(list)[index].scoreboard_tags = tags;
        }
        Some(list[index].scoreboard_tags.clone())
    }

    pub(in crate::play::world) fn data_fields(
        &self,
        key: ChunkPos,
        target: Candidate,
    ) -> io::Result<nbt::Compound> {
        let state = self.state.lock().unwrap();
        if target.kind == "minecraft:item" {
            let item = state
                .items
                .get(&key)
                .and_then(|items| {
                    items
                        .iter()
                        .find(|i| i.id() == target.id && i.uuid() == target.uuid && !i.is_removed())
                })
                .cloned();
            drop(state);
            item.ok_or_else(|| invalid("No entity was found"))?.to_nbt()
        } else {
            let orb = state
                .orbs
                .get(&key)
                .and_then(|orbs| {
                    orbs.iter()
                        .find(|o| o.id() == target.id && o.uuid() == target.uuid && !o.is_removed())
                })
                .cloned();
            drop(state);
            orb.ok_or_else(|| invalid("No entity was found"))?.to_nbt()
        }
    }

    pub(in crate::play::world) fn reload_data(
        &self,
        key: ChunkPos,
        destination: ChunkPos,
        target: Candidate,
        registry: &RegistrySnapshot,
        fields: &Compound,
    ) -> io::Result<()> {
        let mut state = self.state.lock().unwrap();
        let State { items, orbs, slices, .. } = &mut *state;
        if target.kind == "minecraft:item" {
            let mut fields = fields.clone();
            for name in ["Health", "Age", "PickupDelay"] {
                if let Some(value) = fields.get(name).and_then(numeric_short) {
                    fields.insert(name, Tag::Short(value));
                }
            }
            let item = GroundItem::from_nbt(target.id, &fields, registry)?;
            reload_entry(items, key, destination, |old| {
                old.id() == target.id && old.uuid() == target.uuid && !old.is_removed()
            }, item, |old, item| {
                item.pickup_order = if slices::moved(old.pos(), item.pos()) {
                    slices.enter(item.id(), destination)
                } else {
                    old.pickup_order
                };
            })
        } else {
            let mut fields = fields.clone();
            for name in ["Health", "Age", "Fire"] {
                if let Some(value) = fields.get(name).and_then(numeric_short) {
                    fields.insert(name, Tag::Short(value));
                }
            }
            let orb = Orb::from_nbt(target.id, &fields)?;
            reload_entry(orbs, key, destination, |old| {
                old.id() == target.id && old.uuid() == target.uuid && !old.is_removed()
            }, orb, |old, orb| {
                if slices::moved(old.pos(), orb.pos()) {
                    slices.enter(orb.id(), destination);
                }
            })
        }
    }
}

fn numeric_short(value: &Tag) -> Option<i16> {
    Some(match *value {
        Tag::Byte(n) => i16::from(n),
        Tag::Short(n) => n,
        Tag::Int(n) => n as i16,
        Tag::Long(n) => n as i16,
        Tag::Float(bits) => f32::from_bits(bits) as i16,
        Tag::Double(bits) => f64::from_bits(bits) as i16,
        _ => return None,
    })
}

fn reload_entry<T: Clone>(
    groups: &mut HashMap<ChunkPos, Arc<Vec<T>>>,
    source: ChunkPos,
    destination: ChunkPos,
    matches: impl Fn(&T) -> bool,
    mut next: T,
    update_index: impl FnOnce(&T, &mut T),
) -> io::Result<()> {
    let group = groups.get_mut(&source).ok_or_else(|| invalid("No entity was found"))?;
    let index = group.iter().position(matches).ok_or_else(|| invalid("No entity was found"))?;
    update_index(&group[index], &mut next);
    let group = Arc::make_mut(group);
    if source == destination {
        group[index] = next;
    } else {
        group.remove(index);
        if group.is_empty() {
            groups.remove(&source);
        }
        Arc::make_mut(groups.entry(destination).or_default()).push(next);
    }
    Ok(())
}
