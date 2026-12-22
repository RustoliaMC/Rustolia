//! Furnaces follow the owning chunk. Timers run on its block ticks. File
//! writers pin a snapshot during a transaction and do the I/O off the owner.
use super::*;
use crate::furnace::{Furnace, FurnaceKind, Furnaces};
use crate::nbt::Tag;

pub(super) struct Cooking {
    pub(super) tables: Arc<Furnaces>,
    dirty: Arc<Dirty>,
    world: crate::level::BuiltinDimension,
    events: Option<ContainerEvents>,
}

impl Cooking {
    fn discover(
        &self,
        chunk: &ChunkData,
        registry: &RegistrySnapshot,
        copied: bool,
        in_place_java: bool,
    ) -> io::Result<Vec<([i32; 3], Furnace)>> {
        let mut found = Vec::new();
        let donor = copied && !in_place_java;
        let entities = match chunk.block_entities() {
            Ok(entities) => entities,
            Err(_) if copied => return Ok(found),
            Err(error) => return Err(io::Error::other(error)),
        };
        for tag in entities {
            let Tag::Compound(fields) = tag else { continue };
            let Some(Tag::String(id)) = fields.get("id") else {
                continue;
            };
            if FurnaceKind::from_block(&id.to_string_lossy()).is_none() {
                continue;
            }
            let (Some(&Tag::Int(x)), Some(&Tag::Int(y)), Some(&Tag::Int(z))) =
                (fields.get("x"), fields.get("y"), fields.get("z"))
            else {
                if copied {
                    continue;
                }
                return Err(invalid("furnace lacks coordinates"));
            };
            let pos = [x, y, z];
            let furnace = if donor {
                let Some(furnace) = chunk.copied_furnace(pos, registry, &self.tables) else {
                    continue;
                };
                furnace
            } else {
                match chunk.furnace(x, y, z, registry) {
                    Ok(mut furnace) => {
                        if in_place_java {
                            furnace.normalize_java_timers();
                        }
                        furnace
                    }
                    Err(_) if in_place_java => continue,
                    Err(error) => return Err(error),
                }
            };
            found.push((pos, furnace));
        }
        Ok(found)
    }

    pub(super) fn tick(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
    ) -> io::Result<()> {
        let mut drops = Vec::new();
        for &key in chunks.ticking_keys().iter() {
            let Some(loaded) = chunks.visible.get_mut(&key) else {
                continue;
            };
            if !loaded.editable
                || loaded.writing.strong_count() != 0
                || !live.tick_readiness(key).is_some_and(|s| {
                    matches!(
                        s.status,
                        FullChunkStatus::BlockTicking | FullChunkStatus::EntityTicking
                    )
                })
            {
                continue;
            }
            let copied = loaded.copied || ground.in_place_java;
            let mut active = match loaded.furnaces.take() {
                Some(entries) => entries,
                None => self.discover(
                    &loaded.chunk.read().unwrap(),
                    &ground.registry,
                    copied,
                    ground.in_place_java,
                )?,
            };
            let mut changed = false;
            let mut index = 0;
            while index < active.len() {
                let (pos, furnace) = &mut active[index];
                let [x, y, z] = *pos;
                let before = furnace.data();
                let site = crate::furnace::FuelSite {
                    pos: *pos,
                    dimension: self.world.id(),
                    registry: &ground.registry,
                    snapshot: &|| loaded.chunk.read().unwrap().clone(),
                };
                let step = furnace.tick_at(&self.tables, Some(&site), |action, metadata, change| {
                    self.events.as_ref().is_none_or(|handler| {
                        ContainerEvent {
                            action,
                            player: None,
                            world: self.world,
                            pos: *pos,
                            aux1: change.value,
                            aux2: change.total,
                            metadata,
                        }
                        .process(handler, &ground.registry, change)
                    })
                });
                let lit = if furnace.is_lit() { "true" } else { "false" };
                let reconcile_lit = ground.in_place_java
                    && loaded
                        .chunk
                        .read()
                        .unwrap()
                        .block(x, y, z)
                        .is_some_and(|state| {
                            state.property("lit").is_some_and(|flag| *flag == "true")
                                != furnace.is_lit()
                        });
                if step.slots_changed
                    || step.lit_changed
                    || reconcile_lit
                    || furnace.data() != before
                {
                    changed = true;
                    let mut published = loaded.chunk.write().unwrap();
                    let data = Arc::make_mut(&mut published);
                    data.set_furnace(x, y, z, furnace, &ground.registry)?;
                    if step.lit_changed || reconcile_lit {
                        let current = data
                            .block(x, y, z)
                            .ok_or_else(|| invalid("missing furnace"))?;
                        let state = if copied {
                            current
                                .expanded_state(&ground.registry)
                                .ok_or_else(|| invalid("unknown copied furnace state"))?
                        } else {
                            current.clone()
                        }
                        .with_property("lit", lit);
                        let old = if copied {
                            data.set_copied_machine_state(*pos, &state)?
                        } else {
                            data.set_block(x, y, z, state.clone())
                                .map_err(io::Error::other)?
                        };
                        drop(published);
                        loaded.publish(*pos, &old, &state);
                    }
                }
                let pos = *pos;
                if step.slots_changed {
                    loaded.container_changed(pos);
                }
                if !step.dropped.is_empty() {
                    drops.push((pos, step.dropped));
                }
                if step.sleeping {
                    active.remove(index);
                } else {
                    index += 1;
                }
            }
            loaded.furnaces = Some(active);
            if changed {
                self.dirty.mark(key, loaded);
            }
        }
        for (pos, items) in drops {
            ground.publish(ground.prepare(chunks, ground::Source::Block(pos), items)?);
        }
        Ok(())
    }
}

impl World {
    pub(in crate::play) fn install_cooking(&self, tables: Arc<Furnaces>) {
        let _ = self.cooking.set(Cooking {
            tables,
            dirty: self.dirty.clone(),
            world: self.dimension(),
            events: self.container_events.clone(),
        });
    }

    pub(in crate::play) fn furnaces(&self) -> Option<&Arc<Furnaces>> {
        self.cooking.get().map(|c| &c.tables)
    }
}
