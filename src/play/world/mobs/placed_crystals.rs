//! Player-placed End crystals. Unlike generated spike crystals these can be
//! in any editable dimension and survive removal of their original pedestal.
use super::*;
use crate::auxiliary::EntityRecord;
use crate::level::saved;
use crate::nbt::{Compound, Tag};
use crate::registry::CollisionBox;
use std::collections::BTreeMap;

const FILE: &str = "placed_crystals.dat";
const ID: &str = "minecraft:end_crystal";

#[derive(Default)]
pub(super) struct Placed {
    by_id: BTreeMap<i32, Crystal>,
    by_chunk: HashMap<ChunkPos, Vec<i32>>,
    previous: Option<Arc<Compound>>,
    changed: bool,
}

impl Placed {
    pub(super) fn get(&self, id: i32) -> Option<Crystal> {
        self.by_id.get(&id).copied()
    }

    pub(super) fn set_fire_ticks(&mut self, id: i32, ticks: i16) {
        if let Some(crystal) = self.by_id.get_mut(&id) {
            self.changed |= crystal.fire_ticks != ticks;
            crystal.fire_ticks = ticks;
        }
    }

    pub(super) fn entities(&self) -> impl Iterator<Item = &Crystal> {
        self.by_id.values()
    }

    pub(super) fn entities_mut(&mut self) -> impl Iterator<Item = &mut Crystal> {
        self.by_id.values_mut()
    }

    pub(super) fn publish(&mut self, crystal: Crystal) {
        self.insert(crystal);
        self.changed = true;
    }

    fn insert(&mut self, crystal: Crystal) {
        self.by_chunk
            .entry(crystal.pose.chunk())
            .or_default()
            .push(crystal.id);
        self.by_id.insert(crystal.id, crystal);
    }

    pub(super) fn remove(&mut self, id: i32) -> bool {
        let Some(crystal) = self.by_id.remove(&id) else {
            return false;
        };
        let key = crystal.pose.chunk();
        if let Some(ids) = self.by_chunk.get_mut(&key) {
            ids.retain(|&other| other != id);
            if ids.is_empty() {
                self.by_chunk.remove(&key);
            }
        }
        self.changed = true;
        true
    }
}

pub(super) fn beam(fields: &Compound) -> io::Result<Option<[i32; 3]>> {
    let coords = match fields
        .get("beam_target")
        .or_else(|| fields.get("BeamTarget"))
    {
        None => return Ok(None),
        Some(Tag::IntArray(v)) => v
            .as_slice()
            .try_into()
            .map_err(|_| invalid("invalid crystal beam"))?,
        Some(Tag::Compound(tag)) => {
            let axis = |key| match tag.get(key) {
                Some(&Tag::Int(n)) => Ok(n),
                _ => Err(invalid("invalid crystal beam axis")),
            };
            [axis("X")?, axis("Y")?, axis("Z")?]
        }
        _ => return Err(invalid("invalid crystal beam")),
    };
    Ok(Some(coords))
}

fn record(crystal: &Crystal) -> io::Result<Compound> {
    let mut data = EntityRecord::create(ID, crystal.uuid, crystal.pose)?;
    data.insert("ShowBottom", Tag::Byte(crystal.showing_base.into()));
    if crystal.fire_ticks != 0 {
        data.insert("Fire", Tag::Short(crystal.fire_ticks));
    }
    if crystal.invulnerable {
        data.insert("Invulnerable", Tag::Byte(1));
    }
    if let Some(target) = crystal.beam {
        data.insert("beam_target", Tag::IntArray(target.to_vec()));
    }
    data.insert("Paper.GeneratedByDragonFight", Tag::Byte(0));
    Ok(data)
}

fn freeze(entities: &[Crystal]) -> io::Result<Compound> {
    let entries = entities
        .iter()
        .map(|c| record(c).map(Tag::Compound))
        .collect::<io::Result<_>>()?;
    let fields = [("entities", Tag::List(entries))].into_iter().collect();
    Ok([
        ("DataVersion", Tag::Int(crate::chunk::DATA_VERSION)),
        ("data", Tag::Compound(fields)),
    ]
    .into_iter()
    .collect())
}

impl Simulation {
    // Avoid visiting every saved player crystal in every ticking region.
    // Never hold either store lock while dispatching an ignition event.
    pub(in crate::play::world) fn local_crystals(&self, chunks: &Chunks) -> Vec<Crystal> {
        let keys = chunks.entity_ticking_keys();
        let mut result = self.spike_crystals();
        result.retain(|c| keys.contains(&c.pose.chunk()));
        let placed = self.placed_crystals.lock().unwrap();
        if !placed.by_chunk.is_empty() {
            for key in keys.iter() {
                if let Some(ids) = placed.by_chunk.get(key) {
                    result.extend(ids.iter().filter_map(|id| placed.by_id.get(id)).copied());
                }
            }
        }
        drop(placed);
        result.sort_unstable_by_key(|c| c.id);
        result
    }

