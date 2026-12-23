//! SleepInBed and AbstractBedBlock.kickVillagerOutOfBed. Both actor and
//! occupied flag are changed by the owner, using the same paired bed edit
//! as player sleep. Never retain the mob lock over neighbour notifications.
use super::*;
use crate::chunk::Bed;

impl Village {
    pub(in crate::play::world::mobs) fn check_bed(
        &mut self,
        mob: &mut Mob,
        block: &Read<'_>,
        registry: &RegistrySnapshot,
    ) {
        let resting = mob.health > 0.
            && mob.brain.cart.is_none()
            && mob.hurt_ticks == 0
            && mob.brain.panic <= 0
            && mob.villager.trades.customer().is_none()
            && !mob.villager.ai.hiding(self.now)
            && mob.villager.ai.plan().activity == activity::REST;
        if let Some(p @ [x, y, z]) = mob.villager.ai.sleeping {
            if resting
                && mob.villager.home == Some(p)
                && mob.pose.pos[1] > f64::from(y) + 0.4
                && distance(mob.pose.pos, p) < 1.14 * 1.14
                && block(x, y, z)
                    .and_then(|id| registry.block_state(id))
                    .is_some_and(|b| Bed::is_bed(&b.name))
            {
                return;
            }
        } else if !resting
            || mob
                .villager
                .home
                .is_none_or(|p| distance(mob.pose.pos, p) >= 4.)
            || mob
                .villager
                .last_woken
                .is_some_and(|t| self.now.saturating_sub(t) < 100)
        {
            return;
        }
        self.beds.push((mob.pose.chunk(), mob.id));
    }

    pub(in crate::play::world::mobs) fn update_beds(
        &self,
        sim: &Simulation,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        infected: &[Pos],
    ) -> io::Result<()> {
        if self.beds.is_empty() && infected.is_empty() {
            return Ok(());
        }
        let mut changed = false;
        // A sleeping villager removed by infection has no next tick on
        // which to wake up. Publish the same two-half bed release here.
        for &head in infected {
            if let Some(bed) = block_at(chunks, head).and_then(|state| Bed::from_half(head, &state))
                && bed.head == head
                && bed.occupied
                && [bed.head, bed.foot].iter().all(|&p| {
                    live.owns(key(p))
                        && chunks.get(&key(p)).is_some_and(|l| {
                            l.editable && !l.copied && l.writing.strong_count() == 0
                        })
                })
                && sleep::toggle(chunks, &sim.dirty, &sim.registry, bed, false)?
            {
                chunks
                    .get_mut(&key(head))
                    .unwrap()
                    .captured_shapes(vec![head, bed.foot]);
                changed = true;
            }
        }
        for &(cell, id) in &self.beds {
            changed |= sim.change_rest(chunks, live, self.now, cell, Request::Tick(id))?;
        }
        if changed
            && let Some(power) = sim.circuit.upgrade()
            && let Some(power) = power.get()
        {
            power.flush_container_changes(chunks, ground)?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Request {
    Tick(i32),
    Interact(Bed),
}

fn block_at(chunks: &Chunks, p @ [x, y, z]: Pos) -> Option<BlockState> {
    chunks
        .get(&key(p))?
        .chunk
        .read()
        .unwrap()
        .block(x, y, z)
        .cloned()
}

impl Simulation {
    fn change_rest(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        now: i64,
        cell: ChunkPos,
        request: Request,
    ) -> io::Result<bool> {
        if !live.owns(cell) || self.dimension != crate::level::BuiltinDimension::Overworld {
            return Ok(false);
        }
        let _publication = self.rewards.read().unwrap();
        let mut state = self.state.lock().unwrap();
        let Some(group) = state.by_chunk.get_mut(&cell) else {
            return Ok(false);
        };
        let Some(i) = group.iter().position(|m| {
            m.kind == Kind::Villager
                && match request {
                    Request::Tick(id) => m.id == id,
                    Request::Interact(bed) => m.villager.ai.sleeping == Some(bed.head),
                }
        }) else {
            return Ok(false);
        };
        let mob = &group[i];
        let sleeping = mob.villager.ai.sleeping;
        let Some(head) = sleeping.or(mob.villager.home) else {
            return Ok(false);
        };
        let ready = |p| {
            live.owns(key(p))
                && chunks
                    .get(&key(p))
                    .is_some_and(|l| l.editable && !l.copied && l.writing.strong_count() == 0)
        };
        if !ready(head) {
            return Ok(false);
        }
        let bed = block_at(chunks, head)
            .and_then(|b| Bed::from_half(head, &b))
            .filter(|bed| bed.head == head);
        if let Request::Interact(expected) = request
            && bed != Some(expected)
        {
            return Ok(false);
        }
        let mut pose = mob.pose;
        if sleeping.is_none() {
            if !bed.is_some_and(|b| !b.occupied) || distance(pose.pos, head) >= 4. {
                return Ok(false);
            }
            pose.pos = center(head);
            // getSleepHeight is the top of the mattress (9/16); the
            // LivingEntity offset adds 1/8 above it.
            pose.pos[1] += 3. / 16.;
            pose.motion = [0.; 3];
        } else if bed.is_some() {
            let border = self.border.at(now).edges(self.border.limit);
            if let Some(free) = crate::play::game::wake_villager(
                head,
                pose.rotation[0],
                border,
                &self.registry,
                |p| block_at(chunks, p),
            ) {
                pose.pos = free.pos;
                pose.rotation = free.rotation;
            }
        }
        if !ready(pose.pos.map(|n| n.floor() as i32)) {
            return Ok(false);
        }
        if let Some(bed) = bed.filter(|b| b.occupied == sleeping.is_some()) {
            if !ready(bed.foot)
                || !sleep::toggle(chunks, &self.dirty, &self.registry, bed, sleeping.is_none())?
            {
                return Ok(false);
            }
            chunks
                .get_mut(&key(head))
                .unwrap()
                .captured_shapes(vec![head, bed.foot]);
        }
        let group = Arc::make_mut(group);
        let mob = &mut group[i];
        mob.pose = pose;
        if sleeping.is_none() {
            mob.villager.ai.sleeping = Some(head);
            mob.villager.last_slept = Some(now);
            mob.brain.target = None;
            mob.brain.path.clear();
        } else {
            mob.villager.ai.sleeping = None;
            mob.villager.last_woken = Some(now);
        }
        if mob.pose.chunk() != cell {
            let moved = group.remove(i);
            if group.is_empty() {
                state.by_chunk.remove(&cell);
            }
            state.insert(moved);
        }
        Ok(true)
    }
}

impl World {
    pub(in crate::play) fn wake_villager(&self, view: &View, bed: Bed) -> io::Result<bool> {
        if self.save.is_copy()
            || !Arc::ptr_eq(&self.live, &view.window.live)
            || ![bed.head, bed.foot]
                .into_iter()
                .all(|p| visible(view.center, key(p)))
        {
            return Ok(false);
        }
        let mobs = self.mobs.clone();
        let live = self.live.clone();
        let ground = self.ground.clone();
        self.call(view.center, move |chunks| -> io::Result<bool> {
            let Some(sim) = mobs.get() else {
                return Ok(false);
            };
            let changed = sim.change_rest(
                chunks,
                &live,
                sim.clock.game_time(),
                key(bed.head),
                Request::Interact(bed),
            )?;
            if changed
                && let Some(power) = sim.circuit.upgrade()
                && let (Some(power), Some(items)) = (power.get(), ground.get())
            {
                power.flush_container_changes(chunks, items)?;
            }
            Ok(changed)
        })?
    }
}
