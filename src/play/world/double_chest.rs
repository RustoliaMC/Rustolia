//! Both block entities remain independent on disk. Read their contents
//! together on the owner, and compare both inventories on every commit.
use super::*;
use crate::chunk::{CHEST_SLOTS, ChestPair};
use crate::loot::treasure::ChestRoll;
use crate::player_data::Item;

type Rolls = [Option<ChestRoll<String>>; 2];

enum Edit {
    Slots {
        previous: Vec<Option<Item>>,
        slots: Vec<Option<Item>>,
    },
    Generate {
        expected: Rolls,
        locks: [Option<Tag>; 2],
        treasure: Arc<treasure::Treasure>,
        source: Option<(i32, f32)>,
        player: Option<[u8; 16]>,
    },
}

fn key([x, _, z]: [i32; 3]) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}

#[derive(Clone)]
pub(in crate::play) struct DoubleChest {
    pub(in crate::play) pair: ChestPair,
    pub(in crate::play) snapshots: [Arc<ChunkData>; 2],
}

impl DoubleChest {
    pub(super) fn capture(
        chunks: &Chunks,
        pair: ChestPair,
        registry: &RegistrySnapshot,
    ) -> Option<Self> {
        let get = |pos| {
            let loaded = chunks.get(&key(pos))?;
            if !loaded.editable {
                return None;
            }
            let snapshot = loaded.chunk.read().unwrap().clone();
            let [x, y, z] = pos;
            if loaded.copied && !pair.grid(true).accepts_copy(&snapshot, pos, registry) {
                return None;
            }
            (ChestPair::from_half(pos, snapshot.block(x, y, z)?)? == pair).then_some(snapshot)
        };
        let [first, second] = pair.positions();
        Some(Self {
            pair,
            snapshots: [get(first)?, get(second)?],
        })
    }

    pub(in crate::play) fn changed(&self, view: &View) -> bool {
        self.snapshots.iter().any(|snap| {
            view.chunk(snap.pos())
                .is_none_or(|current| !Arc::ptr_eq(&current, snap))
        })
    }

    // ChestBlock asks the first (right) half for its custom name first.
    pub(in crate::play) fn menu_name(&self) -> io::Result<Option<String>> {
        let [a, b] = self.pair.positions();
        let first = self.pair.grid(true).menu_name(&self.snapshots[0], a)?;
        let second = self.pair.grid(true).menu_name(&self.snapshots[1], b)?;
        Ok(first.or(second))
    }

    pub(in crate::play) fn slots(
        &self,
        registry: &RegistrySnapshot,
    ) -> io::Result<Vec<Option<Item>>> {
        let mut slots = Vec::with_capacity(2 * CHEST_SLOTS);
        for (chunk, pos) in self.snapshots.iter().zip(self.pair.positions()) {
            slots.extend(self.pair.grid(true).read(chunk, pos, registry)?);
        }
        Ok(slots)
    }

    pub(in crate::play) fn rolls(&self) -> io::Result<Rolls> {
        let [first, second] = self.pair.positions();
        let grid = self.pair.grid(true);
        Ok([
            grid.pending_loot(&self.snapshots[0], first)?,
            grid.pending_loot(&self.snapshots[1], second)?,
        ])
    }

    fn opening_rolls(
        &self,
        treasure: &treasure::Treasure,
        player: Option<[u8; 16]>,
    ) -> io::Result<Rolls> {
        let [first, second] = self.pair.positions();
        let grid = self.pair.grid(true);
        Ok([
            treasure.opening_roll(grid, &self.snapshots[0], first, player)?,
            treasure.opening_roll(grid, &self.snapshots[1], second, player)?,
        ])
    }

