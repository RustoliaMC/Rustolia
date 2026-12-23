//! PistonMovingBlockEntity.moveCollidedEntities and moveStuckEntities.
//! The two half-block sweeps share the normal collision paths for residents,
//! projectiles, ground stacks, and players.
use super::*;
use crate::play::world::PistonSweep;
use crate::registry::CollisionBox;

impl PistonSweep {
    fn axis(&self) -> Option<usize> {
        [1, 1, 2, 2, 0, 0].get(self.movement).copied()
    }

    fn sign(&self) -> f64 {
        if self.movement.is_multiple_of(2) {
            -1.
        } else {
            1.
        }
    }

    pub(in crate::play) fn touches(&self, body: CollisionBox) -> bool {
        self.strips
            .iter()
            .any(|strip| body.intersects_entity(strip))
            || self.honey.is_some_and(|h| body.intersects_entity(&h))
    }

    // Slime sets velocity on all entities in the union of its original
    // box and swept strip, before checking the leading face for overlap.
    pub(in crate::play) fn bounce(&self, body: CollisionBox, motion: &mut [f64; 3]) -> bool {
        if !self.slime {
            return false;
        }
        let Some(axis) = self.axis() else {
            return false;
        };
        let mut back = [0.; 3];
        back[axis] = -self.sign();
        if !self
            .strips
            .iter()
            .any(|strip| body.intersects_entity(&strip.swept(back)))
        {
            return false;
        }
        motion[axis] = self.sign();
        true
    }

    pub(in crate::play) fn displace(
        &self,
        body: CollisionBox,
        grounded: bool,
        totals: &mut [f64; 3],
        mut collide: impl FnMut(CollisionBox, [f64; 3]) -> io::Result<CollisionBox>,
    ) -> io::Result<()> {
        let Some(axis) = self.axis() else {
            return Ok(());
        };
        let sign = self.sign();
        let mut push = |body, amount: f64| {
            // Charge requested motion, not the distance left after collision.
            let previous = crate::drops::motion::finite_or_zero(totals[axis]).clamp(-0.51, 0.51);
            let total = (previous + amount).clamp(-0.51, 0.51);
            totals[axis] = total;
            if (total - previous).abs() <= f64::from(1.0e-5f32) {
                return Ok(body);
            }
            let mut delta = [0.; 3];
            delta[axis] = total - previous;
            collide(body, delta)
        };
        let mut depth = 0f64;
        for strip in &self.strips {
            if body.intersects_entity(strip) {
                depth = depth.max(if sign > 0. {
                    strip.max[axis] - body.min[axis]
                } else {
                    body.max[axis] - strip.min[axis]
                });
            }
        }
        let mut body = body;
        if depth > 0. {
            body = push(body, sign * (depth.min(0.5) + 0.01))?;
            if self.retracting_base {
                // fixEntityWithinPistonBase ejects toward the opposite face
                // only if the intersected part has the full penetration.
                let min = self.pos.map(f64::from);
                let base = CollisionBox {
                    min,
                    max: min.map(|v| v + 1.),
                };
                if body.intersects_entity(&base) {
                    let (d, clipped) = if sign > 0. {
                        (
                            body.max[axis] - min[axis],
                            body.max[axis].min(base.max[axis]) - min[axis],
                        )
                    } else {
                        (
                            base.max[axis] - body.min[axis],
                            base.max[axis] - body.min[axis].max(min[axis]),
                        )
                    };
                    if ((d + 0.01) - (clipped + 0.01)).abs() < 0.01 {
                        body = push(body, -sign * ((d + 0.01).min(0.5) + 0.01))?;
                    }
                }
            }
        }
        if grounded
            && axis != 1
            && let Some(h) = self.honey
            && body.intersects_entity(&h)
        {
            let center = |i: usize| (body.min[i] + body.max[i]) * 0.5;
            if [0, 2]
                .iter()
                .all(|&i| (h.min[i]..=h.max[i]).contains(&center(i)))
            {
                push(body, sign * 0.5)?;
            }
        }
        Ok(())
    }
}

