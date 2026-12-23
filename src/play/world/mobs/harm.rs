//! Re-resolve the UUID inside its owning region. Target positions are only
//! routing hints and never authorize writes to a moved or replacement actor.
use super::*;

use crate::commands::data::{Candidate, Selector};
use crate::play::game::command::mailbox::harm::Hit as CommandHit;

type HarmResult = io::Result<Option<bool>>;

impl World {
    pub(in crate::play) fn other_candidates(
        &self,
        selector: &Selector,
        origin: [f64; 3],
        output: &mut Vec<Candidate>,
    ) {
        let Some(sim) = self.mobs.get() else { return };
        let mut consider =
            |pos, id, uuid, kind| selector.consider(output, origin, pos, id, uuid, kind, None);
        for d in self.dragons().into_iter().filter(|d| d.health > 0.) {
            consider(d.pose.pos, d.id, d.uuid, "minecraft:ender_dragon");
        }
        for bolt in sim
            .lightning
            .lock()
            .unwrap()
            .values()
            .filter(|bolt| bolt.cell.strong_count() > 0)
        {
            let (id, uuid, pose) = bolt.source;
            consider(pose.pos, id, uuid, "minecraft:lightning_bolt");
        }
        sim.visit_objects(consider);
    }
}

impl Simulation {
    pub(super) fn visit_objects(
        &self,
        mut consider: impl FnMut([f64; 3], i32, [u8; 16], &'static str),
    ) {
        for frame in self.frames.lock().unwrap().values().flatten() {
            consider(frame.pose().pos, frame.id, frame.uuid, frame.kind());
        }
        for p in self.paintings.lock().unwrap().values() {
            consider(p.pose.pos, p.id, p.uuid, "minecraft:painting");
        }
        for c in self.cushions.lock().unwrap().values() {
            consider(c.pose.pos, c.id, c.uuid, "minecraft:cushion");
        }
        for c in self.all_crystals() {
            consider(c.pose.pos, c.id, c.uuid, "minecraft:end_crystal");
        }
        for group in self.displays.lock().unwrap().values() {
            for display in group {
                consider(display.pose.pos, display.id, display.uuid, display.kind.id());
            }
        }
        for group in self.eyes.lock().unwrap().values() {
            for eye in group.iter() {
                consider(eye.pose.pos, eye.id, eye.uuid, "minecraft:eye_of_ender");
            }
        }
        for spawner in self.ominous.lock().unwrap().values() {
            consider(spawner.pose.pos, spawner.id, spawner.uuid, "minecraft:ominous_item_spawner");
        }
        for t in self.tnt.lock().unwrap().values().flatten() {
            consider(t.pose.pos, t.id, t.uuid, "minecraft:tnt");
        }
        for b in self.bullets.lock().unwrap().values().flatten() {
            consider(b.pose.pos, b.id, b.uuid, "minecraft:shulker_bullet");
        }
        for f in self.fangs.lock().unwrap().values() {
            consider(f.pose.pos, f.id, f.uuid, "minecraft:evoker_fangs");
        }
        for group in self.falls.lock().unwrap().values() {
            for f in group.iter() {
                consider(f.pose.pos, f.id, f.uuid, "minecraft:falling_block");
            }
        }
        for group in self.clouds.lock().unwrap().values() {
            for c in group.iter() {
                consider(c.pos, c.id, c.uuid, "minecraft:area_effect_cloud");
            }
        }
    }
}

impl World {
    pub(in crate::play) fn harm_entity(
        &self,
        target: Candidate,
        source: Arc<CommandHit>,
    ) -> HarmResult {
        self.harm_entities(vec![target], source)?
            .pop()
            .unwrap_or(Ok(None))
    }

