//! Adult frogs share the aquatic snapshot with tadpoles so a tongue
//! contact and a hatch never have to search a different owner.
use super::*;
use crate::play::operators::format_uuid;
use farming::frogspawn;
mod jump;

impl Simulation {
    pub(in crate::play::world) fn hatch_tadpoles(
        &self,
        chunks: &Chunks,
        at: Cell,
    ) -> io::Result<()> {
        let [x, y, z] = at;
        let key = ChunkPos::new(x >> 4, z >> 4);
        let Some(loaded) = chunks.get(&key).filter(|c| c.editable && !c.copied) else {
            return Ok(());
        };
        if !self.owner.upgrade().is_some_and(|w| w.owns(key)) {
            return Ok(());
        }
        self.play_sound("minecraft:block.frogspawn.hatch", 4, center(at), 1., 1.);
        let count = farming::precipitation::with_level_random(|r| Ok(r.next_int_inclusive(2, 5)))?;
        for _ in 0..count {
            let pose = farming::precipitation::with_level_random(|r| {
                let mut offset = || r.next_double().clamp(f64::from(0.2f32), 0.7999999970197678);
                Ok(EntityPose {
                    pos: [
                        f64::from(x) + offset(),
                        f64::from(y) - 0.5,
                        f64::from(z) + offset(),
                    ],
                    rotation: [r.next_int_inclusive(1, 360) as f32, 0.],
                    ..Default::default()
                })
            })?;
            let mut tadpole = self.spawn_at(Kind::Tadpole, pose, true)?;
            tadpole.spawn_origin = Some(crate::mobs::SpawnOrigin::Egg);
            if self.approve_creature(&tadpole, events::CreatureSpawnReason::Egg, || {
                loaded.chunk.read().unwrap().clone()
            }) {
                self.state.lock().unwrap().insert(tadpole);
            }
        }
        Ok(())
    }
}

fn edible(kind: Kind) -> bool {
    matches!(kind, Kind::Slime(1) | Kind::MagmaCube(1))
}

