//! Frost Walker's LOCATION_CHANGED effect, after the wearer's grounded
//! movement or equipment change has been accepted.
use super::*;
use crate::physics::EPSILON;
use crate::registry::CollisionBox;

fn disk([x, y, z]: [f64; 3], radius: i32) -> impl Iterator<Item = Pos> {
    let [cx, cy, cz] = [x, y, z].map(|v| v.floor() as i32);
    // ReplaceDisk walks BlockPos.betweenClosed in X-first order. The
    // strict radius is measured from the actual player, not the block.
    (cz - radius..=cz + radius).flat_map(move |bz| {
        (cx - radius..=cx + radius).filter_map(move |bx| {
            let dx = f64::from(bx) + 0.5 - x;
            let dz = f64::from(bz) + 0.5 - z;
            (dx * dx + dz * dz < f64::from(radius * radius)).then_some([bx, cy - 1, bz])
        })
    })
}

fn source(block: &BlockState) -> bool {
    *block.name() == "minecraft:water" && block.property("level").is_none_or(|n| *n == "0")
}

fn obstacles(
    sim: &mobs::Simulation,
    center: ChunkPos,
    wearer: i32,
    [x, y, z]: [f64; 3],
    radius: i32,
) -> Vec<CollisionBox> {
    let reach = f64::from(radius) + 0.5;
    let area = CollisionBox {
        min: [x - reach, y.floor() - 1., z - reach],
        max: [x + reach, y.floor(), z + reach],
    };
    let groups = sim.mob_snapshot(center);
    // The wearer's accepted feet are at or above this layer. Ignore
    // their older roster position if publication trails the movement.
    sim.players
        .mob_targets()
        .into_iter()
        .filter(|p| p.id != wearer)
        .map(|p| p.body)
        .chain(
            groups
                .iter()
                .flat_map(|g| g.iter())
                .map(|mob| mob.body(mob.pose.pos)),
        )
        .filter(|body| area.intersects_entity(body))
        .collect()
}

impl World {
    pub(in crate::play) fn frost_walk(
        &self,
        view: &View,
        actor: &roster::Slot,
        position: [f64; 3],
        level: u8,
    ) -> io::Result<()> {
        if level == 0
            || self.mobs.get().is_none()
            || self.ground.get().is_none()
            || !game::allowed(position)
            || !self
                .dimension()
                .build_range()
                .contains(&(position[1].floor() as i32 - 1))
        {
            return Ok(());
        }
        let center = view.center;
        if !visible(center, cell(position.map(|v| v.floor() as i32))) {
            return Ok(());
        }
        let radius = (i32::from(level) + 2).min(16);
        // Keep a dry step off the region queue. The owner rechecks every
        // predicate against the current terrain before firing an event.
        if !disk(position, radius).any(|p @ [x, y, z]| {
            view.chunk(cell(p))
                .is_some_and(|c| c.block(x, y, z).is_some_and(source))
        }) {
            return Ok(());
        }
        let residents = self.mobs.clone();
        let ground = self.ground.clone();
        let flow = self.liquid.clone();
        let (wearer, uuid) = (actor.id, actor.profile_id);
        self.call(center, move |chunks| {
            let (Some(sim), Some(ground)) = (residents.get(), ground.get()) else {
                return Ok(());
            };
            let mut patch = Patch::new(sim, chunks, ground);
            let bodies = obstacles(sim, center, wearer, position, radius);
            let ice = BlockState::new("minecraft:frosted_ice").with_property("age", "0");
            for pos in disk(position, radius) {
                if !visible(center, cell(pos)) || patch.writing.contains(&cell(pos)) {
                    continue;
                }
                let Some(water) = patch.block(pos).filter(source) else {
                    continue;
                };
                if sim.dimension.build_range().contains(&(pos[1] + 1))
                    && !patch
                        .block(offset(pos, 1))
                        .is_some_and(|b| patch.registry.is_air(&b))
                {
                    continue;
                }
                // UnobstructedPredicate uses the unit block shrunk by
                // Moonrise's collision epsilon. Touching the top is fine.
                let cube = CollisionBox {
                    min: pos.map(|v| f64::from(v) + EPSILON),
                    max: pos.map(|v| f64::from(v) + 1. - EPSILON),
                };
                if bodies.iter().any(|body| cube.intersects_entity(body)) {
                    continue;
                }
                form(&mut patch, pos, water, ice.clone(), Some(uuid))?;
            }
            if patch.batch.edits.is_empty() {
                return Ok(());
            }
            patch
                .finish(chunks)?
                .publish(sim, chunks, ground, flow.get(), None)
        })?
    }
}

