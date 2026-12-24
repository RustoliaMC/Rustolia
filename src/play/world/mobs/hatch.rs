//! Owner-local ThrownEgg.onHit after the regular mob pass.
use super::*;
use crate::drops::motion::Blocks;
use crate::mobs::ChickenVariant;
use crate::random::RandomSource;
use crate::registry::CollisionBox;
use crate::thrown::Thrown;

fn egg_variant(
    registry: &RegistrySnapshot,
    item: &crate::player_data::Item,
) -> Option<ChickenVariant> {
    use crate::nbt::Tag;

    let patch = item.components();
    if patch.get("!minecraft:chicken/variant").is_some() {
        return None;
    }
    let key: std::borrow::Cow<'_, str> = match patch.get("minecraft:chicken/variant") {
        Some(Tag::String(key)) => key.to_string_lossy().into(),
        Some(Tag::ByteArray(bytes)) => {
            let mut input = bytes.as_slice();
            let id = crate::protocol::varint(&mut input, 5).ok()?;
            if !input.is_empty() {
                return None;
            }
            registry.name("minecraft:chicken_variant", id)?.into()
        }
        Some(_) => return None,
        None => {
            let item = crate::item_behaviors_inventory::Items::by_name(&item.id)?;
            serde_json::from_str::<String>(item.component("chicken/variant")?)
                .ok()?
                .into()
        }
    };
    ChickenVariant::ALL
        .into_iter()
        .find(|variant| key == variant.id())
}

fn roll(random: &mut impl RandomSource) -> u8 {
    // CraftBukkit rolls the count even on a miss.
    let hatches = random.next_bounded(8) == 0;
    let count = if random.next_bounded(32) == 0 { 4 } else { 1 };
    if hatches { count } else { 0 }
}

impl Simulation {
    pub(super) fn hatch(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        shot: &Thrown,
        shooter: [u8; 16],
        random: &mut impl RandomSource,
    ) -> io::Result<usize> {
        if shot.hit.is_none() || shot.kind != crate::thrown::Kind::Egg {
            return Ok(0);
        }
        let pose = shot.pose;
        let variant = egg_variant(&self.registry, &shot.item);
        let count = roll(random);
        if (count == 0 && self.egg_hatch_events.is_none())
            || !game::allowed(pose.pos)
            || !(-64.0..320.0).contains(&pose.pos[1])
        {
            return Ok(0);
        }
        // The owner tick already required an entity-ticking source. A hit
        // across a loaded edge is delivered there before the chick's first
        // AI tick, even if the destination is only block-ticking.
        if !live.owns(pose.chunk()) {
            return Ok(0);
        }
        let count = if let Some(callback) = &self.egg_hatch_events {
            let Some(owner) = self.owner.upgrade() else {
                return Ok(0);
            };
            let Some(loaded) = chunks
                .get(&pose.chunk())
                .filter(|c| c.editable && !c.copied)
            else {
                return Ok(0);
            };
            // Drop the read guard before entering the host. No mob changes
            // are published until the returned count passes placement.
            let chunk = loaded.chunk.read().unwrap().clone();
            callback(EggHatchEvent {
                projectile: shot.id,
                uuid: shot.uuid,
                shooter: shot.owner,
                shooter_uuid: (shooter != [0; 16]).then_some(shooter),
                left_shooter: shot.left_owner,
                pose,
                item: shot.item.clone(),
                ticks: shot.ticks,
                count,
                chunk,
                owner,
            })
            .min(i8::MAX as u8)
        } else {
            count
        };
        if count == 0 {
            return Ok(0);
        }
        let count = usize::from(count);
        let mut first = self.spawn_at(
            Kind::Chicken,
            EntityPose {
                pos: pose.pos,
                rotation: [pose.rotation[0], 0.],
                ..Default::default()
            },
            true,
        )?;
        first.age = -24_000;
        if let Some(variant) = variant {
            first.chicken_variant = variant;
        }
        let [width, height] = first.dimensions();
        // Capture just the immutable columns touched by the free-position probe.
        let sweep = around(pose.pos, [width, height, width]);
        let mut terrain = HashMap::new();
        let span =
            |i: usize| ((sweep.min[i].floor() as i32) >> 4)..=((sweep.max[i].floor() as i32) >> 4);
        for x in span(0) {
            for z in span(2) {
                let cell = ChunkPos::new(x, z);
                let Some(loaded) = chunks
                    .get(&cell)
                    .filter(|c| c.editable && !c.copied && live.owns(cell))
                else {
                    return Ok(0);
                };
                terrain.insert(cell, loaded.chunk.read().unwrap().clone());
            }
        }
        let mut blocks = Blocks {
            registry: &self.registry,
            block: |x, y, z| {
                let chunk = terrain.get(&ChunkPos::new(x >> 4, z >> 4))?;
                self.registry.block_id(chunk.block(x, y, z)?)
            },
        };
        let obstacles = blocks.obstacles(sweep)?;
        let Some(pos) = fit(pose.pos, width, height, &obstacles) else {
            return Ok(0);
        };
        first.pose.pos = pos;
        if !live.owns(first.pose.chunk()) || !game::allowed(pos) {
            return Ok(0);
        }

        // Level.findFreePosition considers only block shapes. Siblings share
        // the same placement, each with a fresh UUID, timer and entity ID.
        let mut chicks = Vec::with_capacity(count);
        let pose = first.pose;
        chicks.push(first);
        for _ in 1..count {
            let mut chick = self.spawn_at(Kind::Chicken, pose, true)?;
            chick.age = -24_000;
            if let Some(variant) = variant {
                chick.chicken_variant = variant;
            }
            chicks.push(chick);
        }
        let mut state = self.state.lock().unwrap();
        for chick in chicks {
            state.insert(chick);
        }
        Ok(count)
    }
}

