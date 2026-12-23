//! ArmorStandItem uses the unadjusted destination for the collision test,
//! then EntityType.getYOffset sweeps from one block up to one block down.
use super::*;
use super::use_stand::StandRewards;
use crate::drops::motion::{Blocks, bounded_motion};
use crate::physics::collide;

impl ArmorStand {
    // LivingEntity.travel with zero steering input. Pistons, flowing
    // fluids and geysers can still impart velocity on all three axes.
    fn travel(
        &mut self,
        sim: &Simulation,
        chunks: &Chunks,
        live: &TickWorld,
        lids: &[CollisionBox],
    ) -> io::Result<[f64; 3]> {
        use crate::fluids::FluidKind;
        let body = self.body();
        let mut blocks = Blocks {
            registry: &sim.registry,
            block: |x: i32, y: i32, z: i32| {
                let loaded = chunks.get(&ChunkPos::new(x >> 4, z >> 4))?;
                sim.registry
                    .block_id(loaded.chunk.read().unwrap().block(x, y, z)?)
            },
        };
        let eye = self.pose.pos[1]
            + if self.appearance.small() {
                0.9875
            } else {
                1.7775
            };
        let fluid = match sim.fluids.as_deref() {
            Some(table) => blocks.contact(table, body, eye)?,
            None => Default::default(),
        };
        let speed =
            bounded_motion(fluid.push(self.pose.motion, false, sim.dimension.water_evaporates()))
                .map(|v| if v.abs() < 0.003 { 0. } else { v });
        if move_guard::blocked(sim.guard_velocity(), self.pose.pos, speed, |min, max| {
            live.owns_area(min, max)
        }) {
            self.pose.motion = [0.; 3];
            return Ok([0.; 3]);
        }
        let sweep = body.swept(speed);
        let first = sweep.min.map(|v| v.floor() as i32 >> 4);
        let last = sweep.max.map(|v| (v.ceil() as i32 - 1) >> 4);
        for z in first[2]..=last[2] {
            for x in first[0]..=last[0] {
                let key = ChunkPos::new(x, z);
                if key != self.pose.chunk()
                    && (!live.owns(key)
                        || !chunks.get(&key).is_some_and(|loaded| {
                            sim.gameplay_editable(loaded) && loaded.writing.strong_count() == 0
                        }))
                {
                    return Ok([0.; 3]);
                }
            }
        }
        let mut solids = blocks.obstacles(sweep)?;
        solids.extend(lids.iter().copied().filter(|b| b.intersects(&sweep)));
        let moved = collide(body, speed, &solids);
        let mut motion = std::array::from_fn(|i| if speed[i] == moved[i] { speed[i] } else { 0. });
        let water = fluid.depth(FluidKind::Water) > 0.;
        let lava = fluid.depth(FluidKind::Lava);
        let drag = if water || lava > 0. {
            if water || lava <= 0.4 {
                motion[1] = motion[1] * f64::from(0.8f32) - 0.005;
            } else {
                motion[1] *= 0.5;
            }
            if water {
                f64::from(0.8f32)
            } else {
                motion[1] -= 0.02;
                0.5
            }
        } else {
            motion[1] = (motion[1] - 0.08) * f64::from(0.98f32);
            let friction = if self.pose.grounded && (motion[0] != 0. || motion[2] != 0.) {
                let [x, y, z] = self.pose.pos;
                let below = [x, y - 0.500001, z].map(|v| v.floor() as i32);
                blocks.at(below)?.map_or(0.6, |(_, meta)| meta.friction)
            } else {
                1.
            };
            f64::from(friction * 0.91f32)
        };
        motion[0] *= drag;
        motion[2] *= drag;
        self.pose.grounded = speed[1] < 0. && moved[1] != speed[1];
        self.pose.pos = std::array::from_fn(|i| self.pose.pos[i] + moved[i]);
        self.pose.motion = bounded_motion(motion);
        for column in crate::drops::contact::Column::crossed(&mut blocks, body, moved)? {
            if farming::bubble::inside(sim, chunks, column, || self.contact_actor())? {
                column.apply(&mut self.pose.motion);
            }
        }
        blocks.slide_on_honey(self.body(), &mut self.pose)?;
        Ok(moved)
    }
}

