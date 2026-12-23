//! Each owner evolves the items in its loaded chunks. A world index retains
//! immutable snapshots while chunks are unloaded and lets the connection
//! workers track motion without waiting for another owner dispatch.
mod claim;
mod containers;
#[cfg(test)]
mod owners;
use claim::Claim;
mod copied;
mod data;
mod give;
mod hazard;
mod hopper;
pub use copied::migrate_ground;
pub(super) use hopper::Pickup as HopperPickup;
pub(in crate::play) mod pickup;
mod piston;
pub(super) mod portal;
mod slices;
mod snow;
mod sulfur;
mod villager;
mod wind;
mod xp;
use super::*;
use crate::chunk_wire::ChunkIds;
use crate::drops::{DropSettings, GroundItem, Thrower};
use crate::experience::{Collector, Orb, OrbSettings};
use crate::fluids::Fluids;
use crate::menu::Inventory;
use crate::nbt::{self, Tag};
use crate::physics::PickupArea;
use crate::player_data::Item;
use crate::random::{RandomSource, XoroshiroRandomSource};
use std::collections::{BTreeMap, HashSet};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI32, AtomicI64};
pub(in crate::play::world) use xp::BreedingReward;
pub(in crate::play) use xp::CollectorGuard;

const FIRST_ID: i32 = 1 << 29;
const HISTORY: usize = 512;
const FORMAT: &str = "Rustolia ground items v1";

#[derive(Clone, Copy)]
pub(in crate::play) enum Source {
    Player(Thrower),
    PluginPlayer(Thrower, bool),
    Give(Thrower),
    PlayerDeath(Thrower),
    Mob([f64; 3]),
    Block([i32; 3]),
    Face([i32; 3], usize),
    Plugin([f64; 3], bool),
}

/// An unpublished batch for a menu edit with its own commit checks.
#[must_use]
pub(in crate::play) struct PreparedMenuDrops<'a> {
    ground: &'a Ground,
    batch: Vec<GroundItem>,
}

impl PreparedMenuDrops<'_> {
    pub(in crate::play) fn publish(mut self, count: usize) {
        // A merchant listener can stop a repeated throw after a prefix.
        debug_assert!(count <= self.batch.len());
        self.batch.truncate(count);
        self.ground.publish(self.batch);
    }
}

type Debit = ([u8; 16], u8);

#[derive(Clone, Copy)]
struct StackMerge {
    source: [u8; 16],
    target: [u8; 16],
    moved: u8,
}

// A live stack can contain several saved UUIDs after a merge. Charge
// each unit to its original stack only once, including partial pickups.
#[derive(Default)]
struct DurableItems(HashMap<[u8; 16], Vec<Debit>>);

impl DurableItems {
    fn record(&mut self, uuid: [u8; 16], count: u8) {
        self.0.insert(uuid, vec![(uuid, count)]);
    }

    fn take(parts: &mut Vec<Debit>, mut count: u8, debits: &mut Vec<Debit>) {
        while count > 0
            && let Some((uuid, available)) = parts.last_mut()
        {
            let moved = count.min(*available);
            debits.push((*uuid, moved));
            count -= moved;
            *available -= moved;
            if *available == 0 {
                parts.pop();
            }
        }
    }

    fn merge(&mut self, change: StackMerge) {
        if let Some(parts) = self.0.get_mut(&change.source) {
            let mut moved = Vec::new();
            Self::take(parts, change.moved, &mut moved);
            if parts.is_empty() {
                self.0.remove(&change.source);
            }
            self.0.entry(change.target).or_default().extend(moved);
        }
    }
}

#[derive(Default)]
struct State {
    durable_items: DurableItems,
    checkpoint_merges: Vec<StackMerge>,
    slices: slices::Slices,
    portals: portal::Reservations,
    visuals: HashMap<ChunkPos, give::Visuals>,
    items: HashMap<ChunkPos, Arc<Vec<GroundItem>>>,
    orbs: HashMap<ChunkPos, Arc<Vec<Orb>>>,
    collectors: BTreeMap<i32, Collector>,
    sequence: u64,
    collected: VecDeque<(u64, i32, i32, u8)>,
}

pub(in crate::play) struct Snapshot {
    pub items: BTreeMap<i32, GroundItem>,
    pub orbs: BTreeMap<i32, Orb>,
    pub sequence: u64,
    pub collected: Vec<(i32, i32, u8)>,
}

pub(super) struct Ground {
    pub(super) registry: Arc<RegistrySnapshot>,
    pub(super) moisture_change_events: Option<BlockLevelEvents>,
    pub(super) sponge_absorb_events: Option<SpongeAbsorbEvents>,
    item_lifecycle_events: Option<ItemLifecycleEvents>,
    orb_merge_events: Option<crate::play::paper_events::OrbMergeEvents>,
    entity_notice_events: Option<EntityNoticeEvents>,
    dimension: crate::level::BuiltinDimension,
    pub(super) barrel_rows: u8,
    pub(super) treasure: Option<Arc<treasure::Treasure>>,
    pub(super) in_place_java: bool,
    hopper_exceptions: HashSet<nbt::NbtString>,
    pause_hoppers: AtomicU32,
    checkpoint: Mutex<()>,
    pickup_epoch: AtomicI64,
    pickup_columns: Mutex<HashSet<ChunkPos>>,
    reload: Arc<super::reload::LiveConfig>,
    settings: DropSettings,
    orb_settings: OrbSettings,
    simulation: Weak<std::sync::OnceLock<mobs::Simulation>>,
    path: PathBuf,
    copied: Option<copied::Copied>,
    next: AtomicI32,
    state: Mutex<State>,
}

impl State {
    fn publish(&mut self, batch: Vec<GroundItem>) {
        for drop in batch.into_iter().filter(|d| !d.is_removed()) {
            self.add_item(drop);
        }
    }

    fn take(&mut self, id: i32, player: i32, count: u8) {
        self.sequence += 1;
        if self.collected.len() >= HISTORY {
            self.collected.pop_front();
        }
        self.collected.push_back((self.sequence, id, player, count));
    }
}

fn legacy_records(data: &nbt::Compound) -> io::Result<&[Tag]> {
    if !matches!(data.get("Format"),Some(Tag::String(s)) if *s==FORMAT)
        || data.get("DataVersion") != Some(&Tag::Int(crate::chunk::DATA_VERSION))
        || data.len() != 3
    {
        return Err(invalid("incompatible ground items file"));
    }
    let Some(Tag::List(items)) = data.get("Entities") else {
        return Err(invalid("expected ground item list"));
    };
    Ok(items)
}

// A spawn listener needs a live item before publication. Expose the pending
// stack only on the dispatching owner, never to tracking, pickup or saves.
thread_local! {
    static SPAWNING: std::cell::RefCell<Option<SpawnPreview>> = const { std::cell::RefCell::new(None) };
}

struct SpawnPreview {
    world: crate::level::BuiltinDimension,
    item: GroundItem,
    removed: bool,
}

struct SpawnScope(Option<SpawnPreview>);
impl Drop for SpawnScope {
    fn drop(&mut self) {
        SPAWNING.set(self.0.take());
    }
}

