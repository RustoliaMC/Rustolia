use super::*;
use crate::player_data::Item;
use crate::random::LegacyRandomSource;
use crate::thrown::Thrown;

const EAST: ChunkPos = ChunkPos::new(3, 2);

fn setup(dir: &Path) -> io::Result<(World, Executor, View, View, roster::Slot)> {
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let fluids = Arc::new(Fluids::load(crate::fluids::VANILLA_FLUIDS, &registry)?);
    let (mut world, executor) = World::open(dir, TickRate::new(50.).unwrap())?;
    let roster = Roster::default();
    world.registry = Some(registry.clone());
    world.effects.attach(roster.entities())?;
    world.install_ground(
        dir,
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(dir, &registry, &world, None)?);
    world.install_fluids(fluids);
    world.install_circuit(false, 1_000_000, None);
    world.install_mobs(
        dir,
        registry,
        roster.entities(),
        &PlaySettings::default(),
        false,
    )?;
    let (view, _) = world.watch(CENTER)?;
    let (neighbor, _) = world.watch(EAST)?;
    let slot = roster
        .reserve(
            &world,
            &Profile {
                name: "Alex".into(),
                id: [9; 16],
                properties: Vec::new(),
            },
        )?
        .unwrap();
    let mut pose = world.spawn();
    pose.pos = [46.5, 64., 40.5];
    slot.stage(
        pose,
        Default::default(),
        GameMode::Survival,
        Default::default(),
    );
    slot.set_mob_active(true);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !roster
        .entities()
        .shot_owners()
        .contains_key(&slot.profile_id)
    {
        assert!(Instant::now() < deadline, "player did not publish");
        std::thread::sleep(Duration::from_millis(2));
    }
    let control = world.live.control(CENTER).unwrap();
    control.post(crate::tick::Action::Pause).unwrap();
    world.call(CENTER, |_| ())?;
    world.call(CENTER, |_| ())?;
    assert!(control.is_frozen());

    Ok((world, executor, view, neighbor, slot))
}

