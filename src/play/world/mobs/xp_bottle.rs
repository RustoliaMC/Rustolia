//! ThrownExperienceBottle.onHit, called on the impact owner inside the
//! existing projectile and ground checkpoint barrier.
use super::*;
use crate::experience::{Orb, OrbOrigin};
use crate::random::RandomSource;
use crate::thrown::{Hit as Contact, Kind as ProjectileKind, Thrown};

impl Simulation {
    /// None defers the entire step, before the first hit callback.
    pub(super) fn xp_direction(
        chunks: &Chunks,
        live: &TickWorld,
        shot: &Thrown,
    ) -> io::Result<Option<[f64; 3]>> {
        if shot.kind != ProjectileKind::Experience {
            return Err(invalid("expected experience bottle"));
        }
        let direction = match shot.hit {
            Some(Contact::Block(_, face) | Contact::Border(_, face)) => crate::redstone::DIRECTIONS
                .get(face)
                .ok_or_else(|| invalid("invalid experience bottle face"))?
                .map(f64::from),
            Some(Contact::Entity(_)) => shot.pose.motion.map(|v| -v),
            Some(Contact::Fuse) | None => return Err(invalid("missing experience bottle contact")),
        };
        let offset = EntityPose {
            pos: Orb::spawn_position(shot.pose.pos, direction)?,
            ..Default::default()
        };
        // The hit point and the orb center can be in different chunks. Do
        // this before drawing XP or invoking callbacks, so a retry is clean.
        for cell in [shot.pose.chunk(), offset.chunk()] {
            if !live.owns(cell) || !chunks.get(&cell).is_some_and(|c| c.editable && !c.copied) {
                return Ok(None);
            }
        }
        Ok(Some(direction))
    }