    /// One owner request per chunk. Results follow selector order, even
    /// when the corresponding residents are stored in a different order.
    pub(in crate::play) fn harm_entities(
        &self,
        targets: Vec<Candidate>,
        source: Arc<CommandHit>,
    ) -> io::Result<Vec<HarmResult>> {
        let Some(first) = targets.first() else {
            return Ok(Vec::new());
        };
        if self.staged_copy() {
            return Err(invalid("Cannot modify copied entity data"));
        }
        if first.kind == "minecraft:ender_dragon" && targets.len() == 1 {
            return Ok(vec![self.command_dragon(*first, source)]);
        }
        let key = first.chunk();
        if targets.iter().any(|target| target.chunk() != key) {
            return Err(invalid("Expected targets in a single chunk"));
        }
        let count = targets.len();
        let missing = move || (0..count).map(|_| Ok(None)).collect();
        if !loaded_column(&self.live, &self.index, key) || self.live.owner(key).is_none() {
            return Ok(missing());
        }
        let live = self.live.clone();
        let simulation = self.mobs.clone();
        let ground = self.ground.clone();
        let flow = self.liquid.clone();
        self.dispatch(key, RequestMode::Resident, move |chunks| {
            let Some(sim) = simulation.get() else {
                return missing();
            };
            if !live.owns(key)
                || !chunks
                    .get(&key)
                    .is_some_and(|c| sim.gameplay_editable(c) && c.writing.strong_count() == 0)
            {
                return missing();
            }
            let ground = ground.get();
            let group = sim.state.lock().unwrap().by_chunk.get(&key).cloned();
            let (hits, impacts) = mob_impacts(&sim.registry, key, group, &targets, &source);
            let player = source.cause_player().map(|t| t.actor.uuid);
            let commit = sim.commit_impacts(chunks, ground, player, impacts);
            targets
                .into_iter()
                .zip(hits)
                .map(|(target, hit)| match hit {
                    Some(true) => commit
                        .as_ref()
                        .map(|_| Some(true))
                        .map_err(|e| io::Error::new(e.kind(), e.to_string())),
                    Some(false) => Ok(Some(false)),
                    None => sim.harm_object(chunks, ground, &live, flow.get(), target, &source),
                })
                .collect()
        })
    }
}

fn mob_impacts(
    registry: &RegistrySnapshot,
    key: ChunkPos,
    group: Option<Arc<Vec<Mob>>>,
    targets: &[Candidate],
    source: &CommandHit,
) -> (Vec<Option<bool>>, Vec<Impact>) {
    let mut hits = vec![None; targets.len()];
    let Some(group) = group else {
        return (hits, Vec::new());
    };
    let mut slots: HashMap<_, _> = targets
        .iter()
        .enumerate()
        .map(|(slot, t)| ((t.id, t.uuid), slot))
        .collect();
    let attacker = source.cause.as_ref().map(|t| t.actor.id);
    let mut impacts = Vec::new();
    for (index, resident) in group.iter().enumerate() {
        if resident.health <= 0. {
            continue;
        }
        let Some(slot) = slots.remove(&(resident.id, resident.uuid)) else {
            continue;
        };
        let mut mob = resident.clone();
        let accepted = mob.command_damage(
            registry,
            source.amount,
            source.kind,
            source.origin(),
            attacker,
        );
        hits[slot] = Some(accepted);
        if accepted {
            if let Some(direct) = &source.direct {
                let actor = direct.actor;
                mob.record_direct(actor.id, actor.kind, actor.pos);
                mob.damage_projectile = (Some(actor.id) != attacker).then_some(actor.id);
            }
            impacts.push(Impact {
                pos: key,
                index,
                mob,
                sequence: resident.damage_sequence,
            });
        }
    }
    (hits, impacts)
}

impl Simulation {
    fn harm_object(
        &self,
        chunks: &mut Chunks,
        ground: Option<&ground::Ground>,
        live: &Arc<TickWorld>,
        flow: Option<&liquid::Simulation>,
        target: Candidate,
        source: &CommandHit,
    ) -> HarmResult {
        let key = target.chunk();
        match target.kind {
            "minecraft:item" | "minecraft:experience_orb" => {
                return Ok(ground.and_then(|g| {
                    g.command_hurt(chunks, self, key, target, source.kind, source.amount)
                }));
            }
            "minecraft:painting"
            | "minecraft:item_frame"
            | "minecraft:glow_item_frame"
            | "minecraft:cushion" => {
                return self.command_decoration(chunks, ground, key, target, source);
            }
            armor_stands::ID => {
                return self.command_stand(chunks, ground, key, target, source);
            }
            "minecraft:end_crystal" => {
                let Some(c) = self
                    .all_crystals()
                    .into_iter()
                    .find(|c| c.pose.chunk() == key && c.id == target.id && c.uuid == target.uuid)
                else {
                    return Ok(None);
                };
                let player = source.cause_player().map(|t| t.actor.id);
                if !source.kill
                    && ((c.invulnerable
                        && !crate::armor::tags::DamageTags::new(&self.registry, source.kind)
                            .has("minecraft:bypasses_invulnerability"))
                        || source
                            .cause
                            .as_ref()
                            .is_some_and(|t| t.actor.kind == "minecraft:ender_dragon"))
                {
                    return Ok(Some(false));
                }
                if let Some(attacker) = player
                    && let Some(event) = &self.crystal_hit_events
                    && !event(crate::play::events::CrystalHitEvent {
                        entity: c.id,
                        uuid: c.uuid,
                        attacker,
                        center: c.pose.pos,
                        dimension: self.dimension,
                        showing_base: c.showing_base,
                        damage: source.amount,
                        owner: live.clone(),
                    })
                {
                    return Ok(Some(false));
                }
                let prime = if source.kill
                    || crate::armor::tags::DamageTags::new(&self.registry, source.kind)
                        .has("minecraft:is_explosion")
                {
                    None
                } else {
                    if ground.is_none()
                        || !(-1..=1).all(|dx| {
                            (-1..=1).all(|dz| {
                                let k = ChunkPos::new(key.x + dx, key.z + dz);
                                live.owns(k)
                                    && chunks.get(&k).is_some_and(|v| {
                                        self.gameplay_editable(v) && v.writing.strong_count() == 0
                                    })
                            })
                        })
                    {
                        return Ok(Some(false));
                    }
                    let Some(prime) =
                        self.prime_crystal(chunks, c, player.map(|id| (id, source.amount)))
                    else {
                        return Ok(Some(false));
                    };
                    Some(prime)
                };
                if !self.remove_crystal(c.id) {
                    return Ok(None);
                }
                let attacker = player.unwrap_or(-1);
                let result = if let (Some(prime), Some(ground)) = (prime, ground) {
                    farming::blast::crystal(
                        self, chunks, ground, flow, c.pose.pos, &c, attacker, prime,
                    )
                } else {
                    Ok(())
                };
                self.dragon_crystal_destroyed(c.id, c.pose.pos, attacker);
                result?;
                return Ok(Some(true));
            }
            _ => {}
        }
        if let Some(result) = self.command_vehicle(chunks, ground, key, target, source)? {
            return Ok(Some(result));
        }
        Ok(self.command_transient(key, target, source.kill))
    }

