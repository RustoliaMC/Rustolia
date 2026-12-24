//! TntBlock and PrimedTnt. Resolve the current actor from a saved UUID
//! only on detonation. Chained entities start on the following owner pass.
use super::*;
use crate::play::{TntAction, TntEvent, TntSource};
use crate::random::{RandomSource, XoroshiroRandomSource};
use crate::registry::CollisionBox;
use farming::blast::{self, BlastSource};

mod ignite;
pub(super) mod saved;

pub(in crate::play::world) const ID: &str = "minecraft:tnt";
const HEIGHT: f64 = 0.98f32 as f64;
pub(super) const POWER: f32 = 4.;
pub(super) type Groups = HashMap<ChunkPos, Vec<Primed>>;
type Pos = [i32; 3];

fn cell([x, _, z]: Pos) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}

#[derive(Clone, Copy)]
pub(in crate::play::world) struct Primed {
    pub id: i32,
    pub(super) uuid: [u8; 16],
    pub(super) pose: EntityPose,
    pub(super) fuse: i32,
    pub(super) block: Option<saved::Block>,
    pub(super) radius: f32,
    pub(super) owner: Option<[u8; 16]>,
    pub(super) portal_cooldown: i32,
    pub(super) used_portal: bool,
    pub(super) ticks: i32,
    pub(super) precise: bool,
    pub(super) no_gravity: bool,
}

impl Primed {
    fn source(&self, player: i32) -> TntSource {
        TntSource {
            minecart: false,
            id: self.id,
            uuid: self.uuid,
            pose: self.pose,
            fuse: self.fuse,
            radius: self.radius,
            player,
        }
    }

    pub(super) fn contact_actor(&self) -> crate::play::PlateEntity {
        crate::play::PlateEntity::Primed(self.source(-1), self.owner)
    }

    pub(in crate::play::world) fn body(&self) -> CollisionBox {
        let [x, y, z] = self.pose.pos;
        let r = HEIGHT / 2.;
        CollisionBox {
            min: [x - r, y, z - r],
            max: [x + r, y + HEIGHT, z + r],
        }
    }

    fn move_tick(
        &mut self,
        sim: &Simulation,
        chunks: &Chunks,
        settings: crate::config::TntSettings,
        live: &TickWorld,
        terrain: &HashMap<ChunkPos, Arc<ChunkData>>,
        lids: &[CollisionBox],
    ) -> io::Result<()> {
        let range = sim.dimension.build_range();
        let mut blocks = crate::drops::motion::Blocks {
            registry: &sim.registry,
            block: |x: i32, y: i32, z: i32| {
                if !range.contains(&y) {
                    return sim.registry.default_block_state("minecraft:air");
                }
                match terrain.get(&cell([x, y, z])) {
                    Some(data) => sim.registry.block_id(data.block(x, y, z)?),
                    None => sim.registry.default_block_state("minecraft:bedrock"),
                }
            },
        };
        let body = self.body();
        let start = self.pose.pos;
        let mut velocity = crate::drops::motion::bounded_motion(self.pose.motion);
        if !self.no_gravity {
            velocity[1] = (velocity[1] - 0.04).max(-crate::drops::motion::MAX_COMPONENT);
        }
        if move_guard::blocked(sim.guard_velocity(), start, velocity, |min, max| {
            live.owns_area(min, max)
        }) {
            velocity = [0.; 3];
        } else {
            let sweep = body.swept(velocity);
            let mut shapes = blocks.obstacles(sweep)?;
            shapes.extend(lids.iter().filter(|b| b.intersects(&sweep)).copied());
            let movement = crate::physics::collide(body, velocity, &shapes);
            self.pose.grounded = movement[1] != velocity[1] && velocity[1] < 0.;
            self.precise = movement != velocity;
            let norm = |v: [f64; 3]| v.into_iter().map(|n| n * n).sum::<f64>();
            if norm(movement) > 1e-7 || norm(velocity) - norm(movement) < 1e-7 {
                for (p, d) in self.pose.pos.iter_mut().zip(movement) {
                    *p += d;
                }
            }
            for i in 0..3 {
                if movement[i] != velocity[i] {
                    velocity[i] = 0.;
                }
            }
        }
        if terrain.contains_key(&self.pose.chunk()) {
            let delta = std::array::from_fn(|i| self.pose.pos[i] - start[i]);
            for column in crate::drops::contact::Column::crossed(&mut blocks, body, delta)? {
                self.pose.motion = velocity;
                if farming::bubble::inside(sim, chunks, column, || self.contact_actor())? {
                    column.apply(&mut velocity);
                }
            }
        }
        for (i, v) in velocity.iter_mut().enumerate() {
            *v *= f64::from(0.98f32);
            if self.pose.grounded {
                *v *= if i == 1 { -0.5 } else { 0.7 };
            }
        }
        self.ticks = self.ticks.saturating_add(1);
        if self.fuse > 1
            && let Some(table) = sim.fluids.as_deref()
        {
            let water =
                blocks.contact(table, self.body(), self.pose.pos[1] + f64::from(0.15f32))?;
            if settings.prevent_moving_in_water {
                self.precise |= water.depth(crate::fluids::FluidKind::Water) > 0.;
            } else {
                velocity = water.push(velocity, false, sim.dimension.water_evaporates());
            }
        }
        self.pose.motion = crate::drops::motion::bounded_motion(velocity);
        self.precise |= blocks.slide_on_honey(self.body(), &mut self.pose)?;
        Ok(())
    }
}

