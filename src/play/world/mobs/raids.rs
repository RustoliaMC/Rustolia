//! Raid state is shared per dimension. Only the region owning the eight
//! chunk buffer around a center may advance it or add an omen. Snapshots
//! keep the registry lock out of block reads and plugin callbacks.
use super::*;
use crate::commands::RaidResult;
use crate::datapack::DataPackOverlay;
use crate::data_worldgen_loot::{Pack, Registry, definitions};
use crate::environment_attributes::{AttributeValue, Entry, EnvironmentAttributes};
use crate::level::BuiltinDimension;
use crate::mobs::RaidMember;
use crate::nbt::Tag;
use crate::play::{HitMob, RaidAction, RaidBar, RaidEvent, RaidStatus};
use crate::protocol::boss::{Color, Overlay};
use crate::random::RandomSource;
use std::collections::BTreeMap;

mod command;
mod saved;
mod tick;
mod wave;

type Pos = [i32; 3];
type Uuid = [u8; 16];
type Members = Vec<(i32, HitMob, i32, bool)>;

#[derive(Clone, Default)]
struct Appearance {
    title: Option<(String, Tag)>,
    color: Option<Color>,
    overlay: Option<Overlay>,
    flags: u8,
    hidden: bool,
    manual: bool,
    viewers: BTreeMap<i32, bool>,
}

#[derive(Clone, Default)]
struct MemberState {
    health: f32,
    outside: u8,
}

#[derive(Clone)]
struct Raid {
    bar: Appearance,
    persistent: Option<Tag>,
    id: i32,
    center: Pos,
    started: bool,
    active: bool,
    ticks: i64,
    omen: i32,
    groups: i32,
    waves: i32,
    cooldown: i32,
    post: i32,
    total: f32,
    status: RaidStatus,
    heroes: Vec<Uuid>,
    // Rebuilt from loaded raiders. These fields are not part of Raid.MAP_CODEC.
    celebration: i32,
    spawn: Option<Pos>,
    progress: f32,
    remaining: i32,
    tracked: BTreeMap<Uuid, MemberState>,
}

#[derive(Clone)]
pub(super) struct Raids {
    saved: saved::Disk,
    last_id: i32,
    raids: BTreeMap<i32, Raid>,
    // Event edits target the owner snapshot, never a stale copy from the last tick.
    callbacks: BTreeMap<i32, Raid>,
    // Only the current entity owner can detach a distant passenger or leader.
    pending_detach: BTreeMap<Uuid, i32>,
}

impl Default for Raids {
    fn default() -> Self {
        Self {
            saved: saved::Disk::default(),
            last_id: 1,
            raids: BTreeMap::new(),
            callbacks: BTreeMap::new(),
            pending_detach: BTreeMap::new(),
        }
    }
}

fn cell([x, _, z]: Pos) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}
fn dist(a: Pos, b: Pos) -> f64 {
    (0..3)
        .map(|i| (f64::from(a[i]) - f64::from(b[i])).powi(2))
        .sum()
}

impl Raids {
    fn nearest(&self, pos: Pos, live: Option<&TickWorld>) -> Option<&Raid> {
        self.raids
            .values()
            .filter(|r| {
                r.active
                    && r.status != RaidStatus::Stopped
                    && dist(r.center, pos) < 9216.
                    && live.is_none_or(|l| l.owns_teleport_area(cell(r.center)))
            })
            .min_by(|a, b| dist(a.center, pos).total_cmp(&dist(b.center, pos)))
    }
}

impl Raid {
    fn new(center: Pos, difficulty: Difficulty) -> Self {
        Self {
            bar: Appearance::default(),
            persistent: None,
            id: -1,
            center,
            started: false,
            active: true,
            ticks: 0,
            omen: 0,
            groups: 0,
            waves: match difficulty {
                Difficulty::Peaceful => 0,
                Difficulty::Easy => 3,
                Difficulty::Normal => 5,
                Difficulty::Hard => 7,
            },
            cooldown: 300,
            post: 0,
            total: 0.,
            status: RaidStatus::Ongoing,
            heroes: Vec::new(),
            celebration: 0,
            spawn: None,
            progress: 0.,
            remaining: 0,
            tracked: BTreeMap::new(),
        }
    }

    fn more_waves(&self) -> bool {
        self.groups < self.waves + i32::from(self.omen > 1)
    }