    fn command_transient(&self, key: ChunkPos, target: Candidate, kill: bool) -> Option<bool> {
        let same = |id, uuid| id == target.id && uuid == target.uuid;
        macro_rules! remove {
            ($list:expr, $actor:ident, $test:expr, $allowed:expr) => {{
                let list = $list;
                let index = list.iter().position(|$actor| $test)?;
                if !$allowed {
                    return Some(false);
                }
                list.remove(index);
                Some(true)
            }};
        }
        match target.kind {
            "minecraft:tnt" => {
                let mut groups = self.tnt.lock().unwrap();
                remove!(groups.get_mut(&key)?, a, same(a.id, a.uuid), kill)
            }
            "minecraft:shulker_bullet" => {
                let mut groups = self.bullets.lock().unwrap();
                remove!(groups.get_mut(&key)?, a, same(a.id, a.uuid), true)
            }
            "minecraft:evoker_fangs" => {
                let mut list = self.fangs.lock().unwrap();
                let fang = list.get(&target.id)?;
                if fang.pose.chunk() != key || fang.uuid != target.uuid {
                    return None;
                }
                if kill {
                    list.remove(&target.id);
                }
                Some(kill)
            }
            "minecraft:falling_block" => {
                let mut groups = self.falls.lock().unwrap();
                remove!(
                    Arc::make_mut(groups.get_mut(&key)?),
                    a,
                    same(a.id, a.uuid),
                    kill
                )
            }
            "minecraft:area_effect_cloud" => {
                let mut groups = self.clouds.lock().unwrap();
                remove!(
                    Arc::make_mut(groups.get_mut(&key)?),
                    a,
                    same(a.id, a.uuid),
                    kill
                )
            }
            _ => {
                let mut groups = self.shots.lock().unwrap();
                remove!(
                    Arc::make_mut(groups.get_mut(&key)?),
                    a,
                    same(a.shot.id, a.shot.uuid),
                    kill
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kill() -> Arc<CommandHit> {
        Arc::new(CommandHit {
            kind: "minecraft:generic_kill",
            amount: f32::MAX,
            kill: true,
            at: None,
            direct: None,
            cause: None,
        })
    }

    #[test]
    fn bat_impacts_match_uuid_and_survive_shifted_slots() -> io::Result<()> {
        let mut state = State::default();
        let key = ChunkPos::new(0, 0);
        let mut targets = Vec::new();
        for (id, kind) in [
            (1, Kind::Bat),
            (2, Kind::Cow),
            (3, Kind::Bat),
            (4, Kind::Bat),
        ] {
            let mut mob = Mob::new(id, kind, EntityPose::default(), true)?;
            if kind == Kind::Bat {
                mob.bat_flags = 1;
                Selector::Uuid(mob.uuid).consider(
                    &mut targets,
                    [0.; 3],
                    mob.pose.pos,
                    id,
                    mob.uuid,
                    kind.id(),
                    None,
                );
            }
            state.insert(mob);
        }
        targets.reverse();
        let mut stale = targets[0];
        stale.uuid[0] ^= 1;
        targets.insert(1, stale);
        let group = state.by_chunk.get(&key).cloned();
        let (hits, impacts) = mob_impacts(
            &crate::registry::terrain_registry(&[]),
            key,
            group,
            &targets,
            &kill(),
        );
        assert_eq!(hits, [Some(true), None, Some(true), Some(true)]);
        assert_eq!(impacts.len(), 3);
        for impact in &impacts {
            assert!(impact.mob.brain.bat_disturbed);
            assert_eq!(impact.mob.damage_type, "minecraft:generic_kill");
            assert_eq!(impact.mob.health, 0.);
        }
        // Simulate a removal during a death callback, before publication.
        Arc::make_mut(state.by_chunk.get_mut(&key).unwrap()).remove(0);
        let mut impacts = impacts.into_iter();
        assert!(!state.publish_impact(impacts.next().unwrap()));
        assert!(impacts.all(|impact| state.publish_impact(impact)));
        let group = &state.by_chunk[&key];
        assert_eq!(group.len(), 3);
        assert_eq!(group[0].id, 2);
        assert!(group[0].health > 0.);
        assert_eq!((group[1].id, group[2].id), (3, 4));
        assert_eq!((group[1].health, group[2].health), (0., 0.));
        Ok(())
    }

    #[test]
    fn harm_unowned_bats_never_enqueues_a_request() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let (world, executor) = World::open(root.path(), TickRate::default())?;
        let mut targets = Vec::new();
        for id in 1..=3 {
            let uuid = [id as u8; 16];
            Selector::Uuid(uuid).consider(
                &mut targets,
                [0.; 3],
                [8080., 80., -14016.],
                id,
                uuid,
                Kind::Bat.id(),
                None,
            );
        }
        assert!(world.live.owner(targets[0].chunk()).is_none());
        let before = world.next_request.load(Ordering::Relaxed);
        let start = Instant::now();
        assert_eq!(world.harm_entity(targets[0], kill())?, None);
        let results = world.harm_entities(targets, kill())?;
        assert!(start.elapsed() < Duration::from_millis(500));
        assert_eq!(results.len(), 3);
        assert!(results.iter().all(|hit| matches!(hit, Ok(None))));
        assert_eq!(world.next_request.load(Ordering::Relaxed), before);
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn kill_bats_batches_ticking_and_full_chunks() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
        let (send, deaths) = mpsc::channel();
        let settings = PlaySettings {
            mob_death_events: Some(Arc::new(move |event| {
                let _ = send.send((
                    event.entity,
                    event.damage_type,
                    event.drops.len(),
                    event.experience,
                ));
                None
            })),
            ..Default::default()
        };
        let server = LocalServer::with_settings(root.path(), 0, registry, settings)?;
        let world = &server.world;
        let (view, _) = world.watch(CENTER)?;
        let outer = ChunkPos::new(-8, CENTER.z);
        let tile = world.full_tile(outer, true, None, || false)?.unwrap();
        assert_eq!(
            world.live.chunk_state(CENTER).unwrap().status,
            FullChunkStatus::EntityTicking
        );
        assert_eq!(
            world.live.chunk_state(outer).unwrap().status,
            FullChunkStatus::Full
        );
        let mut bats = HashSet::new();
        let keys: Vec<_> = grid(CENTER).chain(grid(outer)).collect();
        for &key in &keys {
            let residents = world.mobs.clone();
            bats.extend(world.dispatch(
                key,
                RequestMode::Resident,
                move |_| -> io::Result<Vec<i32>> {
                    let sim = residents.get().unwrap();
                    let mut ids = Vec::new();
                    for (i, kind) in [Kind::Bat, Kind::Cow, Kind::Bat, Kind::Bat]
                        .into_iter()
                        .enumerate()
                    {
                        let pos = [
                            f64::from(key.x * 16 + 4) + i as f64,
                            80.,
                            f64::from(key.z * 16 + 4),
                        ];
                        let mut mob = sim.spawn(kind, pos, true)?;
                        mob.no_ai = true;
                        if kind == Kind::Bat {
                            mob.bat_flags = (i % 2) as i8;
                            ids.push(mob.id);
                        }
                        sim.state.lock().unwrap().insert(mob);
                    }
                    Ok(ids)
                },
            )??);
        }
        let before = world.next_request.load(Ordering::Relaxed);
        let start = Instant::now();
        let reply = server.world_command("/kill @e[type=bat]")?;
        let elapsed = start.elapsed();
        assert!(elapsed < Duration::from_secs(1), "kill took {elapsed:?}");
        assert_eq!(reply, format!("Killed {} entities", bats.len()));
        assert_eq!(
            world.next_request.load(Ordering::Relaxed) - before,
            keys.len() as u64
        );
        for (id, kind, drops, xp) in deaths.try_iter() {
            assert!(bats.remove(&id));
            assert_eq!((kind, drops, xp), ("minecraft:generic_kill", 0, 0));
        }
        assert!(bats.is_empty());
        {
            let state = world.mobs.get().unwrap().state.lock().unwrap();
            for key in keys {
                let group = &state.by_chunk[&key];
                assert_eq!(group.iter().filter(|m| m.health > 0.).count(), 1);
                assert!(group.iter().any(|m| m.kind == Kind::Cow && m.health > 0.));
                for bat in group.iter().filter(|m| m.kind == Kind::Bat) {
                    assert_eq!(bat.health, 0.);
                    assert_eq!(bat.damage_type, "minecraft:generic_kill");
                    assert!(bat.pose.motion.iter().all(|v| v.is_finite()));
                }
            }
        }
        assert_eq!(
            server.world_command("kill @e[type=cow,limit=1]")?,
            "Killed Cow"
        );
        drop((tile, view));
        server.shutdown()
    }
}