fn obstacles(
    sim: &Simulation,
    chunks: &Chunks,
    body: CollisionBox,
) -> io::Result<Vec<CollisionBox>> {
    let mut blocks = Blocks {
        registry: &sim.registry,
        block: |x: i32, y: i32, z: i32| {
            let loaded = chunks.get(&ChunkPos::new(x >> 4, z >> 4))?;
            let chunk = loaded.chunk.read().unwrap();
            sim.registry.block_id(chunk.block(x, y, z)?)
        },
    };
    blocks.obstacles(body)
}

impl Simulation {
    pub(super) fn stand_position(
        &self,
        chunks: &Chunks,
        ground: &ground::Ground,
        clicked: [i32; 3],
        face: u8,
    ) -> io::Result<Option<[f64; 3]>> {
        let offset = match face {
            1 => [0, 1, 0],
            2 => [0, 0, -1],
            3 => [0, 0, 1],
            4 => [-1, 0, 0],
            5 => [1, 0, 0],
            _ => return Ok(None),
        };
        let [x, y, z] = clicked;
        let Some(old) = chunks.get(&ChunkPos::new(x >> 4, z >> 4)) else {
            return Ok(None);
        };
        let replaceable = {
            let chunk = old.chunk.read().unwrap();
            chunk
                .block(x, y, z)
                .and_then(|s| self.registry.block_id(s))
                .and_then(|id| self.registry.block_metadata(id))
                .is_some_and(|m| m.replaceable)
        };
        let [x, y, z] = if replaceable {
            clicked
        } else {
            std::array::from_fn(|i| clicked[i] + offset[i])
        };
        let key = ChunkPos::new(x >> 4, z >> 4);
        if !self.dimension.build_range().contains(&y)
            || chunks.get(&key).is_none_or(|c| !self.gameplay_editable(c))
        {
            return Ok(None);
        }
        let mut pos = [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5];
        let area = ArmorStand::bounds(pos);
        if self.blocks_building(key, area)
            || self.occupied(key, area, None)
            || ground.intersects_crystal(key, area)
            || !obstacles(self, chunks, area)?.is_empty()
        {
            return Ok(None);
        }
        let test = CollisionBox {
            min: [f64::from(x), f64::from(y - 1), f64::from(z)],
            max: [f64::from(x + 1), f64::from(y + 1), f64::from(z + 1)],
        };
        let solids = obstacles(self, chunks, test)?;
        pos[1] += 1. + collide(area.translated([0., 1., 0.]), [0., -2., 0.], &solids)[1];
        Ok(Some(pos))
    }

