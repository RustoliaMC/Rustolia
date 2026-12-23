//! TrialSpawnerStateData.tryDetectPlayers and TrialSpawner.spawnMob.
use super::*;

impl Tick<'_> {
    pub(super) fn tracked(&self, chunks: &Chunks, trial: &Trial) -> HashMap<Id, Pos> {
        let mut tracked = HashMap::new();
        if trial.mobs.is_empty() {
            return tracked;
        }
        // Bound the lookup to the 47-block tracking sphere, rather than
        // walking every entity in the dimension for each active trial.
        let root = cell(trial.pos);
        let state = self.sim.state.lock().unwrap();
        let track = |tracked: &mut HashMap<Id, Pos>, mob: &Mob| {
            if mob.health > 0. && mob.from_spawner && trial.mobs.contains(&mob.uuid) {
                let p = floor(mob.pose.pos);
                if distance(p, trial.pos) <= 47. * 47. {
                    tracked.insert(mob.uuid, p);
                }
            }
        };
        let mut pending = Vec::new();
        self.sim.portals.snapshot(&mut pending);
        for mob in pending.iter().flat_map(|group| group.iter()) {
            track(&mut tracked, mob);
        }
        for x in root.x - 3..=root.x + 3 {
            for z in root.z - 3..=root.z + 3 {
                let key = ChunkPos::new(x, z);
                if !chunks.contains_key(&key) {
                    continue;
                }
                let Some(group) = state.by_chunk.get(&key) else {
                    continue;
                };
                for mob in group.iter() {
                    track(&mut tracked, mob);
                }
                if tracked.len() == trial.mobs.len() {
                    return tracked;
                }
            }
        }
        tracked
    }

    fn visible(&self, chunks: &Chunks, pos: Pos, from: [f64; 3]) -> bool {
        // Level.clip runs toward the block center. The spawner itself can
        // be the first hit. A missing ray cell is never treated as air.
        crate::targeting::clip_path(&self.sim.registry, from, center(pos), |p @ [x, y, z]| {
            let chunk = chunks.get(&cell(p))?.chunk.read().unwrap();
            self.sim.registry.block_id(chunk.block(x, y, z)?)
        })
        .is_some_and(|hit| hit.is_none_or(|h| h.pos == pos))
    }

    pub(super) fn detect(
        &self,
        chunks: &Chunks,
        trial: &mut Trial,
        tracked: &HashMap<Id, Pos>,
        effects: &mut Effects,
    ) {
        let origin = trial.pos;
        let mut visible = Vec::new();
        let mut in_range = Vec::new();
        for player in self.players {
            if player.creative
                || distance(floor(player.pos), origin) >= f64::from(trial.range).powi(2)
            {
                continue;
            }
            in_range.push(player);
            if self.visible(chunks, origin, player.eyes) {
                visible.push(player);
            }
        }
        let ominous = !trial.ominous
            && visible
                .iter()
                .find(|p| p.trial_omen())
                .or_else(|| visible.iter().rev().find(|p| p.bad_omen()))
                .is_some_and(|p| {
                    if !self.sim.players.convert_omen(p) {
                        return false;
                    }
                    effects.particles.push((floor(p.eyes), 3020, 0));
                    effects.particles.push((origin, 3020, 1));
                    true
                });
        if ominous {
            trial.ominous = true;
            for id in trial.mobs.drain(..) {
                if let Some(&at) = tracked.get(&id) {
                    effects.particles.push((at, 3012, 0));
                    effects.discard.push((cell(at), id));
                }
            }
            trial.spawn = None;
            trial.total = 0;
            trial.next = self
                .now
                .wrapping_add(trial.profile.config(true, 0).interval);
            trial.end = self.now.wrapping_add(160);
        } else if trial.phase == Phase::Cooldown {
            return;
        }
        let previous = trial.players.len();
        for player in if previous == 0 { visible } else { in_range } {
            if trial.players.len() < 4096 && !trial.players.contains(&player.uuid) {
                trial.players.push(player.uuid);
            }
        }
        if previous != trial.players.len() {
            trial.next = trial.next.max(self.now.wrapping_add(40));
            if !ominous {
                effects.particles.push((
                    origin,
                    if trial.ominous { 3019 } else { 3013 },
                    trial.players.len() as u32,
                ));
            }
        }
    }

    pub(super) fn spawn(&self, chunks: &Chunks, trial: &Trial) -> io::Result<Option<Mob>> {
        let Some(variant) = trial.spawn else { return Ok(None) };
        let (id, baby, size, equipment) = trial.profile.selected(variant, trial.ominous);
        let Some(mut kind) = Kind::from_id(id) else {
            return Ok(None);
        };
        if matches!(kind, Kind::Slime(_)) {
            // The serialized Size is actual size minus one.
            kind = Kind::Slime(size + 1);
        }
        let [x, y, z] = trial.pos.map(f64::from);
        let range = trial.profile.spawn_range(trial.ominous);
        let pos = with_level_random(|rng| {
            Ok([
                x + (rng.next_double() - rng.next_double()) * range + 0.5,
                y + f64::from(rng.next_bounded(3)) - 1.,
                z + (rng.next_double() - rng.next_double()) * range + 0.5,
            ])
        })?;
        let at = cell(floor(pos));
        if !game::allowed(pos)
            || !self.live.owns(at)
            || chunks
                .get(&at)
                .is_none_or(|c| !self.sim.gameplay_editable(c) || c.writing.strong_count() != 0)
        {
            return Ok(None);
        }
        // Limit obstruction checks to the chunks surrounding the spawn.
        let mut terrain = HashMap::new();
        for x in at.x - 1..=at.x + 1 {
            for z in at.z - 1..=at.z + 1 {
                let key = ChunkPos::new(x, z);
                if let Some(chunk) = chunks.get(&key)
                    && self.sim.gameplay_editable(chunk)
                {
                    terrain.insert(key, chunk.chunk.read().unwrap().clone());
                }
            }
        }
        let Some(dry) = checks::shape(self.sim, &terrain, kind, pos)? else {
            return Ok(None);
        };
        if !self.visible(chunks, trial.pos, pos) {
            return Ok(None);
        }
        let yaw = with_level_random(|rng| Ok(rng.next_float() * 360.))?;
        if !dry {
            return Ok(None);
        }
        let pose = EntityPose {
            pos,
            rotation: [yaw, 0.],
            ..Default::default()
        };
        let mut mob = self.sim.spawn_at(kind, pose, true)?;
        mob.from_spawner = true;
        mob.trial_spawned = true;
        mob.baby_zombie = baby;
        let body = mob.body(pos);
        if self.players.iter().any(|p| p.body.intersects_entity(&body)) {
            return Ok(None);
        }
        {
            let state = self.sim.state.lock().unwrap();
            if terrain
                .keys()
                .filter_map(|key| state.by_chunk.get(key))
                .any(|group| {
                    group
                        .iter()
                        .any(|m| m.body(m.pose.pos).intersects_entity(&body))
                })
            {
                return Ok(None);
            }
        }
        if !mob.baby_zombie && kind.finalize_equipment() {
            with_level_random(|rng| {
                self.sim.equip(&mut mob, rng, None);
                Ok(())
            })?;
        }
        if equipment && kind.rolls_gear() {
            let Some(world) = self.sim.gateway_world.get().and_then(Weak::upgrade) else {
                return Ok(None);
            };
            world.treasure.trial_equipment(&mut mob)?;
        }
        if let Some(handler) = &self.sim.trial_spawn_events {
            let Some(owner) = self.sim.owner.upgrade() else {
                return Ok(None);
            };
            let source = cell(trial.pos);
            // Inline spawn ranges can reach beyond the collision window.
            if !terrain.contains_key(&source) {
                let Some(chunk) = chunks.get(&source) else { return Ok(None) };
                terrain.insert(source, chunk.chunk.read().unwrap().clone());
            }
            let snapshots = [source, at]
                .into_iter()
                .map(|key| (key, terrain[&key].clone()))
                .collect();
            if !handler(events::TrialSpawnEvent {
                entity: mob.id,
                mob: events::HitMob {
                    kind: kind.id(),
                    pose,
                    uuid: mob.uuid,
                    health: mob.health,
                },
                pos: trial.pos,
                chunks: snapshots,
                owner,
            }) {
                return Ok(None);
            }
        }
        if !self
            .sim
            .approve_creature(&mob, events::CreatureSpawnReason::TrialSpawner, || {
                terrain[&at].clone()
            })
        {
            return Ok(None);
        }
        Ok(Some(mob))
    }
}