    pub(super) fn load_placed_crystals(&self, root: &Path) -> io::Result<()> {
        let Some(previous) = saved::read_saved_in(root, "rustolia", FILE)? else {
            return Ok(());
        };
        let fields = saved::data(&previous)?;
        let Some(Tag::List(entries)) = fields.get("entities") else {
            return Err(invalid("missing placed crystals"));
        };
        if previous.len() != 2
            || fields.len() != 1
            || self.registry.id("minecraft:entity_type", ID).is_none()
        {
            return Err(invalid("unsupported placed crystal data"));
        }
        let mut placed = Placed::default();
        let mut uuids = HashSet::new();
        for tag in entries {
            let Tag::Compound(fields) = tag else {
                return Err(invalid("invalid placed crystal"));
            };
            let entity = EntityRecord::read(fields)?;
            if !self
                .dimension
                .build_range()
                .contains(&(entity.pose.pos[1].floor() as i32))
                || !uuids.insert(entity.uuid)
                || entity.uuid[6] >> 4 != 4
                || entity.uuid[8] >> 6 != 2
            {
                return Err(invalid("misplaced or duplicate placed crystal"));
            }
            let crystal = Crystal {
                id: self.allocate()?,
                uuid: entity.uuid,
                pose: entity.pose,
                showing_base: fields.get("ShowBottom") == Some(&Tag::Byte(1)),
                beam: beam(fields)?,
                invulnerable: entity.state.invulnerable,
                fire_ticks: entity.state.fire_ticks as i16,
            };
            if record(&crystal)? != *fields {
                return Err(invalid("noncanonical placed crystal"));
            }
            placed.insert(crystal);
        }
        placed.previous = Some(Arc::new(previous));
        *self.placed_crystals.lock().unwrap() = placed;
        Ok(())
    }

    pub(in crate::play::world) fn save_placed_crystals(&self, root: &Path) -> io::Result<()> {
        // Only checkpoint callers take store. Owners never wait for disk.
        let _serial = self.store.lock().unwrap();
        let (entities, previous) = {
            let mut placed = self.placed_crystals.lock().unwrap();
            if !placed.changed {
                return Ok(());
            }
            placed.changed = false;
            (
                placed.by_id.values().copied().collect::<Vec<_>>(),
                placed.previous.clone(),
            )
        };
        let write = || {
            if saved::lab_is_copy(root)?
                || saved::read_saved_in(root, "rustolia", FILE)?.as_ref() != previous.as_deref()
            {
                return Err(invalid("placed crystal data changed outside the server"));
            }
            let next = freeze(&entities)?;
            saved::write_saved_in(root, "rustolia", FILE, &next)?;
            Ok(Arc::new(next))
        };
        let result = write();
        let mut placed = self.placed_crystals.lock().unwrap();
        match result {
            Ok(next) => {
                placed.previous = Some(next);
                Ok(())
            }
            Err(error) => {
                placed.changed = true;
                Err(error)
            }
        }
    }

    // Level.checkEntityCollision only considers entities with blocksBuilding.
    // Items, thrown projectiles and area effect clouds do not stop placement.
    pub(in crate::play::world) fn blocks_building(
        &self,
        key: ChunkPos,
        area: CollisionBox,
    ) -> bool {
        self.blocks_building_for(key, area, None)
    }

    pub(in crate::play::world) fn blocks_building_for(
        &self,
        key: ChunkPos,
        area: CollisionBox,
        viewer: Option<i32>,
    ) -> bool {
        if self.living_fall_or_spike(key, area, None, viewer)
            || self
                .dragon
                .upgrade()
                .and_then(|d| d.active_dragon())
                .is_some_and(|d| d.intersects(area))
        {
            return true;
        }
        {
            let boats = self.boats.lock().unwrap();
            if grid(key)
                .filter_map(|k| boats.get(&k))
                .flatten()
                .any(|b| area.intersects_entity(&b.body()))
            {
                return true;
            }
        }
        let placed = self.placed_crystals.lock().unwrap();
        grid(key)
            .filter_map(|k| placed.by_chunk.get(&k))
            .flatten()
            .filter_map(|id| placed.by_id.get(id))
            .any(|c| area.intersects_entity(&c.bounds()))
    }