fn around(center: [f64; 3], half: [f64; 3]) -> CollisionBox {
    CollisionBox {
        min: std::array::from_fn(|i| center[i] - half[i] - 5e-7),
        max: std::array::from_fn(|i| center[i] + half[i] + 5e-7),
    }
}

// Entity.fudgePositionAfterSizeChange(ZERO_SIZED_DIMENSIONS) subtracts
// inflated obstacles from allowed centers, then tries zero height.
fn fit(origin: [f64; 3], width: f64, height: f64, obstacles: &[CollisionBox]) -> Option<[f64; 3]> {
    for h in [height, 0.] {
        let half = [width / 2., h / 2., width / 2.];
        let mut free = vec![around(origin, half)];
        for shape in obstacles {
            let cut = CollisionBox {
                min: std::array::from_fn(|i| shape.min[i] - half[i]),
                max: std::array::from_fn(|i| shape.max[i] + half[i]),
            };
            let mut next = Vec::new();
            for mut cell in free {
                if !cell.intersects(&cut) {
                    next.push(cell);
                    continue;
                }
                // Retain disjoint slabs on each side of the overlap.
                for i in 0..3 {
                    if cell.min[i] + 1e-7 < cut.min[i] {
                        let mut side = cell;
                        side.max[i] = cut.min[i];
                        next.push(side);
                        cell.min[i] = cut.min[i];
                    }
                    if cell.max[i] - 1e-7 > cut.max[i] {
                        let mut side = cell;
                        side.min[i] = cut.max[i];
                        next.push(side);
                        cell.max[i] = cut.max[i];
                    }
                }
            }
            free = next;
        }
        let distance = |p: &[f64; 3]| (0..3).map(|i| (p[i] - origin[i]).powi(2)).sum::<f64>();
        if let Some(mut point) = free
            .into_iter()
            .map(|cell| std::array::from_fn(|i| origin[i].clamp(cell.min[i], cell.max[i])))
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))
        {
            point[1] += if h == 0. { 1e-6 } else { -h / 2. };
            return Some(point);
        }
    }
    None
}