    fn members(&self, sim: &Simulation, live: &TickWorld) -> Members {
        // A wave can start ninety-eight blocks from the village. Tracking
        // range is independent of a connected player's packet view radius.
        let origin = cell(self.center);
        let groups: Vec<_> = {
            let state = sim.state.lock().unwrap();
            let mut groups: Vec<_> = state
                .by_chunk
                .iter()
                .filter(|(key, _)| key.x.abs_diff(origin.x) <= 8 && key.z.abs_diff(origin.z) <= 8)
                .map(|(_, m)| m.clone())
                .collect();
            sim.portals.snapshot(&mut groups);
            groups
        };
        let mut members = Vec::new();
        for group in groups {
            for mob in group.iter() {
                let Some(member) = mob.brain.raid else {
                    continue;
                };
                let key = mob.pose.chunk();
                if member.id == self.id
                    && mob.health > 0.
                    && key.x.abs_diff(origin.x) <= 8
                    && key.z.abs_diff(origin.z) <= 8
                    && live.owns(key)
                {
                    let snapshot = HitMob {
                        uuid: mob.uuid,
                        pose: mob.pose,
                        health: mob.health,
                        kind: mob.kind.id(),
                    };
                    members.push((mob.id, snapshot, member.wave, member.leader));
                }
            }
        }
        members
    }

    fn dispatch(
        &mut self,
        sim: &Simulation,
        chunks: &Chunks,
        raiders: Members,
        action: RaidAction,
    ) -> bool {
        let Some(handle) = &sim.raid_events else {
            return true;
        };
        let Some(owner) = sim.owner.upgrade() else {
            return false;
        };
        let Some(loaded) = chunks.get(&cell(self.center)) else {
            return false;
        };
        let chunk = loaded.chunk.read().unwrap().clone();
        sim.raids
            .lock()
            .unwrap()
            .callbacks
            .insert(self.id, self.clone());
        let allowed = handle(RaidEvent {
            id: self.id,
            center: self.center,
            started: self.started,
            active_ticks: self.ticks,
            omen: self.omen,
            groups: self.groups,
            waves: self.waves,
            health: raiders.iter().map(|(_, m, ..)| m.health).sum(),
            status: self.status,
            active: self.active,
            progress: self.progress,
            remaining: self.remaining,
            viewers: sim.players.raid_viewers(&owner, self.id),
            heroes: self.heroes.clone(),
            raiders,
            action,
            chunk,
            owner,
        });
        *self = sim
            .raids
            .lock()
            .unwrap()
            .callbacks
            .remove(&self.id)
            .unwrap();
        allowed
    }
}

const RAID_ATTRIBUTE: &str = "gameplay/can_start_raid";

fn raid_attribute(definition: &serde_json::Value) -> Option<Entry> {
    let attribute = EnvironmentAttributes::get(RAID_ATTRIBUTE).expect("registered raid attribute");
    let attributes = definition.get("attributes")?;
    let value = attributes.get(attribute.key).or_else(|| attributes.get(RAID_ATTRIBUTE))?;
    Entry::from_json(attribute, value).ok()
}

