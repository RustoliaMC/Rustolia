//! ChestBlock.getContainer and the two Paper transport hooks. Validate
//! candidate positions without sampling any unopened container loot.
use super::*;
use crate::chunk::{CHEST_SLOTS, ChestPair, StorageGrid};
use crate::nbt::Tag;
use crate::play::{CopperSortEvent, HitMob};

pub(super) struct Target {
    pub pos: Pos,
    pair: Option<ChestPair>,
    grid: StorageGrid,
}

impl Target {
    pub fn positions(&self) -> Vec<Pos> {
        self.pair
            .map_or_else(|| vec![self.pos], |pair| pair.positions().to_vec())
    }

    pub fn resolve(
        chunks: &Chunks,
        world: &World,
        mob: &Mob,
        pos @ [x, y, z]: Pos,
    ) -> Option<Self> {
        let read = |p| {
            let loaded = chunks.get(&key(p))?;
            (loaded.editable
                && !loaded.copied
                && loaded.writing.strong_count() == 0
                && world.live.owns(key(p)))
            .then(|| loaded.chunk.read().unwrap().clone())
        };
        let data = read(pos)?;
        let state = data.block(x, y, z)?;
        let name = ChestPair::material(state)?;
        if ChestPair::copper(name) != mob.carried_item().is_none() {
            return None;
        }
        let pair = ChestPair::from_half(pos, state);
        let grid = StorageGrid::for_block(state, 0)?;
        let target = Self { pos, pair, grid };
        for p @ [x, y, z] in target.positions() {
            let part = read(p)?;
            let state = part.block(x, y, z)?;
            let entity_id = if ChestPair::material(state)? == "minecraft:trapped_chest" {
                "minecraft:trapped_chest"
            } else {
                "minecraft:chest"
            };
            let (_, entity) = part.find_block_entity_id(p, entity_id).ok()??;
            if entity.get("lock").is_some()
                || entity.get("Lock").is_some()
                || ChestPair::from_half(p, state) != pair
                || world.sitting_cat(p)
                || (!world.allow_blocked_chests()
                    && part.block(x, y + 1, z).is_some_and(|state| {
                        chunks[&key(p)]
                            .registry
                            .as_ref()
                            .and_then(|r| r.chunk_metadata(state))
                            .is_none_or(|m| m.redstone_conductor)
                    }))
            {
                return None;
            }
            grid.menu_name(&part, p).ok()?;
        }
        Some(target)
    }

    fn vote(
        &self,
        sim: &Simulation,
        chunks: &Chunks,
        mob: &Mob,
        slots: Option<&[Option<Item>]>,
    ) -> Option<bool> {
        let listener = sim.copper_sort_events.as_ref()?;
        let partner = self.pair.and_then(|p| p.partner(self.pos));
        let view = |p| chunks[&key(p)].chunk.read().unwrap().clone();
        listener(CopperSortEvent {
            entity: mob.id,
            mob: HitMob {
                uuid: mob.uuid,
                kind: mob.kind.id(),
                pose: mob.pose,
                health: mob.health,
            },
            held: mob.carried_item().cloned(),
            validate: slots.is_none(),
            pos: self.pos,
            partner,
            slots: slots.unwrap_or_default().to_vec(),
            chunk: view(self.pos),
            partner_chunk: partner.map(view),
            owner: sim.owner.upgrade()?,
        })
    }