#[test]
fn thrown_egg_rolls_count_on_miss_and_adjusts_for_solids() {
    use crate::random::LegacyRandomSource;
    // Legacy random states immediately after the two bounded draws.
    for (seed, count, state) in [
        (29, 0, 6_852_324_149_930),
        (4096, 1, 246_425_122_192_239),
        (4104, 4, 7_806_889_420_839),
    ] {
        let mut random = LegacyRandomSource::new(seed);
        assert_eq!((roll(&mut random), random.state().seed), (count, state));
    }
    let stone = CollisionBox {
        min: [0.; 3],
        max: [1.; 3],
    };
    assert_eq!(
        fit([0.5, 1., 0.5], 0.3, 0.4, &[stone]),
        Some([0.5, 1., 0.5])
    );
    assert_eq!(
        fit([1., 0.5, 0.5], 0.3, 0.4, &[stone]),
        Some([1.15, 0.3, 0.5])
    );
    assert!(fit([0.5; 3], 0.3, 0.4, &[stone]).is_none());
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn thrown_egg_owner_publishes_and_saves_chick_variants() -> io::Result<()> {
    use crate::random::LegacyRandomSource;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let root = tempfile::tempdir()?;
    let (mut world, executor) = World::open(root.path(), TickRate::new(50.).unwrap())?;
    let roster = Roster::default();
    world.registry = Some(registry.clone());
    world.effects.attach(roster.entities())?;
    world.install_ground(
        root.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(root.path(), &registry, &world, None)?);
    let (sent, received) = std::sync::mpsc::channel();
    let settings = PlaySettings {
        egg_hatch_events: Some(Arc::new(move |event| {
            let count = match event.projectile {
                104 => 2, // Force a natural miss.
                105 => 0, // Suppress a natural group of four.
                _ => event.count,
            };
            assert!(event.owner.owns(event.pose.chunk()));
            sent.send(event).unwrap();
            count
        })),
        ..PlaySettings::default()
    };
    world.install_mobs(root.path(), registry, roster.entities(), &settings, false)?;
    let (_view, _) = world.watch(CENTER)?;
    let live = world.live.clone();
    let simulation = world.mobs.clone();
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let sim = simulation.get().unwrap();
        let pose = EntityPose {
            pos: [40.5, 64., 40.5],
            rotation: [45., 60.],
            motion: [1.; 3],
            ..Default::default()
        };
        let mut ids = HashSet::new();
        for (id, egg, seed, natural, count) in [
            (100, "minecraft:egg", 29, 0, 0),
            (101, "minecraft:blue_egg", 4104, 4, 4),
            (102, "minecraft:brown_egg", 4096, 1, 1),
            (103, "minecraft:egg", 4096, 1, 1),
            (104, "minecraft:blue_egg", 29, 0, 2),
            (105, "minecraft:brown_egg", 4104, 4, 0),
            (106, "minecraft:egg", 4096, 1, 1),
        ] {
            // A restored projectile can leave the ticking chunk with no
            // current player entity ID. Its shooter UUID stays attached.
            let mut pose = pose;
            let shooter = if id == 106 {
                pose.pos[0] = 48.5;
                0
            } else {
                12
            };
            let old = if pose.chunk() == CENTER { ids.len() } else { 0 };
            let mut shot = Thrown::launch(
                id,
                shooter,
                crate::player_data::Item::new(egg, 1)?,
                pose,
                1.62,
                &mut LegacyRandomSource::new(0),
            )?;
            shot.pose = pose;
            shot.hit = Some(crate::thrown::Hit::Block([pose.pos[0] as i32, 63, 40], 1));
            shot.left_owner = true;
            shot.ticks = 7;
            assert_eq!(
                sim.hatch(
                    chunks,
                    &live,
                    &shot,
                    [9; 16],
                    &mut LegacyRandomSource::new(seed)
                )?,
                count
            );
            let event = received.try_recv().unwrap();
            assert_eq!(
                (event.projectile, event.uuid, event.pose),
                (id, shot.uuid, pose)
            );
            assert_eq!(
                (event.shooter, event.shooter_uuid),
                (shooter, Some([9; 16]))
            );
            assert!(event.left_shooter);
            assert_eq!(
                (event.ticks, event.count, event.item),
                (7, natural, shot.item)
            );
            assert_eq!(event.chunk.pos(), pose.chunk());
            assert!(received.try_recv().is_err());
            let group = sim
                .state
                .lock()
                .unwrap()
                .by_chunk
                .get(&pose.chunk())
                .cloned()
                .unwrap_or_default();
            assert_eq!(group.len(), old + count);
            for chick in &group[old..] {
                assert!(ids.insert(chick.id));
                let restored = Mob::load(chick.id, &chick.save())?;
                assert_eq!(restored.chicken_variant.egg(), egg);
                assert_eq!((restored.age, restored.persistent), (-24_000, true));
                assert_eq!(restored.pose.pos, pose.pos);
                assert_eq!(restored.pose.rotation, [45., 0.]);
                assert_eq!(restored.pose.motion, [0.; 3]);
            }
        }
        Ok(())
    })??;
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn egg_variant_uses_stack_override_and_honors_removal() -> io::Result<()> {
    let registry = crate::registry::terrain_registry(&[]);
    let mut egg = crate::player_data::Item::new("blue_egg", 1)?;
    assert_eq!(egg_variant(&registry, &egg), Some(ChickenVariant::Cold));
    egg.insert_patch_component(
        "minecraft:chicken/variant",
        crate::nbt::Tag::String("minecraft:warm".into()),
    );
    assert_eq!(egg_variant(&registry, &egg), Some(ChickenVariant::Warm));
    egg.insert_patch_component(
        "!minecraft:chicken/variant",
        crate::nbt::Tag::Compound(crate::nbt::Compound::new()),
    );
    assert_eq!(egg_variant(&registry, &egg), None);
    Ok(())
}