impl Simulation {
    pub(in crate::play::world) fn push_piston(
        &self,
        live: &TickWorld,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        sweep: &PistonSweep,
    ) {
        let [x, _, z] = sweep.pos;
        let source = ChunkPos::new(x >> 4, z >> 4);
        if sweep.axis().is_none() || !live.owns(source) {
            return;
        }
        self.players.piston_push(live, source, sweep);
        // All moved cells and body margins fit inside this neighborhood.
        // Capture terrain before taking either entity lock.
        let mut terrain = HashMap::new();
        for cz in (source.z - 1)..=(source.z + 1) {
            for cx in (source.x - 1)..=(source.x + 1) {
                let cell = ChunkPos::new(cx, cz);
                if let Some(loaded) = chunks
                    .get(&cell)
                    .filter(|c| c.editable && !c.copied && c.writing.strong_count() == 0)
                    && live.owns(cell)
                {
                    terrain.insert(cell, loaded.chunk.read().unwrap().clone());
                }
            }
        }
        let block = |x: i32, y: i32, z: i32| {
            let chunk = terrain.get(&ChunkPos::new(x >> 4, z >> 4))?;
            self.registry.block_id(chunk.block(x, y, z)?)
        };
        let lids = chunks.piston_lid_obstacles(sweep.movement);
        let decorations = self.push_decorations(chunks, live, ground, sweep);
        let (tick, budget) = &mut chunks.piston_deltas;
        if *tick != sweep.tick {
            *tick = sweep.tick;
            budget.clear();
        }
        let _publication = self.rewards.read().unwrap();
        ground.push_piston(&terrain, sweep, &lids, budget);
        self.push_piston_vehicles(&terrain, sweep, &lids, budget);
        self.push_piston_objects(&terrain, sweep, &lids, budget);
        let mut state = self.state.lock().unwrap();
        let mut transfers = Vec::new();
        for cell in terrain.keys() {
            let Some(group) = state.by_chunk.get_mut(cell) else {
                continue;
            };
            let mut i = 0;
            while i < group.len() {
                let mob = &group[i];
                let body = mob.body(mob.pose.pos);
                let mut velocity = mob.pose.motion;
                if mob.health <= 0. || (!sweep.bounce(body, &mut velocity) && !sweep.touches(body))
                {
                    i += 1;
                    continue;
                }
                let list = Arc::make_mut(group);
                let mob = &mut list[i];
                let old = mob.pose;
                mob.pose.motion = velocity;
                let result = sweep.displace(
                    body,
                    old.grounded,
                    budget.entry(mob.id).or_default(),
                    |_, delta| {
                        let before = mob.pose;
                        mob.push_lid(&self.registry, &block, delta, &lids)?;
                        if delta[1] != 0. {
                            mob.pose.grounded = delta[1] < 0.
                                && (mob.pose.pos[1] - before.pos[1] - delta[1]).abs()
                                    > crate::physics::EPSILON;
                        }
                        Ok(mob.body(mob.pose.pos))
                    },
                );
                if result.is_err()
                    || !terrain.contains_key(&mob.pose.chunk())
                    || mob.pose.validate().is_err()
                {
                    mob.pose = old;
                }
                if mob.pose.chunk() != *cell {
                    transfers.push(list.remove(i));
                } else {
                    i += 1;
                }
            }
        }
        for mob in transfers {
            state.insert(mob);
        }
        drop(state);
        match decorations {
            Ok(losses) => losses.publish(self, chunks, ground),
            Err(error) => eprintln!(
                "Piston could not remove attached entities at {:?}: {error}",
                sweep.pos
            ),
        }
    }