fn raid_environment_allows(
    dimension: BuiltinDimension,
    biome: Option<&str>,
    overlay: &DataPackOverlay,
) -> bool {
    static VANILLA: std::sync::LazyLock<HashMap<(&'static str, String), Entry>> =
        std::sync::LazyLock::new(|| {
            [Registry::DimensionType, Registry::Biome]
                .into_iter()
                .flat_map(|registry| {
                    definitions(Pack::Vanilla, registry).filter_map(move |definition| {
                        let definition = definition.expect("valid bundled environment data");
                        let entry = raid_attribute(&definition.value)?;
                        Some(((registry.path(), definition.key.id.to_string()), entry))
                    })
                })
                .collect()
        });

    let lookup = |registry: Registry, id: &str| {
        let id = if id.contains(':') { id.to_owned() } else { format!("minecraft:{id}") };
        match overlay.resource_json(registry.path(), &id) {
            Some(definition) => raid_attribute(definition),
            None => VANILLA.get(&(registry.path(), id)).cloned(),
        }
    };
    let attribute = EnvironmentAttributes::get(RAID_ATTRIBUTE).expect("registered raid attribute");
    let mut value = attribute.default_value();
    let dimension_type = overlay.resource_json(Registry::Dimension.path(), dimension.id())
        .and_then(|definition| definition.get("type"));
    let dimension_value = match dimension_type {
        Some(inline) if inline.is_object() => raid_attribute(inline),
        other => lookup(Registry::DimensionType, other.and_then(serde_json::Value::as_str).unwrap_or(dimension.id())),
    };
    for entry in [dimension_value, biome.and_then(|id| lookup(Registry::Biome, id))].into_iter().flatten() {
        value = entry.apply_modifier(value);
    }
    matches!(value, AttributeValue::Boolean(true))
}

impl World {
    pub(in crate::play) fn raid_bars(&self, pos: [f64; 3], player: i32) -> Vec<RaidBar> {
        let Some(sim) = self.mobs.get() else {
            return Vec::new();
        };
        let guard = sim.raids.lock().unwrap();
        let nearest = guard
            .nearest(pos.map(|x| x.floor() as i32), None)
            .map(|r| r.id);
        let mut bars = Vec::new();
        for raid in guard.raids.values() {
            if raid.visible_to(player, nearest == Some(raid.id)) {
                bars.push(raid.appearance());
            }
        }
        bars.sort_by_key(|bar| Some(bar.id) != nearest);
        bars
    }

    pub(in crate::play) fn village_omen(
        &self,
        view: &View,
        slot: &roster::Slot,
        pos: Pos,
    ) -> io::Result<bool> {
        if (self.copied() && !self.in_place_java())
            || self.ground.get().is_none()
            || self.mobs.get().is_none()
        {
            return Ok(false);
        }
        let simulation = self.mobs.clone();
        let live = self.live.clone();
        self.ground_call(view, Some(slot), move |_, chunks, claim| {
            let sim = simulation.get().unwrap();
            let key = cell(pos);
            if sim.difficulty() == Difficulty::Peaceful
                || !live.owns(key)
                || !chunks.get(&key).is_some_and(|c| sim.gameplay_editable(c))
            {
                return claim.respond(false);
            }
            let sites = village::occupied_sites(sim, chunks, pos);
            let eligible = village::is_village(&sites, pos)
                && sim
                    .raids
                    .lock()
                    .unwrap()
                    .nearest(pos, Some(&live))
                    .is_none_or(|r| r.omen < 5);
            claim.respond(eligible)
        })
    }

    pub(in crate::play) fn trigger_raid(
        &self,
        view: &View,
        slot: &roster::Slot,
        origin: Pos,
        level: i32,
    ) -> io::Result<()> {
        self.begin_raid(view, slot, origin, level, None).map(|_| ())
    }

    // A manual start still runs createOrExtendRaid, including trigger veto
    // and absorption of an existing Raid Omen, before overriding its level.
    fn begin_raid(
        &self,
        view: &View,
        slot: &roster::Slot,
        origin: Pos,
        level: i32,
        command: Option<i32>,
    ) -> io::Result<RaidResult> {
        if (self.copied() && !self.in_place_java())
            || self.ground.get().is_none()
            || self.mobs.get().is_none()
        {
            return Ok(RaidResult::Failed);
        }
        let simulation = self.mobs.clone();
        let live = self.live.clone();
        let player = slot.id;
        let profile = slot.profile_id;
        let current = view.center;
        let packs = self.primary_datapacks.get().unwrap_or(&self.datapacks).clone();
        let generator = self.save.generator_handle();
        self.ground_call(view, Some(slot), move |_, chunks, claim| {
            let sim = simulation.get().unwrap();
            if command.is_some() {
                if sim
                    .raids
                    .lock()
                    .unwrap()
                    .nearest(origin, Some(&live))
                    .is_some()
                {
                    return claim.respond(RaidResult::Already);
                }
                if sim
                    .players
                    .state(player)
                    .is_none_or(|s| s.mode == crate::properties::GameMode::Spectator)
                {
                    return claim.respond(RaidResult::Failed);
                }
            }
            if !sim.clock.rules().raids
                || !live.owns_teleport_area(current)
                || !live.owns_teleport_area(cell(origin))
            {
                return claim.respond(RaidResult::Failed);
            }
            let [x, y, z] = sim.biome_cell(origin);
            let biome = chunks.get(&cell([x, y, z])).and_then(|chunk| {
                chunk.chunk.read().unwrap().biome(x, y, z).map(|name| name.to_string_lossy())
            });
            let overlay = packs.read().unwrap().overlay.clone();
            let biome = biome.as_deref()
                .or_else(|| generator.as_ref().and_then(|generator| generator.source_biome([x, y, z])));
            if !raid_environment_allows(sim.dimension, biome, &overlay) {
                return claim.respond(RaidResult::Failed);
            }
            // Raids.createOrExtendRaid uses a sphere, not a section box.
            // The arithmetic mean is floored, including negative coordinates.
            let mut sum = [0i64; 3];
            let mut count = 0;
            for point in village::occupied_sites(sim, chunks, origin)
                .into_iter()
                .filter(|p| dist(*p, origin) <= 4096.)
            {
                for i in 0..3 {
                    sum[i] += i64::from(point[i]);
                }
                count += 1;
            }
            let center = if count == 0 {
                origin
            } else {
                sum.map(|s| s.div_euclid(count) as i32)
            };
            let key = cell(center);
            if !live.owns_teleport_area(key)
                || !chunks.get(&key).is_some_and(|c| sim.gameplay_editable(c))
            {
                return claim.respond(RaidResult::Failed);
            }
            let mut raid = sim
                .raids
                .lock()
                .unwrap()
                .nearest(center, Some(&live))
                .cloned()
                .unwrap_or_else(|| Raid::new(center, sim.difficulty()));
            let absorb = !raid.started || (raid.status == RaidStatus::Ongoing && raid.omen < 5);
            if !absorb && command.is_none() {
                return claim.respond(RaidResult::Failed);
            }
            // Reserve the final identity before the first plugin callback.
            // A veto leaves a gap, never a handle pointing at a different raid.
            if raid.id < 0 {
                let mut all = sim.raids.lock().unwrap();
                all.last_id = all
                    .last_id
                    .checked_add(1)
                    .ok_or_else(|| invalid("raid id space exhausted"))?;
                raid.id = all.last_id;
            }
            let first = absorb && level > 0 && raid.groups == 0;
            raid.omen = command.unwrap_or_else(|| raid.omen.saturating_add(level).clamp(0, 5));
            if absorb
                && !raid.dispatch(
                    sim,
                    chunks,
                    raid.members(sim, &live),
                    RaidAction::Trigger(player),
                )
            {
                return claim.respond(RaidResult::Vetoed);
            }
            claim.commit(|| {
                let mut all = sim.raids.lock().unwrap();
                all.raids.insert(raid.id, raid);
                Ok(RaidResult::Started)
            })?;
            if first {
                sim.players.raid_trigger(profile);
            }
            Ok(())
        })
    }
}

impl Simulation {
    pub(super) fn nearby_raid(&self, pos: Pos) -> Option<(RaidStatus, bool)> {
        let owner = self.owner.upgrade()?;
        let all = self.raids.lock().unwrap();
        let raid = all.nearest(pos, Some(&owner))?;
        Some((
            raid.status,
            raid.groups > 0 && !(raid.remaining == 0 && raid.cooldown > 0),
        ))
    }

    pub(super) fn raid_destination(&self, member: RaidMember) -> Option<(Pos, bool)> {
        let all = self.raids.lock().unwrap();
        let raid = all.raids.get(&member.id)?;
        match raid.status {
            RaidStatus::Ongoing | RaidStatus::Loss if raid.active => {
                Some((raid.center, raid.status == RaidStatus::Loss))
            }
            _ => None,
        }
    }

    pub(super) fn raid_credit(&self, member: RaidMember, uuid: Uuid) {
        if member.leader {
            self.players.raid_captain(uuid);
        }
        if let Some(raid) = self.raids.lock().unwrap().raids.get_mut(&member.id)
            && raid.status == RaidStatus::Ongoing
            && !raid.heroes.contains(&uuid)
        {
            raid.heroes.push(uuid);
        }
    }
}

impl Raid {
    fn appearance(&self) -> RaidBar {
        RaidBar {
            id: self.id,
            progress: self.progress,
            remaining: self.remaining,
            status: self.status,
            name: self.bar.title.as_ref().map(|(_, tag)| tag.clone()),
            color: self.bar.color.unwrap_or(Color::Red),
            overlay: self.bar.overlay.unwrap_or(Overlay::Notched10),
            flags: self.bar.flags,
        }
    }

    fn visible_to(&self, player: i32, nearest: bool) -> bool {
        self.active
            && self.status != RaidStatus::Stopped
            && !self.bar.hidden
            && self
                .bar
                .viewers
                .get(&player)
                .copied()
                .unwrap_or(nearest && !self.bar.manual)
    }

    fn edit(&mut self, data: &[u8]) -> Option<()> {
        let (&op, data) = data.split_first()?;
        let int = || Some(i32::from_be_bytes(data.try_into().ok()?));
        match op {
            0 => self.omen = int().filter(|level| (0..=5).contains(level))?,
            1 => self.waves = int().filter(|n| (1..=7).contains(n) && *n >= self.groups)?,
            2 => {
                let (length, body) = data.split_at_checked(4)?;
                let (title, tag) =
                    body.split_at_checked(u32::from_be_bytes(length.try_into().ok()?) as usize)?;
                let tag = crate::nbt::read_network(tag, Default::default()).ok()?;
                if !matches!(tag, Tag::String(_) | Tag::Compound(_) | Tag::List(_)) {
                    return None;
                }
                self.bar.title = Some((std::str::from_utf8(title).ok()?.to_owned(), tag));
            }
            3 => {
                self.progress =
                    Some(f32::from_bits(int()? as u32)).filter(|v| (0.0..=1.0).contains(v))?
            }
            4 => self.bar.color = Some(*Color::ALL.get(int()? as usize)?),
            5 => self.bar.overlay = Some(*Overlay::ALL.get(int()? as usize)?),
            6 => self.bar.flags = u8::try_from(int()?).ok().filter(|v| *v < 8)?,
            7 => self.bar.hidden = int().filter(|n| matches!(n, 0 | 1))? == 0,
            8 | 9 => {
                self.bar
                    .viewers
                    .insert(int().filter(|id| *id > 0)?, op == 8);
            }
            10 if data.is_empty() => {
                self.bar.viewers.clear();
                self.bar.manual = true;
            }
            11 => {
                let tag = crate::nbt::read_network(data, Default::default()).ok()?;
                if !matches!(tag, Tag::Compound(_)) {
                    return None;
                }
                self.persistent = Some(tag);
            }
            _ => return None,
        }
        Some(())
    }
}

impl WorldAccess {
    /// World-local registry, including a not-yet-committed trigger on its owner.
    pub fn raid_registry(&self) -> Vec<(i32, Pos, bool)> {
        let Some(mobs) = self.mobs.upgrade() else {
            return Vec::new();
        };
        let Some(sim) = mobs.get() else {
            return Vec::new();
        };
        let all = sim.raids.lock().unwrap();
        let mut index = BTreeMap::new();
        for raid in all.raids.values().chain(
            all.callbacks
                .values()
                .filter(|r| self.live.owns(cell(r.center))),
        ) {
            if raid.status != RaidStatus::Stopped {
                index.insert(raid.id, (raid.id, raid.center, raid.active));
            }
        }
        index.into_values().collect()
    }

    pub fn edit_raid(&self, id: i32, data: &[u8]) -> Option<()> {
        let mobs = self.mobs.upgrade()?;
        let mut all = mobs.get()?.raids.lock().ok()?;
        let Raids {
            raids, callbacks, ..
        } = &mut *all;
        let raid = callbacks.get_mut(&id).or_else(|| raids.get_mut(&id))?;
        if !self.live.owns(cell(raid.center)) || raid.status == RaidStatus::Stopped {
            return None;
        }
        raid.edit(data)
    }

    pub fn raid_snapshot(&self, id: i32) -> Option<(Vec<u8>, Members)> {
        let mobs = self.mobs.upgrade()?;
        let sim = mobs.get()?;
        let raid = {
            let all = sim.raids.lock().ok()?;
            all.callbacks
                .get(&id)
                .or_else(|| all.raids.get(&id))?
                .clone()
        };
        if !self.live.owns(cell(raid.center)) || raid.status == RaidStatus::Stopped {
            return None;
        }
        let members = raid.members(sim, &self.live);
        let health: f32 = members.iter().map(|(_, m, ..)| m.health).sum();
        let mut viewers = sim.players.raid_viewers(&self.live, raid.id);
        viewers.retain(|player| !raid.bar.manual && !raid.bar.viewers.contains_key(player));
        viewers.extend(
            raid.bar
                .viewers
                .iter()
                .filter_map(|(&id, &show)| show.then_some(id)),
        );
        let mut data = Vec::new();
        data.push(u8::from(raid.started));
        data.extend(raid.ticks.to_be_bytes());
        for value in [raid.omen, raid.groups, raid.waves] {
            data.extend(value.to_be_bytes());
        }
        data.extend(health.to_be_bytes());
        data.push(raid.status as u8);
        data.push(u8::from(raid.active && !raid.bar.hidden));
        data.extend(raid.progress.to_be_bytes());
        data.extend(raid.remaining.to_be_bytes());
        data.extend([
            raid.bar.color.unwrap_or(Color::Red) as u8,
            raid.bar.overlay.unwrap_or(Overlay::Notched10) as u8,
            raid.bar.flags,
        ]);
        if let Some((title, _)) = raid.bar.title {
            data.extend(i32::try_from(title.len()).ok()?.to_be_bytes());
            data.extend(title.as_bytes());
        } else {
            data.extend((-1i32).to_be_bytes());
        }
        data.extend(u16::try_from(viewers.len()).ok()?.to_be_bytes());
        for viewer in viewers {
            data.extend(viewer.to_be_bytes());
        }
        data.extend(u16::try_from(raid.heroes.len()).ok()?.to_be_bytes());
        for uuid in raid.heroes {
            data.extend(uuid);
        }
        let pdc = match raid.persistent {
            Some(tag) => crate::nbt::write_network(&tag).ok()?,
            None => vec![10, 0],
        };
        data.extend(u32::try_from(pdc.len()).ok()?.to_be_bytes());
        data.extend(pdc);
        Some((data, members))
    }
}

#[cfg(test)]
mod plugin_tests {
    use super::*;

    #[test]
    fn raid_edits_validate_against_spawned_groups_and_drive_native_bar() {
        let mut raid = Raid::new([1, 64, 1], Difficulty::Normal);
        raid.groups = 2;
        let mut edit = |op, value: i32| {
            let mut data = vec![op];
            data.extend(value.to_be_bytes());
            raid.edit(&data).is_some()
        };
        assert!(!edit(0, 6) && !edit(1, 1) && !edit(1, 8));
        assert!(edit(0, 3) && edit(1, 4));
        assert!(edit(3, 0.25f32.to_bits() as i32) && !edit(3, -1));
        assert!(edit(4, 1) && edit(5, 4) && edit(6, 5) && edit(8, 42));
        assert_eq!((raid.omen, raid.waves), (3, 4));
        let bar = raid.appearance();
        assert_eq!(
            (bar.color, bar.overlay, bar.progress, bar.flags),
            (Color::Blue, Overlay::Notched20, 0.25, 5)
        );
        assert!(raid.visible_to(42, false));
        raid.edit(&[10]).unwrap();
        assert!(!raid.visible_to(42, true));
        raid.groups = 4;
        assert!(raid.more_waves());
        raid.groups = 5;
        assert!(!raid.more_waves());
    }
}


#[test]
fn raid_environment_applies_dimension_and_origin_biome_attributes() -> io::Result<()> {
    let vanilla = DataPackOverlay::default();
    assert!(raid_environment_allows(BuiltinDimension::Overworld, Some("minecraft:plains"), &vanilla));
    assert!(raid_environment_allows(BuiltinDimension::End, Some("minecraft:the_end"), &vanilla));
    assert!(!raid_environment_allows(BuiltinDimension::Nether, Some("minecraft:nether_wastes"), &vanilla));

    let root = tempfile::tempdir()?;
    let pack = root.path().join("datapacks/raid-rules");
    let biomes = pack.join("data/minecraft/worldgen/biome");
    std::fs::create_dir_all(&biomes)?;
    std::fs::write(pack.join("pack.mcmeta"),
        r#"{"pack":{"description":"Raid rule test","min_format":[121,0],"max_format":[121,1]}}"#)?;
    std::fs::write(biomes.join("the_end.json"),
        r#"{"attributes":{"minecraft:gameplay/can_start_raid":false}}"#)?;
    let loaded = DataPackOverlay::discover(root.path(), &[], &[])?;
    assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
    assert!(!raid_environment_allows(BuiltinDimension::End, Some("minecraft:the_end"), &loaded.overlay));
    assert!(raid_environment_allows(BuiltinDimension::End, Some("minecraft:end_highlands"), &loaded.overlay));
    Ok(())
}
