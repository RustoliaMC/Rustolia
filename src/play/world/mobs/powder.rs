//! PowderSnowBlock.entityInside schedules a destruction attempt before
//! EXTINGUISH. Vetoing destruction leaves the extinguish effect intact.
use super::*;
use crate::play::{EntityChangeSource, HitMob};

pub(super) fn source(mob: &Mob) -> EntityChangeSource {
    EntityChangeSource::Mob(
        mob.id,
        HitMob {
            uuid: mob.uuid,
            kind: mob.kind.id(),
            pose: mob.pose,
            health: mob.health,
        },
    )
}

impl Simulation {
    /// The player path checks mayInteract before dispatch. Mobs use the
    /// current mobGriefing rule as the event's initial cancellation state.
    pub(in crate::play::world) fn melt_powder(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
        source: EntityChangeSource,
        pos @ [x, y, z]: [i32; 3],
    ) -> io::Result<bool> {
        let default_cancelled = match source {
            EntityChangeSource::Mob(..) => !self.clock.rules().mob_griefing,
            EntityChangeSource::Player(_) => false,
            EntityChangeSource::Lightning(_)
            | EntityChangeSource::Potion { .. }
            | EntityChangeSource::Projectile(_)
            | EntityChangeSource::Falling { .. } => {
                return Ok(false);
            }
        };
        let key = ChunkPos::new(x >> 4, z >> 4);
        let Some(loaded) = chunks.get_mut(&key) else {
            return Ok(false);
        };
        if !live.owns(key)
            || !(-64..320).contains(&y)
            || !loaded.editable
            || loaded.copied
            || loaded.writing.strong_count() != 0
        {
            return Ok(false);
        }
        let snapshot = loaded.chunk.read().unwrap().clone();
        let Some(old) = snapshot.block(x, y, z) else {
            return Ok(false);
        };
        if *old.name() != "minecraft:powder_snow" || !snapshot.bed_space(pos) {
            return Ok(false);
        }
        let Some(data) = self.registry.block_id(old) else {
            return Ok(false);
        };
        let air = BlockState::new("minecraft:air");
        if let Some(handler) = &self.entity_change_block_events {
            let Some(owner) = self.owner.upgrade() else {
                return Ok(false);
            };
            if !handler(EntityChangeBlockEvent {
                source,
                default_cancelled,
                pos,
                old: old.clone(),
                new: air.clone(),
                chunk: snapshot.clone(),
                owner,
            }) {
                return Ok(false);
            }
        } else if default_cancelled {
            return Ok(false);
        }
        // A prior overlapping cell or listener may have changed the snapshot.
        let old = {
            let mut current = loaded.chunk.write().unwrap();
            if !Arc::ptr_eq(&current, &snapshot) || loaded.writing.strong_count() != 0 {
                return Ok(false);
            }
            drop(snapshot);
            Arc::make_mut(&mut current)
                .set_block(x, y, z, air.clone())
                .map_err(io::Error::other)?
        };
        self.dirty.mark(key, loaded);
        loaded.effects.level_event_data(pos, 2001, data);
        loaded.publish(pos, &old, &air);
        if let Some(flow) = flow {
            flow.notify(chunks, ground, pos)?;
        }
        Ok(true)
    }
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn burning_mob_powder_melt_honors_griefing_override_and_extinguishes() -> io::Result<()> {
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
    let west = [47, 64, 40];
    let east = [48, 64, 40];
    let (send, events) = mpsc::channel();
    let settings = PlaySettings {
        entity_change_block_events: Some(Arc::new(move |event| {
            let EntityChangeSource::Mob(id, mob) = event.source else {
                panic!("expected a burning mob");
            };
            assert!(event.owner.owns(event.chunk.pos()));
            assert_eq!(mob.kind, "minecraft:cow");
            assert_eq!(*event.old.name(), "minecraft:powder_snow");
            assert_eq!(*event.new.name(), "minecraft:air");
            send.send((id, event.pos, event.default_cancelled)).unwrap();
            event.pos == east
        })),
        ..Default::default()
    };
    let roster = Roster::default();
    world.install_mobs(dir.path(), registry, roster.entities(), &settings, false)?;
    let (view, _) = world.watch(CENTER)?;
    world.time.as_ref().unwrap().edit_rules(
        &world,
        0,
        vec![(Rule::MobGriefing, Value::Bool(false))],
        true,
    )?;
    // Keep asynchronous snowy grass updates out of the seam publication check.
    for [x, y, z] in [west, east] {
        world.set_block(&view, [x, y - 1, z], BlockState::new("minecraft:stone"))?;
    }
    view.changes()?.for_each(drop);
    for pos in [west, east] {
        assert!(world.set_block(&view, pos, BlockState::new("minecraft:powder_snow"))?);
    }
    assert_eq!(view.changes()?.count(), 2);
    let simulation = world.mobs.clone();
    let id = world.call(CENTER, move |_| -> io::Result<i32> {
        let sim = simulation.get().unwrap();
        let mut mob = sim.spawn(Kind::Cow, [47.875, 64., 40.5], false)?;
        let id = mob.id;
        mob.fire_ticks = 39;
        sim.state.lock().unwrap().insert(mob);
        Ok(id)
    })??;
    for pos in [west, east] {
        assert_eq!(
            events.recv_timeout(Duration::from_secs(3)).unwrap(),
            (id, pos, true)
        );
    }
    // Wait for the approved edit to publish. The rejected cell remains
    // powder, and the cow is no longer burning on the next tick.
    world.call(CENTER, |_| ())?;
    assert!(
        world
            .mob_snapshot(CENTER)
            .iter()
            .flat_map(|group| group.iter())
            .any(|m| m.id == id && m.fire_ticks <= 0)
    );
    assert_eq!(*view.block(west).unwrap().name(), "minecraft:powder_snow");
    assert_eq!(*view.block(east).unwrap().name(), "minecraft:air");
    assert_eq!(view.changes()?.map(|e| e.pos).collect::<Vec<_>>(), [east]);
    executor.shutdown().unwrap();
    Ok(())
}