    /// Set slime velocity before clipping positional displacement. This
    /// pass must not tick gravity, fuse or fall age. No-gravity stands use
    /// Entity.move's noPhysics branch. Markers ignore pistons entirely.
    fn push_piston_objects(
        &self,
        terrain: &boats::Terrain,
        sweep: &PistonSweep,
        lids: &[CollisionBox],
        budget: &mut HashMap<i32, [f64; 3]>,
    ) {
        let mut blocks = boats::blocks(&self.registry, terrain);
        let mut push =
            |id, mut pose: EntityPose, body: CollisionBox, noclip: bool| -> Option<EntityPose> {
                if !sweep.bounce(body, &mut pose.motion) && !sweep.touches(body) {
                    return None;
                }
                sweep
                    .displace(
                        body,
                        pose.grounded,
                        budget.entry(id).or_default(),
                        |body, delta| {
                            let area = body.swept(delta);
                            if !boats::loaded(terrain, area) {
                                return Ok(body);
                            }
                            let shift = if noclip {
                                delta
                            } else {
                                let mut shapes = blocks.obstacles(area)?;
                                shapes.extend(lids.iter().copied().filter(|b| area.intersects(b)));
                                crate::physics::collide(body, delta, &shapes)
                            };
                            for i in 0..3 {
                                pose.pos[i] += shift[i];
                                if (shift[i] - delta[i]).abs() > crate::physics::EPSILON {
                                    pose.motion[i] = 0.;
                                }
                            }
                            if !noclip && delta[1] != 0. {
                                pose.grounded = shift[1] != delta[1] && delta[1] < 0.;
                            }
                            Ok(body.translated(shift))
                        },
                    )
                    .ok()?;
                (pose.validate().is_ok() && terrain.contains_key(&pose.chunk())).then_some(pose)
            };
        // Reindex only after visiting every original group. A chunk-edge
        // sweep must not apply a second impulse in the destination chunk.
        fn displace<T>(
            groups: &mut HashMap<ChunkPos, Vec<T>>,
            terrain: &boats::Terrain,
            mut move_one: impl FnMut(&mut T) -> Option<ChunkPos>,
        ) {
            if groups.is_empty() {
                return;
            }
            let mut moved = Vec::new();
            for key in terrain.keys() {
                let Some(group) = groups.get_mut(key) else {
                    continue;
                };
                for i in (0..group.len()).rev() {
                    if let Some(dest) = move_one(&mut group[i])
                        && dest != *key
                    {
                        moved.push((dest, group.remove(i)));
                    }
                }
                if group.is_empty() {
                    groups.remove(key);
                }
            }
            for (dest, entity) in moved {
                groups.entry(dest).or_default().push(entity);
            }
        }
        displace(&mut self.tnt.lock().unwrap(), terrain, |t| {
            t.pose = push(t.id, t.pose, t.body(), false)?;
            t.precise = true;
            Some(t.pose.chunk())
        });
        displace(&mut self.stands.lock().unwrap(), terrain, |s| {
            if s.appearance.marker() {
                return None;
            }
            s.pose = push(s.id, s.pose, s.body(), s.appearance.no_gravity)?;
            Some(s.pose.chunk())
        });
        // The online-owner snapshot is taken outside the projectile mutex.
        if !self.shots.lock().unwrap().is_empty() {
            let owners = self.players.pearl_owners();
            displace_shared(
                &mut self.shots.lock().unwrap(),
                terrain,
                |flight| {
                    let shot = &flight.shot;
                    if !flight.can_push(|owner| owners.contains_key(&owner)) {
                        return None;
                    }
                    let mut pose = push(shot.id, shot.pose, shot.body(), shot.returning())?;
                    if !matches!(shot.kind, crate::thrown::Kind::Firework { .. }) {
                        pose.grounded = false;
                    }
                    (pose != shot.pose).then_some(pose)
                },
                |flight, pose| {
                    let shot = &mut flight.shot;
                    shot.impulse_revision = shot.impulse_revision.wrapping_add(1);
                    shot.pose = pose;
                },
            );
        }
        displace(&mut self.bullets.lock().unwrap(), terrain, |bullet| {
            // ShulkerBullet uses Entity.move's noPhysics path.
            let pose = push(bullet.id, bullet.pose, bullet.body(), true)?;
            if pose != bullet.pose {
                bullet.impulse_revision = bullet.impulse_revision.wrapping_add(1);
            }
            bullet.pose = pose;
            Some(pose.chunk())
        });
        displace_shared(
            &mut self.falls.lock().unwrap(),
            terrain,
            |f| push(f.id, f.pose, f.body(), false),
            |f, pose| f.pose = pose,
        );
    }
}

fn displace_shared<T: Clone>(
    groups: &mut HashMap<ChunkPos, Arc<Vec<T>>>,
    terrain: &boats::Terrain,
    mut displaced_pose: impl FnMut(&T) -> Option<EntityPose>,
    mut update: impl FnMut(&mut T, EntityPose),
) {
    if groups.is_empty() {
        return;
    }
    let mut moved = Vec::new();
    for key in terrain.keys() {
        let Some(group) = groups.get_mut(key) else {
            continue;
        };
        for i in (0..group.len()).rev() {
            if let Some(pose) = displaced_pose(&group[i]) {
                let list = Arc::make_mut(group);
                update(&mut list[i], pose);
                if pose.chunk() != *key {
                    moved.push((pose.chunk(), list.remove(i)));
                }
            }
        }
        if group.is_empty() {
            groups.remove(key);
        }
    }
    for (dest, entity) in moved {
        Arc::make_mut(groups.entry(dest).or_default()).push(entity);
    }
}

