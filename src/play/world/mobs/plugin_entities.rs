use super::*;
use crate::auxiliary::{EventData, EntityTags};
use crate::mobs::Leash;
use crate::player_data::Item;

pub(super) fn decode_custom_name(tag: &crate::nbt::Tag) -> io::Result<(String, crate::nbt::Tag)> {
    use crate::{chat::ComponentSerialization, nbt::Tag};

    let component = ComponentSerialization::from_nbt(tag).map_err(io::Error::other)?;
    let encoded = ComponentSerialization::to_nbt(&component).map_err(io::Error::other)?;
    let encoded = match encoded {
        Tag::String(ref name) if !crate::anvil::valid_name(name) => {
            Tag::Compound([("text", encoded)].into_iter().collect())
        }
        tag => tag,
    };
    if crate::nbt::write_network(&encoded)
        .map_err(io::Error::other)?
        .len()
        > 16383
    {
        return Err(invalid("entity name exceeds bridge limit"));
    }
    Ok((component.get_string(), encoded))
}

pub(super) fn name_tag(
    plain: Option<&str>,
    rich: &Option<(String, crate::nbt::Tag)>,
) -> Option<crate::nbt::Tag> {
    let plain = plain?;
    Some(match rich {
        Some((original, tag)) if original == plain => tag.clone(),
        _ => crate::nbt::Tag::String(plain.into()),
    })
}

pub(in crate::play::world) enum Group {
    Mob,
    Stand,
    Boat,
    Shot,
    Lightning,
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

fn relocate<T: Default, E>(
    groups: &mut HashMap<ChunkPos, T>,
    source: ChunkPos,
    target: ChunkPos,
    entries: impl Fn(&mut T) -> &mut Vec<E>,
    mut move_entity: impl FnMut(&mut E) -> bool,
) -> bool {
    let Some(group) = groups.get_mut(&source).map(&entries) else {
        return false;
    };
    let Some(index) = group.iter_mut().position(&mut move_entity) else {
        return false;
    };
    if source != target {
        let entity = group.remove(index);
        if group.is_empty() {
            groups.remove(&source);
        }
        entries(groups.entry(target).or_default()).push(entity);
    }
    true
}

#[derive(Clone, Copy)]
struct ChunkRange {
    min: ChunkPos,
    max: ChunkPos,
}

impl ChunkRange {
    fn around(min: [f64; 3], max: [f64; 3], margin: f64) -> Self {
        let chunk = |v: f64| (v.floor() as i32) >> 4;
        Self {
            min: ChunkPos::new(chunk(min[0] - margin), chunk(min[2] - margin)),
            max: ChunkPos::new(chunk(max[0] + margin), chunk(max[2] + margin)),
        }
    }

    fn contains(self, pos: ChunkPos) -> bool {
        (self.min.x..=self.max.x).contains(&pos.x) && (self.min.z..=self.max.z).contains(&pos.z)
    }

    fn expanded(self, chunks: i32) -> Self {
        Self {
            min: ChunkPos::new(
                self.min.x.saturating_sub(chunks),
                self.min.z.saturating_sub(chunks),
            ),
            max: ChunkPos::new(
                self.max.x.saturating_add(chunks),
                self.max.z.saturating_add(chunks),
            ),
        }
    }

    fn count(self) -> u64 {
        let width = u64::from(self.max.x.abs_diff(self.min.x)) + 1;
        let depth = u64::from(self.max.z.abs_diff(self.min.z)) + 1;
        width.saturating_mul(depth)
    }

    fn chunks(self) -> impl Iterator<Item = ChunkPos> {
        (self.min.z..=self.max.z)
            .flat_map(move |z| (self.min.x..=self.max.x).map(move |x| ChunkPos::new(x, z)))
    }
}

fn visit_groups<T>(
    groups: &HashMap<ChunkPos, T>,
    range: Option<ChunkRange>,
    mut visit: impl FnMut(&T),
) {
    match range {
        // For huge boxes, visit only the resident keys inside the query.
        Some(range) if range.count() <= groups.capacity().max(1) as u64 => {
            range
                .chunks()
                .filter_map(|key| groups.get(&key))
                .for_each(visit);
        }
        Some(range) => {
            for (&key, group) in groups {
                if range.contains(key) {
                    visit(group);
                }
            }
        }
        None => groups.values().for_each(visit),
    }
}

#[derive(Clone, Copy)]
enum ViewQuery {
    Id(i32),
    Chunk(ChunkPos),
    Box(crate::registry::CollisionBox),
}

impl ViewQuery {
    fn chunks(self) -> Option<ChunkRange> {
        match self {
            Self::Id(_) => None,
            Self::Chunk(chunk) => Some(ChunkRange {
                min: chunk,
                max: chunk,
            }),
            // Entities centered outside the box can still overlap it.
            Self::Box(area) => Some(ChunkRange::around(area.min, area.max, 16.)),
        }
    }

    fn wants(self, id: i32, pose: EntityPose) -> bool {
        match self {
            Self::Id(wanted) => wanted == 0 || wanted == id,
            Self::Chunk(chunk) => pose.chunk() == chunk,
            Self::Box(_) => true,
        }
    }

    fn matches(self, view: &PluginEntityView) -> bool {
        self.wants(view.id, view.pose)
            && match self {
                Self::Box(area) => area.intersects_entity(&view.bounds),
                _ => true,
            }
    }

    fn push(self, views: &mut Vec<PluginEntityView>, view: PluginEntityView) {
        if self.matches(&view) {
            views.push(view);
        }
    }
}

impl Simulation {
    pub(in crate::play::world) fn plugin_persistent_data(
        &self,
        live: &TickWorld,
        id: i32,
        replacement: Option<crate::nbt::Compound>,
    ) -> Result<crate::nbt::Compound, PluginBlockError> {
        use PluginBlockError::{Unavailable, WrongOwner};

        let writing = replacement.is_some();
        let apply = |key, data: &mut crate::auxiliary::PersistentData| {
            if let Some(replacement) = replacement {
                if !live.owns(key) {
                    return Err(WrongOwner);
                }
                data.replace(replacement);
                Ok(crate::nbt::Compound::new())
            } else {
                Ok(data.snapshot())
            }
        };
        // A synchronous event may already hold a simulation lock.
        if let Ok(mut state) = self.state.try_lock() {
            for (&key, group) in &mut state.by_chunk {
                if let Some(index) = group.iter().position(|mob| mob.id == id && mob.health > 0.) {
                    if !writing {
                        return Ok(group[index].persistent_data.snapshot());
                    }
                    if !live.owns(key) {
                        return Err(WrongOwner);
                    }
                    return apply(key, &mut Arc::make_mut(group)[index].persistent_data);
                }
            }
        }
        if let Ok(mut stands) = self.stands.try_lock() {
            for (&key, group) in &mut *stands {
                if let Some(stand) = group
                    .iter_mut()
                    .find(|stand| stand.id == id && stand.health > 0.)
                {
                    return apply(key, &mut stand.persistent_data);
                }
            }
        }
        if let Ok(mut boats) = self.boats.try_lock() {
            for (&key, group) in &mut *boats {
                if let Some(boat) = group.iter_mut().find(|boat| boat.id == id) {
                    return apply(key, &mut boat.persistent_data);
                }
            }
        }
        Err(Unavailable)
    }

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
        if let Some(key) = locate(&self.shots.lock().unwrap(), |group| {
            group.iter().any(|flight| flight.shot.id == id)
        }) {
            return Some((key, Group::Shot));
        }
        self.lightning
            .lock()
            .unwrap()
            .values()
            .find(|bolt| bolt.source.0 == id && bolt.cell.strong_count() != 0)
            .map(|bolt| (bolt.source.2.chunk(), Group::Lightning))
    }

    pub(in crate::play::world) fn plugin_views(&self, id: i32, views: &mut Vec<PluginEntityView>) {
        self.collect_plugin_views(ViewQuery::Id(id), views);
    }

    pub(in crate::play::world) fn plugin_views_in_chunk(
        &self,
        chunk: ChunkPos,
        views: &mut Vec<PluginEntityView>,
    ) {
        self.collect_plugin_views(ViewQuery::Chunk(chunk), views);
    }

    pub(in crate::play::world) fn plugin_views_in_box(
        &self,
        min: [f64; 3],
        max: [f64; 3],
        views: &mut Vec<PluginEntityView>,
    ) {
        self.collect_plugin_views(
            ViewQuery::Box(crate::registry::CollisionBox { min, max }),
            views,
        );
    }