pub(super) fn plugin_drop_view(item: &GroundItem) -> PluginEntityView {
    let mut view = PluginEntityView::new(
        item.id(),
        item.uuid(),
        "minecraft:item",
        item.tracking_pose().pose,
        [0.25; 2],
    );
    view.item = item.item().cloned();
    view
}

pub(super) fn spawning(world: crate::level::BuiltinDimension, id: i32) -> Option<PluginEntityView> {
    SPAWNING.with_borrow(|current| {
        let SpawnPreview {
            world: dimension,
            item,
            ..
        } = current.as_ref()?;
        if *dimension != world || item.id() != id {
            return None;
        }
        Some(plugin_drop_view(item))
    })
}

pub(super) fn discard_spawning(world: crate::level::BuiltinDimension, id: i32) -> Option<bool> {
    SPAWNING.with_borrow_mut(|current| {
        let preview = current
            .as_mut()
            .filter(|p| p.world == world && p.item.id() == id)?;
        Some(!std::mem::replace(&mut preview.removed, true))
    })
}

impl Ground {
    pub(super) fn entity_counts(&self, counts: &mut HashMap<ChunkPos, usize>) {
        let state = self.state.lock().unwrap();
        for (&pos, items) in &state.items {
            *counts.entry(pos).or_default() += items.len();
        }
        for (&pos, orbs) in &state.orbs {
            *counts.entry(pos).or_default() += orbs.len();
        }
    }

    fn actor(&self, id: i32) -> GameplayActor {
        GameplayActor {
            world: self.dimension,
            id,
        }
    }

    pub(super) fn allow_spawn(&self, item: &GroundItem) -> bool {
        let Some(handler) = &self.item_lifecycle_events else {
            return true;
        };
        if item.is_removed() {
            return false;
        }
        let _scope = SpawnScope(SPAWNING.replace(Some(SpawnPreview {
            world: self.dimension,
            item: item.clone(),
            removed: false,
        })));
        handler(self.actor(item.id()), ItemLifecycle::Spawn)
            && SPAWNING.with_borrow(|current| current.as_ref().is_some_and(|p| !p.removed))
    }

    fn approve_spawns(&self, batch: &mut Vec<GroundItem>) {
        if self.item_lifecycle_events.is_some() {
            batch.retain(|item| self.allow_spawn(item));
        }
    }

    fn remove_notice(&self, id: i32, cause: RemovalCause) {
        if let Some(handler) = &self.entity_notice_events {
            handler(self.actor(id), EntityNotice::Remove(cause));
        }
    }

    // Record the source of durable units even without plugin listeners.
    // With listeners, propose each eligible pair on detached stacks. A
    // veto leaves both available for the rest of the ordered scan.
    fn merge_items(
        &self,
        items: &mut [(GroundItem, bool)],
        settings: &DropSettings,
        mut block: impl FnMut([i32; 3]) -> Option<u32>,
        merged: &mut Vec<i32>,
        transfers: &mut Vec<StackMerge>,
    ) -> io::Result<()> {
        let mut removed = |id| {
            self.remove_notice(id, RemovalCause::Merge);
            merged.push(id);
        };
        let Some(handler) = &self.item_lifecycle_events else {
            return crate::drops::merge_tracking_removals(
                items,
                settings,
                &self.registry,
                block,
                removed,
                |source, target, moved| {
                    transfers.push(StackMerge {
                        source,
                        target,
                        moved,
                    })
                },
            );
        };
        items.sort_unstable_by_key(|(item, _)| item.id());
        if !items.iter().any(|(_, due)| *due) {
            return Ok(());
        }
        if !settings.merge_radius.is_finite() || settings.merge_radius < 0. {
            return Err(invalid("invalid item merge radius"));
        }
        let width = (settings.merge_radius + 0.5).max(1.);
        let cell = |item: &GroundItem| {
            let [x, _, z] = item.pos();
            ((x / width).floor() as i32, (z / width).floor() as i32)
        };
        let mut bins = HashMap::<_, Vec<usize>>::new();
        for (i, (item, _)) in items.iter().enumerate() {
            bins.entry(cell(item)).or_default().push(i);
        }
        let mut neighbors = Vec::new();
        for i in 0..items.len() {
            if !items[i].1 || items[i].0.is_removed() {
                continue;
            }
            neighbors.clear();
            let (x, z) = cell(&items[i].0);
            for dx in -1..=1 {
                for dz in -1..=1 {
                    if let Some(bin) = bins.get(&(x + dx, z + dz)) {
                        neighbors.extend_from_slice(bin);
                    }
                }
            }
            neighbors.sort_unstable();
            for &j in &neighbors {
                if i == j || items[j].0.is_removed() {
                    continue;
                }
                let mut a = items[i].0.clone();
                let mut b = items[j].0.clone();
                if !a.try_merge_with(&mut b, settings, &self.registry, &mut block)? {
                    continue;
                }
                let (source, target) =
                    if a.item().map_or(0, |s| s.count) < items[i].0.item().unwrap().count {
                        (a.id(), b.id())
                    } else {
                        (b.id(), a.id())
                    };
                if !handler(self.actor(source), ItemLifecycle::Merge { target }) {
                    continue;
                }
                let (before, after, into) = if source == a.id() {
                    (&items[i].0, &a, &b)
                } else {
                    (&items[j].0, &b, &a)
                };
                transfers.push(StackMerge {
                    source: before.uuid(),
                    target: into.uuid(),
                    moved: before.item().unwrap().count - after.item().map_or(0, |item| item.count),
                });
                items[i].0 = a;
                items[j].0 = b;
                if items[i].0.is_removed() {
                    removed(source);
                    break;
                }
                if items[j].0.is_removed() {
                    removed(source);
                }
            }
        }
        Ok(())
    }

    fn review_despawn(
        &self,
        source: &GroundItem,
        item: &mut GroundItem,
        rate: i32,
    ) -> io::Result<()> {
        // Only advance_age increments the age and discards the stack. Fire,
        // damage and void removals return earlier and must never be revived.
        if item.is_removed()
            && item.age() >= rate
            && item.age() != source.age()
            && let Some(handler) = &self.item_lifecycle_events
            && !handler(self.actor(item.id()), ItemLifecycle::Despawn)
        {
            item.replace_stack(source.item().cloned(), &self.registry)?;
            item.set_age(0);
        }
        Ok(())
    }

    fn new(
        root: &Path,
        registry: Arc<RegistrySnapshot>,
        settings: DropSettings,
        orb_settings: OrbSettings,
    ) -> Self {
        let hopper_exceptions = registry
            .tag_ids("minecraft:block", "minecraft:does_not_block_hoppers")
            .ok()
            .flatten()
            .into_iter()
            .flatten()
            .filter_map(|id| registry.name("minecraft:block", id).map(nbt::NbtString::from))
            .collect();
        Self {
            registry,
            hopper_exceptions,
            moisture_change_events: None,
            sponge_absorb_events: None,
            item_lifecycle_events: None,
            orb_merge_events: None,
            entity_notice_events: None,
            dimension: crate::level::BuiltinDimension::Overworld,
            barrel_rows: 3,
            treasure: None,
            in_place_java: false,
            pause_hoppers: AtomicU32::new(0),
            checkpoint: Mutex::default(),
            pickup_epoch: AtomicI64::new(0),
            pickup_columns: Mutex::default(),
            reload: Arc::default(),
            settings,
            orb_settings,
            simulation: Weak::new(),
            path: root.join("rustolia.items.dat"),
            copied: None,
            next: AtomicI32::new(FIRST_ID),
            state: Default::default(),
        }
    }