    pub fn select(
        sim: &Simulation,
        chunks: &Chunks,
        world: &World,
        mob: &Mob,
        state: &CopperGolem,
    ) -> Option<Self> {
        let [x, y, z] = mob.pose.pos.map(|n| n.floor() as i32);
        let mut best = None;
        let mut nearest = f64::MAX;
        // Iterate loaded block entities, never load a new chunk for a target.
        for cz in (z - 32) >> 4..=(z + 32) >> 4 {
            for cx in (x - 32) >> 4..=(x + 32) >> 4 {
                let k = ChunkPos::new(cx, cz);
                let Some(loaded) = chunks.get(&k) else {
                    continue;
                };
                if loaded.copied || !loaded.editable || !world.live.owns(k) {
                    continue;
                }
                let column = loaded.chunk.read().unwrap().clone();
                for record in column.block_entities().unwrap_or_default() {
                    let Tag::Compound(tag) = record else { continue };
                    if !matches!(tag.get("id"),Some(Tag::String(id)) if *id=="minecraft:chest" || *id=="minecraft:trapped_chest")
                    {
                        continue;
                    }
                    let [Some(Tag::Int(a)), Some(Tag::Int(b)), Some(Tag::Int(c))] =
                        ["x", "y", "z"].map(|s| tag.get(s))
                    else {
                        continue;
                    };
                    let p = [*a, *b, *c];
                    if key(p) != k || a.abs_diff(x) > 32 || b.abs_diff(y) > 8 || c.abs_diff(z) > 32
                    {
                        continue;
                    }
                    let distance: f64 = p
                        .into_iter()
                        .zip(mob.pose.pos)
                        .map(|(n, d)| (f64::from(n) + 0.5 - d).powi(2))
                        .sum();
                    if distance >= nearest {
                        continue;
                    }
                    let Some(target) = Self::resolve(chunks, world, mob, p) else {
                        continue;
                    };
                    if target
                        .positions()
                        .iter()
                        .any(|p| state.visited.contains(p) || state.unreachable.contains(p))
                    {
                        continue;
                    }
                    if target.vote(sim, chunks, mob, None) == Some(false) {
                        continue;
                    }
                    best = Some(target);
                    nearest = distance;
                }
            }
        }
        best
    }

    pub fn accepts(
        &self,
        sim: &Simulation,
        chunks: &Chunks,
        mob: &Mob,
        slots: &[Option<Item>],
    ) -> bool {
        let Some(hand) = mob.carried_item() else {
            return slots.iter().any(Option::is_some);
        };
        self.vote(sim, chunks, mob, Some(slots)).unwrap_or_else(|| {
            slots.iter().all(Option::is_none) || slots.iter().flatten().any(|v| v.id == hand.id)
        })
    }

    /// Reopen on each actual inventory assessment, including tick 60.
    /// The right half is first, regardless of the side being approached.
    pub fn read(
        &self,
        sim: &Simulation,
        chunks: &mut Chunks,
        world: &World,
        signals: &mut Vec<Pos>,
    ) -> Option<Vec<Option<Item>>> {
        let mut slots = Vec::new();
        let mut updates = HashMap::new();
        let positions = self.positions();
        for &pos in &positions {
            let mut chunk = updates
                .remove(&key(pos))
                .unwrap_or_else(|| chunks[&key(pos)].chunk.read().unwrap().clone());
            let changed = if self.grid.chest_roll(&chunk, pos).ok()?.is_some() {
                world
                    .treasure
                    .unpack(Arc::make_mut(&mut chunk), pos, &sim.registry)
                    .ok()?
            } else {
                false
            };
            slots.extend(self.grid.read(&chunk, pos, &sim.registry).ok()?);
            if changed || !Arc::ptr_eq(&chunk, &chunks[&key(pos)].chunk.read().unwrap()) {
                updates.insert(key(pos), chunk);
            }
        }
        if !updates.is_empty() {
            for (k, data) in updates {
                let loaded = chunks.get_mut(&k).unwrap();
                *loaded.chunk.write().unwrap() = data;
                sim.dirty.mark(k, loaded);
            }
            signals.extend(positions);
        }
        Some(slots)
    }

    pub fn stage(
        &self,
        sim: &Simulation,
        slots: &[Option<Item>],
        edits: &mut Changes,
    ) -> io::Result<()> {
        for (pos, half) in self
            .positions()
            .into_iter()
            .zip(slots.as_chunks::<CHEST_SLOTS>().0)
        {
            let (_, data) = edits
                .get_mut(&key(pos))
                .ok_or_else(|| invalid("missing chest snapshot"))?;
            self.grid
                .write(Arc::make_mut(data), pos, half, &sim.registry)?;
        }
        Ok(())
    }
}
