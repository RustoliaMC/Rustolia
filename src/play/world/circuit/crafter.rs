use super::*;
use crate::chunk::CRAFTER;
use crate::nbt::Tag;

// Invoked by the normal menu receipt path. A power transition or animation
// step since the click should survive it. Slot edits must never be replayed
// onto a different grid or into a slot disabled by another viewer.
pub(in crate::play::world) fn edit_crafter(
    data: &mut ChunkData,
    expected: &ChunkData,
    pos: Pos,
    contents: Vec<Option<Item>>,
    edit: ContainerEdit,
    registry: &RegistrySnapshot,
) -> io::Result<bool> {
    let old = expected.crafter(pos, registry)?;
    let Ok(mut machine) = data.crafter(pos, registry) else {
        return Ok(false);
    };
    if old.slots != machine.slots || old.disabled != machine.disabled {
        return Ok(false);
    }
    match edit {
        ContainerEdit::CrafterSlot(slot, enabled) => {
            if slot >= 9 || machine.slots[slot].is_some() || machine.disabled[slot] != enabled {
                return Ok(false);
            }
            machine.disabled[slot] = !enabled;
        }
        ContainerEdit::Slots => {
            if contents.len() != 9
                || contents
                    .iter()
                    .enumerate()
                    .any(|(i, s)| machine.disabled[i] && s.is_some())
            {
                return Ok(false);
            }
            machine.slots = contents.try_into().unwrap();
        }
        _ => return Ok(false),
    }
    data.set_crafter(pos, &machine, registry)?;
    Ok(true)
}

impl Queue {
    pub(in crate::play::world) fn animate_crafter(&mut self, pos: Pos) {
        if let Some(active) = &mut self.crafting
            && !active.contains(&pos)
        {
            active.push(pos);
        }
    }
}

fn pending(snapshot: &ChunkData) -> Vec<Pos> {
    let mut active = Vec::new();
    if let Ok(entities) = snapshot.block_entities() {
        for tag in entities {
            let Tag::Compound(fields) = tag else { continue };
            if !matches!(fields.get("id"),Some(Tag::String(id)) if *id == CRAFTER)
                || !matches!(fields.get("crafting_ticks_remaining"),Some(Tag::Int(n)) if *n > 0)
            {
                continue;
            }
            if let (Some(&Tag::Int(x)), Some(&Tag::Int(y)), Some(&Tag::Int(z))) =
                (fields.get("x"), fields.get("y"), fields.get("z"))
            {
                let pos = [x, y, z];
                if chunk(pos) == snapshot.pos() && !active.contains(&pos) {
                    active.push(pos);
                }
            }
        }
    }
    active
}

impl Simulation {
    /// CrafterBlockEntity.serverTick is asleep except for the six animation
    /// ticks following a successful recipe. A second craft restarts the clock.
    pub(super) fn tick_crafters(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
    ) -> io::Result<()> {
        let mut updates = Vec::new();
        for (&key, loaded) in chunks.iter_mut() {
            if !loaded.editable || loaded.copied || loaded.writing.strong_count() != 0 {
                continue;
            }
            let active = loaded
                .circuit
                .crafting
                .get_or_insert_with(|| pending(&loaded.chunk.read().unwrap()));
            if active.is_empty()
                || !live.owns(key)
                || !live.tick_readiness(key).is_some_and(|s| {
                    matches!(
                        s.status,
                        FullChunkStatus::EntityTicking | FullChunkStatus::BlockTicking
                    )
                })
            {
                continue;
            }
            let mut work = std::mem::take(active);
            let mut i = 0;
            while i < work.len() {
                let pos @ [x, y, z] = work[i];
                let mut snapshot = loaded.chunk.write().unwrap();
                let Ok(mut state) = snapshot.crafter(pos, &self.registry) else {
                    work.swap_remove(i);
                    continue;
                };
                if state.ticks == 0 {
                    work.swap_remove(i);
                    continue;
                }
                state.ticks -= 1;
                let data = Arc::make_mut(&mut snapshot);
                data.set_crafter(pos, &state, &self.registry)?;
                let mut change = None;
                if state.ticks == 0 {
                    work.swap_remove(i);
                    if let Some(old) = data
                        .block(x, y, z)
                        .filter(|s| s.property("crafting").is_some_and(|v| *v == "true"))
                    {
                        let new = old.clone().with_property("crafting", "false");
                        let old = data
                            .set_block(x, y, z, new.clone())
                            .map_err(io::Error::other)?;
                        change = Some((old, new));
                    }
                } else {
                    i += 1;
                }
                drop(snapshot);
                self.dirty.mark(key, loaded);
                if let Some((old, new)) = change {
                    loaded.broadcast(pos, &old, &new, false);
                    updates.push((pos, self.registry.block_id(&old)));
                }
            }
            loaded.circuit.crafting = Some(work);
        }
        for (pos, old) in updates {
            self.notify(chunks, ground, pos, old)?;
        }
        Ok(())
    }
}