    pub(super) fn take_java_mobs(&self) -> Vec<crate::mobs::Mob> {
        self.copied
            .as_ref()
            .map_or_else(Vec::new, copied::Copied::take_java_mobs)
    }

    fn drop_rules(&self) -> DropSettings {
        self.reload.get(self.settings, |s| s.drop_settings)
    }

    fn orb_rules(&self) -> OrbSettings {
        self.reload.get(self.orb_settings, |s| s.orb_settings)
    }

    pub(super) fn pickup_epoch(&self) -> i64 {
        self.pickup_epoch.load(Ordering::Acquire)
    }

    // A directory of candidate columns is durable before any terrain write.
    // The actual debits live in the same Anvil record as the inventory.
    // A failed or rolled-back write therefore contributes no new debits.
    pub(super) fn index_pickups(&self, save: &Save, chunks: &[&ChunkData]) -> io::Result<()> {
        if save.is_copy()
            || !chunks
                .iter()
                .any(|chunk| !chunk.pickup_debits(self.pickup_epoch()).is_empty())
        {
            return Ok(());
        }
        save.check_writer()?;
        let mut indexed = self.pickup_columns.lock().unwrap();
        let epoch = self.pickup_epoch();
        let new = chunks
            .iter()
            .filter(|chunk| {
                !chunk.pickup_debits(epoch).is_empty() && !indexed.contains(&chunk.pos())
            })
            .map(|chunk| chunk.pos());
        let mut new = new.peekable();
        if new.peek().is_none() {
            return Ok(());
        }
        let mut next = indexed.clone();
        next.extend(new);
        let positions = next.iter().flat_map(|p| [p.x, p.z]).collect();
        let root = [
            ("Epoch", Tag::Long(epoch)),
            ("Columns", Tag::IntArray(positions)),
        ]
        .into_iter()
        .collect();
        let directory = self.path.parent().unwrap();
        let mut stage = tempfile::NamedTempFile::new_in(directory)?;
        stage.write_all(&nbt::encode_gzip_save(&root)?)?;
        stage.as_file().sync_all()?;
        stage.persist(directory.join("rustolia.pickups.dat"))?;
        #[cfg(unix)]
        std::fs::File::open(directory)?.sync_all()?;
        *indexed = next;
        Ok(())
    }

    fn recover_pickups(&mut self, save: &Save) -> io::Result<HashMap<[u8; 16], u8>> {
        let mut debits = HashMap::new();
        let index = match crate::level::read_gzip(&self.path.with_file_name("rustolia.pickups.dat"))
        {
            Ok(data) => data,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(debits),
            Err(e) => return Err(e),
        };
        let (Some(Tag::Long(epoch)), Some(Tag::IntArray(columns))) =
            (index.get("Epoch"), index.get("Columns"))
        else {
            return Err(invalid("invalid hopper pickup index"));
        };
        if *epoch != self.pickup_epoch() {
            return Ok(debits);
        }
        let (pairs, tail) = columns.as_chunks::<2>();
        if !tail.is_empty() {
            return Err(invalid("truncated hopper pickup index"));
        }
        for &[x, z] in pairs {
            let pos = ChunkPos::new(x, z);
            if !self.pickup_columns.get_mut().unwrap().insert(pos) {
                return Err(invalid("duplicate hopper pickup column"));
            }
            let Some(mut file) = save.open_region(pos.into())? else {
                continue;
            };
            let Some(column) = file.read_chunk(pos)? else {
                continue;
            };
            let (entries, tail) = column.pickup_debits(*epoch).as_chunks::<3>();
            if !tail.is_empty() {
                return Err(invalid("truncated hopper debit"));
            }
            for &[hi, lo, count] in entries {
                let uuid = ((i128::from(hi) << 64) | i128::from(lo as u64)).to_be_bytes();
                let count = u8::try_from(count).map_err(|_| invalid("invalid hopper debit"))?;
                let total = debits.entry(uuid).or_insert(0u8);
                *total = total.saturating_add(count);
            }
        }
        Ok(debits)
    }