    fn living_fall_or_spike(
        &self,
        key: ChunkPos,
        area: CollisionBox,
        except: Option<i32>,
        viewer: Option<i32>,
    ) -> bool {
        {
            let stands = self.stands.lock().unwrap();
            if grid(key).filter_map(|p| stands.get(&p)).flatten().any(|s| {
                !s.appearance.marker() && Some(s.id) != except && area.intersects_entity(&s.body())
            }) {
                return true;
            }
        }
        if self.players.mob_targets().iter().any(|player| {
            area.intersects_entity(&player.body)
                && viewer.is_none_or(|id| self.players.can_see(id, player.id))
        }) || self
            .mob_snapshot(key)
            .iter()
            .flat_map(|group| group.iter())
            .any(|mob| except != Some(mob.id) && area.intersects_entity(&mob.body(mob.pose.pos)))
        {
            return true;
        }
        {
            let falls = self.falls.lock().unwrap();
            if grid(key)
                .filter_map(|c| falls.get(&c))
                .flat_map(|group| group.iter())
                .any(|f| area.intersects_entity(&f.body()))
            {
                return true;
            }
        }
        self.spike_crystals()
            .iter()
            .any(|c| area.intersects_entity(&c.bounds()))
    }

    pub(super) fn occupied(&self, key: ChunkPos, area: CollisionBox, except: Option<i32>) -> bool {
        if self.living_fall_or_spike(key, area, except, None) {
            return true;
        }
        {
            let shots = self.shots.lock().unwrap();
            if grid(key)
                .filter_map(|c| shots.get(&c))
                .flat_map(|group| group.iter())
                .any(|f| f.shot.hit.is_none() && area.intersects_entity(&f.shot.body()))
            {
                return true;
            }
        }
        {
            let clouds = self.clouds.lock().unwrap();
            if grid(key)
                .filter_map(|c| clouds.get(&c))
                .flat_map(|group| group.iter())
                .any(|cloud| area.intersects_entity(&cloud.body()))
            {
                return true;
            }
        }
        false
    }
}

impl World {
    pub(in crate::play) fn placement_shapes(
        registry: &RegistrySnapshot,
        pos: [i32; 3],
        state: &BlockState,
    ) -> Option<Vec<(ChunkPos, CollisionBox)>> {
        let metadata = registry.chunk_metadata(state)?;
        // ScaffoldingBlock.getCollisionShape is empty for placement, including
        // the owner-side entity check before publication.
        if *state.name() == farming::scaffold::ID {
            return Some(Vec::new());
        }
        let boxes = &metadata.collision;
        let origin = if *state.name() == farming::pointed::ID {
            crate::play::world::farming::pointed::origin(pos)
        } else {
            pos.map(f64::from)
        };
        let companion = if crate::redstone::kind(&state.name().to_string_lossy())
            == crate::redstone::Kind::Door
        {
            Some((
                crate::redstone::offset(pos, 1),
                state.clone().with_property("half", "upper"),
            ))
        } else {
            crate::chunk::Bed::from_half(pos, state).map(|bed| {
                let [_, head] = bed.states();
                (bed.head, head)
            })
        };
        let key = |[x, _, z]: [i32; 3]| ChunkPos::new(x >> 4, z >> 4);
        let mut shapes: Vec<_> = boxes
            .iter()
            .map(|b| (key(pos), b.translated(origin)))
            .collect();
        if let Some((at, state)) = companion {
            let meta = registry.chunk_metadata(&state)?;
            shapes.extend(
                meta.collision
                    .iter()
                    .map(|b| (key(at), b.translated(at.map(f64::from)))),
            );
        }
        Some(shapes)
    }

    // World::modify invokes the block hook on the owner after resolving the
    // final state and both halves, before plugin callbacks or publication.
    pub(in crate::play) fn install_placement_events(&mut self, listener: Option<BlockEvents>) {
        let mobs = self.mobs.clone();
        self.events = Some(Arc::new(move |event| {
            if let Some(place) = &event.place
                && let Some(sim) = mobs.get()
                // Tool uses (e.g. stripping an existing log) share the hook.
                && sim.registry.default_block_state(&place.item.id).is_some()
            {
                let Some(shapes) = Self::placement_shapes(&sim.registry, event.pos, &event.new)
                else {
                    return false;
                };
                let viewer = sim.players.current_id(event.uuid);
                if shapes.into_iter().any(|(key, bounds)| {
                    !event.owner.owns(key) || sim.blocks_building_for(key, bounds, viewer)
                }) {
                    return false;
                }
            }
            listener.as_ref().is_none_or(|handler| handler(event))
        }));
    }

