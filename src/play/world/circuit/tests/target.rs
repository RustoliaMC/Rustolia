use super::*;
use crate::auxiliary::EntityPose;
use crate::random::LegacyRandomSource;
use crate::thrown::{Hit, Thrown};
use std::sync::Mutex;

#[test]
fn target_uses_the_outermost_coordinate_on_the_hit_face() {
    use crate::redstone::target_strength;
    for (face, normal) in [1, 1, 2, 2, 0, 0].into_iter().enumerate() {
        let mut point = [-1.5, -2.5, -3.5];
        point[normal] = -1.;
        assert_eq!(target_strength(face, point), 15);
        point[(normal + 1) % 3] += 0.125;
        assert_eq!(target_strength(face, point), 12);
        point[(normal + 2) % 3] -= 0.25;
        assert_eq!(target_strength(face, point), 8);
        point[(normal + 1) % 3] -= 0.625;
        assert_eq!(target_strength(face, point), 1);
    }
}

#[test]
#[ignore = "uses the assembled block registry"]
fn target_projectile_events_and_pending_pulse_cross_the_chunk_boundary() -> io::Result<()> {
    #[derive(Debug, PartialEq)]
    enum Event {
        Projectile,
        Target(u8),
        Power(i32, i32),
    }
    use Event::*;

    let dir = tempfile::tempdir()?;
    let events = Arc::new(Mutex::new(Vec::new()));
    let trace = events.clone();
    let (mut world, executor) = with_events(
        dir.path(),
        false,
        Some(Arc::new(move |e| {
            if e.pos != BUTTON {
                return e.new_current;
            }
            trace
                .lock()
                .unwrap()
                .push(Power(e.old_current, e.new_current));
            if e.new_current == 11 {
                6
            } else {
                e.new_current
            }
        })),
    );
    let hits = events.clone();
    let targets = events.clone();
    let settings = PlaySettings {
        projectile_hit_events: Some(Arc::new(move |e, _| {
            assert!(matches!(e.hit, PotionHit::Block(BUTTON, 4)));
            let mut trace = hits.lock().unwrap();
            trace.push(Projectile);
            trace.len() != 1
        })),
        target_hit_events: Some(Arc::new(move |e, power| {
            assert!(matches!(e.hit, PotionHit::Block(BUTTON, 4)));
            let mut trace = targets.lock().unwrap();
            trace.push(Target(power));
            (trace.len() != 3).then_some(11)
        })),
        ..Default::default()
    };
    let registry = world.registry.clone().unwrap();
    let roster = Roster::default();
    world.time = Some(time::Time::start(dir.path(), &registry, &world, None)?);
    world.install_mobs(dir.path(), registry, roster.entities(), &settings, false)?;
    let source = ChunkPos::new(3, 2);
    // pause and advance use the center ticket. launch_shot requires its
    // own entity-ticking source directly west of the target chunk.
    let (_center, _) = world.watch(CENTER)?;
    let (view, _) = world.watch(source)?;
    pause(&world);
    world.set_block(
        &view,
        BUTTON,
        BlockState::new("minecraft:target").with_property("power", "12"),
    )?;
    assert_eq!(property(&view, BUTTON, "power"), "0");
    world.set_block(
        &view,
        LAMP,
        BlockState::new("minecraft:redstone_lamp").with_property("lit", "false"),
    )?;

    let fire = |z| -> io::Result<i32> {
        let id = world.allocate_shot()?.unwrap();
        let mut shot = Thrown::launch(
            id,
            0,
            Item::new("snowball", 1)?,
            EntityPose::default(),
            1.62,
            &mut LegacyRandomSource::new(31),
        )?;
        shot.pose.pos = [63.5, 64.5, z];
        shot.pose.motion = [1., 0.03, 0.];
        assert!(world.launch_shot(&view, shot, [0; 16])?);
        Ok(id)
    };
    let step = || -> io::Result<()> {
        let sim = world.mobs.clone();
        let live = world.live.clone();
        let ground = world.ground.clone();
        world.call(source, move |chunks| {
            sim.get()
                .unwrap()
                .tick_shots(chunks, &live, ground.get().unwrap(), None)
        })?
    };
    let token = world.call(source, |chunks| {
        chunks.get_mut(&EDGE).unwrap().begin_write()
    })?;
    let id = fire(40.5)?;
    step()?;
    assert!(events.lock().unwrap().is_empty());
    drop(token);
    step()?;
    // A projectile veto still records the block impact. A TargetHitEvent
    // veto also suppresses the entire pulse, including the scheduled tick.
    assert!(
        world
            .shot_snapshot(source)
            .iter()
            .any(|s| s.id == id && s.hit == Some(Hit::Block(BUTTON, 4)))
    );
    assert_eq!(delay(&view, BUTTON), None);
    fire(40.5)?;
    step()?;
    assert_eq!(delay(&view, BUTTON), None);
    fire(40.5)?;
    step()?;
    assert_eq!(property(&view, BUTTON, "power"), "6");
    assert_eq!(property(&view, LAMP, "lit"), "true");
    assert_eq!(delay(&view, BUTTON), Some(8));
    advance(&world, 3);
    fire(40.25)?;
    step()?;
    assert_eq!(delay(&view, BUTTON), Some(5));
    advance(&world, 5);
    assert_eq!(property(&view, BUTTON, "power"), "0");
    assert_eq!(delay(&view, LAMP), Some(4));
    assert_eq!(
        *events.lock().unwrap(),
        [
            Projectile,
            Projectile,
            Target(15),
            Projectile,
            Target(15),
            Power(0, 11),
            Projectile,
            Target(8),
            Power(6, 0)
        ]
    );
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "uses the assembled block registry"]
fn disabled_target_clock_survives_restart_and_release_veto() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor) = start(dir.path(), true);
    let view = manual_view(&world);
    world.set_block(&view, BUTTON, BlockState::new("minecraft:target"))?;
    world.set_block(
        &view,
        LAMP,
        BlockState::new("minecraft:redstone_lamp").with_property("lit", "false"),
    )?;
    let hit = |power| -> io::Result<bool> {
        let circuits = world.circuit.clone();
        let ground = world.ground.clone();
        world.call(CENTER, move |chunks| {
            circuits
                .get()
                .unwrap()
                .target_hit(chunks, ground.get().unwrap(), BUTTON, power)
        })?
    };
    // A listener can set signal strength to zero. It still reserves the deadline.
    assert!(hit(0)?);
    assert!(!hit(15)?);
    assert_eq!(property(&view, BUTTON, "power"), "0");
    advance(&world, 8);
    assert!(hit(13)?);
    assert_eq!(property(&view, LAMP, "lit"), "false");
    advance(&world, 6);
    drop(view);
    executor.shutdown().unwrap();
    world.save_chunks()?;
    drop(world);

    let (world, executor) = with_events(
        dir.path(),
        true,
        Some(Arc::new(|e| {
            if e.pos == BUTTON && e.new_current == 0 {
                1
            } else {
                e.new_current
            }
        })),
    );
    let view = manual_view(&world);
    assert_eq!(delay(&view, BUTTON), Some(2));
    advance(&world, 2);
    assert_eq!(delay(&view, BUTTON), None);
    assert_eq!(property(&view, BUTTON, "power"), "13");
    assert_eq!(property(&view, LAMP, "lit"), "false");
    executor.shutdown().unwrap();
    Ok(())
}