    fn load_legacy(&mut self, save: &Save) -> io::Result<()> {
        let mut data = match crate::level::read_gzip(&self.path) {
            Ok(data) => data,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        if !save.is_copy()
            && let Some(value) = data.remove("PickupEpoch")
        {
            let Tag::Long(epoch) = value else {
                return Err(invalid("invalid pickup epoch"));
            };
            *self.pickup_epoch.get_mut() = epoch;
        }
        let items = legacy_records(&data)?;
        if save.is_copy() && !items.is_empty() {
            return Err(invalid(
                "legacy rustolia.items.dat may duplicate copied Java entities, explicit migration required with rustolia migrate-ground <copy-dir>, files left intact",
            ));
        }
        let debits = if save.is_copy() {
            HashMap::new()
        } else {
            self.recover_pickups(save)?
        };
        let mut ids = HashSet::new();
        for tag in items {
            let Tag::Compound(fields) = tag else {
                return Err(invalid("invalid ground item"));
            };
            if matches!(fields.get("id"), Some(Tag::String(s)) if *s == "minecraft:experience_orb")
            {
                let orb = Orb::from_nbt(self.id()?, fields)?;
                if !ids.insert(orb.uuid()) {
                    return Err(invalid("duplicate item entity UUID"));
                }
                self.state.get_mut().unwrap().add_orb(orb);
                continue;
            }
            let mut item = GroundItem::from_nbt(self.id()?, fields, &self.registry)?;
            if !ids.insert(item.uuid()) {
                return Err(invalid("duplicate item entity UUID"));
            }
            if let Some(count) = debits.get(&item.uuid()) {
                let mut remaining = item.item().unwrap().clone();
                remaining.count = remaining.count.saturating_sub(*count);
                if remaining.count == 0 {
                    continue;
                }
                item.replace_stack(Some(remaining), &self.registry)?;
            }
            let state = self.state.get_mut().unwrap();
            state
                .durable_items
                .record(item.uuid(), item.item().unwrap().count);
            state.add_item(item);
        }
        Ok(())
    }

    pub(super) fn writable_entities(&self, pos: ChunkPos) -> bool {
        self.copied
            .as_ref()
            .is_none_or(|storage| storage.writable(pos))
    }

    fn can_store(&self, chunks: &Chunks, pos: ChunkPos) -> bool {
        chunks.get(&pos).is_some_and(|loaded| {
            self.copied.is_none() || (loaded.editable && self.writable_entities(pos))
        })
    }

    fn block(&self, chunks: &Chunks, x: i32, y: i32, z: i32) -> Option<u32> {
        let pos = ChunkPos::new(x >> 4, z >> 4);
        let Some(loaded) = chunks.get(&pos) else {
            return self.registry.default_block_state("minecraft:bedrock");
        };
        let chunk = loaded.chunk.read().unwrap();
        self.registry.block_id(chunk.block(x, y, z)?)
    }

    fn id(&self) -> io::Result<i32> {
        self.next
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .map_err(|_| invalid("entity ID range exhausted"))
    }

    pub(super) fn has_identity(&self, uuid: [u8; 16]) -> bool {
        if self
            .copied
            .as_ref()
            .is_some_and(|store| store.protects(uuid))
        {
            return true;
        }
        let state = self.state.lock().unwrap();
        state.portals.reserved(uuid)
            || state
                .items
                .values()
                .any(|g| g.iter().any(|i| i.uuid() == uuid))
            || state
                .orbs
                .values()
                .any(|g| g.iter().any(|o| o.uuid() == uuid))
    }

    /// Explicit /summon coordinates bypass the normal random drop offsets,
    /// thrower pickup delay and experience reward splitting.
    pub(super) fn summon(
        &self,
        chunks: &Chunks,
        fields: &nbt::Compound,
        orb: bool,
    ) -> io::Result<i32> {
        let id = self.id()?;
        if orb {
            let entity = Orb::from_nbt(id, fields)?;
            if entity.is_removed() || !self.can_store(chunks, entity.chunk()) {
                return Err(invalid("invalid summoned experience orb"));
            }
            self.state.lock().unwrap().add_orb(entity);
        } else {
            let entity = GroundItem::from_nbt(id, fields, &self.registry)?;
            if entity.is_removed() || !self.can_store(chunks, entity.chunk()) {
                return Err(invalid("invalid summoned item"));
            }
            if !self.allow_spawn(&entity) {
                return Err(invalid("item spawn cancelled"));
            }
            self.state.lock().unwrap().add_item(entity);
        }
        Ok(id)
    }

    /// No region mutex is held during physics or merge checks. The scheduler
    /// guarantees that a loaded chunk belongs to a single running visitor.
    pub(super) fn tick(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        fluids: Option<&Fluids>,
        climate: Option<&mobs::Simulation>,
    ) -> io::Result<()> {
        let (boxes, pushes) = chunks.moving_lids();
        let lids = crate::drops::motion::Lids { boxes, pushes };
        let settings = self.drop_rules();
        self.tick_orbs(chunks, live, fluids, climate, &lids)?;
        let entries = {
            let mut state = self.state.lock().unwrap();
            // ItemEntity.makeFakeItem starts one tick short of despawning.
            // Only the owning region may retire a live chunk's visuals.
            if !state.visuals.is_empty() {
                for &key in chunks.entity_ticking_keys().iter() {
                    if state.visuals.contains_key(&key) && chunks.ticks_entities(live, key) {
                        state.visuals.remove(&key);
                    }
                }
            }
            chunks.entity_groups(live, &state.items)
        };
        if entries.is_empty() {
            return Ok(());
        }
        let mut changed = HashMap::<ChunkPos, Vec<GroundItem>>::new();
        let mut all = Vec::new();
        let mut moved = HashSet::new();
        let mut departures = Vec::new();
        let mut changes = Vec::new();
        let mut bounces = Vec::new();
        let mut contacts = hazard::Contacts::new(self, chunks, climate);
        let mut spills = BTreeMap::new();
        for (_, items) in &entries {
            for source in items.iter() {
                if climate.is_some_and(|sim| sim.above_ceiling(source.pos()[1])) {
                    self.remove_notice(source.id(), RemovalCause::Discard);
                    changes.push((source.id(), None));
                    continue;
                }
                let mut item = source.clone();
                let update = item.tick_with_lids(
                    &settings,
                    &self.registry,
                    fluids,
                    |x, y, z| self.block(chunks, x, y, z),
                    &lids,
                    &mut contacts,
                )?;
                let merge = if self.can_store(chunks, item.chunk()) {
                    if !item.is_removed()
                        && source.tracking_pose().hints.bounces
                            != item.tracking_pose().hints.bounces
                    {
                        bounces.push(item.clone());
                    }
                    update.merge_due
                } else {
                    // Never transfer to a location with no loaded snapshot.
                    item = source.clone();
                    false
                };
                self.review_despawn(source, &mut item, settings.despawn_rate)?;
                if item.is_removed() {
                    self.remove_notice(
                        item.id(),
                        if item.age() != source.age() && item.age() >= settings.despawn_rate {
                            RemovalCause::Despawn
                        } else {
                            RemovalCause::Discard
                        },
                    );
                    // ItemStack.onDestroyed applies only to lethal damage.
                    // Despawn and the void discard the container intact.
                    if item.hits != source.hits
                        && item.health <= 0
                        && source.item().is_some_and(|i| i.spills_contents())
                    {
                        let mut batch = self.spill_container(source, &item, Some(chunks))?;
                        self.approve_spawns(&mut batch);
                        spills.insert(item.id(), batch);
                    }
                    changes.push((item.id(), None));
                } else {
                    if slices::moved(source.pos(), item.pos()) {
                        moved.insert(item.id());
                    }
                    // ItemEntity applies block effects before the merge
                    // pass. Only survivors detach after owner publication.
                    if self.copied.is_none()
                        && let Some(sim) = climate
                        && let Some(request) = sim.item_portal(&mut item, source.pos(), chunks)
                    {
                        departures.push(request);
                    }
                    all.push((item, merge));
                }
            }
        }
        let mut merged = Vec::new();
        let mut transfers = Vec::new();
        self.merge_items(
            &mut all,
            &settings,
            |[x, y, z]| self.block(chunks, x, y, z),
            &mut merged,
            &mut transfers,
        )?;
        if let Some(sim) = climate {
            contacts.cauldrons.publish(sim, chunks)?;
            for item in bounces {
                let origin = item.pos();
                let surface = [origin[0], origin[1] - f64::from(0.2f32), origin[2]]
                    .map(|component| component.floor() as i32);
                circuit::bounce(
                    chunks,
                    sim,
                    surface,
                    origin,
                    crate::play::PlateEntity::Item(Box::new(item)),
                );
            }
        }
        for (item, _) in all {
            let list = changed.entry(item.chunk()).or_default();
            if moved.contains(&item.id()) {
                // A moved entity enters the destination even if the merge
                // pass discards it before this snapshot is published.
                let index = (!item.is_removed()).then_some(list.len());
                changes.push((item.id(), Some((item.chunk(), index))));
            }
            if !item.is_removed() {
                list.push(item);
            }
        }
        // Chunk hash traversal cannot choose between simultaneous arrivals.
        // Apply changes in the same entity order used by the owner pass.
        changes.sort_unstable_by_key(|&(id, _)| id);
        let mut state = self.state.lock().unwrap();
        for (id, target) in changes {
            if let Some((pos, index)) = target {
                let rank = state.slices.enter(id, pos);
                if let Some(index) = index {
                    changed.get_mut(&pos).unwrap()[index].pickup_order = rank;
                }
            } else {
                // Children enter the pickup order just before their parent
                // leaves it, and first participate in physics next tick.
                if let Some(batch) = spills.remove(&id) {
                    for mut stack in batch {
                        let pos = stack.chunk();
                        stack.pickup_order = state.slices.enter(stack.id(), pos);
                        changed.entry(pos).or_default().push(stack);
                    }
                }
                state.slices.remove(id);
            }
        }
        for change in transfers {
            state.durable_items.merge(change);
            if self.hoppers_paused() {
                state.checkpoint_merges.push(change);
            }
        }
        for id in merged {
            state.slices.remove(id);
        }
        mobs::publish_groups(
            &mut state.items,
            entries.iter().map(|(pos, _)| *pos),
            changed,
        );
        if let Some(sim) = climate {
            state.detach_ground(sim, departures);
        }
        Ok(())
    }

    pub(super) fn prepare(
        &self,
        chunks: &Chunks,
        source: Source,
        items: Vec<Item>,
    ) -> io::Result<Vec<GroundItem>> {
        let mut batch = Vec::with_capacity(items.len());
        for stack in items {
            let drop = self.spawn(source, stack)?;
            if !self.can_store(chunks, drop.chunk()) {
                return Err(invalid("drop outside loaded region"));
            }
            batch.push(drop);
        }
        Ok(batch)
    }

    fn spawn(&self, source: Source, stack: Item) -> io::Result<GroundItem> {
        let mut uuid = [0; 16];
        getrandom::fill(&mut uuid).map_err(|_| io::Error::other("drop UUID unavailable"))?;
        uuid[6] = (uuid[6] & 15) | 64;
        uuid[8] = (uuid[8] & 63) | 128;
        let mut rng = XoroshiroRandomSource::new(i64::from_be_bytes(uuid[..8].try_into().unwrap()));
        let id = self.id()?;
        let drop = match source {
            Source::Player(player) | Source::Give(player) | Source::PluginPlayer(player, _) => {
                let mut drop =
                    GroundItem::player_throw(id, uuid, stack, player, &mut rng, &self.registry)?;
                if matches!(source, Source::PluginPlayer(_, true)) {
                    drop.player_scatter(&mut rng);
                }
                if matches!(source, Source::Give(_)) {
                    drop.clear_thrower();
                    drop.set_pickup_delay(0);
                    drop.set_target(Some(player.uuid));
                }
                drop
            }
            Source::PlayerDeath(player) => GroundItem::player_death(
                id,
                uuid,
                stack,
                player,
                self.drop_rules().death_velocity_factor,
                &mut rng,
                &self.registry,
            )?,
            Source::Plugin(mut pos, natural) => {
                if natural {
                    let [dx, dy, dz] = std::array::from_fn(|_| rng.next_double() * 0.5 - 0.25);
                    pos[0] += dx;
                    pos[1] += dy - 0.125;
                    pos[2] += dz;
                }
                GroundItem::mob_drop(id, uuid, stack, pos, &mut rng, &self.registry)?
            }
            Source::Mob(pos) => {
                GroundItem::mob_drop(id, uuid, stack, pos, &mut rng, &self.registry)?
            }
            Source::Block(pos) => {
                GroundItem::block_break(id, uuid, stack, pos, &mut rng, &self.registry)?
            }
            Source::Face(pos, face) => {
                GroundItem::block_face(id, uuid, stack, pos, face, &mut rng, &self.registry)?
            }
        };
        Ok(drop)
    }

    pub(super) fn prepare_plugin_drop(
        &self,
        pos: [f64; 3],
        item: Item,
        natural: bool,
    ) -> io::Result<GroundItem> {
        self.spawn(Source::Plugin(pos, natural), item)
    }

    pub(super) fn prepare_plugin_player_drop(
        &self,
        pose: EntityPose,
        item: Item,
        uuid: [u8; 16],
        random: bool,
    ) -> io::Result<GroundItem> {
        self.spawn(
            Source::PluginPlayer(Thrower {
                uuid,
                pos: pose.pos,
                eye_height: f64::from(0.3_f32),
                rotation: pose.rotation,
            }, random),
            item,
        )
    }

    pub(super) fn apply_plugin_drop(
        &self,
        drop: &mut GroundItem,
        edits: &crate::nbt::Compound,
    ) -> io::Result<()> {
        if let Some(crate::nbt::Tag::Compound(stack)) = edits.get("Item") {
            drop.replace_stack(Some(Item::parse(stack)?), &self.registry)?;
        }
        if let Some(crate::nbt::Tag::Short(delay)) = edits.get("PickupDelay") {
            drop.set_pickup_delay(*delay);
        }
        if let Some(crate::nbt::Tag::List(values)) = edits.get("Motion") {
            use crate::nbt::Tag;
            let [Tag::Double(x), Tag::Double(y), Tag::Double(z)] = values.as_slice() else {
                return Err(invalid("invalid plugin drop motion"));
            };
            drop.set_drop_motion([*x, *y, *z].map(f64::from_bits))?;
        }
        Ok(())
    }

    pub(super) fn publish_plugin_drop(&self, drop: GroundItem) -> i32 {
        let id = drop.id();
        self.state.lock().unwrap().add_item(drop);
        id
    }

    pub(super) fn item_event_view(&self, item: &GroundItem) -> Box<GroundItem> {
        Box::new(item.for_event(self.dimension))
    }

    /// Inventory overflow has the same event as a hand throw but no
    /// Thrower tag. A veto or invalid replacement leaves the caller's
    /// staged inventory and block entity untouched.
    pub(super) fn control_drop(
        &self,
        id: i32,
        drop: &mut GroundItem,
        controls: Option<PlayerControls>,
        thrown_from_hand: bool,
    ) -> ControlReply {
        if !thrown_from_hand {
            drop.clear_thrower();
        }
        let mut reply = controls.map_or_else(ControlReply::default, |controls| {
            controls(id, PlayerControl::DropItem(self.item_event_view(drop)))
        });
        if let Some(stack) = reply.ground_item.clone()
            && drop.replace_stack(Some(stack), &self.registry).is_err()
        {
            reply.cancelled = true;
            reply.ground_item = None;
        }
        if !reply.cancelled {
            drop.apply_pickup_edits(reply.ground_pickup);
        }
        reply
    }

    /// Stage a container take that will not fit in the player's inventory.
    /// Delivery remains the caller's responsibility so a veto, expired
    /// claim or failed block write cannot duplicate the stack.
    pub(super) fn overflow(
        &self,
        chunks: &Chunks,
        players: &PlayerEntities,
        center: ChunkPos,
        id: i32,
        (who, controls): (Thrower, Option<PlayerControls>),
        item: Item,
    ) -> io::Result<Option<Vec<GroundItem>>> {
        let mut drops = self.prepare(chunks, Source::Player(who), vec![item])?;
        if !visible(center, drops[0].chunk()) {
            return Ok(None);
        }
        let reply = self.control_drop(id, &mut drops[0], controls, false);
        players.plugin_messages(id, reply.messages);
        Ok((!reply.cancelled).then_some(drops))
    }

    pub(super) fn publish(&self, mut batch: Vec<GroundItem>) {
        self.approve_spawns(&mut batch);
        self.state.lock().unwrap().publish(batch);
    }

    /// The block owner still holds its publication fence. Match hopper
    /// pickups so a checkpoint cannot capture just the inventory debit.
    pub(super) fn dispense(&self, batch: Vec<GroundItem>) -> bool {
        self.dispense_if(batch, || true)
    }

    /// A crafter can fill a vehicle inventory and eject the remaining items
    /// in the same operation. Fence both against a ground/vehicle checkpoint.
    pub(super) fn dispense_if(
        &self,
        mut batch: Vec<GroundItem>,
        commit: impl FnOnce() -> bool,
    ) -> bool {
        self.approve_spawns(&mut batch);
        let mut state = self.state.lock().unwrap();
        if self.hoppers_paused() || !commit() {
            return false;
        }
        state.publish(batch);
        true
    }

    pub(super) fn obscures_view(
        &self,
        keys: &[ChunkPos],
        nearer: impl Fn(crate::registry::CollisionBox) -> bool,
    ) -> bool {
        let state = self.state.lock().unwrap();
        keys.iter().any(|key| {
            state
                .items
                .get(key)
                .is_some_and(|items| items.iter().any(|i| nearer(i.bounds())))
                || state
                    .orbs
                    .get(key)
                    .is_some_and(|orbs| orbs.iter().any(|o| nearer(o.bounds())))
        })
    }

    pub(super) fn hook_items(&self, center: ChunkPos) -> Vec<Arc<Vec<GroundItem>>> {
        let state = self.state.lock().unwrap();
        if state.items.is_empty() {
            return Vec::new();
        }
        grid(center)
            .filter_map(|key| state.items.get(&key).cloned())
            .collect()
    }

    pub(super) fn pull_item(&self, cell: ChunkPos, id: i32, impulse: [f64; 3]) -> bool {
        let mut state = self.state.lock().unwrap();
        let Some(list) = state.items.get_mut(&cell) else {
            return false;
        };
        let Some(index) = list
            .iter()
            .position(|item| item.id() == id && !item.is_removed())
        else {
            return false;
        };
        Arc::make_mut(list)[index].pull(impulse);
        true
    }

    pub(super) fn plate_contacts(&self, keys: &[ChunkPos], scan: &mut circuit::PlateScan<'_>) {
        let state = self.state.lock().unwrap();
        for key in keys {
            if let Some(items) = state.items.get(key) {
                for item in items.iter().filter(|i| !i.is_removed()) {
                    scan.visit(item.bounds(), false, || {
                        Some(crate::play::PlateEntity::Item(Box::new(item.clone())))
                    });
                }
            }
            if let Some(orbs) = state.orbs.get(key) {
                for orb in orbs.iter().filter(|o| !o.is_removed()) {
                    scan.visit(orb.bounds(), false, || {
                        Some(crate::play::PlateEntity::Orb(Box::new(orb.clone())))
                    });
                }
            }
        }
    }

    pub(super) fn spin_overlaps(
        &self,
        keys: &[ChunkPos],
        overlaps: impl Fn([u8; 16], crate::registry::CollisionBox) -> bool,
    ) -> bool {
        let state = self.state.lock().unwrap();
        keys.iter().any(|key| {
            state.items.get(key).is_some_and(|items| {
                items
                    .iter()
                    .any(|item| !item.is_removed() && overlaps(item.uuid(), item.bounds()))
            }) || state.orbs.get(key).is_some_and(|orbs| {
                orbs.iter()
                    .any(|orb| !orb.is_removed() && overlaps(orb.uuid(), orb.bounds()))
            })
        })
    }

    pub(super) fn intersects_crystal(
        &self,
        center: ChunkPos,
        area: crate::registry::CollisionBox,
    ) -> bool {
        let state = self.state.lock().unwrap();
        grid(center).any(|c| {
            state.items.get(&c).is_some_and(|items| {
                items
                    .iter()
                    .any(|item| area.intersects_entity(&item.bounds()))
            }) || state
                .orbs
                .get(&c)
                .is_some_and(|orbs| orbs.iter().any(|orb| area.intersects_entity(&orb.bounds())))
        })
    }

    fn snapshot<'a>(&self, area: impl Into<TrackingView<'a>>, since: u64) -> Snapshot {
        let view = area.into();
        let state = self.state.lock().unwrap();
        // Copy the published handles and sequence under one lock. Expanding
        // stacks and tags is connection work and must not stall other owners.
        let mut stacks = Vec::new();
        let mut rewards = Vec::new();
        if !state.items.is_empty() || !state.orbs.is_empty() || !state.visuals.is_empty() {
            for pos in view.grid() {
                if let Some(list) = state.items.get(&pos) {
                    stacks.push(list.clone());
                }
                if let Some(batch) = state.visuals.get(&pos).filter(|batch| batch.live()) {
                    stacks.push(batch.items.clone());
                }
                if let Some(list) = state.orbs.get(&pos) {
                    rewards.push(list.clone());
                }
            }
        }
        let sequence = state.sequence;
        let mut collected = Vec::new();
        if sequence > since {
            collected.extend(
                state
                    .collected
                    .iter()
                    .rev()
                    .take_while(|e| e.0 > since)
                    .map(|&(_, a, b, n)| (a, b, n)),
            );
            collected.reverse();
        }
        drop(state);
        Snapshot {
            items: stacks
                .iter()
                .flat_map(|v| v.iter())
                .map(|d| (d.id(), d.clone()))
                .collect(),
            orbs: rewards
                .iter()
                .flat_map(|v| v.iter())
                .map(|d| (d.id(), d.clone()))
                .collect(),
            sequence,
            collected,
        }
    }
}