#[test]
fn frost_walker_uses_fractional_location_and_excludes_the_radius() {
    let p = [47.5, 64., 40.5];
    assert_eq!(disk(p, 3).count(), 25);
    assert_eq!(disk(p, 4).count(), 45);
    assert!(!disk(p, 3).any(|p| p == [50, 63, 40]));
    assert!(disk([47.6, 64.75, 40.5], 3).any(|p| p == [50, 63, 40]));
    assert_eq!(disk([-0.1, -0.1, -0.1], 3).next(), Some([-2, -2, -3]));
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn frost_walker_obeys_owner_occupancy_and_form_results_at_a_seam() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(root.path(), TickRate::new(50.).unwrap())?;
    world.registry = Some(registry.clone());
    world.install_ground(
        root.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(root.path(), &registry, &world, None)?);
    world.install_circuit(false, 1_000_000, None);
    let roster = Roster::default();
    let events = Arc::new(Mutex::new(Vec::new()));
    let seen = events.clone();
    let settings = PlaySettings {
        form_events: Some(Arc::new(move |event| {
            assert_eq!(event.player, Some([1; 16]));
            assert!(event.owner.owns(cell(event.pos)));
            let [x, y, z] = event.pos;
            assert_eq!(event.chunk.block(x, y, z), Some(&event.old));
            seen.lock().unwrap().push(event.pos);
            match x {
                45 => None,
                46 => Some(BlockState::new("minecraft:packed_ice")),
                48 => Some(BlockState::new("minecraft:chest")),
                _ => Some(event.new),
            }
        })),
        ..Default::default()
    };
    world.install_mobs(root.path(), registry, roster.entities(), &settings, false)?;
    let (view, _) = world.watch(CENTER)?;
    let reserve = |name: &str, id| {
        roster
            .reserve(
                &world,
                &Profile {
                    name: name.into(),
                    id: [id; 16],
                    properties: Vec::new(),
                },
            )
            .map(Option::unwrap)
    };
    let actor = reserve("Alex", 1)?;
    let peer = reserve("Steve", 2)?;
    peer.stage(
        roster::Pose {
            pos: [46.5, 63., 41.5],
            ..Default::default()
        },
        Default::default(),
        GameMode::Creative,
        Default::default(),
    );
    peer.set_mob_active(true);
    let control = world.live.control(CENTER).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while roster.entities().mob_targets().is_empty() {
        assert!(Instant::now() < deadline);
        world.call(CENTER, |_| ())?;
    }
    control.post(crate::tick::Action::Pause).unwrap();
    while !control.is_frozen() {
        assert!(Instant::now() < deadline);
        world.call(CENTER, |_| ())?;
    }
    world.summon(&view, "minecraft:pig", [48.5, 63., 41.5])?;
    let east = ChunkPos::new(3, 2);
    let token = world.call(CENTER, move |chunks| {
        for (x, z) in [
            (45, 38),
            (46, 38),
            (47, 38),
            (48, 38),
            (49, 38),
            (47, 39),
            (50, 40),
            (46, 41),
            (47, 41),
            (48, 41),
        ] {
            let loaded = &chunks[&cell([x, 63, z])];
            let mut snapshot = loaded.chunk.write().unwrap();
            let data = Arc::make_mut(&mut snapshot);
            let level = if (x, z) == (47, 41) { "1" } else { "0" };
            data.set_block(
                x,
                63,
                z,
                BlockState::new("minecraft:water").with_property("level", level),
            )
            .unwrap();
            if z == 39 {
                data.set_block(x, 64, z, BlockState::new("minecraft:stone"))
                    .unwrap();
            }
        }
        chunks.get_mut(&east).unwrap().begin_write()
    })?;
    let pos = [47.5, 64., 40.5];
    world.frost_walk(&view, &actor, pos, 1)?;
    assert_eq!(
        *events.lock().unwrap(),
        [[45, 63, 38], [46, 63, 38], [47, 63, 38]]
    );
    assert_eq!(
        view.block([46, 63, 38]),
        Some(BlockState::new("minecraft:packed_ice"))
    );
    let ice = BlockState::new("minecraft:frosted_ice").with_property("age", "0");
    assert_eq!(view.block([47, 63, 38]), Some(ice.clone()));
    assert!(source(&view.block([49, 63, 38]).unwrap()));
    drop(token);
    events.lock().unwrap().clear();
    world.frost_walk(&view, &actor, pos, 1)?;
    assert_eq!(
        *events.lock().unwrap(),
        [[45, 63, 38], [48, 63, 38], [49, 63, 38]]
    );
    assert!(source(&view.block([48, 63, 38]).unwrap()));
    assert_eq!(view.block([49, 63, 38]), Some(ice));
    drop((actor, peer, view));
    executor.shutdown().unwrap();
    Ok(())
}