impl Simulation {
    pub(in crate::play::world) fn new_tnt(
        &self,
        [x, y, z]: Pos,
        owner: Option<[u8; 16]>,
        short: bool,
    ) -> io::Result<Primed> {
        let mut uuid = [0; 16];
        getrandom::fill(&mut uuid).map_err(io::Error::other)?;
        // PrimedTnt's constructor uses its own random, separate from the
        // level stream that selects the shortened fuse on chain reactions.
        let mut rng = XoroshiroRandomSource::new(i64::from_ne_bytes(uuid[..8].try_into().unwrap()));
        let angle = rng.next_double() * f64::from(std::f32::consts::TAU);
        uuid[6] = uuid[6] & 15 | 64;
        uuid[8] = uuid[8] & 63 | 128;
        let fuse = if short {
            farming::precipitation::with_level_random(|r| Ok(10 + r.next_bounded(20)))?
        } else {
            80
        };
        Ok(Primed {
            id: self.allocate()?,
            uuid,
            owner,
            pose: EntityPose {
                pos: [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5],
                motion: [-angle.sin() * 0.02, f64::from(0.2f32), -angle.cos() * 0.02],
                ..Default::default()
            },
            ticks: 0,
            fuse,
            block: None,
            radius: POWER,
            precise: false,
            no_gravity: false,
            portal_cooldown: 0,
            used_portal: false,
        })
    }

    pub(in crate::play::world) fn publish_tnt(&self, entities: Vec<Primed>) {
        if entities.is_empty() {
            return;
        }
        let mut entities = entities;
        for t in &mut entities {
            if let Some(block) = &mut t.block {
                block.wire_id = block.resolve(&self.registry);
            }
        }
        let mut all = self.tnt.lock().unwrap();
        for t in entities {
            all.entry(t.pose.chunk()).or_default().push(t);
        }
    }

    pub(in crate::play::world) fn tnt_event(
        &self,
        chunk: &Arc<ChunkData>,
        pos: Pos,
        action: TntAction,
    ) -> Option<(f32, bool)> {
        let Some(handler) = &self.tnt_events else {
            return Some((
                match action {
                    TntAction::Prime(source) => source.radius,
                    TntAction::IgniteCart(source) => source.fuse as f32,
                    _ => POWER,
                },
                false,
            ));
        };
        let owner = self.owner.upgrade()?;
        if !owner.owns(chunk.pos()) || chunk.pos() != cell(pos) {
            return None;
        }
        handler(TntEvent {
            pos,
            chunk: chunk.clone(),
            action,
            owner,
        })
    }