    /// None is a cancelled EntityPlaceEvent, which requires a full menu sync.
    pub(in crate::play) fn place_end_crystal(
        &self,
        view: &View,
        actor: &roster::Slot,
        pos @ [x, y, z]: [i32; 3],
        expected: BlockState,
        hand: u32,
        face: usize,
    ) -> io::Result<Option<bool>> {
        let key = ChunkPos::new(x >> 4, z >> 4);
        let above = [x, y + 1, z];
        let range = self.dimension().build_range();
        if self.copied() && !self.in_place_java()
            || !visible(view.center, key)
            || !range.contains(&y)
            || !range.contains(&above[1])
            || (*expected.name() != "minecraft:obsidian" && *expected.name() != "minecraft:bedrock")
        {
            return Ok(Some(false));
        }
        // EndCrystalItem tests one air block but a two-block entity volume.
        let min = above.map(f64::from);
        let area = CollisionBox {
            min,
            max: [min[0] + 1., min[1] + 2., min[2] + 1.],
        };
        let center = [min[0] + 0.5, min[1], min[2] + 0.5];
        let player = actor.profile_id;
        let entity = actor.id;
        let owner = self.live.clone();
        let hook = self.crystal_place_events.clone();
        let protection = self.spawn_protection.clone();
        let mobs = self.mobs.clone();
        let Some(sim) = mobs.get() else {
            return Ok(Some(false));
        };
        let border = self.border_at(sim.clock.game_time());
        if (f64::from(x) - border.center_x).abs() >= border.size * 0.5
            || (f64::from(z) - border.center_z).abs() >= border.size * 0.5
        {
            return Ok(Some(false));
        }
        let dragon = if self.dimension() == crate::level::BuiltinDimension::End {
            self.dragon()
        } else {
            None
        };
        self.ground_call(view, Some(actor), move |ground, chunks, claim| {
            let deny = || claim.respond(Some(false));
            let (Some(sim), Some(loaded)) = (mobs.get(), chunks.get(&key)) else {
                return deny();
            };
            if !owner.owns(key)
                || !sim.gameplay_editable(loaded)
                || loaded.writing.strong_count() != 0
                || protection.as_ref().is_some_and(|p| p.applies(pos, player))
                || sim.players.shot_player(entity, &owner) != Some(player)
                || sim.registry.id("minecraft:entity_type", ID).is_none()
            {
                return deny();
            }
            let chunk = loaded.chunk.read().unwrap().clone();
            if chunk.block(x, y, z) != Some(&expected)
                || !chunk
                    .block(x, y + 1, z)
                    .is_some_and(|s| sim.registry.is_air(s))
                || !chunk.bed_space(above)
                || dragon.is_some_and(|d| d.intersects(area))
                || ground.intersects_crystal(key, area)
                || sim.occupied(key, area, None)
            {
                return deny();
            }
            let overlaps = |placed: &Placed| {
                placed
                    .entities()
                    .any(|c| area.intersects_entity(&c.bounds()))
            };
            if overlaps(&sim.placed_crystals.lock().unwrap()) {
                return deny();
            }
            let id = sim.allocate()?;
            let mut uuid = [0; 16];
            getrandom::fill(&mut uuid).map_err(io::Error::other)?;
            uuid[6] = (uuid[6] & 15) | 64;
            uuid[8] = (uuid[8] & 63) | 128;
            if let Some(hook) = hook
                && !hook(crate::play::CrystalPlaceEvent {
                    entity: id,
                    uuid,
                    center,
                    player,
                    hand,
                    face: face as u32,
                    pos,
                    chunk: chunk.clone(),
                    owner: owner.clone(),
                })
            {
                return claim.respond(None);
            }
            if sim.players.shot_player(entity, &owner) != Some(player)
                || loaded.writing.strong_count() != 0
                || !Arc::ptr_eq(&chunk, &loaded.chunk.read().unwrap())
            {
                return deny();
            }
            let mut inserted = false;
            claim.commit(|| {
                let mut placed = sim.placed_crystals.lock().unwrap();
                if overlaps(&placed) {
                    return Ok(Some(false));
                }
                placed.insert(Crystal {
                    id,
                    uuid,
                    pose: EntityPose {
                        pos: center,
                        ..Default::default()
                    },
                    showing_base: false,
                    beam: None,
                    invulnerable: false,
                    fire_ticks: 0,
                });
                placed.changed = true;
                inserted = true;
                Ok(Some(true))
            })?;
            if inserted && sim.dimension == crate::level::BuiltinDimension::End {
                sim.try_respawn_dragon(above);
            }
            Ok(())
        })
    }
}

#[test]
fn scaffold_placement_ignores_the_cached_collision_shape() {
    let registry = crate::registry::terrain_registry(&[farming::scaffold::ID, "minecraft:stone"]);
    let shapes = |id| World::placement_shapes(&registry, [0, 64, 0], &BlockState::new(id)).unwrap();
    assert!(shapes(farming::scaffold::ID).is_empty());
    assert!(!shapes("minecraft:stone").is_empty());
}