impl Schools<'_> {
    fn frog_air(&self, [x, y, z]: Cell) -> bool {
        (self.block)(x, y, z)
            .and_then(|id| self.sim.registry.block_metadata(id))
            .is_some_and(|b| b.is_air)
    }

    fn shore_water(&self, [x, y, z]: Cell) -> bool {
        [[0, -1], [1, 0], [0, 1], [-1, 0]]
            .into_iter()
            .any(|[dx, dz]| {
                let key = ChunkPos::new((x + dx) >> 4, (z + dz) >> 4);
                self.active(key)
                    && self.frog_air([x + dx, y, z + dz])
                    && (self.block)(x + dx, y - 1, z + dz)
                        .is_some_and(|id| frogspawn::water(&self.sim.registry, id, true))
            })
    }

    // TryFindLandNearLiquid or TryFindLand. Never choose a shore outside
    // this owner's loaded terrain, including at the edge of a ticking area.
    fn shore(&self, origin: Point, lay: bool) -> Option<Point> {
        let [x, y, z] = cell(origin);
        for radius in 0i32..=8 {
            let mut best = None;
            let mut closest = f64::INFINITY;
            for dx in -radius..=radius {
                for dz in -radius..=radius {
                    if dx.abs().max(dz.abs()) != radius
                        || !self.active(ChunkPos::new((x + dx) >> 4, (z + dz) >> 4))
                    {
                        continue;
                    }
                    for dy in [0, 1, -1, 2, -2] {
                        let at = [x + dx, y + dy, z + dz];
                        if !self.frog_air(at)
                            || !(self.block)(at[0], at[1] - 1, at[2])
                                .and_then(|id| self.sim.registry.block_metadata(id))
                                .is_some_and(|b| {
                                    !b.has_fluid && b.collision.iter().any(|s| s.max[1] == 1.)
                                })
                            || lay && !self.shore_water(at)
                        {
                            continue;
                        }
                        let mut dest = center(at);
                        dest[1] -= 0.5;
                        let d = distance(origin, dest);
                        if d < closest {
                            closest = d;
                            best = Some(dest);
                        }
                    }
                }
            }
            if best.is_some() {
                return best;
            }
        }
        None
    }

    fn edible_target(&self, mob: &Mob, old: Option<i32>) -> Option<(i32, Point, Point)> {
        self.nearby(mob.pose.chunk())
            .filter(|m| {
                edible(m.kind)
                    && old.is_none_or(|id| id == m.id)
                    && distance(mob.pose.pos, m.pose.pos) < 100.
                    && crate::targeting::clear_path(
                        &self.sim.registry,
                        mob.eyes(),
                        m.eyes(),
                        |[x, y, z]| (self.block)(x, y, z),
                    ) == Some(true)
            })
            .min_by(|a, b| {
                distance(mob.pose.pos, a.pose.pos).total_cmp(&distance(mob.pose.pos, b.pose.pos))
            })
            .map(|m| (m.id, m.pose.pos, m.eyes()))
    }

    pub(in crate::play::world::mobs) fn frog(
        &mut self,
        mob: &mut Mob,
        mut goal: Option<(Point, Point)>,
    ) -> ([f32; 2], bool, Option<Strike>) {
        let now = mob.ticks.wrapping_add(mob.id);
        let pos = mob.pose.pos;
        let water = mob.immersion(&self.sim.registry, self.block)[0] > 0.;
        let panic = mob.brain.panic > 0 || mob.hurt_ticks == 9;
        let old = mob.frog.as_ref().unwrap().tongue;
        let prey =
            if !panic && mob.brain.mate.is_none() && (old.is_some() || now.rem_euclid(20) == 0) {
                self.edible_target(mob, old)
            } else {
                None
            };
        let busy = panic || goal.is_some() || prey.is_some() || mob.brain.tempted.is_some();
        if self.frog_jump(mob, water, busy) {
            return ([0.; 2], false, None);
        }
        let frog = mob.frog.as_mut().unwrap();
        frog.pace = 1.;
        if frog.pose == 9 {
            frog.animation += 1;
            if !panic && frog.animation <= 11 {
                if frog.animation == 7 {
                    self.sim
                        .play_sound("minecraft:entity.frog.eat", 6, pos, 2., 1.);
                    if let Some(id) = old {
                        self.tongues.push((mob.id, id, true));
                    }
                }
                return ([0.; 2], false, None);
            }
            frog.pose = 0;
            frog.animation = 0;
            frog.tongue = None;
        } else if let Some((id, feet, eyes)) = prey {
            frog.tongue = Some(id);
            frog.pace = 2.;
            goal = Some((feet, eyes));
            if distance(feet, pos) < 1.75 * 1.75 {
                frog.pose = 9;
                frog.animation = 0;
                mob.brain.path.clear();
                self.sim
                    .play_sound("minecraft:entity.frog.tongue", 6, pos, 2., 1.);
                self.tongues.push((mob.id, id, false));
                return ([0.; 2], false, None);
            }
        } else {
            frog.tongue = None;
            if !panic && (frog.pregnant || water && goal.is_none()) {
                if frog.pregnant && !water && mob.pose.grounded && self.shore_water(cell(pos)) {
                    self.laying.push(mob.id);
                    frog.shore = None;
                    return ([0.; 2], false, None);
                }
                if now.rem_euclid(40) == 0 || mob.ticks == 1 {
                    frog.shore = self.shore(pos, frog.pregnant);
                }
                if let Some(shore) = frog.shore {
                    frog.pace = if water && !frog.pregnant { 1.5 } else { 1. };
                    goal = Some((shore, shore));
                }
            } else {
                frog.shore = None;
            }
        }
        mob.steer(&self.sim.registry, self.block, &[], goal)
    }

    pub(in crate::play::world::mobs) fn lay_spawn(
        &self,
        next: &mut HashMap<ChunkPos, Vec<Mob>>,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
    ) -> io::Result<()> {
        if self.laying.is_empty() {
            return Ok(());
        }
        for m in next.values_mut().flatten().filter(|m| {
            m.kind == Kind::Frog && m.health > 0. && m.pose.grounded && self.laying.contains(&m.id)
        }) {
            let source = events::HitMob {
                uuid: m.uuid,
                kind: m.kind.id(),
                pose: m.pose,
                health: m.health,
            };
            if frogspawn::lay(self.sim, chunks, ground, flow, (m.id, source))? {
                m.frog.as_mut().unwrap().pregnant = false;
            }
        }
        Ok(())
    }

    pub(super) fn catch(
        &self,
        chunks: &Chunks,
        next: &mut HashMap<ChunkPos, Vec<Mob>>,
        deaths: &mut Vec<Mob>,
        silverfish: &mut Vec<Mob>,
    ) -> io::Result<()> {
        if self.tongues.is_empty() {
            return Ok(());
        }
        let mut locations = HashMap::new();
        for (&key, group) in next.iter() {
            if !self.active(key) {
                continue;
            }
            for (i, m) in group
                .iter()
                .enumerate()
                .filter(|(_, m)| m.kind == Kind::Frog || edible(m.kind))
            {
                locations.insert(m.id, (key, i));
            }
        }
        let teams = self.sim.clock.teams();
        for &(id, prey, eat) in &self.tongues {
            let (Some(&(a, i)), Some(&(b, j))) = (locations.get(&id), locations.get(&prey)) else {
                continue;
            };
            let actor = &next[&a][i];
            let pos = actor.pose.pos;
            let target = &next[&b][j];
            if actor.health <= 0.
                || target.health <= 0.
                || distance(pos, target.pose.pos) >= 100.
                || teams
                    .by_member(&format_uuid(actor.uuid))
                    .is_some_and(|team| {
                        teams
                            .by_member(&format_uuid(target.uuid))
                            .is_some_and(|t| std::ptr::eq(t, team))
                    })
            {
                continue;
            }
            let variant = actor.frog.as_ref().unwrap().variant;
            let target = &mut next.get_mut(&b).unwrap()[j];
            let d: [f64; 3] = std::array::from_fn(|k| pos[k] - target.pose.pos[k]);
            if !eat {
                let length = distance(pos, target.pose.pos).sqrt();
                target.pose.motion = if length < 1e-4 {
                    [0.; 3]
                } else {
                    d.map(|v| v * 0.75 / length)
                };
                target.brain.impulse_revision = target.brain.impulse_revision.wrapping_add(1);
                continue;
            }
            let previous = target.damage_sequence;
            let push = sweep::push(target, [-d[0], -d[2]]);
            if target.hurt_by_mob(&self.sim.registry, 10., push, id) {
                self.sim
                    .hurt_effects(chunks, target, previous, silverfish)?;
                if target.health <= 0. {
                    target.brain.eaten_by_frog = Some(variant);
                    deaths.push(target.clone());
                }
            }
        }
        Ok(())
    }
}