impl World {
    /// LivingEntity.causeExtraKnockback damps the attacker's horizontal
    /// velocity only after the victim actually accepts the attack.
    pub(in crate::play) fn melee_recoil(&self, view: &View, id: i32, uuid: Id) -> io::Result<()> {
        let simulation = self.mobs.clone();
        let center = view.center;
        self.call(center, move |chunks| {
            let Some(sim) = simulation.get() else {
                return;
            };
            let mut state = sim.state.lock().unwrap();
            for key in grid(center) {
                if !chunks
                    .get(&key)
                    .is_some_and(|c| sim.gameplay_editable(c) && c.writing.strong_count() == 0)
                {
                    continue;
                }
                let Some(group) = state.by_chunk.get_mut(&key) else {
                    continue;
                };
                let Some(index) = group.iter().position(|m| {
                    m.id == id
                        && m.uuid == uuid
                        && m.health > 0.
                        && (matches!(m.kind, Kind::Ravager | Kind::Warden)
                            || m.attack_knockback().is_some_and(|level| level > 0.)
                            || m.gear.trial_knockback())
                }) else {
                    continue;
                };
                let motion = &mut Arc::make_mut(group)[index].pose.motion;
                motion[0] *= 0.6;
                motion[2] *= 0.6;
                break;
            }
        })
    }
}