impl World {
    /// Prepare a selected-hand throw on the owner, retaining the entity ID
    /// through any listener stack changes. No ground lock spans the event.
    pub(in crate::play) fn throw_controlled(
        &self,
        view: &View,
        slot: &roster::Slot,
        source: Thrower,
        stack: Item,
        controls: &PlayerControls,
    ) -> io::Result<ControlReply> {
        self.drop_player_item(view, slot, source, stack, Some(controls), true)
    }

    /// LivingEntity.drop uses the same forward motion for inventory overflow
    /// and hand throws. Only hand throws credit the player as the thrower.
    pub(in crate::play) fn drop_player_item(
        &self,
        view: &View,
        slot: &roster::Slot,
        source: Thrower,
        stack: Item,
        controls: Option<&PlayerControls>,
        thrown_from_hand: bool,
    ) -> io::Result<ControlReply> {
        if source.uuid != slot.profile_id {
            return Err(invalid("drop source does not match player"));
        }
        let controls = controls.cloned();
        let id = slot.id;
        let center = view.center;
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            let mut batch = ground.prepare(chunks, Source::Player(source), vec![stack])?;
            if !visible(center, batch[0].chunk()) {
                return Err(invalid("drop outside player view"));
            }
            let mut reply = ground.control_drop(id, &mut batch[0], controls, thrown_from_hand);
            if !reply.cancelled && !ground.allow_spawn(&batch[0]) {
                reply.cancelled = true;
            }
            claim.commit(|| {
                if !reply.cancelled {
                    ground.state.lock().unwrap().publish(batch);
                }
                Ok(reply)
            })
        })
    }

    pub(in crate::play) fn install_ground(
        &self,
        root: &Path,
        registry: Arc<RegistrySnapshot>,
        settings: DropSettings,
        orb_settings: OrbSettings,
    ) -> io::Result<()> {
        let mut store = Ground::new(root, registry, settings, orb_settings);
        store.simulation = Arc::downgrade(&self.mobs);
        store.dimension = self.dimension();
        store.moisture_change_events = self.moisture_change_events.clone();
        store.sponge_absorb_events = self.sponge_absorb_events.clone();
        store.item_lifecycle_events = self.item_lifecycle_events.clone();
        store.orb_merge_events = self.paper_events.orb_merge.clone();
        store.entity_notice_events = self.entity_notice_events.clone();
        store.reload = self.reload.clone();
        store.barrel_rows = self.barrel_rows;
        store.in_place_java = self.in_place_java();
        // Only the native item simulation can materialize deferred loot.
        if !self.save.is_copy() {
            store.treasure = Some(self.treasure.clone());
        }
        // In-place Java worlds use the entity regions as their ground store.
        // Replaying a legacy file on each open could reintroduce saved drops.
        if !store.in_place_java {
            store.load_legacy(&self.save)?;
        }
        if self.save.is_copy() {
            store.copied = Some(copied::Copied::load(&self.save, &mut store)?);
        } else {
            // Pending support checks may have been restored before the first editor connected.
            self.sign_seams.install(self);
        }
        self.ground
            .set(store)
            .map_err(|_| invalid("ground items already installed"))
    }

    /// A hopper must not consume a ground stack between the entity and
    /// chunk snapshots. Pickups check this counter under the entity lock.
    /// A pickup already holding that lock completes before capture().
    pub(in crate::play) fn save_ground_and_chunks(&self, pearls: PearlSave) -> io::Result<()> {
        self.save_dragon()?;
        let ground = self.ground.get().unwrap();
        let _checkpoint = ground.checkpoint.lock().unwrap();
        struct Paused<'a>(&'a AtomicU32);
        impl Drop for Paused<'_> {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::Release);
            }
        }
        ground.pause_hoppers.fetch_add(1, Ordering::AcqRel);
        let _paused = Paused(&ground.pause_hoppers);
        // Drain any pickup which had already passed the pause check.
        ground.state.lock().unwrap().checkpoint_merges.clear();
        if ground.copied.is_some() {
            self.save_ground_selected(pearls)?;
            self.save_chunks()?;
        } else {
            self.save_chunks()?;
            self.save_ground_selected(pearls)?;
        }
        self.save.flush_poi()
    }

    #[cfg(test)]
    pub(in crate::play) fn save_ground(&self) -> io::Result<()> {
        self.save_ground_and_chunks(PearlSave::All)
    }

    /// Connection workers have paused or drained. Region owners may still
    /// be ticking. Retain immutable vectors and release the lock before
    /// converting, sorting or writing any of the entities.
    fn save_ground_selected(&self, pearls: PearlSave) -> io::Result<()> {
        self.save_spike_crystals()?;
        let ground = self.ground.get().unwrap();
        if let Some(copied) = &ground.copied {
            return copied.save(&self.save, ground, |pos| self.ensure_java_mob_terrain(pos));
        }
        // Only replay merges that follow this exact snapshot. A partial
        // merge completed during the terrain write is already represented.
        let capture = || {
            let mut state = ground.state.lock().unwrap();
            state.checkpoint_merges.clear();
            Ground::capture_locked(&state)
        };
        let snapshot = match self.mobs.get() {
            Some(mobs) => {
                mobs.save_placed_crystals(self.save.root())?;
                mobs.checkpoint(&self.save, pearls, capture)?
            }
            None => capture(),
        };
        let mut list = Vec::new();
        let mut durable = DurableItems::default();
        snapshot.encode(None, |_, uuid, fields| {
            if let Some(Tag::Compound(item)) = fields.get("Item")
                && let Some(Tag::Int(count)) = item.get("count")
            {
                durable.record(uuid, *count as u8);
            }
            list.push(Tag::Compound(fields));
            Ok(())
        })?;
        let exists = match crate::level::open_regular(&ground.path, false) {
            Ok(_) => true,
            Err(e) if e.kind() == io::ErrorKind::NotFound => false,
            Err(e) => return Err(e),
        };
        if list.is_empty() && !exists {
            return Ok(());
        }
        // Advance the epoch in the very same rename as the new ground
        // snapshot. Old column receipts are now inert, even after a crash
        // before the next index replacement.
        let epoch = ground
            .pickup_epoch()
            .checked_add(1)
            .ok_or_else(|| invalid("hopper epoch overflow"))?;
        let root = [
            ("DataVersion", Tag::Int(crate::chunk::DATA_VERSION)),
            ("Format", Tag::String(FORMAT.into())),
            ("PickupEpoch", Tag::Long(epoch)),
            ("Entities", Tag::List(list)),
        ]
        .into_iter()
        .collect();
        let bytes = nbt::encode_gzip_save(&root)?;
        let directory = ground.path.parent().unwrap();
        let mut stage = tempfile::NamedTempFile::new_in(directory)?;
        stage.write_all(&bytes)?;
        stage.as_file().sync_all()?;
        let mut indexed = ground.pickup_columns.lock().unwrap();
        if exists {
            stage.persist(&ground.path)?;
        } else {
            stage.persist_noclobber(&ground.path)?;
        }
        ground.pickup_epoch.store(epoch, Ordering::Release);
        indexed.clear();
        drop(indexed);
        {
            let mut state = ground.state.lock().unwrap();
            for change in state.checkpoint_merges.drain(..) {
                durable.merge(change);
            }
            state.durable_items = durable;
        }
        #[cfg(unix)]
        std::fs::File::open(directory)?.sync_all()?;
        Ok(())
    }

    pub(in crate::play) fn drops<'a>(
        &self,
        area: impl Into<TrackingView<'a>>,
        since: u64,
    ) -> Snapshot {
        self.ground.get().unwrap().snapshot(area, since)
    }

    /// Prepare while the view pins the destination. Publish on the same
    /// connection after the menu's owner accepts its staged edit.
    pub(in crate::play) fn prepare_menu_drops(
        &self,
        view: &View,
        slot: &roster::Slot,
        source: Thrower,
        items: Vec<Item>,
    ) -> io::Result<PreparedMenuDrops<'_>> {
        if source.uuid != slot.profile_id {
            return Err(invalid("drop source does not match player"));
        }
        let center = view.center;
        let batch = self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            let batch = ground.prepare(chunks, Source::Player(source), items)?;
            if batch.iter().any(|drop| !visible(center, drop.chunk())) {
                return Err(invalid("drop outside player view"));
            }
            claim.respond(batch)
        })?;
        Ok(PreparedMenuDrops {
            ground: self.ground.get().expect("ground installed"),
            batch,
        })
    }

    pub(in crate::play) fn drop_stacks(
        &self,
        view: &View,
        slot: Option<&roster::Slot>,
        source: Source,
        items: Vec<Item>,
    ) -> io::Result<()> {
        self.drop_stacks_if(view, slot, source, items, || true)
            .map(|_| ())
    }

    /// Approve a staged batch on the owner after all fallible checks.
    /// The approval must never wait for another owner or perform I/O.
    /// A closed delivery rejects the whole batch before running approval.
    pub(in crate::play) fn drop_stacks_if(
        &self,
        view: &View,
        slot: Option<&roster::Slot>,
        source: Source,
        items: Vec<Item>,
        before_commit: impl FnOnce() -> bool + Send + 'static,
    ) -> io::Result<bool> {
        if items.is_empty() {
            return Ok(before_commit());
        }
        self.commit_drops(
            view,
            slot,
            source,
            give::Request::Real(items),
            before_commit,
        )
    }

    fn commit_drops(
        &self,
        view: &View,
        slot: Option<&roster::Slot>,
        source: Source,
        items: give::Request,
        before_commit: impl FnOnce() -> bool + Send + 'static,
    ) -> io::Result<bool> {
        if let Source::Player(player) | Source::Give(player) | Source::PlayerDeath(player) = &source
            && slot.is_none_or(|s| s.profile_id != player.uuid)
        {
            return Err(invalid("drop source does not match player"));
        }
        let center = view.center;
        let window = Arc::downgrade(&view.window);
        self.ground_call(view, slot, move |ground, chunks, claim| {
            let (mut batch, visuals) = items.prepare(ground, chunks, source, center)?;
            if batch.iter().any(|drop| !visible(center, drop.chunk())) {
                return Err(invalid("drop outside player view"));
            }
            ground.approve_spawns(&mut batch);
            claim.commit(|| {
                if !before_commit() {
                    return Ok(false);
                }
                let mut state = ground.state.lock().unwrap();
                state.publish(batch);
                state.show(center, window, visuals);
                Ok(true)
            })
        })
    }
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn gameplay_item_spawn_and_despawn_vetoes_preserve_stacks() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let mut ground = Ground::new(dir.path(), registry, Default::default(), Default::default());
    ground.item_lifecycle_events = Some(Arc::new(|actor, event| {
        if event == ItemLifecycle::Spawn {
            assert_eq!(
                spawning(actor.world, actor.id).unwrap().item.unwrap().count,
                3
            );
        }
        false
    }));
    let mut source = ground.spawn(Source::Block([40, 64, 40]), Item::new("stick", 3)?)?;
    assert!(!ground.allow_spawn(&source));
    assert!(spawning(ground.dimension, source.id()).is_none());
    let settings = ground.drop_rules();
    source.set_age(settings.despawn_rate - 1);
    let mut item = source.clone();
    assert!(item.inactive_tick(&settings));
    ground.review_despawn(&source, &mut item, settings.despawn_rate)?;
    assert_eq!(item.item(), source.item());
    assert_eq!(item.age(), 0);
    Ok(())
}