    pub(in crate::play::world::mobs) fn tick_stands(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
    ) -> io::Result<()> {
        let groups: Vec<_> = {
            let all = self.stands.lock().unwrap();
            chunks.entity_groups(live, &all)
        };
        if groups.is_empty() {
            return Ok(());
        }
        let lids = chunks.piston_lid_obstacles(6);
        for (key, mut stands) in groups {
            if chunks
                .get(&key)
                .is_none_or(|c| !self.gameplay_editable(c) || c.writing.strong_count() != 0)
            {
                continue;
            }
            let mut drops = StandRewards::default();
            let mut departures = Vec::new();
            let residents = stands.len();
            for stand in &mut stands {
                let fixed = stand.appearance.marker() || stand.appearance.no_gravity;
                let before = if fixed {
                    damage::Contact::default()
                } else {
                    damage::Contact::sample(self, chunks, stand.body())?
                };
                if stand.fire_ticks > 0 {
                    if stand.fire_ticks % 20 == 0
                        && !before.immersed
                        && stand.hurt_by(
                            self,
                            chunks,
                            ground,
                            StandCause::Burning,
                            1.,
                            &mut drops,
                        )?
                    {
                        stand.health = 0.;
                        continue;
                    }
                    stand.fire_ticks -= 1;
                }
                if self.outside_world(stand.pose.pos[1])
                    && stand.hurt_by(self, chunks, ground, StandCause::Void, 4., &mut drops)?
                {
                    stand.health = 0.;
                    continue;
                }
                stand.ticks = stand.ticks.saturating_add(1);
                let start = stand.pose.pos;
                if fixed {
                    if !stand.appearance.marker()
                        && let Some(request) = self.object_portal(stand, start, chunks)
                    {
                        departures.push(request);
                    }
                    continue;
                }
                let body = stand.body();
                let moved = stand.travel(self, chunks, live, &lids)?;
                let contact = if moved == [0.; 3] {
                    before
                } else {
                    damage::Contact::swept(self, chunks, body, moved)?
                };
                if stand.contact(self, chunks, ground, &contact, &mut drops)? {
                    stand.health = 0.;
                } else if let Some(request) = self.object_portal(stand, start, chunks) {
                    departures.push(request);
                }
            }
            stands.retain(|s| s.health > 0.);
            let _publication = self.rewards.read().unwrap();
            let mut all = self.stands.lock().unwrap();
            for request in departures {
                self.detach_object(request, &mut stands);
            }
            // A stand moving across a boundary must be visited only once.
            // The original snapshot precedes any newly appended arrivals.
            if let Some(mut current) = all.remove(&key)
                && current.len() > residents
            {
                stands.extend(current.drain(residents..));
            }
            for i in (0..stands.len()).rev() {
                let dest = stands[i].pose.chunk();
                if dest != key {
                    all.entry(dest).or_default().push(stands.remove(i));
                }
            }
            if !stands.is_empty() {
                all.insert(key, stands);
            }
            drop(all);
            drops.publish(ground);
        }
        Ok(())
    }
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn armor_stand_honey_slide_uses_post_travel_velocity() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let host = crate::play::LocalServer::start(root.path(), 0, registry)?;
    let key = ChunkPos::new(2, 2);
    let (view, _) = host.world.watch(key)?;
    host.world_command("setblock 40 65 40 honey_block")?;
    let simulation = host.world.mobs.clone();
    let live = host.world.live.clone();
    let motion = host.world.call(key, move |chunks| -> io::Result<_> {
        let mut stand = ArmorStand::new(
            1,
            EntityPose {
                pos: [41.1875, 66., 40.5],
                motion: [0., -0.4, 0.1],
                ..Default::default()
            },
        )?;
        stand.travel(simulation.get().unwrap(), chunks, &live, &[])?;
        Ok(stand.pose.motion)
    })??;
    assert_eq!(motion[1], -0.13 * f64::from(0.98_f32));
    assert!(motion[2] > 0. && motion[2] < 0.02);
    drop(view);
    host.shutdown()
}

#[test]
fn armor_stand_destruction_commits_replacement_drops_and_experience() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let settings = crate::play::PlaySettings {
        armor_stand_events: Some(Arc::new(|event| {
            if let Some(death) = event.death {
                death.drops = vec![Item::new("diamond", 2).unwrap()];
                death.experience = 7;
            }
            true
        })),
        ..Default::default()
    };
    let host = crate::play::LocalServer::with_settings(root.path(), 0, registry, settings)?;
    let key = ChunkPos::new(2, 2);
    let (_view, _) = host.world.watch(key)?;
    let simulation = host.world.mobs.clone();
    let ground = host.world.ground.clone();
    let live = host.world.live.clone();
    let stand_id = host.world.call(key, move |chunks| -> io::Result<i32> {
        let sim = simulation.get().unwrap();
        let mut stand = ArmorStand::new(
            sim.allocate()?,
            EntityPose { pos: [40.5, 80., 40.5], ..Default::default() },
        )?;
        stand.health = 1.;
        stand.fire_ticks = 20;
        stand.appearance.no_gravity = true;
        Arc::make_mut(&mut stand.equipment)[0] = Some(Item::new("iron_pickaxe", 1)?);
        let id = stand.id;
        sim.stands.lock().unwrap().entry(key).or_default().push(stand);
        sim.tick_stands(chunks, &live, ground.get().unwrap())?;
        assert!(sim.stand(key, id).is_none());
        Ok(id)
    })??;
    let drops = host.world.drops(key, 0);
    let items = drops.items.values().filter_map(|drop| drop.item()).cloned().collect::<Vec<_>>();
    assert_eq!(items, [Item::new("diamond", 2)?]);
    assert_eq!(drops.orbs.values().map(|orb| orb.value() * orb.count()).sum::<i32>(), 7);
    assert!(!drops.orbs.contains_key(&stand_id));
    host.shutdown()
}