#[test]
fn piston_sweeps_projectiles_across_chunks_and_shares_the_step_budget() -> io::Result<()> {
    use crate::auxiliary::EntityRecord;
    use crate::nbt::Tag;
    use crate::player_data::Item;
    use crate::random::LegacyRandomSource;
    use crate::thrown::{Hit, Thrown};

    let root = tempfile::tempdir()?;
    let (world, executor, _roster) = live_loot_tests::world(root.path(), &[], Default::default())?;
    let sim = world.mobs.get().unwrap();
    let left = ChunkPos::new(0, 0);
    let right = ChunkPos::new(1, 0);
    let mut wall = crate::storage::flat_chunk(right);
    wall.set_block(16, 70, 2, BlockState::new("minecraft:stone"))
        .map_err(io::Error::other)?;
    let terrain = HashMap::from([
        (left, Arc::new(crate::storage::flat_chunk(left))),
        (right, Arc::new(wall)),
    ]);
    let flight = |id, x, z| -> io::Result<thrown::Flight> {
        let mut shot = Thrown::launch(
            id,
            12,
            Item::new("snowball", 1)?,
            EntityPose::default(),
            1.62,
            &mut LegacyRandomSource::new(9),
        )?;
        shot.pose.pos = [x, 70., z];
        shot.pose.motion = [0.2, 0., 0.3];
        Ok(thrown::Flight::new(shot, [7; 16]))
    };
    let mut retired = flight(103, 15.875, 1.5)?;
    retired.shot.hit = Some(Hit::Block([15, 70, 1], 2));
    let retired_pose = retired.shot.pose;
    sim.shots.lock().unwrap().insert(
        left,
        Arc::new(vec![
            flight(101, 15.875, 1.5)?,
            flight(102, 15.75, 2.5)?,
            retired,
        ]),
    );

    let bullet_pose = EntityPose {
        pos: [15.875, 70., 2.5],
        motion: [0.2, 0., 0.3],
        ..Default::default()
    };
    let mut uuid = [4; 16];
    uuid[6] = 0x40;
    uuid[8] = 0x80;
    let mut record = EntityRecord::create("minecraft:shulker_bullet", uuid, bullet_pose)?;
    record.insert("Owner", Tag::IntArray(vec![7; 4]));
    record.insert("Steps", Tag::Int(0));
    record.insert("Spigot.ticksLived", Tag::Int(0));
    record.insert("HasBeenShot", Tag::Byte(0));
    for key in ["TXD", "TYD", "TZD"] {
        record.insert(key, Tag::Double(0));
    }
    let mut bullets = Bullet::read_all(
        Some(&Tag::List(vec![Tag::Compound(record)])),
        &mut HashSet::new(),
        &mut || Ok(104),
    )?;
    bullets[0].owner = 12;
    sim.bullets.lock().unwrap().insert(left, bullets);

    let sweep = PistonSweep {
        tick: 1,
        pos: [15, 70, 1],
        movement: 5,
        strips: vec![CollisionBox {
            min: [15.7, 70., 1.],
            max: [16.3, 71., 3.],
        }],
        slime: true,
        honey: None,
        retracting_base: false,
    };
    let mut budget = HashMap::new();
    sim.push_piston_objects(&terrain, &sweep, &[], &mut budget);
    {
        let shots = sim.shots.lock().unwrap();
        let clipped = &shots[&left].iter().find(|f| f.shot.id == 102).unwrap().shot;
        assert_eq!(clipped.pose.pos[0], 15.875);
        assert_eq!(clipped.pose.motion, [0., 0., 0.3]);
    }
    sim.push_piston_objects(&terrain, &sweep, &[], &mut budget);
    let shots = sim.shots.lock().unwrap();
    let moved = &shots[&right][0];
    assert_eq!(
        (moved.shot.id, moved.shot.owner, moved.shooter),
        (101, 12, [7; 16])
    );
    assert_eq!(moved.shot.pose.pos[0], 15.875 + 0.51);
    assert_eq!(moved.shot.pose.motion, [1., 0., 0.3]);
    let clipped = &shots[&left].iter().find(|f| f.shot.id == 102).unwrap().shot;
    assert_eq!(clipped.pose.pos[0], 15.875);
    // Slime still updates velocity in a later sweep after the budget is spent.
    assert_eq!(clipped.pose.motion, [1., 0., 0.3]);
    assert_eq!(
        shots[&left].iter().find(|f| f.shot.id == 103).unwrap().shot.pose,
        retired_pose
    );
    assert!(!budget.contains_key(&103));
    drop(shots);
    let bullets = sim.bullets.lock().unwrap();
    assert!(!bullets.contains_key(&left));
    let bullet = &bullets[&right][0];
    assert_eq!((bullet.id, bullet.uuid, bullet.owner), (104, uuid, 12));
    assert_eq!(bullet.pose.pos[0], 15.875 + 0.51);
    assert_eq!(bullet.pose.motion, [1., 0., 0.3]);
    assert_eq!(bullet.impulse_revision, 1);
    assert_eq!(budget[&101], [0.51, 0., 0.]);
    assert_eq!(budget[&104], [0.51, 0., 0.]);
    drop(bullets);
    executor.shutdown().unwrap();
    Ok(())
}