    // ChestBlock.createMenu opens RIGHT first regardless of the clicked
    // half. Validate the non-deferred halves before consuming any sequence.
    fn generate(
        &mut self,
        rolls: &Rolls,
        treasure: &treasure::Treasure,
        registry: &RegistrySnapshot,
        source: Option<(i32, f32)>,
        player: Option<[u8; 16]>,
    ) -> io::Result<[bool; 2]> {
        let positions = self.pair.positions();
        for (i, pos) in positions.into_iter().enumerate() {
            if let Some(roll) = &rolls[i] {
                if !treasure.registered(roll) {
                    return Err(invalid("unregistered double chest loot table"));
                }
            } else {
                self.pair
                    .grid(true)
                    .read(&self.snapshots[i], pos, registry)?;
            }
        }
        let mut changed = [false; 2];
        let same = self.snapshots[0].pos() == self.snapshots[1].pos();
        for (i, pos) in positions.into_iter().enumerate() {
            if rolls[i].is_some() {
                let target = if same { 0 } else { i };
                let data = Arc::make_mut(&mut self.snapshots[target]);
                if !treasure.unpack_player(data, pos, registry, source, player)? {
                    return Err(invalid("missing double chest loot"));
                }
                changed[target] = true;
            }
        }
        if same {
            self.snapshots[1] = self.snapshots[0].clone();
        }
        Ok(changed)
    }

    /// Comparator and hopper reads on the owner use the tick's existing
    /// dirty publication fence. No player earns a criterion for these rolls.
    pub(super) fn generate_on_owner(
        &mut self,
        chunks: &Chunks,
        treasure: &treasure::Treasure,
        registry: &RegistrySnapshot,
        dirty: &Dirty,
    ) -> io::Result<bool> {
        let rolls = self.rolls()?;
        if rolls == [None, None] {
            return Ok(false);
        }
        for data in &self.snapshots {
            let loaded = &chunks[&data.pos()];
            if loaded.copied
                || loaded.writing.strong_count() != 0
                || !Arc::ptr_eq(&loaded.chunk.read().unwrap(), data)
            {
                return Ok(false);
            }
        }
        let changed = self.generate(&rolls, treasure, registry, None, None)?;
        for (i, data) in self.snapshots.iter().enumerate() {
            if changed[i] {
                let loaded = &chunks[&data.pos()];
                *loaded.chunk.write().unwrap() = data.clone();
                dirty.mark(data.pos(), loaded);
            }
        }
        Ok(true)
    }

    fn apply(
        &mut self,
        slots: &[Option<Item>],
        registry: &RegistrySnapshot,
    ) -> io::Result<[bool; 2]> {
        let mut changed = [false; 2];
        let same = self.snapshots[0].pos() == self.snapshots[1].pos();
        for (i, (pos, half)) in self
            .pair
            .positions()
            .into_iter()
            .zip(slots.as_chunks::<CHEST_SLOTS>().0)
            .enumerate()
        {
            let destination = if same { 0 } else { i };
            let data = Arc::make_mut(&mut self.snapshots[destination]);
            changed[destination] |= self.pair.grid(true).write(data, pos, half, registry)?;
        }
        if same {
            self.snapshots[1] = self.snapshots[0].clone();
        }
        Ok(changed)
    }
}

impl World {
    pub(in crate::play) fn double_chest(
        &self,
        view: &View,
        pair: ChestPair,
    ) -> io::Result<Option<DoubleChest>> {
        if self.registry.is_none()
            || !pair
                .positions()
                .iter()
                .all(|&pos| visible(view.center, key(pos)))
        {
            return Ok(None);
        }
        let registry = self.registry.clone().unwrap();
        self.call(view.center, move |chunks| {
            DoubleChest::capture(chunks, pair, &registry)
        })
    }

    pub(in crate::play) fn write_double_chest(
        &self,
        view: &View,
        expected: &DoubleChest,
        slots: Vec<Option<Item>>,
    ) -> io::Result<Option<DoubleChest>> {
        let Some(registry) = &self.registry else {
            return Ok(None);
        };
        if slots.len() != 2 * CHEST_SLOTS {
            return Ok(None);
        }
        let previous = expected.slots(registry)?;
        Ok(self
            .edit_double(view, expected.pair, Edit::Slots { previous, slots })?
            .map(|(chest, _)| chest))
    }

    pub(in crate::play) fn opening_double_loot(
        &self,
        chest: &DoubleChest,
        source: Option<(i32, f32)>,
    ) -> io::Result<Rolls> {
        chest.opening_rolls(&self.treasure, self.loot_player_uuid(source))
    }