#[test]
#[ignore = "requires Canvas registry and fluids snapshots"]
fn wind_charged_removal_pushes_loaded_entities_and_presses_a_button_across_a_seam() -> io::Result<()>
{
    let dir = tempfile::tempdir()?;
    let (world, executor, view, _neighbor, slot) = setup(dir.path())?;
    let east = EAST;
    let button = [47, 64, 41];
    let lamp = [48, 64, 41];
    let candle = [47, 64, 39];
    let floor = BlockState::new("minecraft:stone_button")
        .with_property("face", "floor")
        .with_property("facing", "east")
        .with_property("powered", "false");
    let lit = BlockState::new("minecraft:candle")
        .with_property("lit", "true")
        .with_property("candles", "2")
        .with_property("waterlogged", "false");
    assert!(world.set_block(&view, button, floor)?);
    assert!(world.set_block(&view, lamp, BlockState::new("minecraft:redstone_lamp"))?);
    assert!(world.set_block(&view, candle, lit)?);
    let shooter = slot.id;
    let live = world.live.clone();
    let mobs = world.mobs.clone();
    let flows = world.liquid.clone();
    let ground = world.ground.clone();
    let removed = world.call(CENTER, move |chunks| -> io::Result<i32> {
        let sim = mobs.get().unwrap();
        let mut victim = sim.spawn(Kind::Cow, [47.5, 64., 40.5], false)?;
        victim.effects.drink(&[crate::brewing::Effect {
            effect: "minecraft:wind_charged".into(),
            duration: 1,
            amplifier: 0,
            instant: false,
            ambient: false,
            visible: true,
            icon: true,
        }])?;
        victim.health = 0.;
        victim.death_ticks = 19;
        let id = victim.id;
        let pig = sim.spawn(Kind::Pig, [49.5, 64., 40.5], false)?;
        let target = pig.id;
        {
            let mut state = sim.state.lock().unwrap();
            state.insert(victim);
            state.insert(pig);
        }
        let mut shot = Thrown::launch(
            sim.allocate()?,
            shooter,
            Item::new("snowball", 1)?,
            EntityPose::default(),
            1.62,
            &mut LegacyRandomSource::new(1),
        )?;
        shot.pose.pos = [48.5, 65., 40.5];
        shot.pose.motion = [0., 0., 1.5];
        sim.shots
            .lock()
            .unwrap()
            .insert(east, Arc::new(vec![thrown::Flight::new(shot, [9; 16])]));

        // Inspect the publication before the next travel or projectile step.
        sim.tick(chunks, &live, ground.get().unwrap(), flows.get())?;
        let group = sim.state.lock().unwrap().by_chunk[&east].clone();
        let pig = group.iter().find(|m| m.id == target).unwrap();
        assert_eq!(pig.health, 10.);
        assert_eq!(pig.brain.impulse_revision, 1);
        assert!(pig.pose.motion[0] > 0.);
        let group = sim.shots.lock().unwrap()[&east].clone();
        let shot = &group[0].shot;
        assert_eq!(shot.impulse_revision, 1);
        assert!(shot.pose.motion[0] > 0. && shot.pose.motion[1] > 0.);
        assert_eq!(shot.owner, shooter);
        Ok(id)
    })??;
    assert!(world.removed_mob(removed).is_some());
    for (pos, key, value) in [
        (button, "powered", "true"),
        (lamp, "lit", "true"),
        (candle, "lit", "false"),
        (candle, "candles", "2"),
    ] {
        assert!(
            view.block(pos)
                .unwrap()
                .property(key)
                .is_some_and(|v| *v == value),
            "{pos:?} {key}"
        );
    }
    let mut gusts = slot
        .effects
        .deliveries(false)?
        .filter(|(packet, _)| packet.id == 36);
    let (packet, impulse) = gusts.next().expect("missing burst");
    assert!(gusts.next().is_none());
    let [x, y, z] = impulse.expect("missing player impulse");
    assert!(x < 0. && y > 0.);
    assert_eq!(z, 0.);
    assert_eq!(packet.payload[32], 1);
    assert_eq!(packet.payload[33..41], x.to_be_bytes());
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "requires Canvas registry and fluids snapshots"]
fn water_protected_anchor_removes_only_itself_and_hits_across_a_seam() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor, view, _neighbor, slot) = setup(dir.path())?;
    let pos = [47, 64, 40];
    let anchor = BlockState::new("minecraft:respawn_anchor").with_property("charges", "2");
    let water = BlockState::new("minecraft:water").with_property("level", "0");
    let stone = BlockState::new("minecraft:stone");
    let activate = || world.activate_anchor(&view, pos, &slot, &anchor);
    assert!(world.set_block(&view, pos, anchor.clone())?);
    // A water-protected explosion still needs the neighboring chunk writable.
    assert!(world.set_block(&view, [48, 64, 40], water.clone())?);
    let token = world.call(CENTER, |chunks| {
        chunks.get_mut(&EAST).unwrap().begin_write()
    })?;
    assert!(!activate()?);
    drop(token);
    let stale = anchor.clone().with_property("charges", "1");
    assert!(!world.activate_anchor(&view, pos, &slot, &stale)?);
    assert_eq!(view.block(pos), Some(anchor.clone()));
    assert!(slot.effects.blasts()?.is_empty());
    for y in [64, 65] {
        assert!(world.set_block(&view, [50, y, 40], stone.clone())?);
    }
    let mobs = world.mobs.clone();
    let ids = world.call(CENTER, move |_| -> io::Result<_> {
        let sim = mobs.get().unwrap();
        let open = sim.spawn(Kind::Cow, [49.5, 64., 40.5], false)?;
        let hidden = sim.spawn(Kind::Cow, [52.5, 64., 40.5], false)?;
        let ids = [open.id, hidden.id];
        let mut state = sim.state.lock().unwrap();
        state.insert(open);
        state.insert(hidden);
        Ok(ids)
    })??;
    let (peer, _) = world.watch(CENTER)?;
    assert!(activate()?);
    assert!(!activate()?);
    let changes = peer.changes()?.filter(|c| c.pos == pos).collect::<Vec<_>>();
    assert_eq!(changes.len(), 1);
    assert!(changes[0].relight);
    assert_eq!(*changes[0].state.name(), "minecraft:air");
    assert_eq!(view.block([48, 64, 40]), Some(water));
    assert_eq!(view.block([50, 64, 40]), Some(stone));
    let blasts = slot.effects.blasts()?;
    assert_eq!(blasts.len(), 1);
    let blast = &blasts[0];
    assert_eq!(blast.center, [47.5, 64.5, 40.5]);
    assert_eq!(
        blast.prior,
        Some(world.registry.as_ref().unwrap().block_id(&anchor).unwrap())
    );
    assert!(blast.damage > 0. && blast.velocity().unwrap()[0] < 0.);
    let group = world.mobs.get().unwrap().state.lock().unwrap().by_chunk[&EAST].clone();
    let [open, hidden] = ids.map(|id| group.iter().find(|m| m.id == id).unwrap());
    assert_eq!(open.health, 0.);
    assert!(open.pose.motion[0] > 0.);
    assert_eq!(open.damage_type, "minecraft:bad_respawn_point");
    // ExplosionDamageCalculator includes one point even at zero exposure.
    assert_eq!(hidden.health, 9.);
    assert_eq!(hidden.pose.motion, [0.; 3]);
    world.save_chunks()?;
    let mut disk = crate::storage::RegionFile::open(dir.path(), crate::play::world::save::REGION)?;
    assert_eq!(
        *disk
            .read_chunk(CENTER)?
            .unwrap()
            .block(47, 64, 40)
            .unwrap()
            .name(),
        "minecraft:air"
    );
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "requires Canvas registry and fluids snapshots"]
fn creeper_detonation_drops_one_head_only_when_charged() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor, _view, _neighbor, _slot) = setup(dir.path())?;
    let live = world.live.clone();
    let mobs = world.mobs.clone();
    let ground = world.ground.clone();
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let sim = mobs.get().unwrap();
        let ground = ground.get().unwrap();
        for (powered, y) in [(false, 100.), (true, 132.)] {
            let source = [40.5, y, 40.5];
            let mut creeper = sim.spawn(Kind::Creeper, source, false)?;
            creeper.powered = powered;
            creeper.swell = creeper.fuse;
            let mut victims = Vec::new();
            {
                let mut state = sim.state.lock().unwrap();
                state.insert(creeper.clone());
                for (kind, x) in [(Kind::Skeleton, 41.5), (Kind::Piglin, 42.5)] {
                    let mut victim = sim.spawn(kind, [x, y, 40.5], false)?;
                    victim.health = 1.;
                    victims.push(victim.id);
                    state.insert(victim);
                }
            }
            assert!(sim.detonate_creeper(&creeper, chunks, &live, ground, None)?);
            let killed = sim.state.lock().unwrap().by_chunk[&CENTER]
                .iter()
                .filter(|mob| victims.contains(&mob.id) && mob.health == 0.)
                .count();
            assert_eq!(killed, victims.len());
            let heads: usize = ground
                .village_items(chunks)
                .values()
                .flat_map(|group| group.iter())
                .filter_map(|drop| drop.item())
                .filter(|item| {
                    matches!(
                        item.id.as_str(),
                        "minecraft:skeleton_skull" | "minecraft:piglin_head"
                    )
                })
                .map(|item| usize::from(item.count))
                .sum();
            assert_eq!(heads, usize::from(powered));
        }
        Ok(())
    })??;
    drop(executor);
    Ok(())
}
