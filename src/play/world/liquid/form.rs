//! BlockFormEvent for LiquidBlock contact and downward LavaFluid spread.
use super::*;
use crate::fluids::FluidChange;
use crate::random::RandomSource;

impl Simulation {
    pub(super) fn flow_tick(
        &self,
        chunks: &Chunks,
        registry: &RegistrySnapshot,
        settings: &FluidSettings,
        tick: FluidTick,
        random: &mut impl RandomSource,
    ) -> io::Result<FluidUpdate> {
        self.tables.tick_with_form(
            registry,
            settings,
            tick,
            random,
            |x, y, z| block(registry, chunks, x, y, z),
            &|change, earlier| self.form(registry, chunks, change, earlier),
        )
    }

    pub(super) fn form(
        &self,
        registry: &RegistrySnapshot,
        chunks: &Chunks,
        change: FluidChange,
        earlier: &[FluidChange],
    ) -> Option<u32> {
        let Some((live, handler)) = &self.forms else {
            return Some(change.new);
        };
        let owner = live.upgrade()?;
        let pos @ [x, y, z] = change.pos;
        let key = chunk(pos);
        let loaded = chunks.get(&key)?;
        if !owner.owns(key)
            || loaded.copied
            || !loaded.editable
            || loaded.writing.strong_count() != 0
        {
            return None;
        }
        // Flow is staged until evaluation finishes. Reproduce the event's
        // local block view without publishing it or holding a chunk lock.
        let current = loaded.chunk.read().unwrap().clone();
        let mut snapshot = current.clone();
        for edit in earlier.iter().filter(|edit| chunk(edit.pos) == key) {
            let [x, y, z] = edit.pos;
            Arc::make_mut(&mut snapshot)
                .set_block(x, y, z, state(registry, edit.new).ok()?)
                .ok()?;
        }
        let old = snapshot.block(x, y, z)?.clone();
        if registry.block_id(&old)? != change.old {
            return None;
        }
        let approved = handler(FormEvent {
            snow_golem: None,
            wither_rose: None,
            player: None,
            pos,
            old,
            new: state(registry, change.new).ok()?,
            chunk: snapshot,
            owner,
        })?;
        let id = registry.block_id(&approved)?;
        // An edited fluid would require a new placement cycle. Never
        // install an uninitialised block entity through a state-only write.
        if self.tables.state(id).is_some()
            || registry.block_metadata(id)?.has_block_entity
            || loaded.writing.strong_count() != 0
            || !Arc::ptr_eq(&current, &loaded.chunk.read().unwrap())
        {
            return None;
        }
        Some(id)
    }
}

#[test]
#[ignore = "requires vanilla registry and fluids snapshots"]
fn lava_forms_observe_pending_flow_and_respect_owner_vetoes() -> io::Result<()> {
    use crate::fluids::{FluidKind, VANILLA_FLUIDS};
    const SOURCE: [i32; 3] = [46, 64, 42];
    const FLOW: [i32; 3] = [47, 64, 42];
    const DROP: [i32; 3] = [44, 65, 35];
    const BELOW: [i32; 3] = [44, 64, 35];
    const CONTACT: [i32; 3] = [35, 64, 35];
    const BASALT: [i32; 3] = [35, 64, 45];
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let fluids = Arc::new(Fluids::load(VANILLA_FLUIDS, &registry)?);
    let (mut world, executor) = World::open(dir.path(), TickRate::new(50.).unwrap())?;
    world.registry = Some(registry.clone());
    world.install_ground(dir.path(), registry, Default::default(), Default::default())?;
    let (tx, rx) = mpsc::channel();
    world.install_fluids_with_forms(
        fluids,
        Some(Arc::new(move |event| {
            let pos = event.pos;
            tx.send((event.owner.owns(CENTER), event)).unwrap();
            match pos {
                FLOW => Some(BlockState::new("minecraft:gold_block")),
                BASALT => Some(BlockState::new("minecraft:chest")),
                _ => None,
            }
        })),
    );
    let (view, _) = world.watch(CENTER)?;
    let ground = world.ground.clone();
    let liquid = world.liquid.clone();
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let sim = liquid.get().unwrap();
        let ground = ground.get().unwrap();
        for (pos, name) in [
            (CONTACT, "lava"),
            ([36, 64, 35], "water"),
            (BASALT, "lava"),
            ([35, 63, 45], "soul_soil"),
            ([36, 64, 45], "blue_ice"),
            (DROP, "lava"),
            (BELOW, "water"),
            (SOURCE, "lava"),
            ([46, 63, 42], "stone"),
            ([45, 64, 42], "stone"),
            ([46, 64, 41], "stone"),
            ([46, 64, 43], "stone"),
            ([48, 64, 42], "water"),
        ] {
            let [x, y, z] = pos;
            let id = ground
                .registry
                .default_block_state(&format!("minecraft:{name}"))
                .unwrap();
            let mut data = chunks[&chunk(pos)].chunk.write().unwrap();
            Arc::make_mut(&mut data)
                .set_block(x, y, z, state(&ground.registry, id)?)
                .unwrap();
        }
        for pos in [CONTACT, BASALT] {
            sim.notify(chunks, ground, pos)?;
        }
        for pos in [DROP, SOURCE] {
            sim.schedule(chunks, FluidTick::new(pos, FluidKind::Lava, 1))?;
        }
        let ready = sim.prepare(chunks, |_| (true, 1))?;
        sim.tick(chunks, ground, ready, &mut TickIndex::default())
    })??;
    for (pos, old, new) in [
        (CONTACT, "minecraft:lava", "minecraft:obsidian"),
        (BASALT, "minecraft:lava", "minecraft:basalt"),
        (BELOW, "minecraft:water", "minecraft:stone"),
        (FLOW, "minecraft:lava", "minecraft:cobblestone"),
    ] {
        let (owned, e) = rx.try_recv().unwrap();
        assert!(owned && e.player.is_none());
        assert_eq!(e.pos, pos);
        let [x, y, z] = pos;
        assert_eq!(e.chunk.block(x, y, z), Some(&e.old));
        assert_eq!(*e.old.name(), old);
        assert_eq!(*e.new.name(), new);
        if pos == FLOW {
            assert_eq!(*e.old.property("level").unwrap(), "2");
        } else {
            assert_eq!(view.block(pos), Some(e.old));
        }
    }
    assert!(rx.try_recv().is_err());
    let changes: Vec<_> = view
        .changes()?
        .map(|c| (c.pos, c.state.name().to_string_lossy(), c.fizz))
        .collect();
    assert_eq!(
        changes,
        [
            (FLOW, "minecraft:lava".to_string(), false),
            (FLOW, "minecraft:gold_block".to_string(), true)
        ]
    );
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}
