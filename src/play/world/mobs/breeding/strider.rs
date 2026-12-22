use super::*;
use crate::player_data::Item;

#[test]
#[ignore = "requires Canvas registry and fluid snapshots"]
fn strider_lava_birth_and_fed_baby_survive_checkpoint() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(root, TickRate::new(40.).unwrap())?;
    let roster = Roster::default();
    world.registry = Some(registry.clone());
    world.effects.attach(roster.entities())?;
    world.install_ground(
        root,
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(root, &registry, &world, None)?);
    world.install_fluids(Arc::new(Fluids::load(
        crate::fluids::VANILLA_FLUIDS,
        &registry,
    )?));
    world.install_circuit(false, 1_000_000, None);
    world.install_mobs(
        root,
        registry.clone(),
        roster.entities(),
        &PlaySettings::default(),
        false,
    )?;
    let (send, events) = mpsc::channel();
    world.love_events = Some(Arc::new(move |event| {
        assert!(event.owner.owns(event.pose.chunk()));
        assert_eq!(event.kind, "minecraft:strider");
        assert_eq!(event.food.id, "minecraft:warped_fungus");
        send.send(event.animal_id).unwrap();
        Some(LoveReply::Ticks(600))
    }));
    let (view, _) = world.watch(CENTER)?;
    let actor = roster
        .reserve(
            &world,
            &Profile {
                name: "Alex".into(),
                id: [9; 16],
                properties: Vec::new(),
            },
        )?
        .unwrap();
    let control = world.live.control(CENTER).unwrap();
    control.post(crate::tick::Action::Pause).unwrap();
    world.call(CENTER, |_| ())?;
    world.call(CENTER, |_| ())?;
    assert!(control.is_frozen());
    for x in 40..=41 {
        let lava = BlockState::new("minecraft:lava").with_property("level", "0");
        assert!(world.set_block(&view, [x, 64, 40], lava)?);
    }
    let sim = world.mobs.clone();
    let [first, second] = world.call(CENTER, move |_| -> io::Result<_> {
        let sim = sim.get().unwrap();
        let a = sim.spawn(Kind::Strider, [40.5, 64., 40.5], false)?;
        let b = sim.spawn(Kind::Strider, [41.5, 64., 40.5], false)?;
        let ids = [a.id, b.id];
        let mut state = sim.state.lock().unwrap();
        state.insert(a);
        state.insert(b);
        Ok(ids)
    })??;
    let feed = |entity, food| {
        world.use_animal(
            &view,
            AnimalUse {
                entity,
                eye: [40., 65.6, 39.],
                reach: 6.,
                action: AnimalAction::Feed,
                actor: &actor,
                origin: [40., 64., 39.],
                offhand: false,
                stack: &Item::new(food, 1)?,
            },
        )
    };
    assert!(feed(first, "warped_fungus_on_a_stick")?.is_none());
    for id in [first, second] {
        assert!(matches!(
            feed(id, "warped_fungus")?,
            Some((BucketReply::Allow, false))
        ));
        assert_eq!(events.try_recv().unwrap(), id);
        assert!(feed(id, "warped_fungus")?.is_none());
    }
    let live = world.live.clone();
    let mobs = world.mobs.clone();
    let flows = world.liquid.clone();
    let ground = world.ground.clone();
    let (child, uuid) = world.call(CENTER, move |chunks| -> io::Result<_> {
        let sim = mobs.get().unwrap();
        // Start both goals one selector step before birth to exercise the
        // duplicate-parent guard in the real movement and publication path.
        {
            let mut state = sim.state.lock().unwrap();
            let pair = Arc::make_mut(state.by_chunk.get_mut(&CENTER).unwrap());
            for mob in pair {
                assert_eq!(mob.in_love, 600);
                mob.brain.mate = Some(if mob.id == first { second } else { first });
                mob.brain.love_ticks = 29;
            }
        }
        sim.tick(chunks, &live, ground.get().unwrap(), flows.get())?;
        let group = sim.state.lock().unwrap().by_chunk[&CENTER].clone();
        assert_eq!(group.len(), 3);
        let baby = group.iter().find(|m| m.baby()).unwrap();
        assert_eq!((baby.kind, baby.age), (Kind::Strider, -24000));
        assert_eq!(baby.dimensions(), [0.45f32, 0.85].map(f64::from));
        assert_eq!(baby.eyes()[1] - baby.pose.pos[1], 0.4375);
        assert_eq!(baby.pose.pos, group[0].pose.pos);
        for adult in group.iter().filter(|m| !m.baby()) {
            assert_eq!((adult.age, adult.in_love), (6000, 0));
            assert!(adult.brain.in_lava && !adult.brain.cold);
        }
        Ok((baby.id, baby.uuid))
    })??;
    assert!(feed(first, "warped_fungus")?.is_none());
    assert!(matches!(
        feed(child, "warped_fungus")?,
        Some((BucketReply::Allow, true))
    ));
    assert!(events.try_recv().is_err());
    world.save_ground()?;
    let sim = world.mobs.get().unwrap();
    let (mut restored, ..) = store::Store::open(root)?.load(|| sim.allocate())?;
    assert_eq!(restored.len(), 3);
    let calf = restored.iter_mut().find(|m| m.uuid == uuid).unwrap();
    assert_eq!((calf.age, calf.forced_age, calf.in_love), (-21600, 2400, 0));
    // Temperature is recomputed, independent of the persisted age.
    calf.strider_temperature(
        &registry,
        &|_, _, _| registry.default_block_state("minecraft:air"),
        |_, _| true,
    );
    assert!(calf.brain.cold);
    calf.strider_temperature(
        &registry,
        &|_, _, _| registry.default_block_state("minecraft:lava"),
        |_, _| true,
    );
    assert!(!calf.brain.cold);
    assert_eq!(
        restored
            .iter()
            .filter(|m| m.age == 6000 && m.love_cause == Some([9; 16]))
            .count(),
        2
    );
    executor.shutdown().unwrap();
    Ok(())
}