#[test]
fn plugin_drop_discarded_during_spawn_retains_identity_without_publication() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let mut ground = Ground::new(dir.path(), registry, Default::default(), Default::default());
    let drop = ground.prepare_plugin_drop([40.5, 64., 40.5], Item::new("stone", 3)?, true)?;
    assert_eq!(drop.pickup_delay(), 10);
    assert!(drop.chunk() == ChunkPos::new(2, 2));
    let id = drop.id();
    let uuid = drop.uuid();
    let pos = drop.pos();
    ground.item_lifecycle_events = Some(Arc::new(move |actor, event| {
        assert_eq!(event, ItemLifecycle::Spawn);
        assert_eq!(actor.id, id);
        let preview = spawning(actor.world, id).unwrap();
        assert_eq!(preview.uuid, uuid);
        assert_eq!(preview.pose.pos, pos);
        assert_eq!(preview.item.unwrap().count, 3);
        assert_eq!(discard_spawning(actor.world, id + 1), None);
        assert_eq!(discard_spawning(actor.world, id), Some(true));
        assert_eq!(discard_spawning(actor.world, id), Some(false));
        true
    }));
    assert!(!ground.allow_spawn(&drop));
    assert!(spawning(ground.dimension, id).is_none());
    assert!(!ground.has_identity(uuid));
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn gameplay_item_merge_veto_leaves_both_candidates() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let mut ground = Ground::new(dir.path(), registry, Default::default(), Default::default());
    let spawn = |count| {
        ground.spawn(
            Source::Plugin([40., 65., 40.], false),
            Item::new("stone", count)?,
        )
    };
    let mut items = [(spawn(1)?, true), (spawn(3)?, false)];
    let source = items[0].0.id();
    let target = items[1].0.id();
    let original = items.clone();
    let mut removed = Vec::new();
    for allow in [false, true] {
        ground.item_lifecycle_events = Some(Arc::new(move |actor, event| {
            assert_eq!(actor.id, source);
            assert_eq!(event, ItemLifecycle::Merge { target });
            allow
        }));
        ground.merge_items(
            &mut items,
            &ground.drop_rules(),
            |_| None,
            &mut removed,
            &mut Vec::new(),
        )?;
        if !allow {
            assert_eq!(items, original);
            assert!(removed.is_empty());
        }
    }
    assert_eq!(removed, [source]);
    assert_eq!(items[1].0.item().unwrap().count, 4);
    Ok(())
}