    fn collect_plugin_views(&self, query: ViewQuery, views: &mut Vec<PluginEntityView>) {
        let range = query.chunks();
        // A leash knot belongs to its post, which can be across a chunk
        // boundary from its animal or boat. Look through the leash search grid.
        let leads = range.map(|range| range.expanded(i32::from(super::super::VIEW_RADIUS)));
        // Saved slimes can reach size 128 with an attribute scale of 16.
        let mob_range = match query {
            ViewQuery::Box(area) => Some(ChunkRange::around(area.min, area.max, 533.)),
            _ => range,
        };
        let mut knots = HashMap::new();
        let mut add_mob = |mob: &Mob| {
            if mob.health <= 0. || mob.health.is_nan() {
                return;
            }
            if let Some(knot) = mob.leash.and_then(Leash::knot)
                && query.wants(
                    knot.entity,
                    EntityPose {
                        pos: knot.target().pos,
                        ..Default::default()
                    },
                )
            {
                knots.insert(knot.entity, knot);
            }
            if !query.wants(mob.id, mob.pose)
                || mob_range.is_some_and(|range| !range.contains(mob.pose.chunk()))
            {
                return;
            }
            let mut view =
                PluginEntityView::new(mob.id, mob.uuid, mob.kind.id(), mob.pose, mob.dimensions());
            if !query.matches(&view) {
                return;
            }
            view.name.clone_from(&mob.custom_name);
            view.name_component = mob.name_tag();
            view.flags = metadata_flags(
                mob.name_visible,
                mob.glowing_tag || mob.effects.get(crate::effects::Kind::Glowing).is_some(),
                mob.silent,
                mob.invulnerable,
            ) | (u8::from(mob.no_gravity) << 5)
                | (u8::from(mob.no_ai) << 6);
            view.health = Some(mob.health);
            view.max_health = Some((
                mob.max_health(),
                mob.attributes.base(
                    crate::attributes::Key::MaxHealth,
                    f64::from(mob.base_health()),
                ),
            ));
            views.push(view);
        };
        if let ViewQuery::Id(_) = query {
            let groups: Vec<_> = self
                .state
                .lock()
                .unwrap()
                .by_chunk
                .values()
                .cloned()
                .collect();
            groups
                .iter()
                .flat_map(|group| group.iter())
                .for_each(&mut add_mob);
        } else {
            let read_range = if matches!(query, ViewQuery::Box(_)) {
                mob_range
            } else {
                leads
            };
            visit_groups(&self.state.lock().unwrap().by_chunk, read_range, |group| {
                group.iter().for_each(&mut add_mob);
            });
        }
        visit_groups(&self.stands.lock().unwrap(), range, |group| {
            for stand in group
                .iter()
                .filter(|stand| stand.health > 0. && query.wants(stand.id, stand.pose))
            {
                let mut view = PluginEntityView::new(
                    stand.id,
                    stand.uuid,
                    armor_stands::ID,
                    stand.pose,
                    [0.; 2],
                );
                view.bounds = stand.body();
                view.name.clone_from(&stand.name);
                view.name_component = stand.name_tag();
                view.flags = metadata_flags(
                    stand.appearance.name_visible,
                    stand.glowing,
                    stand.silent,
                    stand.invulnerable,
                );
                view.health = Some(stand.health);
                query.push(views, view);
            }
        });
        visit_groups(&self.boats.lock().unwrap(), leads, |group| {
            for boat in group {
                if let Some(knot) = boat.leash.and_then(Leash::knot)
                    && query.wants(
                        knot.entity,
                        EntityPose {
                            pos: knot.target().pos,
                            ..Default::default()
                        },
                    )
                {
                    knots.insert(knot.entity, knot);
                }
                if !query.wants(boat.id, boat.pose)
                    || range.is_some_and(|range| !range.contains(boat.pose.chunk()))
                {
                    continue;
                }
                let mut view =
                    PluginEntityView::new(boat.id, boat.uuid, boat.kind, boat.pose, [0.; 2]);
                view.bounds = boat.body();
                view.name = boat.name.as_deref().map(str::to_owned);
                view.name_component = boat.name_tag();
                view.flags = u8::from(boat.name_visible);
                query.push(views, view);
            }
        });
        visit_groups(&self.shots.lock().unwrap(), range, |group| {
            for shot in group
                .iter()
                .map(|flight| &flight.shot)
                .filter(|shot| shot.hit.is_none())
            {
                query.push(
                    views,
                    PluginEntityView::new(shot.id, shot.uuid, shot.kind.id(), shot.pose, [0.25; 2]),
                );
            }
        });
        for bolt in self.lightning.lock().unwrap().values().filter(|bolt| {
            query.wants(bolt.source.0, bolt.source.2) && bolt.cell.strong_count() != 0
        }) {
            let (id, uuid, pose) = bolt.source;
            let mut view =
                PluginEntityView::new(id, uuid, "minecraft:lightning_bolt", pose, [0.; 2]);
            view.flags = u8::from(bolt.effect_only) << 4;
            query.push(views, view);
        }
        for knot in knots.into_values() {
            let target = knot.target();
            let pose = EntityPose {
                pos: target.pos,
                ..Default::default()
            };
            let mut view = PluginEntityView::new(
                knot.entity,
                knot.uuid,
                "minecraft:leash_knot",
                pose,
                [0.; 2],
            );
            view.bounds = target.body;
            query.push(views, view);
        }
        if let ViewQuery::Id(id) = query {
            self.plugin_fishing_views(id, views);
        } else {
            let mut bobbers = Vec::new();
            self.plugin_fishing_views(0, &mut bobbers);
            views.extend(bobbers.into_iter().filter(|view| query.matches(view)));
        }
        self.plugin_other_views(query, views);
    }

