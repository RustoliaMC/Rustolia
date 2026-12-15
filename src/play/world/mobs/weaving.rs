//! WeavingMobEffect.onMobRemoved for killed, owner-local mobs.
use super::*;
use crate::play::{EntityChangeSource, HitMob};
use crate::random::RandomSource;

type Pos = [i32; 3];

fn cell([x, _, z]: Pos) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}

fn candidates(
    origin: Pos,
    random: &mut impl RandomSource,
    mut eligible: impl FnMut(Pos) -> bool,
) -> Vec<Pos> {
    let limit = random.next_int_inclusive(2, 3) as usize;
    let mut selected = Vec::with_capacity(limit);
    for _ in 0..15 {
        // BlockPos.randomInCube samples x, y and z in that order.
        let pos = origin.map(|coord| coord + random.next_bounded(3) - 1);
        if !selected.contains(&pos) && eligible(pos) {
            selected.push(pos);
            if selected.len() == limit {
                break;
            }
        }
    }
    // Vec3i.hashCode and the first 16 buckets of Java's default HashSet.
    // At most three entries, so a tie retains insertion order.
    selected.sort_by_key(|&[x, y, z]| {
        let hash = ((i64::from(z) * 31 + i64::from(y)) * 31 + i64::from(x)) as u32;
        (hash ^ (hash >> 16)) & 15
    });
    selected
}

impl Simulation {
    pub(super) fn weave(
        &self,
        mob: &Mob,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
    ) -> io::Result<()> {
        if !self.clock.rules().mob_griefing {
            return Ok(());
        }
        let origin = mob.pose.pos.map(|v| v.floor() as i32);
        let positions = candidates(origin, &mut mob.brain.rng(), |pos @ [x, y, z]| {
            let key = cell(pos);
            let Some(loaded) = chunks.get(&key) else {
                return false;
            };
            if !(-63..320).contains(&y)
                || !live.owns(key)
                || !loaded.editable
                || loaded.copied
                || loaded.writing.strong_count() != 0
            {
                return false;
            }
            let data = loaded.chunk.read().unwrap();
            let meta = |height| self.registry.chunk_metadata(data.block(x, height, z)?);
            meta(y).is_some_and(|s| s.replaceable && !s.has_block_entity)
                && meta(y - 1).is_some_and(|s| s.sturdy_faces & 2 != 0)
        });
        // Paper fires EntityChangeBlockEvent for each already chosen position.
        // Cancelling one proposal does not spend any more random draws.
        let web = BlockState::new("minecraft:cobweb");
        for pos @ [x, y, z] in positions {
            let key = cell(pos);
            let loaded = chunks.get_mut(&key).unwrap();
            if let Some(handler) = &self.entity_change_block_events {
                let Some(owner) = self.owner.upgrade() else {
                    break;
                };
                let chunk = loaded.chunk.read().unwrap().clone();
                if !handler(EntityChangeBlockEvent {
                    default_cancelled: false,
                    source: EntityChangeSource::Mob(
                        mob.id,
                        HitMob {
                            uuid: mob.uuid,
                            kind: mob.kind.id(),
                            pose: mob.pose,
                            health: mob.health,
                        },
                    ),
                    pos,
                    old: chunk.block(x, y, z).unwrap().clone(),
                    new: web.clone(),
                    chunk,
                    owner,
                }) {
                    continue;
                }
            }
            let old = {
                let mut data = loaded.chunk.write().unwrap();
                Arc::make_mut(&mut data)
                    .set_block(x, y, z, web.clone())
                    .map_err(io::Error::other)?
            };
            self.dirty.mark(key, loaded);
            loaded.publish(pos, &old, &web);
            let effects = loaded.effects.clone();
            if let Some(flow) = flow {
                flow.notify(chunks, ground, pos)?;
            }
            effects.level_event(pos, 3018);
        }
        Ok(())
    }
}