    /// Whether to emit level effects is independent of the XP amount.
    pub(super) fn xp_bottle(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        shot: &Thrown,
        shooter: [u8; 16],
        direction: [f64; 3],
    ) -> io::Result<bool> {
        let mut random = reward_random()?;
        let amount = 3 + random.next_bounded(5) + random.next_bounded(5);
        let (amount, show) = self.bottle_event(chunks, shot, shooter, amount);
        if amount > 0 {
            let origin = OrbOrigin::ExperienceBottle {
                source: shot.uuid,
                trigger: self
                    .players
                    .shot_player(shot.owner, live)
                    .filter(|id| *id == shooter),
            };
            ground.award_with_direction(chunks, shot.pose.pos, direction, &[amount], origin)?;
        }
        Ok(show)
    }
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn xp_bottle_impacts_defer_at_edges_and_preserve_direction_and_origin() -> io::Result<()> {
    use crate::experience::OrbSettings;
    use crate::nbt::Tag;
    use crate::player_data::Item;
    use crate::random::LegacyRandomSource;
    use crate::tick::Action;

    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), TickRate::new(50.).unwrap())?;
    let roster = Roster::default();
    world.registry = Some(registry.clone());
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        OrbSettings {
            groups_per_area: 1,
            ..Default::default()
        },
    )?;
    world.time = Some(time::Time::start(dir.path(), &registry, &world, None)?);
    let calls = Arc::new(AtomicU32::new(0));
    let record = calls.clone();
    let contacts = Arc::new(AtomicU32::new(0));
    let count = contacts.clone();
    let settings = PlaySettings {
        projectile_hit_events: Some(Arc::new(move |event, mob| {
            assert!(mob.is_none());
            count.fetch_add(1, Ordering::Relaxed);
            // A block veto still permits the bottle, an entity veto does not.
            !matches!(event.projectile, 77 | 80)
        })),
        xp_bottle_events: Some(Arc::new(move |event, xp| {
            assert!((3..=11).contains(&xp));
            record.fetch_add(1, Ordering::Relaxed);
            match event.projectile {
                77 => (11, false),
                78 => (5, true),
                _ => (-1, true),
            }
        })),
        ..Default::default()
    };
    world.install_mobs(dir.path(), registry, roster.entities(), &settings, false)?;
    let (_view, _) = world.watch(CENTER)?;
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
    slot.stage(
        Default::default(),
        Default::default(),
        GameMode::Survival,
        Default::default(),
    );
    let limit = Instant::now() + Duration::from_secs(5);
    while !roster
        .entities()
        .shot_owners()
        .contains_key(&slot.profile_id)
    {
        assert!(Instant::now() < limit);
        std::thread::sleep(Duration::from_millis(2));
    }
    let control = world.live.control(CENTER).unwrap();
    control.post(Action::Pause).unwrap();
    world.call(CENTER, |_| ())?;
    world.call(CENTER, |_| ())?;
    assert!(control.is_frozen());
    let shooter = slot.id;
    let mobs = world.mobs.clone();
    let live = world.live.clone();
    let ground = world.ground.clone();
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let sim = mobs.get().unwrap();
        let hit = |bottle: &mut Thrown| -> io::Result<Option<bool>> {
            let Some(direction) = Simulation::xp_direction(chunks, &live, bottle)? else {
                return Ok(None);
            };
            sim.pre_hit(chunks, bottle, [9; 16], &[]);
            if bottle.hit.is_none() {
                return Ok(None);
            }
            sim.xp_bottle(
                chunks,
                &live,
                ground.get().unwrap(),
                bottle,
                [9; 16],
                direction,
            )
            .map(Some)
        };
        let mut shot = Thrown::launch(
            77,
            shooter,
            Item::new("experience_bottle", 1)?,
            EntityPose {
                pos: SPAWN,
                ..Default::default()
            },
            1.62,
            &mut LegacyRandomSource::new(24),
        )?;
        shot.uuid = [3; 16];
        shot.pose.pos = [79.875, 65., 40.5];
        shot.hit = Some(Contact::Block([79, 65, 40], 5));
        assert_eq!(hit(&mut shot)?, None);

        // West face at the chunk seam. Only the orb origin crosses west.
        shot.pose.pos = [48., 65., 40.5];
        shot.hit = Some(Contact::Block([48, 65, 40], 4));
        assert_eq!(hit(&mut shot)?, Some(false));

        shot.id = 78;
        shot.uuid = [4; 16];
        shot.owner = 0;
        shot.pose.pos = [40.5, 65., 40.5];
        shot.pose.motion = [0.3, 0., 0.4];
        shot.hit = Some(Contact::Entity(shooter));
        assert_eq!(hit(&mut shot)?, Some(true));

        shot.id = 79;
        shot.uuid = [5; 16];
        assert_eq!(hit(&mut shot)?, Some(true));

        shot.id = 80;
        shot.uuid = [6; 16];
        let before = shot.pose;
        assert_eq!(hit(&mut shot)?, None);
        assert!(shot.hit.is_none());
        assert_eq!(shot.pose.pos, before.pos);
        assert_eq!(shot.pose.motion, before.motion);
        Ok(())
    })??;
    assert_eq!(contacts.load(Ordering::Relaxed), 4);
    assert_eq!(calls.load(Ordering::Relaxed), 3);
    let orbs = world.drops(CENTER, 0).orbs;
    let mut amounts = Vec::new();
    let uuid = |byte| Tag::IntArray(vec![i32::from_be_bytes([byte; 4]); 4]);
    for orb in orbs.values() {
        let block = orb.pos()[0] > 45.;
        if block {
            assert_eq!(orb.pos(), [47.75, 65., 40.5]);
            assert!(orb.motion()[0] <= 0.);
        } else {
            assert_eq!(orb.pos(), [40.35, 65., 40.3]);
            assert!(orb.motion()[0] * 0.3 + orb.motion()[2] * 0.4 <= 0.);
        }
        amounts.push((orb.value(), orb.count()));
        let saved = orb.to_nbt()?;
        let Some(Tag::Compound(data)) = saved.get("Paper.ExpData") else {
            panic!()
        };
        assert_eq!(data.get("reason"), Some(&Tag::String("EXP_BOTTLE".into())));
        assert_eq!(data.get("source"), Some(&uuid(if block { 3 } else { 4 })));
        assert_eq!(data.get("trigger"), block.then(|| uuid(9)).as_ref());
    }
    assert_eq!(amounts, [(7, 1), (3, 1), (1, 1), (3, 1), (1, 2)]);
    drop(slot);
    executor.shutdown().unwrap();
    Ok(())
}
