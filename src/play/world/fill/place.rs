use super::*;
use crate::commands::{Place, PlaceKind};
use crate::terrain::place::{Plan, Site, Template};
use std::cell::{Cell, RefCell};

struct Area<'a> {
    world: &'a World,
    registry: &'a RegistrySnapshot,
    columns: RefCell<HashMap<ChunkPos, Column>>,
    unavailable: Cell<bool>,
}

impl Area<'_> {
    fn lookup<T>(&self, pos: Pos, f: impl FnOnce(&ChunkData) -> Option<T>) -> Option<T> {
        let mut columns = self.columns.borrow_mut();
        if let std::collections::hash_map::Entry::Vacant(entry) = columns.entry(chunk(pos)) {
            let key = *entry.key();
            let base = self
                .world
                .index
                .lock()
                .unwrap()
                .get(&key)
                .and_then(Weak::upgrade)?
                .read()
                .unwrap()
                .clone();
            entry.insert(Column {
                after: base.clone(),
                base,
            });
        }
        f(&columns[&chunk(pos)].base)
    }

    fn read(&self, pos @ [x, y, z]: Pos) -> u32 {
        if !self.world.dimension().build_range().contains(&y) {
            return 0;
        }
        self.lookup(pos, |column| self.registry.block_id(column.block(x, y, z)?))
            .unwrap_or_else(|| {
                self.unavailable.set(true);
                0
            })
    }
}

impl World {
    pub(in crate::play) fn place(&self, request: &Place) -> Result<bool, FillError> {
        let pos = request.pos;
        self.edit_bounds(pos, pos)?;
        let center = self.edit_center(pos)?;
        let registry = self.registry.as_deref().ok_or(FillError::Unloaded)?;
        let mut min = pos;
        let mut max = pos;
        let template = match request.kind {
            PlaceKind::Template { .. } => {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as i64;
                let Some(template) = Template::read(request, now)? else {
                    return Ok(false);
                };
                max[0] += template.size[0];
                max[2] += template.size[2];
                Some(template)
            }
            PlaceKind::Feature => {
                for axis in [0, 2] {
                    min[axis] -= 16;
                    max[axis] += 16;
                }
                None
            }
            _ => None,
        };
        let area = Area {
            world: self,
            registry,
            columns: RefCell::new(Batch::capture(self, min, max)?),
            unavailable: Cell::new(false),
        };
        let plan = if let Some(template) = template {
            Some(template.plan(request, registry, &|p| area.read(p))?)
        } else {
            let Some(generator) = self.save.generator() else {
                return Ok(false);
            };
            let site = Site {
                read: &|p| area.read(p),
                column: &|key| {
                    area.lookup([key.x << 4, 0, key.z << 4], |_| Some(()))
                        .and_then(|_| {
                            area.columns
                                .borrow()
                                .get(&key)
                                .map(|column| column.base.clone())
                        })
                },
                range: self.dimension().build_range(),
                seed: getrandom::u64().map_err(io::Error::other)? as i64,
            };
            generator.plan_placement(request, &site)?
        };
        if area.unavailable.get() {
            return Err(FillError::Unloaded);
        }
        let Some(plan) = plan else { return Ok(false) };
        let strict = matches!(request.kind, PlaceKind::Template { strict: true, .. });
        let (batch, updates) = area.stage(plan, strict)?;
        self.commit_batch(center, batch, updates)?;
        Ok(true)
    }
}

impl Area<'_> {
    fn stage(self, mut plan: Plan, strict: bool) -> Result<(Batch, Updates), FillError> {
        // Transforms may reach outside PlaceCommand's positive-size preflight.
        // Require those columns as well, even for delayed liquid updates.
        let range = self.world.dimension().build_range();
        for pos in plan
            .cells
            .iter()
            .map(|(pos, _)| *pos)
            .chain(plan.ticks.iter().map(|t| t.pos))
            .chain(plan.fluids.iter().map(|t| t.pos))
        {
            if !range.contains(&pos[1]) {
                continue;
            }
            self.world.edit_bounds(pos, pos)?;
            self.lookup(pos, |_| Some(())).ok_or(FillError::Unloaded)?;
        }
        let mut batch = Batch {
            columns: self.columns.into_inner(),
            edits: vec![],
            strict,
        };
        let mut records = HashSet::new();
        for column in batch.columns.values() {
            protected(&column.base, &mut records)?;
        }
        let last: HashMap<_, _> = plan
            .cells
            .iter()
            .enumerate()
            .map(|(i, (p, _))| (*p, i))
            .collect();
        // Pool elements can overwrite earlier cells. Publish the last state
        // of each position together with the corresponding block entity.
        for (i, (pos @ [x, y, z], id)) in plan.cells.into_iter().enumerate() {
            if !range.contains(&y) || last[&pos] != i {
                continue;
            }
            let column = batch.columns.get_mut(&chunk(pos)).unwrap();
            let before = self
                .registry
                .block_id(column.base.block(x, y, z).ok_or(FillError::Unloaded)?)
                .ok_or(FillError::Protected)?;
            if before == id && !plan.records.contains_key(&pos) {
                continue;
            }
            if !ordinary(self.registry, before) || records.contains(&pos) {
                return Err(FillError::Protected);
            }
            let state = liquid::state(self.registry, id)?;
            let updated = Arc::make_mut(&mut column.after);
            updated
                .set_block(x, y, z, state)
                .map_err(io::Error::other)?;
            if self
                .registry
                .block_metadata(id)
                .is_some_and(|meta| meta.has_block_entity)
            {
                let data = plan.records.remove(&pos).ok_or(FillError::Protected)?;
                updated.install_template_record(pos, data)?;
            }
            batch.edits.push(Edit {
                pos,
                before,
                revision: updated.block_revision(),
            });
        }
        let mut updates = Updates::default();
        for t in plan.ticks.into_iter().filter(|t| range.contains(&t.pos[1])) {
            updates.ticks.push(clone::ClonedTick {
                pos: t.pos,
                name: t.id,
                delay: t.delay,
                priority: t.priority,
                order: 0,
            });
        }
        for t in plan
            .fluids
            .into_iter()
            .filter(|t| range.contains(&t.pos[1]))
        {
            let kind = self
                .registry
                .block_metadata(t.state)
                .and_then(|s| self.registry.fluid_state(s.fluid_state))
                .and_then(|s| crate::fluids::FluidKind::from_name(&s.name))
                .ok_or(FillError::Protected)?;
            updates
                .fluids
                .push(crate::fluids::FluidTick::new(t.pos, kind, t.delay));
        }
        Ok((batch, updates))
    }
}