    pub(in crate::play) fn unpack_double_chest(
        &self,
        view: &View,
        chest: &DoubleChest,
        expected: Rolls,
        source: Option<(i32, f32)>,
    ) -> io::Result<Option<(DoubleChest, Rolls)>> {
        if self.staged_copy() {
            return Ok(None);
        }
        let pair = chest.pair;
        let grid = pair.grid(true);
        let [a, b] = pair.positions();
        let locks = [
            grid.lock(&chest.snapshots[0], a)?.cloned(),
            grid.lock(&chest.snapshots[1], b)?.cloned(),
        ];
        self.edit_double(
            view,
            pair,
            Edit::Generate {
                expected,
                locks,
                treasure: self.treasure.clone(),
                source,
                player: self.loot_player_uuid(source),
            },
        )
    }

    fn edit_double(
        &self,
        view: &View,
        pair: ChestPair,
        request: Edit,
    ) -> io::Result<Option<(DoubleChest, Rolls)>> {
        let keys = pair.positions().map(key);
        if self.registry.is_none() || !keys.iter().all(|&key| visible(view.center, key)) {
            return Ok(None);
        }
        let registry = self.registry.clone().unwrap();
        let mut stripes = keys.map(stripe);
        stripes.sort_unstable();
        let _first = self.files[stripes[0]].lock().unwrap();
        let _second = (stripes[0] != stripes[1]).then(|| self.files[stripes[1]].lock().unwrap());
        let edit = self.call(view.center, move |chunks| -> io::Result<_> {
            let Some(mut now) = DoubleChest::capture(chunks, pair, &registry) else {
                return Ok(None);
            };
            let (changed, generated) = match request {
                Edit::Slots { previous, slots } => {
                    if now.slots(&registry).ok().as_ref() != Some(&previous) {
                        return Ok(None);
                    }
                    (now.apply(&slots, &registry)?, [None, None])
                }
                Edit::Generate {
                    expected,
                    locks,
                    treasure,
                    source,
                    player,
                } => {
                    let Ok(rolls) = now.opening_rolls(&treasure, player) else {
                        return Ok(None);
                    };
                    for (i, roll) in rolls.iter().enumerate() {
                        let at = pair.positions()[i];
                        let Ok(lock) = pair.grid(true).lock(&now.snapshots[i], at) else {
                            return Ok(None);
                        };
                        if lock != locks[i].as_ref()
                            || (roll.is_some() && *roll != expected[i])
                            || chunks[&keys[i]].writing.strong_count() != 0
                            || chunks[&keys[i]].copied
                        {
                            return Ok(None);
                        }
                    }
                    let changed = match now.generate(&rolls, &treasure, &registry, source, player) {
                        Ok(changed) => changed,
                        Err(e) if e.kind() == io::ErrorKind::InvalidData => return Ok(None),
                        Err(e) => return Err(e),
                    };
                    (changed, rolls)
                }
            };
            let tokens: [Option<Arc<()>>; 2] = std::array::from_fn(|i| {
                changed[i].then(|| chunks.get_mut(&keys[i]).unwrap().begin_write())
            });
            Ok(Some((now, changed, tokens, generated)))
        })??;
        let Some((next, changed, _tokens, generated)) = edit else {
            return Ok(None);
        };
        let [first, second] = &next.snapshots;
        let replacements: &[&ChunkData] = match changed {
            [true, true] => &[first, second],
            [true, false] => &[first],
            [false, true] => &[second],
            [false, false] => &[],
        };
        let Some(receipt) = self.save.stage(replacements, &keys)? else {
            return Ok(None);
        };
        if replacements.is_empty() {
            return Ok(Some((next, generated)));
        }
        receipt.commit(self, view.center, move |chunks, installed| {
            for (i, &at) in keys.iter().enumerate() {
                if changed[i] {
                    chunks
                        .get_mut(&at)
                        .expect("view pins both halves")
                        .replace(next.snapshots[i].clone());
                }
            }
            installed.done();
            for pos in pair.positions() {
                chunks.get_mut(&key(pos)).unwrap().container_changed(pos);
            }
            Some((next, generated))
        })
    }
}

/// A placement or break also changes TYPE on the adjacent block. If it
/// shares the source chunk, apply both state edits to the same snapshot.
pub(super) struct PartnerEdit {
    pos: [i32; 3],
    previous: BlockState,
    state: BlockState,
    other: Option<(Box<ChunkData>, Arc<()>)>,
}