    fn plugin_other_views(&self, query: ViewQuery, views: &mut Vec<PluginEntityView>) {
        let range = query.chunks();
        let mut add = |entity, uuid, kind, pose, size| {
            query.push(views, PluginEntityView::new(entity, uuid, kind, pose, size));
        };
        let frames = self.frames.lock().unwrap();
        // Frames are keyed by block position, ordered by X first.
        let (first, last) = range.map_or((i32::MIN, i32::MAX), |range| {
            (
                range.min.x.saturating_mul(16),
                range.max.x.saturating_mul(16).saturating_add(15),
            )
        });
        for frame in frames
            .range(([first, i32::MIN, i32::MIN], 0)..=([last, i32::MAX, i32::MAX], u8::MAX))
            .filter_map(|(_, frame)| frame.as_ref())
        {
            add(frame.id, frame.uuid, frame.kind(), frame.pose(), [0.5; 2]);
        }
        drop(frames);
        for painting in self.paintings.lock().unwrap().values() {
            add(
                painting.id,
                painting.uuid,
                "minecraft:painting",
                painting.pose,
                [1.; 2],
            );
        }
        for cushion in self.cushions.lock().unwrap().values() {
            add(
                cushion.id,
                cushion.uuid,
                "minecraft:cushion",
                cushion.pose,
                [0.75, 0.25],
            );
        }
        let spikes = self.spike_crystals();
        let placed = self.placed_crystals.lock().unwrap();
        for crystal in spikes.iter().chain(placed.entities()) {
            add(
                crystal.id,
                crystal.uuid,
                "minecraft:end_crystal",
                crystal.pose,
                [2.; 2],
            );
        }
        drop(placed);
        visit_groups(&self.tnt.lock().unwrap(), range, |group| {
            for tnt in group {
                add(tnt.id, tnt.uuid, "minecraft:tnt", tnt.pose, [0.98; 2]);
            }
        });
        visit_groups(&self.bullets.lock().unwrap(), range, |group| {
            for bullet in group {
                add(
                    bullet.id,
                    bullet.uuid,
                    "minecraft:shulker_bullet",
                    bullet.pose,
                    [0.3125; 2],
                );
            }
        });
        for fang in self.fangs.lock().unwrap().values() {
            add(
                fang.id,
                fang.uuid,
                "minecraft:evoker_fangs",
                fang.pose,
                [0.5, 0.8],
            );
        }
        visit_groups(&self.falls.lock().unwrap(), range, |group| {
            for fall in group.iter() {
                add(
                    fall.id,
                    fall.uuid,
                    "minecraft:falling_block",
                    fall.pose,
                    [0.98; 2],
                );
            }
        });
        visit_groups(&self.eyes.lock().unwrap(), range, |group| {
            for eye in group.iter() {
                add(
                    eye.id,
                    eye.uuid,
                    "minecraft:eye_of_ender",
                    eye.pose,
                    [0.25; 2],
                );
            }
        });
        for spawner in self.ominous.lock().unwrap().values() {
            add(
                spawner.id,
                spawner.uuid,
                "minecraft:ominous_item_spawner",
                spawner.pose,
                [0.25; 2],
            );
        }
        if let Some(dragon) = self
            .gateway_world
            .get()
            .and_then(Weak::upgrade)
            .and_then(|world| world.dragon())
            .filter(|dragon| query.wants(dragon.id, dragon.pose) && dragon.health > 0.)
        {
            let mut view = PluginEntityView::new(
                dragon.id,
                dragon.uuid,
                "minecraft:ender_dragon",
                dragon.pose,
                [16., 8.],
            );
            view.health = Some(dragon.health);
            query.push(views, view);
        }
        visit_groups(&self.clouds.lock().unwrap(), range, |group| {
            for cloud in group.iter() {
                let pose = EntityPose {
                    pos: cloud.pos,
                    ..Default::default()
                };
                let mut view = PluginEntityView::new(
                    cloud.id,
                    cloud.uuid,
                    "minecraft:area_effect_cloud",
                    pose,
                    [0.; 2],
                );
                view.bounds = cloud.body();
                query.push(views, view);
            }
        });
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
            Group::Lightning => {
                let mut bolts = self.lightning.lock().unwrap();
                bolts.get(&id).is_some_and(|b| b.source.2.chunk() == key)
                    && bolts.remove(&id).is_some()
            }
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

impl Mob {
    fn plugin_hit(
        &mut self,
        registry: &crate::registry::RegistrySnapshot,
        amount: f32,
        cause: &'static str,
        source: i32,
    ) -> bool {
        // command_damage uses a fixed 20-tick window. Preserve elapsed time
        // for stronger hits and use the entity's duration for fresh hits.
        let remaining = self.damage_cooldown;
        let partial = i32::from(remaining) > self.max_damage_ticks / 2
            && !crate::armor::tags::DamageTags::new(registry, cause)
                .has("minecraft:bypasses_cooldown");
        self.damage_cooldown = if partial { 11 } else { 0 };
        let accepted = self.command_damage(
            registry,
            amount,
            cause,
            None,
            (source > 0).then_some(source),
        );
        self.damage_cooldown = if accepted && !partial {
            self.max_damage_ticks.clamp(0, 255) as u8
        } else {
            remaining
        };
        accepted
    }

    fn plugin_properties(&self) -> [i32; 5] {
        let pickup = self
            .dolphin
            .as_ref()
            .map_or(self.can_pick_up, |d| d.can_pick_up);
        [
            i32::from(self.invulnerable)
                | (i32::from(self.save_entity) << 1)
                | (i32::from(self.collidable) << 2)
                | (i32::from(pickup) << 3)
                | (i32::from(!self.persistent) << 4),
            i32::from(self.damage_cooldown),
            self.max_damage_ticks,
            self.last_damage.to_bits() as i32,
            self.effects.absorption().to_bits() as i32,
        ]
    }

    fn edit_plugin_state(&mut self, field: u8, values: &[f64]) -> Result<(), PluginBlockError> {
        use PluginBlockError::Unavailable;
        if !values.iter().all(|n| n.is_finite()) {
            return Err(Unavailable);
        }
        match (field, values) {
            (11, &[ticks]) if (0.0..=255.).contains(&ticks) => self.damage_cooldown = ticks as u8,
            (12, &[ticks]) => self.max_damage_ticks = ticks as i32,
            (13, &[amount]) if (amount as f32).is_finite() => self.last_damage = amount as f32,
            (14, &[amount]) if amount >= 0. => self
                .effects
                .plugin_absorption(amount as f32)
                .map_err(|_| Unavailable)?,
            (15, &[x, y, z]) => self.pose.motion = [x, y, z],
            (16, &[yaw, pitch]) if (yaw as f32).is_finite() && (-90.0..=90.).contains(&pitch) => {
                self.pose.rotation = [yaw as f32, pitch as f32];
                self.brain.head_yaw = yaw as f32;
                self.brain.body_yaw = yaw as f32;
            }
            _ => return Err(Unavailable),
        }
        Ok(())
    }
}

fn metadata_flags(visible: bool, glowing: bool, silent: bool, invulnerable: bool) -> u8 {
    u8::from(visible)
        | (u8::from(glowing) << 1)
        | (u8::from(silent) << 2)
        | (u8::from(invulnerable) << 3)
}

// A callback may already hold a simulation lock. Resolve compact residents
// independently so an unrelated busy group never prevents a tag operation.
impl Simulation {
    fn plugin_tag_object(&self, id: i32) -> Option<(ChunkPos, [u8; 16])> {
        if let Ok(frames) = self.frames.try_lock()
            && let Some(frame) = frames.values().flatten().find(|frame| frame.id == id)
        {
            return Some((frame.pose().chunk(), frame.uuid));
        }
        macro_rules! indexed {
            ($index:ident) => {
                if let Ok(index) = self.$index.try_lock()
                    && let Some(actor) = index.get(&id)
                {
                    return Some((actor.pose.chunk(), actor.uuid));
                }
            };
        }
        indexed!(paintings);
        indexed!(cushions);
        indexed!(fangs);
        indexed!(ominous);
        if let Ok(placed) = self.placed_crystals.try_lock()
            && let Some(crystal) = placed.entities().find(|crystal| crystal.id == id)
        {
            return Some((crystal.pose.chunk(), crystal.uuid));
        }
        macro_rules! grouped {
            ($groups:ident) => {
                if let Ok(groups) = self.$groups.try_lock() {
                    for (&key, group) in &*groups {
                        if let Some(actor) = group.iter().find(|actor| actor.id == id) {
                            return Some((key, actor.uuid));
                        }
                    }
                }
            };
        }
        grouped!(tnt);
        grouped!(bullets);
        grouped!(falls);
        grouped!(eyes);
        grouped!(clouds);
        let mut hooks = Vec::new();
        self.plugin_fishing_views(id, &mut hooks);
        hooks.first().map(|hook| (hook.pose.chunk(), hook.uuid))
    }
}

impl WorldAccess {
    pub fn plugin_scoreboard_tags(
        &self,
        id: i32,
        hash: i32,
        replacement: Option<crate::nbt::Compound>,
        in_callback: bool,
    ) -> Result<crate::nbt::Compound, PluginBlockError> {
        use PluginBlockError::{Unavailable, WrongOwner};

        let next = replacement.as_ref().map(EntityTags::read);
        if let (Some(fields), Some(tags)) = (&replacement, &next)
            && (fields.len() != 1 || !matches!(fields.get("Tags"),
                Some(crate::nbt::Tag::List(list)) if list.len() == tags.names().len()))
        {
            return Err(Unavailable);
        }
        let encode = |tags: &EntityTags| {
            let mut fields = crate::nbt::Compound::new();
            tags.write(&mut fields);
            Ok(fields)
        };
        if let Some(data) = EventData::find(id, hash) {
            if next.is_some() && self.live.local_data_owner().is_none() {
                return Err(WrongOwner);
            }
            return encode(&data.tags(next));
        }
        if let Some(tags) = self.plugin_bolt_tags(id, hash, next.as_ref()) {
            return encode(&tags?);
        }
        let mobs = self.mobs.upgrade().ok_or(Unavailable)?;
        let sim = mobs.get().ok_or(Unavailable)?;
        let matches = |other, uuid| id == other && EventData::key(other, uuid).1 == hash;
        let apply = |key, tags: &mut EntityTags| {
            if let Some(next) = &next {
                if !self.live.owns(key) {
                    return Err(WrongOwner);
                }
                tags.clone_from(next);
            }
            encode(tags)
        };
        let mut post = None;
        let mut check_leash = |leash: Option<Leash>| {
            if let Some(knot) = leash.and_then(Leash::knot)
                && matches(knot.entity, knot.uuid)
            {
                let pose = EntityPose {
                    pos: knot.target().pos,
                    ..Default::default()
                };
                post = Some((pose.chunk(), knot.uuid));
            }
        };
        // Event callbacks can run inside a simulation lock. Never re-enter
        // such a lock, or clone a published chunk group just for a read.
        if let Ok(mut state) = sim.state.try_lock() {
            for (&key, group) in &mut state.by_chunk {
                if let Some(i) = group.iter().position(|m| {
                    check_leash(m.leash);
                    matches(m.id, m.uuid) && m.health > 0.
                }) {
                    if next.is_none() {
                        return encode(&group[i].scoreboard_tags);
                    }
                    if !self.live.owns(key) {
                        return Err(WrongOwner);
                    }
                    return apply(key, &mut Arc::make_mut(group)[i].scoreboard_tags);
                }
            }
        }
        if let Ok(mut stands) = sim.stands.try_lock() {
            for (&key, group) in &mut *stands {
                if let Some(stand) = group
                    .iter_mut()
                    .find(|s| matches(s.id, s.uuid) && s.health > 0.)
                {
                    return apply(key, &mut stand.scoreboard_tags);
                }
            }
        }
        if let Ok(mut boats) = sim.boats.try_lock() {
            for (&key, group) in &mut *boats {
                if let Some(boat) = group.iter_mut().find(|b| {
                    check_leash(b.leash);
                    matches(b.id, b.uuid)
                }) {
                    return apply(key, &mut boat.scoreboard_tags);
                }
            }
        }
        if let Some(ground) = self.ground.upgrade()
            && let Some(ground) = ground.get()
            && let Some(tags) = ground.plugin_tags(&self.live, id, hash, next.as_ref())
        {
            return encode(&tags?);
        }
        // Compact residents share the UUID overlay used by /tag and Java
        // save records. Generated spikes and dragons have separate indexes.
        let (key, uuid) = if let Some(actor) = post.or_else(|| sim.plugin_tag_object(id)) {
            actor
        } else {
            if in_callback {
                return Err(Unavailable);
            }
            if let Some(crystal) = sim.spike_crystals().into_iter().find(|c| c.id == id) {
                (crystal.pose.chunk(), crystal.uuid)
            } else {
                let dragon = sim.dragon.upgrade().ok_or(Unavailable)?;
                let key = dragon.command_owner(id).ok_or(Unavailable)?;
                if next.is_some() && !self.live.owns(key) {
                    return Err(WrongOwner);
                }
                let body = dragon
                    .bodies()
                    .into_iter()
                    .find(|body| matches(body.id, body.uuid))
                    .ok_or(Unavailable)?;
                let mut actor = None;
                crate::commands::data::Selector::Uuid(body.uuid).consider(
                    &mut actor,
                    [0.; 3],
                    body.pose.pos,
                    id,
                    body.uuid,
                    "minecraft:ender_dragon",
                    None,
                );
                let data = dragon
                    .command_record(actor.ok_or(Unavailable)?, next.as_ref())
                    .map_err(|_| Unavailable)?;
                return encode(&EntityTags::read(&data));
            }
        };
        if !matches(id, uuid) {
            return Err(Unavailable);
        }
        let mut stored = sim.object_tags.lock().unwrap();
        if let Some(next) = next {
            if !self.live.owns(key) {
                return Err(WrongOwner);
            }
            stored.insert(uuid, next);
        }
        encode(&stored.get(&uuid).cloned().unwrap_or_default())
    }

    pub fn plugin_check_entity_owner(&self, id: i32) -> Result<bool, PluginBlockError> {
        let mobs = self.mobs.upgrade().ok_or(PluginBlockError::Unavailable)?;
        let sim = mobs.get().ok_or(PluginBlockError::Unavailable)?;
        let Some((key, _)) = sim.plugin_entity(id) else {
            return Ok(false);
        };
        self.check_plugin_entity_owner(key, id)?;
        Ok(true)
    }

    pub fn plugin_teleport_entity(
        &self,
        id: i32,
        pos: [f64; 3],
        yaw: f32,
        pitch: f32,
    ) -> Result<bool, PluginBlockError> {
        use PluginBlockError::{Unavailable, WrongOwner};

        if id <= 0 || !game::allowed(pos) || !yaw.is_finite() || !pitch.is_finite() {
            return Err(Unavailable);
        }
        let mobs = self.mobs.upgrade().ok_or(Unavailable)?;
        let sim = mobs.get().ok_or(Unavailable)?;
        let Some((source, group)) = sim.plugin_entity(id) else {
            return Ok(false);
        };
        let location = EntityPose {
            pos,
            rotation: [yaw, pitch],
            ..EntityPose::default()
        };
        let target = location.chunk();
        self.with_plugin_entity_column(source, id, |chunks| {
            if !self.is_chunk_loaded(target.x, target.z) {
                return Ok(false);
            }
            if !self.live.owns(target) {
                return Err(WrongOwner);
            }
            if !self.live.owns_full_columns(std::iter::once(target))
                || !chunks.get(&target).is_some_and(|chunk| {
                    chunk.editable && !chunk.copied && chunk.writing.strong_count() == 0
                })
            {
                return Ok(false);
            }
            let move_pose = |pose: &mut EntityPose| {
                pose.pos = pos;
                pose.rotation = [yaw, pitch];
                pose.motion = [0.; 3];
                pose.grounded = false;
            };
            Ok(match group {
                Group::Mob => {
                    let mut state = sim.state.lock().unwrap();
                    let mut transmitter = false;
                    let moved =
                        relocate(&mut state.by_chunk, source, target, Arc::make_mut, |mob| {
                            if mob.id != id
                                || mob.health <= 0.
                                || mob.brain.cart.is_some()
                                || mob.brain.mob_mount.is_some()
                                || mob.rider_ids().iter().any(Option::is_some)
                            {
                                return false;
                            }
                            move_pose(&mut mob.pose);
                            mob.brain.head_yaw = yaw;
                            mob.fall_distance = 0.;
                            mob.plugin_teleports = mob.plugin_teleports.wrapping_add(1);
                            transmitter = mob.attributes.has(crate::attributes::Key::Transmit);
                            true
                        });
                    state.waypoints.changed(transmitter);
                    moved
                }
                Group::Stand => relocate(
                    &mut sim.stands.lock().unwrap(),
                    source,
                    target,
                    |v| v,
                    |stand| {
                        if stand.id != id || stand.health <= 0. {
                            return false;
                        }
                        move_pose(&mut stand.pose);
                        true
                    },
                ),
                Group::Boat => relocate(
                    &mut sim.boats.lock().unwrap(),
                    source,
                    target,
                    |v| v,
                    |boat| {
                        if boat.id != id || !boat.passengers().is_empty() {
                            return false;
                        }
                        move_pose(&mut boat.pose);
                        true
                    },
                ),
                _ => false,
            })
        })
    }

    pub fn plugin_get_mob_equipment(
        &self,
        id: i32,
        slot: usize,
    ) -> Result<Option<Item>, PluginBlockError> {
        use PluginBlockError::Unavailable;

        if slot >= 6 {
            return Err(Unavailable);
        }
        let mobs = self.mobs.upgrade().ok_or(Unavailable)?;
        let sim = mobs.get().ok_or(Unavailable)?;
        let (key, group) = sim.plugin_entity(id).ok_or(Unavailable)?;
        self.check_plugin_entity_owner(key, id)?;
        match group {
            Group::Mob => sim
                .state
                .lock()
                .unwrap()
                .by_chunk
                .get(&key)
                .and_then(|mobs| mobs.iter().find(|mob| mob.id == id && mob.health > 0.))
                .map(|mob| mob.equipped_item(slot)),
            Group::Stand => sim
                .stands
                .lock()
                .unwrap()
                .get(&key)
                .and_then(|stands| {
                    stands
                        .iter()
                        .find(|stand| stand.id == id && stand.health > 0.)
                })
                .map(|stand| stand.equipment[slot].clone()),
            _ => None,
        }
        .ok_or(Unavailable)
    }

    pub fn plugin_set_mob_equipment(
        &self,
        id: i32,
        slot: usize,
        item: Option<Item>,
    ) -> Result<bool, PluginBlockError> {
        use PluginBlockError::Unavailable;

        if slot >= 6 {
            return Err(Unavailable);
        }
        let mobs = self.mobs.upgrade().ok_or(Unavailable)?;
        let sim = mobs.get().ok_or(Unavailable)?;
        let Some((key, group)) = sim.plugin_entity(id) else {
            return Ok(false);
        };
        self.with_plugin_entity_column(key, id, |_| {
            match group {
                Group::Mob => {
                    let mut state = sim.state.lock().unwrap();
                    let Some(mob) = state.by_chunk.get_mut(&key).and_then(|mobs| {
                        Arc::make_mut(mobs)
                            .iter_mut()
                            .find(|mob| mob.id == id && mob.health > 0.)
                    }) else {
                        return Ok(false);
                    };
                    mob.plugin_equipment.get_or_insert_with(Default::default)[slot] = Some(item);
                }
                Group::Stand => {
                    let mut stands = sim.stands.lock().unwrap();
                    let Some(stand) = stands.get_mut(&key).and_then(|stands| {
                        stands
                            .iter_mut()
                            .find(|stand| stand.id == id && stand.health > 0.)
                    }) else {
                        return Ok(false);
                    };
                    Arc::make_mut(&mut stand.equipment)[slot] = item;
                }
                _ => return Err(Unavailable),
            }
            Ok(true)
        })
    }

    pub(in crate::play) fn command_mob_effect(
        &self,
        id: i32,
        uuid: [u8; 16],
        action: &crate::commands::EffectAction,
    ) -> Result<bool, PluginBlockError> {
        use crate::commands::EffectAction;
        use crate::effects::{Details, Kind as Effect};
        self.with_plugin_mob(id, |sim, _, impact| {
            let mut state = sim.state.lock().unwrap();
            let mob = state
                .by_chunk
                .get_mut(&impact.pos)
                .and_then(|group| Arc::make_mut(group).get_mut(impact.index))
                .filter(|mob| mob.id == id && mob.uuid == uuid && mob.health > 0.)
                .ok_or(PluginBlockError::Unavailable)?;
            let changed = match action {
                EffectAction::Clear(None) => !mob.effects.clear().is_empty(),
                EffectAction::Clear(Some(name)) => Effect::lookup(name)
                    .and_then(|kind| mob.effects.remove(kind))
                    .is_some(),
                EffectAction::Give {
                    effect,
                    amplifier,
                    hide_particles,
                    ..
                } => {
                    let Some(kind) = Effect::lookup(effect) else {
                        return Ok(false);
                    };
                    if !super::splash::can_affect(mob.kind, effect) {
                        return Ok(false);
                    }
                    mob.effects
                        .give(
                            kind,
                            Details {
                                duration: action
                                    .duration_ticks(kind.instantaneous())
                                    .expect("give duration"),
                                amplifier: *amplifier,
                                ambient: false,
                                visible: !*hide_particles,
                                icon: !*hide_particles,
                            },
                        )
                        .map_err(|_| PluginBlockError::Unavailable)?
                        .is_some()
                }
            };
            mob.health = mob.health.min(mob.max_health());
            mob.attributes.cap_absorption(&mut mob.effects);
            Ok(changed)
        })
    }

    pub fn plugin_check_mob_owner(&self, id: i32) -> Result<(), PluginBlockError> {
        self.with_plugin_mob(id, |_, _, _| Ok(()))
    }

    pub fn plugin_set_mob_health(&self, id: i32, health: f64) -> Result<(), PluginBlockError> {
        if !health.is_finite() || health < 0. {
            return Err(PluginBlockError::Unavailable);
        }
        self.edit_plugin_mob_health(id, health, None).map(drop)
    }

    pub fn plugin_damage_mob(
        &self,
        id: i32,
        amount: f64,
        source: i32,
        player: Option<[u8; 16]>,
    ) -> Result<(), PluginBlockError> {
        if !amount.is_finite() || amount <= 0. || source < 0 {
            return Err(PluginBlockError::Unavailable);
        }
        let cause = if player.is_some() {
            "minecraft:player_attack"
        } else if source > 0 {
            "minecraft:mob_attack"
        } else {
            "minecraft:generic"
        };
        self.plugin_damage_mob_from(id, amount, source, player, cause)
            .map(drop)
    }

    pub fn plugin_damage_mob_from(
        &self,
        id: i32,
        amount: f64,
        source: i32,
        player: Option<[u8; 16]>,
        cause: &'static str,
    ) -> Result<bool, PluginBlockError> {
        if !(amount as f32).is_finite() || amount <= 0. || source < 0 {
            return Err(PluginBlockError::Unavailable);
        }
        self.edit_plugin_mob_health(id, amount, Some((source, player, cause)))
    }

    fn with_plugin_mob<T>(
        &self,
        id: i32,
        apply: impl FnOnce(&Simulation, &Chunks, Impact) -> Result<T, PluginBlockError>,
    ) -> Result<T, PluginBlockError> {
        use PluginBlockError::{Unavailable, WrongOwner};

        if id <= 0 {
            return Err(Unavailable);
        }
        if !TickWorld::is_worker() {
            return Err(WrongOwner);
        }
        let mobs = self.mobs.upgrade().ok_or(Unavailable)?;
        let sim = mobs.get().ok_or(Unavailable)?;
        let Some((key, Group::Mob)) = sim.plugin_entity(id) else {
            return Err(Unavailable);
        };
        self.with_plugin_entity_column(key, id, |chunks| {
            let impact = sim
                .state
                .lock()
                .unwrap()
                .by_chunk
                .get(&key)
                .and_then(|group| {
                    group
                        .iter()
                        .enumerate()
                        .find(|(_, mob)| mob.id == id && mob.health > 0.)
                        .map(|(index, mob)| Impact {
                            pos: key,
                            index,
                            sequence: mob.damage_sequence,
                            mob: mob.clone(),
                        })
                })
                .ok_or(Unavailable)?;
            apply(sim, chunks, impact)
        })
    }

    fn edit_plugin_mob_health(
        &self,
        id: i32,
        value: f64,
        damage: Option<(i32, Option<[u8; 16]>, &'static str)>,
    ) -> Result<bool, PluginBlockError> {
        use PluginBlockError::Unavailable;

        self.with_plugin_mob(id, |sim, chunks, mut impact| {
            let mob = &mut impact.mob;
            if let Some((source, player, cause)) = damage {
                if !mob.plugin_hit(&sim.registry, value as f32, cause, source) {
                    return Ok(false);
                }
                if let Some(player) = player {
                    mob.credit_player_hit(player);
                }
            } else {
                if value > f64::from(mob.max_health()) {
                    return Err(Unavailable);
                }
                mob.health = value as f32;
                if mob.health <= 0. {
                    mob.direct_hit = None;
                    mob.damage_type = "minecraft:generic";
                    mob.attacker = None;
                    mob.damage_projectile = None;
                }
            }

            // Retain a lethal mob for the vanilla tracking death interval.
            // World API queries already omit it once health reaches zero.
            let ground = self.ground.upgrade();
            let _death = if mob.health <= 0. {
                let guard = sim.rewards.read().unwrap();
                let ground = ground
                    .as_ref()
                    .and_then(|ground| ground.get())
                    .ok_or(Unavailable)?;
                sim.loot(chunks, ground, std::iter::once(mob))
                    .map_err(|_| Unavailable)?;
                Some(guard)
            } else {
                None
            };
            sim.publish_witnessed(chunks, vec![impact], Vec::new());
            Ok(true)
        })
    }

    pub fn plugin_projectile_properties(&self, id: i32) -> Option<crate::play::LaunchProperties> {
        use crate::play::LaunchProperties;
        use crate::thrown::Kind as Shot;
        let mobs = self.mobs.upgrade()?;
        let shots = mobs.get()?.shots.try_lock().ok()?;
        let shot = &shots
            .values()
            .flat_map(|group| group.iter())
            .find(|f| f.shot.id == id)?
            .shot;
        match shot.kind {
            Shot::Arrow(a) => Some(LaunchProperties::Arrow {
                damage: a.base_damage(),
                critical: a.critical,
                pickup: a.pickup,
                pierce: Some(a.pierce),
            }),
            kind if kind.hurting() => {
                let (radius, incendiary) = shot.explosion.unwrap_or(match kind {
                    Shot::LargeFireball {
                        power, incendiary, ..
                    } => (f32::from(power), incendiary),
                    Shot::SmallFireball { incendiary } => (1., incendiary),
                    _ => (1., kind.wind()),
                });
                Some(LaunchProperties::Fireball { radius, incendiary })
            }
            _ => None,
        }
    }

    // Additional living state is requested by ID only. Keep the spatial
    // enumeration and projectile/item rows at their existing fixed cost.
    pub fn plugin_mob_ai(&self, id: i32) -> Option<[i32; 3]> {
        let mobs = self.mobs.upgrade()?;
        let state = mobs.get()?.state.try_lock().ok()?;
        let mob = state
            .by_chunk
            .values()
            .flat_map(|group| group.iter())
            .find(|mob| mob.id == id && mob.health > 0. && self.live.owns(mob.pose.chunk()))?;
        Some([
            mob.brain.prey.unwrap_or_default(),
            i32::from(!mob.brain.unaware),
            i32::from(mob.aggressive()),
        ])
    }

    pub fn plugin_edit_mob_ai(
        &self,
        id: i32,
        field: i32,
        value: i32,
    ) -> Result<bool, PluginBlockError> {
        use PluginBlockError::{Unavailable, WrongOwner};
        let mobs = self.mobs.upgrade().ok_or(Unavailable)?;
        let sim = mobs.get().ok_or(Unavailable)?;
        let mut state = sim.state.try_lock().map_err(|_| Unavailable)?;
        let locate = |id| {
            state.by_chunk.iter().find_map(|(&key, group)| {
                group
                    .iter()
                    .position(|m| m.id == id && m.health > 0.)
                    .map(|index| (key, index))
            })
        };
        let (key, index) = locate(id).ok_or(Unavailable)?;
        if !self.live.owns(key) {
            return Err(WrongOwner);
        }
        if field == 24 && value > 0 {
            if (FIRST_ID..END_ID).contains(&value) {
                if !locate(value).is_some_and(|(key, _)| self.live.owns(key)) {
                    return Err(Unavailable);
                }
            } else if sim.players.shot_player(value, &self.live).is_none() {
                return Err(Unavailable);
            }
        }
        Ok(
            Arc::make_mut(state.by_chunk.get_mut(&key).unwrap())[index]
                .edit_plugin_ai(field, value),
        )
    }

    pub fn plugin_mob_properties(&self, id: i32) -> Option<[i32; 5]> {
        let mobs = self.mobs.upgrade()?;
        let sim = mobs.get()?;
        let (key, Group::Mob) = sim.plugin_entity(id)? else {
            return None;
        };
        let state = sim.state.lock().ok()?;
        let mob = state
            .by_chunk
            .get(&key)?
            .iter()
            .find(|m| m.id == id && m.health > 0.)?;
        Some(mob.plugin_properties())
    }

    pub fn plugin_mob_attribute(
        &self,
        id: i32,
        name: &str,
    ) -> Option<(f64, f64, Vec<(String, f64, u8)>)> {
        let key = crate::attributes::Key::parse(name)?;
        let mobs = self.mobs.upgrade()?;
        let sim = mobs.get()?;
        let (chunk, Group::Mob) = sim.plugin_entity(id)? else {
            return None;
        };
        let state = sim.state.lock().ok()?;
        let mob = state
            .by_chunk
            .get(&chunk)?
            .iter()
            .find(|m| m.id == id && m.health > 0.)?;
        Some(mob.attributes.plugin_view(key, &mob.native_attribute(key)?))
    }

    pub fn plugin_edit_mob_attribute(
        &self,
        id: i32,
        name: &str,
        edit: &str,
    ) -> Result<bool, PluginBlockError> {
        use PluginBlockError::Unavailable;
        let key = crate::attributes::Key::parse(name)
            .filter(|k| k.mob())
            .ok_or(Unavailable)?;
        self.mutate_plugin_mob(id, |mob| {
            let native = mob.native_attribute(key).ok_or(Unavailable)?;
            if !mob.attributes.plugin_edit(key, &native, edit) {
                return Err(Unavailable);
            }
            mob.transient_modifiers.record(key, edit);
            mob.health = mob.health.min(mob.max_health());
            mob.attributes.cap_absorption(&mut mob.effects);
            Ok(())
        })
    }

    pub fn plugin_edit_mob_state(
        &self,
        id: i32,
        field: u8,
        values: &[f64],
    ) -> Result<bool, PluginBlockError> {
        self.mutate_plugin_mob(id, |mob| mob.edit_plugin_state(field, values))
    }

    fn mutate_plugin_mob(
        &self,
        id: i32,
        edit: impl FnOnce(&mut Mob) -> Result<(), PluginBlockError>,
    ) -> Result<bool, PluginBlockError> {
        use PluginBlockError::Unavailable;
        let mobs = self.mobs.upgrade().ok_or(Unavailable)?;
        let sim = mobs.get().ok_or(Unavailable)?;
        let Some((key, Group::Mob)) = sim.plugin_entity(id) else {
            return Ok(false);
        };
        self.check_plugin_entity_owner(key, id)?;
        let mut state = sim.state.lock().unwrap();
        let Some(mob) = state.by_chunk.get_mut(&key).and_then(|mobs| {
            Arc::make_mut(mobs)
                .iter_mut()
                .find(|m| m.id == id && m.health > 0.)
        }) else {
            return Ok(false);
        };
        edit(mob)?;
        Ok(true)
    }

    /// Update the published entity. Connection trackers diff their metadata
    /// against this same state, including when viewers start tracking later.
    pub fn plugin_edit_entity(
        &self,
        id: i32,
        field: u8,
        name: Option<String>,
        value: bool,
    ) -> Result<bool, PluginBlockError> {
        self.edit_entity_component(
            id,
            field,
            name.map(|name| crate::nbt::Tag::String(name.into())),
            value,
        )
    }

    pub fn plugin_set_entity_name_component(
        &self,
        id: i32,
        name: Option<crate::nbt::Tag>,
    ) -> Result<bool, PluginBlockError> {
        self.edit_entity_component(id, 0, name, false)
    }

    fn edit_entity_component(
        &self,
        id: i32,
        field: u8,
        name: Option<crate::nbt::Tag>,
        value: bool,
    ) -> Result<bool, PluginBlockError> {
        use PluginBlockError::{Unavailable, WrongOwner};

        if !TickWorld::is_worker() {
            return Err(WrongOwner);
        }
        let name = name
            .as_ref()
            .map(decode_custom_name)
            .transpose()
            .map_err(|_| Unavailable)?;
        let mobs = self.mobs.upgrade().ok_or(Unavailable)?;
        let sim = mobs.get().ok_or(Unavailable)?;
        let Some((key, group)) = sim.plugin_entity(id) else {
            return Ok(false);
        };
        self.check_plugin_entity_owner(key, id)?;
        match group {
            Group::Mob => {
                let mut state = sim.state.lock().unwrap();
                let Some(mob) = state.by_chunk.get_mut(&key).and_then(|group| {
                    Arc::make_mut(group)
                        .iter_mut()
                        .find(|mob| mob.id == id && mob.health > 0.)
                }) else {
                    return Ok(false);
                };
                match field {
                    0 => mob.apply_name_component(name),
                    1 => mob.name_visible = value,
                    2 => mob.glowing_tag = value,
                    3 => mob.silent = value,
                    4 => mob.invulnerable = value,
                    5 => mob.no_gravity = !value,
                    6 => mob.save_entity = value,
                    7 => mob.no_ai = !value,
                    8 => mob.collidable = value,
                    9 => {
                        mob.can_pick_up = value;
                        if let Some(dolphin) = &mut mob.dolphin {
                            dolphin.can_pick_up = value;
                        }
                    }
                    10 => mob.persistent = !value,
                    _ => return Err(Unavailable),
                }
            }
            Group::Stand => {
                let mut stands = sim.stands.lock().unwrap();
                let Some(stand) = stands.get_mut(&key).and_then(|group| {
                    group
                        .iter_mut()
                        .find(|stand| stand.id == id && stand.health > 0.)
                }) else {
                    return Ok(false);
                };
                match field {
                    0 => {
                        stand.name = name.as_ref().map(|(plain, _)| plain.clone());
                        stand.name_component = name;
                    }
                    1 => stand.appearance.name_visible = value,
                    2 => stand.glowing = value,
                    3 => stand.silent = value,
                    4 => stand.invulnerable = value,
                    _ => return Err(Unavailable),
                }
            }
            Group::Boat => {
                let mut boats = sim.boats.lock().unwrap();
                let Some(boat) = boats
                    .get_mut(&key)
                    .and_then(|group| group.iter_mut().find(|boat| boat.id == id))
                else {
                    return Ok(false);
                };
                match field {
                    0 => {
                        boat.name = name.as_ref().map(|(plain, _)| Arc::from(plain.as_str()));
                        boat.name_component = name;
                    }
                    1 => boat.name_visible = value,
                    _ => return Err(Unavailable),
                }
            }
            _ => return Err(Unavailable),
        }
        Ok(true)
    }
}

pub(super) enum TransferEntity {
    Mob(Box<Mob>),
    Stand(Box<ArmorStand>),
    Boat(Box<Boat>),
}

impl TransferEntity {
    fn take(
        sim: &Simulation,
        key: ChunkPos,
        group: Group,
        id: i32,
        uuid: [u8; 16],
    ) -> Option<Self> {
        match group {
            Group::Mob => {
                let mut state = sim.state.lock().unwrap();
                let mobs = state.by_chunk.get_mut(&key)?;
                let mob = discard(Arc::make_mut(mobs), |mob| {
                    mob.id == id
                        && mob.uuid == uuid
                        && mob.health > 0.
                        && mob.leash.is_none()
                        && mob.brain.cart.is_none()
                        && mob.brain.mob_mount.is_none()
                        && mob.rider_ids().iter().all(Option::is_none)
                })?;
                if mobs.is_empty() {
                    state.by_chunk.remove(&key);
                }
                state
                    .waypoints
                    .changed(mob.attributes.has(crate::attributes::Key::Transmit));
                Some(Self::Mob(Box::new(mob)))
            }
            Group::Stand => {
                let mut stands = sim.stands.lock().unwrap();
                let stand = discard(stands.get_mut(&key)?, |stand| {
                    stand.id == id && stand.uuid == uuid && stand.health > 0.
                })?;
                Some(Self::Stand(Box::new(stand)))
            }
            Group::Boat => {
                let mut boats = sim.boats.lock().unwrap();
                let boat = discard(boats.get_mut(&key)?, |boat| {
                    boat.id == id
                        && boat.uuid == uuid
                        && boat.leash.is_none()
                        && boat.passengers().is_empty()
                })?;
                Some(Self::Boat(Box::new(boat)))
            }
            _ => None,
        }
    }

    fn move_to(
        &mut self,
        sim: &Simulation,
        new_id: Option<i32>,
        location: EntityPose,
    ) -> io::Result<()> {
        let pose = match self {
            Self::Mob(mob) => {
                if let Some(id) = new_id {
                    let mut restored = Mob::load(id, &mob.save())?;
                    restored.villager.set_dimension(sim.dimension)?;
                    restored.baby_speed = sim.baby_zombie_movement_modifier;
                    restored.attributes = mob.attributes.clone();
                    restored.transient_modifiers = mob.transient_modifiers.clone();
                    restored.health = mob.health;
                    restored.save_entity = mob.save_entity;
                    restored.collidable = mob.collidable;
                    restored.can_pick_up = mob.can_pick_up;
                    restored.max_damage_ticks = mob.max_damage_ticks;
                    **mob = restored;
                }
                mob.brain.head_yaw = location.rotation[0];
                mob.brain.last_head_yaw = location.rotation[0];
                mob.fall_distance = 0.;
                mob.plugin_teleports = mob.plugin_teleports.wrapping_add(1);
                &mut mob.pose
            }
            Self::Stand(stand) => {
                if let Some(id) = new_id {
                    stand.id = id;
                }
                &mut stand.pose
            }
            Self::Boat(boat) => {
                if let Some(id) = new_id {
                    boat.id = id;
                }
                &mut boat.pose
            }
        };
        *pose = location;
        Ok(())
    }

    fn insert(self, sim: &Simulation) {
        match self {
            Self::Mob(mob) => sim.state.lock().unwrap().insert(*mob),
            Self::Stand(stand) => sim
                .stands
                .lock()
                .unwrap()
                .entry(stand.pose.chunk())
                .or_default()
                .push(*stand),
            Self::Boat(boat) => sim
                .boats
                .lock()
                .unwrap()
                .entry(boat.pose.chunk())
                .or_default()
                .push(*boat),
        }
    }
}

struct TransferTicket {
    live: Arc<TickWorld>,
    pos: ChunkPos,
    id: u32,
}

impl TransferTicket {
    fn acquire(world: &World, pos: ChunkPos) -> io::Result<Self> {
        let id = world.next.fetch_add(1, Ordering::Relaxed);
        if !world
            .live
            .add_ticket(pos, id, crate::ticket::FULL_CHUNK_LEVEL, 0)
            .map_err(io::Error::other)?
        {
            return Err(invalid("duplicate entity teleport ticket"));
        }
        Ok(Self {
            live: world.live.clone(),
            pos,
            id,
        })
    }
}

impl Drop for TransferTicket {
    fn drop(&mut self) {
        let _ = self
            .live
            .remove_ticket(self.pos, self.id, crate::ticket::FULL_CHUNK_LEVEL);
    }
}

#[derive(Clone, Copy)]
struct TransferRequest {
    id: i32,
    uuid: [u8; 16],
    location: EntityPose,
}

impl TransferRequest {
    fn run(
        self,
        source: &Arc<World>,
        destination: &World,
        checkpoints: &crate::play::checkpoint::Checkpoints,
        running: &Arc<AtomicBool>,
    ) -> io::Result<i32> {
        use crate::queue::Priority;
        let Some(_departure) = source.mount.arrive() else {
            return Ok(0);
        };
        let Some(_arrival) = destination.mount.arrive() else {
            return Ok(0);
        };
        let from = source
            .mobs
            .get()
            .ok_or_else(|| invalid("missing source entities"))?;
        let to = destination
            .mobs
            .get()
            .ok_or_else(|| invalid("missing destination entities"))?;
        let target = self.location.chunk();
        let _target_ticket = TransferTicket::acquire(destination, target)?;
        let access = destination.access();
        if !access.is_chunk_loaded(target.x, target.z) {
            let (loaded, ready) = mpsc::sync_channel(1);
            access.load_chunk_async(target, true, true, move |success| {
                let _ = loaded.send(success);
            })?;
            if !dimensions::transfer::receive(&ready, Duration::from_secs(20), running)
                .unwrap_or(false)
            {
                return Ok(0);
            }
        }
        destination.retain_portal(target)?;
        let Some((origin, group)) = from.plugin_entity(self.id) else {
            return Ok(0);
        };
        let _source_ticket = TransferTicket::acquire(source, origin)?;
        let new_id = (source.dimension() != destination.dimension())
            .then(|| to.allocate())
            .transpose()?;
        let mode = RequestMode::FullColumn(Priority::Higher);
        let Some(_reservation) = checkpoints.reserve_teleport() else {
            return Ok(0);
        };
        // The outer option closes the handoff to late owner callbacks. A
        // timeout may race a task already removed from the dispatch queue.
        let held = Arc::new(Mutex::new(Some(None)));
        let outgoing = held.clone();
        let mobs = source.mobs.clone();
        let active = running.clone();
        let _ = source.dispatch_while(origin, mode, Some(running), move |chunks| {
            let mut slot = outgoing.lock().unwrap();
            if let Some(entry) = slot.as_mut()
                && active.load(Ordering::Acquire)
                && editable_column(chunks, origin)
            {
                *entry =
                    TransferEntity::take(mobs.get().unwrap(), origin, group, self.id, self.uuid);
            }
        });
        {
            let mut slot = held.lock().unwrap();
            if slot.as_ref().is_none_or(Option::is_none) {
                *slot = None;
                return Ok(0);
            }
        }
        if running.load(Ordering::Acquire) {
            let incoming = held.clone();
            let active = running.clone();
            let mobs = destination.mobs.clone();
            let _ = destination.dispatch_while(target, mode, Some(running), move |chunks| {
                let mut slot = incoming.lock().unwrap();
                if let Some(Some(entity)) = slot.as_mut()
                    && active.load(Ordering::Acquire)
                    && editable_column(chunks, target)
                    && let Some(sim) = mobs.get()
                    && entity.move_to(sim, new_id, self.location).is_ok()
                {
                    slot.take().flatten().unwrap().insert(sim);
                }
            });
        }
        // Failed arrival uses the source's checkpointed portal escrow.
        // Its owner restores on the next available turn, even if the
        // worker has stopped or the chunk first has to reload.
        if let Some(entity) = held.lock().unwrap().take().flatten() {
            from.portals.return_teleport(entity);
            return Ok(0);
        }
        Ok(new_id.unwrap_or(self.id))
    }
}

fn editable_column(chunks: &Chunks, key: ChunkPos) -> bool {
    chunks
        .get(&key)
        .is_some_and(|chunk| chunk.editable && !chunk.copied && chunk.writing.strong_count() == 0)
}

impl WorldAccess {
    /// Copy resident entity views from a single column without loading it.
    pub fn plugin_entities_in_chunk(&self, cx: i32, cz: i32) -> Vec<PluginEntityView> {
        let chunk = ChunkPos::new(cx, cz);
        let mut views = Vec::new();
        if let Some(sim) = self.mobs.upgrade().as_ref().and_then(|mobs| mobs.get()) {
            sim.plugin_views_in_chunk(chunk, &mut views);
        }
        self.plugin_ground_views(ViewQuery::Chunk(chunk), &mut views);
        views
    }

    /// Copy resident entities whose bounds overlap the supplied box.
    pub fn plugin_entities_in_box(&self, min: [f64; 3], max: [f64; 3]) -> Vec<PluginEntityView> {
        if (0..3)
            .any(|axis| !min[axis].is_finite() || !max[axis].is_finite() || min[axis] > max[axis])
        {
            return Vec::new();
        }
        let mut views = Vec::new();
        if let Some(sim) = self.mobs.upgrade().as_ref().and_then(|mobs| mobs.get()) {
            sim.plugin_views_in_box(min, max, &mut views);
        }
        self.plugin_ground_views(
            ViewQuery::Box(crate::registry::CollisionBox { min, max }),
            &mut views,
        );
        views
    }

    fn plugin_ground_views(&self, query: ViewQuery, views: &mut Vec<PluginEntityView>) {
        let range = match query {
            ViewQuery::Box(area) => ChunkRange::around(area.min, area.max, 0.25),
            _ => query.chunks().unwrap(),
        };
        let mut add = |id, uuid, kind, pos, size| {
            let pose = EntityPose {
                pos,
                ..Default::default()
            };
            query.push(views, PluginEntityView::new(id, uuid, kind, pose, size));
        };
        // Very large boxes should cost at most one scan of the resident ground store.
        if range.count() > 4096 {
            for candidate in self.plugin_ground_candidates(0) {
                let size = if candidate.kind == "minecraft:item" {
                    0.25
                } else {
                    0.5
                };
                add(
                    candidate.id,
                    candidate.uuid,
                    candidate.kind,
                    candidate.pos,
                    [size; 2],
                );
            }
            return;
        }
        let Some(world) = self.world.upgrade() else {
            return;
        };
        let Some(ground) = world.ground.get() else {
            return;
        };
        let mut sent = HashMap::new();
        for chunk in range.chunks() {
            if !ground.obscures_view(&[chunk], |_| true) {
                continue;
            }
            // The item index excludes transient /give visuals. The tracking
            // snapshot also supplies experience orbs for the same column.
            for group in ground.hook_items(chunk) {
                for item in group
                    .iter()
                    .filter(|item| item.chunk() == chunk && !item.is_removed())
                {
                    add(
                        item.id(),
                        item.uuid(),
                        "minecraft:item",
                        item.pos(),
                        [0.25; 2],
                    );
                }
            }
            sent.insert(chunk, super::super::streaming::Stamp::default());
            let snapshot = world.drops(
                TrackingView {
                    center: chunk,
                    radius: 0,
                    core: None,
                    sent: Some(&sent),
                },
                u64::MAX,
            );
            sent.clear();
            for orb in snapshot.orbs.values().filter(|orb| !orb.is_removed()) {
                add(
                    orb.id(),
                    orb.uuid(),
                    "minecraft:experience_orb",
                    orb.pos(),
                    [0.5; 2],
                );
            }
        }
    }

    pub fn plugin_entity_owner_task(
        &self,
        id: i32,
        uuid: [u8; 16],
        complete: impl FnOnce(bool) + Send + 'static,
    ) -> bool {
        let Some(mobs) = self.mobs.upgrade() else {
            return false;
        };
        let Some(queue) = mobs.get().and_then(|sim| sim.portals.queue.get()).cloned() else {
            return false;
        };
        let access = self.clone();
        // The caller may be an event inside a simulation store's lock.
        // Resolve the source off-owner, then recheck the entity on its owner.
        queue.submit(self.dimension, move |_, _| {
            let Some((key, _)) = mobs.get().and_then(|sim| sim.plugin_entity(id)) else {
                complete(false);
                return Ok(());
            };
            let live = access.live.clone();
            let _ = live.queue_task(
                key,
                crate::queue::QueueKind::Tick,
                crate::queue::Priority::Normal,
                move || {
                    let owned = access.plugin_check_entity_owner(id) == Ok(true)
                        && access
                            .plugin_entities(id)
                            .iter()
                            .any(|view| view.uuid == uuid);
                    complete(owned);
                },
            );
            Ok(())
        })
    }

    pub fn plugin_entity_teleport_async(
        &self,
        id: i32,
        uuid: [u8; 16],
        destination: crate::level::BuiltinDimension,
        location: EntityPose,
        complete: impl FnOnce(i32) + Send + 'static,
    ) -> bool {
        if id <= 0 || !game::allowed(location.pos) || location.validate().is_err() {
            return false;
        }
        let target = location.chunk();
        if self.dimension == destination
            && self.live.owns(target)
            && self.is_chunk_loaded(target.x, target.z)
            && self
                .plugin_entities(id)
                .iter()
                .any(|view| view.uuid == uuid)
            && self.plugin_teleport_entity(
                id,
                location.pos,
                location.rotation[0],
                location.rotation[1],
            ) == Ok(true)
        {
            complete(id);
            return true;
        }
        let Some(source) = self.world.upgrade() else {
            return false;
        };
        let Some(queue) = source
            .mobs
            .get()
            .and_then(|sim| sim.portals.queue.get())
            .cloned()
        else {
            return false;
        };
        let request = TransferRequest { id, uuid, location };
        let running = queue.running();
        queue.submit(destination, move |target, checkpoints| {
            let result = request.run(&source, target, checkpoints, &running);
            complete(result.as_ref().copied().unwrap_or(0));
            result.map(|_| ())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::experience::OrbOrigin;
    use std::collections::BTreeSet;

    #[test]
    fn rotation_preserves_motion_and_landing_state() -> io::Result<()> {
        let mut mob = Mob::new(1, crate::mobs::Kind::Cow, Default::default(), false)?;
        mob.fall_distance = 8.5;
        mob.pose.grounded = true;
        mob.edit_plugin_state(15, &[1., -2., 3.]).unwrap();
        mob.edit_plugin_state(16, &[-40., 22.]).unwrap();
        assert_eq!(mob.pose.motion, [1., -2., 3.]);
        assert_eq!(mob.pose.rotation, [-40., 22.]);
        assert_eq!(mob.brain.head_yaw, -40.);
        assert_eq!(mob.fall_distance, 8.5);
        assert!(mob.pose.grounded);
        assert!(mob.edit_plugin_state(15, &[f64::NAN, 0., 1.]).is_err());
        assert_eq!(mob.pose.motion, [1., -2., 3.]);
        mob.edit_plugin_state(11, &[15.]).unwrap();
        mob.edit_plugin_state(13, &[4.]).unwrap();
        assert!(!mob.command_damage(
            &crate::registry::terrain_registry(&[]),
            3.,
            "minecraft:generic",
            None,
            None
        ));
        let registry = crate::registry::terrain_registry(&[]);
        mob.edit_plugin_state(12, &[40.]).unwrap();
        assert!(mob.plugin_hit(&registry, 3., "minecraft:generic", 0));
        assert_eq!(mob.damage_cooldown, 40);
        assert!(!mob.plugin_hit(&registry, 2., "minecraft:generic", 0));
        assert!(mob.plugin_hit(&registry, 5., "minecraft:generic", 0));
        assert_eq!(mob.health, 5.);
        Ok(())
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn spatial_plugin_views_match_resident_mobs_items_and_orbs() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
        let (mut world, executor) = World::open(dir.path(), TickRate::default())?;
        world.registry = Some(registry.clone());
        world.install_ground(
            dir.path(),
            registry.clone(),
            Default::default(),
            Default::default(),
        )?;
        let roster = Roster::default();
        world.time = Some(time::Time::start(dir.path(), &registry, &world, None)?);
        world.install_mobs(
            dir.path(),
            registry,
            roster.entities(),
            &Default::default(),
            false,
        )?;

        let world = Arc::new(world);
        world.weak.set(Arc::downgrade(&world)).unwrap();
        let chunk = ChunkPos::new(2, 2);
        let (_view, _) = world.watch(chunk)?;
        let access = world.access();
        let ground = world.ground.clone();
        let mobs = world.mobs.clone();
        world.call(chunk, move |chunks| -> io::Result<()> {
            let ground = ground.get().unwrap();
            let sim = mobs.get().unwrap();
            let pos = [47.95, 64., 40.5];
            let cow = sim
                .summon_record(
                    chunks,
                    Some(ground),
                    "minecraft:cow",
                    EntityPose {
                        pos,
                        ..Default::default()
                    },
                    Default::default(),
                )?
                .spawned()
                .unwrap();
            let stack = Item::new("minecraft:diamond", 2)?;
            let item = ground.publish_plugin_drop(ground.prepare_plugin_drop(
                pos,
                stack.clone(),
                false,
            )?);
            let other = ground.publish_plugin_drop(ground.prepare_plugin_drop(
                [48.5, 64., 40.5],
                stack.clone(),
                false,
            )?);
            ground.award(chunks, [42., 65., 41.], &[3], OrbOrigin::BlockBreak(None))?;

            let all = access.plugin_entities(0);
            let scoped = access.plugin_entities_in_chunk(chunk.x, chunk.z);
            let ids =
                |views: &[PluginEntityView]| views.iter().map(|v| v.id).collect::<BTreeSet<_>>();
            assert_eq!(
                ids(&scoped),
                all.iter()
                    .filter(|v| v.pose.chunk() == chunk)
                    .map(|v| v.id)
                    .collect()
            );
            assert!(ids(&scoped).is_superset(&BTreeSet::from([cow, item])));
            assert!(scoped.iter().any(|v| v.kind == "minecraft:experience_orb"));
            assert!(!ids(&scoped).contains(&other));
            assert!(scoped.iter().all(|v| v.item.is_none()));
            assert_eq!(access.plugin_entities(item)[0].item.as_ref(), Some(&stack));
            assert!(access.plugin_entities_in_chunk(-100, -100).is_empty());

            for area in [
                crate::registry::CollisionBox {
                    min: [32., 63., 32.],
                    max: [49., 66., 48.],
                },
                crate::registry::CollisionBox {
                    min: [48., 64., 40.],
                    max: [48.05, 65., 41.],
                },
                crate::registry::CollisionBox {
                    min: [48., 70., 40.],
                    max: [49., 71., 41.],
                },
            ] {
                let scoped = access.plugin_entities_in_box(area.min, area.max);
                assert_eq!(
                    ids(&scoped),
                    all.iter()
                        .filter(|v| area.intersects_entity(&v.bounds))
                        .map(|v| v.id)
                        .collect()
                );
                if area.max[0] == 48.05 {
                    assert_eq!(ids(&scoped), BTreeSet::from([cow, item]));
                }
            }
            let mut drop = ground.prepare_plugin_drop(
                [47.8, 64., 40.5],
                Item::new("diamond_sword", 1)?,
                false,
            )?;
            drop.set_pickup_delay(0);
            let sword = ground.publish_plugin_drop(drop);
            piglin::Pickups::default().collect(sim, chunks, ground)?;
            assert!(!access.plugin_entities(sword).is_empty());
            {
                let mut state = sim.state.lock().unwrap();
                let group = Arc::make_mut(state.by_chunk.get_mut(&chunk).unwrap());
                group
                    .iter_mut()
                    .find(|mob| mob.id == cow)
                    .unwrap()
                    .can_pick_up = true;
            }
            piglin::Pickups::default().collect(sim, chunks, ground)?;
            assert!(access.plugin_entities(sword).is_empty());
            let state = sim.state.lock().unwrap();
            let cow = state.by_chunk[&chunk]
                .iter()
                .find(|mob| mob.id == cow)
                .unwrap();
            assert_eq!(cow.equipped_item(0).unwrap().id, "minecraft:diamond_sword");
            Ok(())
        })??;
        executor.shutdown().unwrap();
        Ok(())
    }
}

#[test]
fn failed_teleport_is_checkpointed_without_a_source_dispatch() -> io::Result<()> {
    let routes = portal::Routes::new(&PlaySettings::default());
    let cow = Mob::new(1, crate::mobs::Kind::Cow, Default::default(), false)?;
    let stand = ArmorStand::new(2, Default::default())?;
    let cart = Boat::new(3, [7; 16], Boat::CHEST_CART, Default::default());
    routes.return_teleport(TransferEntity::Boat(Box::new(cart)));
    let ids = (cow.uuid, stand.uuid);
    routes.return_teleport(TransferEntity::Mob(Box::new(cow)));
    routes.return_teleport(TransferEntity::Stand(Box::new(stand)));
    for _ in 0..2 {
        let mut groups = Vec::new();
        routes.snapshot(&mut groups);
        let residents = routes.checkpoint_objects(Default::default());
        assert_eq!(residents.boats.len(), 1);
        assert_eq!(residents.boats[0].uuid, [7; 16]);
        assert_eq!(
            groups
                .iter()
                .flat_map(|group| group.iter())
                .map(|mob| mob.uuid)
                .collect::<Vec<_>>(),
            [ids.0]
        );
        assert_eq!(
            residents
                .stands
                .iter()
                .map(|stand| stand.uuid)
                .collect::<Vec<_>>(),
            [ids.1]
        );
    }
    Ok(())
}

#[test]
fn rejected_teleport_returns_one_resident_to_its_source_owner() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let server = LocalServer::start(root.path(), 0, registry)?;
    let world = server.worlds.primary();
    let (_view, _) = world.watch(CENTER)?;
    let source = EntityPose {
        pos: [40.5, 65., 40.5],
        ..Default::default()
    };
    let dest = EntityPose {
        pos: [56.5, 65., 40.5],
        ..Default::default()
    };
    let mobs = world.mobs.clone();
    let (id, uuid) = world.call(CENTER, move |_| -> io::Result<_> {
        let sim = mobs.get().unwrap();
        let stand = ArmorStand::new(sim.allocate()?, source)?;
        let identity = (stand.id, stand.uuid);
        TransferEntity::Stand(Box::new(stand)).insert(sim);
        Ok(identity)
    })??;
    let writing = world.call(CENTER, move |chunks| {
        chunks.get_mut(&dest.chunk()).unwrap().begin_write()
    })?;
    let (tx, rx) = mpsc::channel();
    assert!(world.access().plugin_entity_teleport_async(
        id,
        uuid,
        world.dimension(),
        dest,
        move |placed| tx.send(placed).unwrap()
    ));
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(io::Error::other)?,
        0
    );
    drop(writing);
    let mobs = world.mobs.clone();
    world.call(CENTER, move |chunks| {
        let sim = mobs.get().unwrap();
        let owner = sim.owner.upgrade().unwrap();
        for _ in 0..2 {
            sim.restore_objects(chunks, &owner);
        }
        let stands = sim.stands.lock().unwrap();
        let residents = stands
            .values()
            .flatten()
            .filter(|s| s.uuid == uuid)
            .collect::<Vec<_>>();
        assert_eq!(residents.len(), 1);
        assert_eq!(residents[0].pose.chunk(), CENTER);
    })?;
    drop(_view);
    server.shutdown()
}