    pub(super) fn push_tnt(&self, gust: &Gust<'_>, factor: f64) {
        let mut all = self.tnt.lock().unwrap();
        for group in all
            .iter_mut()
            .filter(|(key, _)| gust.loaded(**key))
            .map(|(_, v)| v)
        {
            for t in group {
                if !gust.affects(t.id, t.uuid) {
                    continue;
                }
                // ServerExplosion uses the feet for this entity's direction.
                if let Some(delta) = gust.scaled_impulse(t.pose.pos, t.pose.pos, t.body(), factor) {
                    crate::drops::motion::push(&mut t.pose.motion, delta);
                }
            }
        }
    }

    pub(in crate::play::world) fn tick_tnt(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
    ) -> io::Result<()> {
        let mut pending = Vec::new();
        {
            let all = self.tnt.lock().unwrap();
            if all.is_empty() {
                return Ok(());
            }
            for &key in chunks.entity_ticking_keys().iter() {
                let Some(loaded) = chunks.get(&key) else {
                    continue;
                };
                if let Some(group) = all.get(&key)
                    && self.gameplay_editable(loaded)
                    && loaded.writing.strong_count() == 0
                    && live.owns(key)
                    && live
                        .tick_readiness(key)
                        .is_some_and(|s| s.status == FullChunkStatus::EntityTicking)
                {
                    pending.extend(group.iter().map(|t| (t.id, key)));
                }
            }
        }
        if pending.is_empty() {
            return Ok(());
        }
        let settings = self.reload.get(self.tnt_settings, |s| s.tnt_settings);
        let limit = if settings.max_per_tick > 0 {
            settings.max_per_tick as usize
        } else {
            usize::MAX
        };
        if pending.len() > limit {
            pending.select_nth_unstable_by_key(limit, |t| t.0);
            pending.truncate(limit);
        }
        pending.sort_unstable_by_key(|t| t.0);
        let mut lids = chunks.piston_lid_obstacles(6);
        let mut terrain = HashMap::new();
        // SpigotWorldConfig.maxTntTicksPerTick is counted per Folia region.
        for (id, key) in pending {
            // An earlier explosion can have pushed this entity. Read its
            // latest velocity and the freshly committed surroundings.
            let Some(mut t) = self
                .tnt
                .lock()
                .unwrap()
                .get(&key)
                .and_then(|list| list.iter().find(|t| t.id == id))
                .copied()
            else {
                continue;
            };
            // Motion is bounded to 16 blocks per axis. Two columns cover
            // the swept body plus overhanging collision and fluid neighbors.
            for pos in grid(key) {
                if let std::collections::hash_map::Entry::Vacant(entry) = terrain.entry(pos)
                    && let Some(loaded) = chunks.get(&pos)
                    && self.gameplay_editable(loaded)
                    && loaded.writing.strong_count() == 0
                    && live.owns(pos)
                {
                    entry.insert(loaded.chunk.read().unwrap().clone());
                }
            }
            t.pose.motion = crate::drops::motion::bounded_motion(t.pose.motion);
            let start = t.pose.pos;
            t.move_tick(self, chunks, settings, live, &terrain, &lids)?;
            let removed = self.outside_world(t.pose.pos[1]) || t.pose.validate().is_err();
            if !removed && !terrain.contains_key(&t.pose.chunk()) {
                continue;
            }
            // PrimedTnt applies inside-block effects before its fuse ticks.
            // Call back with no resident or checkpoint locks held.
            let departure = if removed {
                None
            } else {
                self.object_portal(&mut t, start, chunks)
            };
            let removed = removed
                || settings
                    .height_limit
                    .is_some_and(|y| t.pose.pos[1] > f64::from(y));
            t.fuse = t.fuse.saturating_sub(1);
            {
                let _publication = self.rewards.read().unwrap();
                let mut all = self.tnt.lock().unwrap();
                let Some(group) = all.get_mut(&key) else {
                    continue;
                };
                let Some(index) = group.iter().position(|other| other.id == id) else {
                    continue;
                };
                if !removed && t.fuse > 0 && t.pose.chunk() == key {
                    group[index] = t;
                    if let Some(request) = departure {
                        self.detach_object(request, group);
                        if group.is_empty() {
                            all.remove(&key);
                        }
                    }
                    continue;
                }
                group.remove(index);
                if group.is_empty() {
                    all.remove(&key);
                }
                if removed {
                    continue;
                }
                if t.fuse > 0 {
                    let group = all.entry(t.pose.chunk()).or_default();
                    group.push(t);
                    if let Some(request) = departure {
                        self.detach_object(request, group);
                        if group.is_empty() {
                            all.remove(&t.pose.chunk());
                        }
                    }
                    continue;
                }
            }
            if !self.clock.rules().tnt_explodes {
                continue;
            }
            let player = t
                .owner
                .and_then(|uuid| {
                    self.players
                        .current_id(uuid)
                        .filter(|&id| self.players.shot_player(id, live) == Some(uuid))
                })
                .unwrap_or(-1);
            let source = t.source(player);
            let pos = t.pose.pos.map(|n| n.floor() as i32);
            let Some(data) = terrain.get(&t.pose.chunk()) else {
                continue;
            };
            let Some((radius, fire)) = self.tnt_event(data, pos, TntAction::Prime(source)) else {
                continue;
            };
            terrain.clear();
            let mut center = t.pose.pos;
            center[1] += HEIGHT * 0.0625;
            blast::explode(
                self,
                chunks,
                ground,
                flow,
                center,
                BlastSource::Tnt {
                    source,
                    owner: t.owner,
                    radius,
                    fire,
                    visual: true,
                    used_portal: t.used_portal,
                },
            )?;
            lids = chunks.piston_lid_obstacles(6);
        }
        Ok(())
    }
}