impl PartnerEdit {
    pub(super) fn prepare(
        chunks: &mut Chunks,
        edited: &mut ChunkData,
        source: [i32; 3],
        pair: ChestPair,
        joining: bool,
        placed_item: Option<&str>,
        registry: &RegistrySnapshot,
    ) -> io::Result<Option<Self>> {
        let Some(pos) = pair.partner(source) else {
            return Ok(None);
        };
        let [x, y, z] = pos;
        let Some(loaded) = chunks.get_mut(&key(pos)) else {
            return Ok(None);
        };
        if !loaded.editable || loaded.copied || loaded.writing.strong_count() != 0 {
            return Ok(None);
        }
        let current = loaded.chunk.read().unwrap().clone();
        let Some(state) = current
            .block(x, y, z)
            .filter(|other| {
                !joining || placed_item.is_none_or(|item| pair.validates_join(item, other))
            })
            .and_then(|old| pair.update_partner(pos, old, joining))
        else {
            return Ok(None);
        };
        let grid = pair.grid(!joining);
        if grid.read(&current, pos, registry).is_err()
            && !matches!(grid.pending_loot(&current, pos), Ok(Some(_)))
        {
            return Ok(None);
        }
        let mut other = (current.pos() != edited.pos())
            .then(|| (Box::new((*current).clone()), loaded.begin_write()));
        let target = other.as_mut().map_or(edited, |(chunk, _)| chunk.as_mut());
        let previous = target
            .set_block(x, y, z, state.clone())
            .map_err(io::Error::other)?;
        Ok(Some(Self {
            pos,
            previous,
            state,
            other,
        }))
    }

    pub(super) fn extra(&self) -> Option<&ChunkData> {
        self.other.as_ref().map(|(chunk, _)| chunk.as_ref())
    }

    pub(super) fn publish(self, chunks: &mut Chunks) {
        let target = chunks.get_mut(&key(self.pos)).expect("view pins neighbor");
        if let Some((chunk, _token)) = self.other {
            target.replace(Arc::new(*chunk));
        }
        target.reshape_lid(self.pos);
        target.container_changed(self.pos);
        target.publish(self.pos, &self.previous, &self.state);
    }
}

#[test]
fn missing_partner_table_leaves_both_deferred_halves_and_sequence_untouched() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let (mut world, executor) = World::open(root.path(), TickRate::default())?;
    world.registry = Some(Arc::new(crate::registry::heightmap_registry()));
    let table = crate::loot::treasure::ChestTable::Buried.key();
    let right = [0, 64, 8];
    for (pos, half, name) in [
        (right, "right", table),
        ([-1, 64, 8], "left", "missing:partner"),
    ] {
        let mut data = crate::storage::flat_chunk(key(pos));
        let block = BlockState::new("minecraft:chest")
            .with_property("facing", "north")
            .with_property("type", half);
        data.set_block(pos[0], pos[1], pos[2], block).unwrap();
        let mut fields = crate::terrain::structure::GeneratedChest {
            pos,
            loot_table: name,
            loot_seed: 0,
        }
        .to_nbt();
        fields.insert("CustomName", Tag::String("Cache".into()));
        data.install_template_record(pos, fields)?;
        world.save.write(&data)?;
    }
    let (view, _) = world.watch(key(right))?;
    let pair = ChestPair::from_half(right, &view.block(right).unwrap()).unwrap();
    let original = world.double_chest(&view, pair)?.unwrap();
    let rolls = original.rolls()?;
    assert!(rolls.iter().all(Option::is_some));
    assert!(world.unpack_double_chest(&view, &original, rolls, None)?.is_none());
    assert!(!original.changed(&view));
    for pos in pair.positions() {
        let saved = world.save.read_disk_chunk(key(pos))?.unwrap();
        assert!(pair.grid(true).pending_loot(&saved, pos)?.is_some());
    }
    use crate::random::RandomSource;
    let mut expected = crate::random::XoroshiroRandomSource::for_sequence(0, Some(table));
    assert_eq!(
        world.random_draw(Some(table), 0, 10000)?,
        expected.next_int_inclusive(0, 10000)
    );
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}
