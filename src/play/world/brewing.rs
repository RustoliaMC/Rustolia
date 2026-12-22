//! Only the owning region advances a brewing stand. A committed slot
//! change wakes a sleeping stand, retaining its in-flight ingredient.
use super::*;
use crate::brewing::{Brewing, BrewingStand, STAND};
use crate::nbt::Tag;

pub(super) struct Brewers {
    pub(super) tables: Arc<Brewing>,
    dirty: Arc<Dirty>,
    world: crate::level::BuiltinDimension,
    events: Option<ContainerEvents>,
}

#[derive(Default)]
pub(super) struct Stands {
    pub(super) current: bool,
    generation: std::sync::Weak<Brewing>,
    active: Vec<([i32; 3], BrewingStand)>,
}

impl Stands {
    fn refresh(
        &mut self,
        chunk: &ChunkData,
        registry: &RegistrySnapshot,
        copied: Option<&Brewing>,
    ) -> io::Result<()> {
        let previous: HashMap<_, _> = self.active.drain(..).collect();
        let entities = match chunk.block_entities() {
            Ok(entries) => entries,
            Err(_) if copied.is_some() => &[],
            Err(error) => return Err(io::Error::other(error)),
        };
        for tag in entities {
            let Tag::Compound(fields) = tag else {
                continue;
            };
            if !matches!(fields.get("id"),Some(Tag::String(id)) if *id==STAND) {
                continue;
            }
            let (Some(&Tag::Int(x)), Some(&Tag::Int(y)), Some(&Tag::Int(z))) =
                (fields.get("x"), fields.get("y"), fields.get("z"))
            else {
                if copied.is_some() {
                    continue;
                }
                return Err(invalid("stand lacks coordinates"));
            };
            let pos = [x, y, z];
            let mut stand = if let Some(tables) = copied {
                let Some(stand) = chunk.copied_brewing_stand(pos, registry, tables) else {
                    continue;
                };
                stand
            } else {
                chunk.brewing_stand(x, y, z, registry)?
            };
            if let Some(old) = previous.get(&pos) {
                stand.retain_ingredient(old);
            }
            self.active.push((pos, stand));
        }
        self.current = true;
        Ok(())
    }
}

impl Brewers {
    pub(super) fn tick(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
    ) -> io::Result<()> {
        let tables = self.tables.active().unwrap_or_else(|| self.tables.clone());
        let registry = tables.registry_arc(&ground.registry);
        let mut drops = Vec::new();
        for &key in chunks.ticking_keys().iter() {
            let Some(loaded) = chunks.visible.get_mut(&key) else {
                continue;
            };
            let generation = Arc::downgrade(&tables);
            let stale = !loaded.stands.generation.ptr_eq(&generation);
            if !loaded.editable
                || (!stale && loaded.stands.current && loaded.stands.active.is_empty())
                || loaded.writing.strong_count() != 0
                || !live.tick_readiness(key).is_some_and(|c| {
                    matches!(
                        c.status,
                        FullChunkStatus::BlockTicking | FullChunkStatus::EntityTicking
                    )
                })
            {
                continue;
            }
            let copied = loaded.copied || ground.in_place_java;
            if stale || !loaded.stands.current {
                loaded.stands.refresh(
                    &loaded.chunk.read().unwrap(),
                    registry,
                    copied.then_some(tables.as_ref()),
                )?;
                loaded.stands.generation = generation;
            }
            let mut changed = false;
            let mut index = 0;
            while index < loaded.stands.active.len() {
                let (pos, stand) = &mut loaded.stands.active[index];
                let pos = *pos;
                let [x, y, z] = pos;
                let fuel = stand.slots()[4].as_ref().map(|item| item.count);
                let site = crate::furnace::FuelSite {
                    pos,
                    dimension: self.world.id(),
                    registry,
                    snapshot: &|| loaded.chunk.read().unwrap().clone(),
                };
                let step = stand.tick_at(&tables, Some(&site), |action, metadata, change| {
                    self.events.as_ref().is_none_or(|handler| {
                        ContainerEvent {
                            action,
                            player: None,
                            world: self.world,
                            pos,
                            aux1: change.value,
                            aux2: change.total,
                            metadata,
                        }
                        .process(handler, registry, change)
                    })
                });
                let consumed = fuel != stand.slots()[4].as_ref().map(|item| item.count);
                let mut published = loaded.chunk.write().unwrap();
                let old = published
                    .block(x, y, z)
                    .ok_or_else(|| invalid("missing brewing stand"))?;
                let mut update = None;
                let bottles = stand.bottles();
                // Java's bare default state already has all three flags false.
                if !copied || old.properties().is_some() || bottles.contains(&true) {
                    for (i, present) in bottles.into_iter().enumerate() {
                        let key = ["has_bottle_0", "has_bottle_1", "has_bottle_2"][i];
                        let value = if present { "true" } else { "false" };
                        if old.property(key).is_none_or(|v| *v != value) {
                            update = Some(
                                update
                                    .unwrap_or_else(|| old.clone())
                                    .with_property(key, value),
                            );
                        }
                    }
                }
                if step.changed || update.is_some() {
                    let data = Arc::make_mut(&mut published);
                    if step.changed {
                        data.set_brewing_stand(x, y, z, stand, registry)?;
                    }
                    let transition = if let Some(state) = update {
                        let previous = if copied {
                            data.set_copied_machine_state(pos, &state)?
                        } else {
                            data.set_block(x, y, z, state.clone())
                                .map_err(io::Error::other)?
                        };
                        Some((previous, state))
                    } else {
                        None
                    };
                    changed = true;
                    drop(published);
                    if let Some((previous, state)) = transition {
                        loaded.publish(pos, &previous, &state);
                    }
                } else {
                    drop(published);
                }
                if consumed || step.completed {
                    loaded.container_changed(pos);
                }
                if !step.dropped.is_empty() {
                    drops.push((pos, step.dropped));
                }
                if step.sleeping {
                    loaded.stands.active.remove(index);
                } else {
                    index += 1;
                }
            }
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
    pub(in crate::play) fn install_brewing(&self, tables: Arc<Brewing>) {
        let _ = self.brewing.set(Brewers {
            tables,
            dirty: self.dirty.clone(),
            world: self.dimension(),
            events: self.container_events.clone(),
        });
    }

    pub(in crate::play) fn brewing(&self) -> Option<&Arc<Brewing>> {
        self.brewing.get().map(|stands| &stands.tables)
    }
}