#[test]
fn ground_initialized_drop_publishes_only_approved_stack_and_identity() -> io::Result<()> {
    use crate::play::CENTER;

    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(root.path(), TickRate::default())?;
    world.registry = Some(registry.clone());
    world.install_ground(
        root.path(),
        registry,
        Default::default(),
        Default::default(),
    )?;
    let (_view, _) = world.watch(CENTER)?;
    let access = world.access();
    roster::Slot::on_region(&world.live, CENTER, move || {
        let pose = EntityPose {
            pos: [40.5, 94., 40.5],
            ..Default::default()
        };
        for verdict in [-1, 0, 1] {
            let mut identity = None;
            let result =
                access.plugin_drop_initialized(pose, Item::new("stone", 3).unwrap(), |draft, _| {
                    assert!(draft.id > 0);
                    assert!(access.plugin_entities(draft.id).is_empty());
                    assert_eq!(draft.item.as_ref().unwrap().count, 3);
                    identity = Some((draft.id, draft.uuid));
                    match verdict {
                        -1 => Err(invalid("initializer failed")),
                        0 => Ok(None),
                        _ => {
                            let mut edits = crate::nbt::Compound::new();
                            edits.insert("Item", Item::new("dirt", 2)?.compound(None));
                            Ok(Some(edits))
                        }
                    }
                });
            let (id, uuid) = identity.unwrap();
            let views = access.plugin_entities(id);
            match verdict {
                -1 => assert_eq!(result, Err(PluginBlockError::Unavailable)),
                0 => assert_eq!(result, Ok(0)),
                _ => {
                    assert_eq!(result, Ok(id));
                    assert_eq!(views[0].uuid, uuid);
                    assert_eq!(views[0].item, Some(Item::new("dirt", 2).unwrap()));
                }
            }
            assert_eq!(views.len(), usize::from(verdict == 1));
        }
    })?;
    executor.shutdown().unwrap();
    Ok(())
}