#[test]
fn weaving_seeded_cube_stops_after_distinct_positions() {
    let mut random = crate::random::LegacyRandomSource::new(0);
    assert_eq!(
        candidates([47, 64, 47], &mut random, |p| p[1] == 64),
        [[48, 64, 48], [48, 64, 46], [47, 64, 48]]
    );
    // One count draw and fourteen three-coordinate trials.
    assert_eq!(random.state().seed, 137_143_852_080_246);
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn weaving_uses_removal_duration_griefing_and_per_block_veto() -> io::Result<()> {
    use crate::gamerules::{Rule, Value};
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), TickRate::new(80.).unwrap())?;
    world.registry = Some(registry.clone());
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(dir.path(), &registry, &world, None)?);
    let (send, events) = mpsc::channel();
    let mut settings = PlaySettings::default();
    settings.combat.remove_red_death_animation = false;
    settings.entity_change_block_events = Some(Arc::new(move |event| {
        assert!(!event.default_cancelled);
        assert!(event.owner.owns(cell(event.pos)));
        assert_eq!(event.chunk.pos(), cell(event.pos));
        let EntityChangeSource::Mob(_, mob) = event.source else {
            panic!("expected weaving mob")
        };
        assert_eq!((mob.kind, mob.health), ("minecraft:cow", 0.));
        assert_eq!(*event.old.name(), "minecraft:air");
        assert_eq!(*event.new.name(), "minecraft:cobweb");
        send.send(event.pos).unwrap();
        event.pos != [48, 64, 46]
    }));
    let roster = Roster::default();
    world.install_mobs(
        dir.path(),
        registry.clone(),
        roster.entities(),
        &settings,
        false,
    )?;
    let (view, _) = world.watch(CENTER)?;
    for (griefing, duration) in [(false, 2), (true, 1), (true, 2)] {
        world.time.as_ref().unwrap().edit_rules(
            &world,
            0,
            vec![(Rule::MobGriefing, Value::Bool(griefing))],
            true,
        )?;
        let sim = world.mobs.clone();
        let id = world.call(CENTER, move |_| -> io::Result<i32> {
            let sim = sim.get().unwrap();
            let mut mob = sim.spawn(Kind::Cow, [47.5, 64., 47.5], false)?;
            let id = mob.id;
            mob.effects.drink(&[crate::brewing::Effect {
                effect: "minecraft:weaving".into(),
                duration,
                amplifier: 0,
                instant: false,
                ambient: false,
                visible: true,
                icon: true,
            }])?;
            mob.health = 0.;
            mob.death_ticks = 18;
            mob.brain.random = crate::random::LegacyRandomSource::new(0).state().seed;
            sim.state.lock().unwrap().insert(mob);
            Ok(id)
        })??;
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            world.call(CENTER, |_| ())?;
            if world.removed_mob(id).is_some() {
                // Wait through any ongoing listener and block publication.
                world.call(CENTER, |_| ())?;
                break;
            }
            assert!(Instant::now() < deadline, "dead cow was not removed");
        }
        if !griefing || duration == 1 {
            assert!(events.try_recv().is_err());
        }
    }
    assert_eq!(
        events.try_iter().collect::<Vec<_>>(),
        [[48, 64, 48], [48, 64, 46], [47, 64, 48]]
    );
    assert_eq!(
        view.changes()?.map(|e| e.pos).collect::<Vec<_>>(),
        [[48, 64, 48], [47, 64, 48]]
    );
    drop(view);
    executor.shutdown().unwrap();
    world.save_chunks()?;
    drop(world);
    let (mut world, executor) = World::open(dir.path(), TickRate::new(80.).unwrap())?;
    world.registry = Some(registry);
    let (view, _) = world.watch(CENTER)?;
    assert_eq!(
        *view.block([48, 64, 48]).unwrap().name(),
        "minecraft:cobweb"
    );
    assert_eq!(*view.block([48, 64, 46]).unwrap().name(), "minecraft:air");
    assert_eq!(
        *view.block([47, 64, 48]).unwrap().name(),
        "minecraft:cobweb"
    );
    executor.shutdown().unwrap();
    Ok(())
}