impl World {
    pub(in crate::play) fn tnt_snapshot(
        &self,
        view: TrackingView<'_>,
    ) -> Vec<(TntSource, i32, bool, Option<u32>)> {
        let Some(sim) = self.mobs.get() else {
            return Vec::new();
        };
        let all = sim.tnt.lock().unwrap();
        if all.is_empty() {
            return Vec::new();
        }
        view.grid()
            .filter_map(|key| all.get(&key))
            .flatten()
            .map(|t| {
                (
                    t.source(-1),
                    t.ticks,
                    t.precise,
                    t.block.as_ref().and_then(|b| b.wire_id),
                )
            })
            .collect()
    }
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn primed_tnt_slides_on_honey_after_motion_drag() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let host = crate::play::LocalServer::start(root.path(), 0, registry)?;
    let key = ChunkPos::new(2, 2);
    let (view, _) = host.world.watch(key)?;
    host.world_command("setblock 40 65 40 honey_block")?;
    let terrain = HashMap::from([(key, view.chunk(key).unwrap())]);
    let simulation = host.world.mobs.clone();
    let live = host.world.live.clone();
    let motion = host.world.call(key, move |chunks| -> io::Result<_> {
        let sim = simulation.get().unwrap();
        let mut tnt = sim.new_tnt([40, 66, 40], None, false)?;
        tnt.pose.pos[0] = 40.9375 + HEIGHT * 0.5;
        tnt.pose.motion = [0., -0.4, 0.1];
        tnt.move_tick(sim, chunks, sim.tnt_settings, &live, &terrain, &[])?;
        Ok(tnt.pose.motion)
    })??;
    assert_eq!(motion[1], -0.13 * f64::from(0.98_f32));
    assert!(motion[2] > 0. && motion[2] < 0.02);
    drop(view);
    host.shutdown()
}

#[test]
fn primed_tnt_round_trips_canvas_power_limit() -> io::Result<()> {
    let mut uuid = [1; 16];
    uuid[6] = 0x41;
    uuid[8] = 0x81;
    let source = Primed {
        id: 1,
        uuid,
        pose: Default::default(),
        fuse: 40,
        block: None,
        radius: 128.,
        owner: None,
        portal_cooldown: 0,
        used_portal: false,
        ticks: 0,
        precise: false,
        no_gravity: false,
    };
    let mut tag = crate::nbt::Compound::new();
    Primed::write_all(&mut tag, vec![source])?;
    let loaded = Primed::read_all(tag.get("PrimedTnt"), &mut HashSet::new(), &mut || Ok(2))?;
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].radius, 128.);
    assert_eq!(loaded[0].source(-1).radius, 128.);
    assert!(
        Primed {
            radius: 129.,
            ..source
        }
        .save()
        .is_err()
    );
    Ok(())
}
