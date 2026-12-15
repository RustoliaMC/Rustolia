//! AbstractThrownPotion.extinguishFires on the projectile's region.
use super::*;
use crate::thrown::{Hit, Thrown};

enum Doused {
    Fire,
    Candle,
    Campfire,
}

fn replacement(registry: &RegistrySnapshot, block: &BlockState) -> Option<(Doused, BlockState)> {
    let state = registry.block_state(registry.block_id(block)?)?;
    let kind = match state.name.strip_prefix("minecraft:")? {
        "fire" | "soul_fire" => return Some((Doused::Fire, BlockState::new("minecraft:air"))),
        "campfire" | "soul_campfire" => Doused::Campfire,
        "candle" | "candle_cake" => Doused::Candle,
        name if name.ends_with("_candle") || name.ends_with("_candle_cake") => Doused::Candle,
        _ => return None,
    };
    // A palette entry without properties uses the registry default.
    // Preserve the original facing, signal fire, candles and waterlogging.
    if !state.pairs().any(|p| p == ("lit", "true")) {
        return None;
    }
    let unlit = state
        .pairs()
        .fold(BlockState::new(state.name.as_str()), |s, (k, v)| {
            s.with_property(k, if k == "lit" { "false" } else { v })
        });
    Some((kind, unlit))
}

fn targets(hit: Pos, face: usize) -> [Pos; 6] {
    let at = offset(hit, face);
    // Direction.Plane.HORIZONTAL visits N,E,S,W. A side hit can revisit
    // the original block. Its second read sees the first write.
    [
        at,
        hit,
        offset(at, 2),
        offset(at, 5),
        offset(at, 3),
        offset(at, 4),
    ]
}

pub(in crate::play::world) fn douse_candle(
    sim: &mobs::Simulation,
    loaded: &mut Loaded,
    pos: Pos,
) -> io::Result<bool> {
    Ok(douse_at(sim, loaded, pos, Dousing::Wind)?.is_some())
}

enum Dousing<'a> {
    Wind,
    Potion(&'a Thrown, [u8; 16]),
}

fn douse_at(
    sim: &mobs::Simulation,
    loaded: &mut Loaded,
    pos @ [x, y, z]: Pos,
    source: Dousing<'_>,
) -> io::Result<Option<Doused>> {
    let (kind, old, new) = {
        let mut snapshot = loaded.chunk.write().unwrap();
        let Some((kind, new)) = snapshot
            .block(x, y, z)
            .and_then(|s| replacement(&sim.registry, s))
        else {
            return Ok(None);
        };
        match source {
            Dousing::Wind if !matches!(kind, Doused::Candle) => return Ok(None),
            Dousing::Potion(shot, shooter)
                if let Some(handler) = &sim.entity_change_block_events =>
            {
                let Some(owner) = sim.owner.upgrade() else {
                    return Ok(None);
                };
                // The event sees this cell after any earlier douse. Never
                // dispatch while holding its chunk lock, or overwrite a newer edit.
                let chunk = snapshot.clone();
                drop(snapshot);
                if !handler(crate::play::EntityChangeBlockEvent {
                    source: crate::play::EntityChangeSource::potion(shot, shooter),
                    default_cancelled: false,
                    pos,
                    old: chunk.block(x, y, z).unwrap().clone(),
                    new: new.clone(),
                    chunk: chunk.clone(),
                    owner,
                }) {
                    return Ok(None);
                }
                snapshot = loaded.chunk.write().unwrap();
                if !Arc::ptr_eq(&snapshot, &chunk) || loaded.writing.strong_count() != 0 {
                    return Ok(None);
                }
            }
            _ => {}
        }
        // The campfire stays the same block, so the original block
        // entity and any cooking inventory remain entirely untouched.
        let old = Arc::make_mut(&mut snapshot)
            .set_block(x, y, z, new.clone())
            .map_err(io::Error::other)?;
        (kind, old, new)
    };

    sim.dirty.mark(cell(pos), loaded);
    if matches!(kind, Doused::Campfire) {
        effects::level(&sim.players, pos, 1009, 0);
    }
    loaded.publish(pos, &old, &new);
    if matches!(kind, Doused::Candle)
        && let Some(sound) = sim
            .registry
            .id("minecraft:sound_event", "minecraft:block.candle.extinguish")
    {
        loaded.effects.block_sound(pos, sound, 1., 1., None);
    }
    Ok(Some(kind))
}

/// Called for an accepted splash before potion particles. True invalidates
/// the flight pass's cached block view, including any fluid reactions.
pub(in crate::play::world) fn douse_water(
    sim: &mobs::Simulation,
    chunks: &mut Chunks,
    live: &TickWorld,
    ground: &ground::Ground,
    flow: Option<&liquid::Simulation>,
    shot: &Thrown,
    shooter: [u8; 16],
) -> io::Result<bool> {
    let Some(Hit::Block(hit, face)) = shot.hit else {
        return Ok(false);
    };
    if face >= 6
        || !shot.kind.is_potion()
        || shot.item.id != shot.kind.id()
        || !shot.item.is_water_potion()
    {
        return Ok(false);
    }
    let mut changed = false;
    for pos in targets(hit, face) {
        let key = cell(pos);
        let Some(loaded) = chunks
            .get_mut(&key)
            .filter(|c| c.editable && !c.copied && c.writing.strong_count() == 0 && live.owns(key))
        else {
            continue;
        };
        let Some(kind) = douse_at(sim, loaded, pos, Dousing::Potion(shot, shooter))? else {
            continue;
        };
        changed = true;
        match kind {
            Doused::Fire => {
                // BaseFireBlock suppresses destruction particles, and the
                // projectile destroys without drops. Adjacent water can flow.
                if let Some(flow) = flow {
                    flow.notify(chunks, ground, pos)?;
                }
            }
            Doused::Campfire | Doused::Candle => {}
        }
    }
    Ok(changed)
}

#[test]
#[ignore = "requires the Canvas registry and brewing snapshots"]
fn splash_water_extinguishes_only_the_impacted_face_and_neighbors() -> io::Result<()> {
    use crate::auxiliary::EntityPose;
    use crate::nbt::{Compound, Tag};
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
    let order = Arc::new(std::sync::Mutex::new(Vec::new()));
    let first = order.clone();
    let change = order.clone();
    let last = order.clone();
    world.install_mobs(
        root.path(),
        registry.clone(),
        roster.entities(),
        &PlaySettings {
            brewing: Some(Arc::new(crate::brewing::Brewing::load(
                crate::brewing::VANILLA_BREWING,
                &registry,
            )?)),
            entity_change_block_events: Some(Arc::new(move |event| {
                assert!(!event.default_cancelled);
                let [x, y, z] = event.pos;
                if x <= 41 {
                    change.lock().unwrap().push(x);
                }
                assert_eq!(event.chunk.block(x, y, z), Some(&event.old));
                let crate::play::EntityChangeSource::Potion { item, .. } = event.source else {
                    panic!("wrong douse source");
                };
                if event.pos == [39, 64, 40] {
                    assert_eq!(item.id, "minecraft:lingering_potion");
                    assert_eq!(*event.new.name(), "minecraft:air");
                    return false;
                }
                true
            })),
            water_bottle_events: Some(Arc::new(move |event| {
                first.lock().unwrap().push(1);
                let chunk = &event.impact.chunks[&CENTER];
                assert_eq!(*chunk.block(41, 64, 40).unwrap().name(), "minecraft:fire");
                crate::play::PotionSplashReply {
                    water: event.cloud.is_some(),
                    ..Default::default()
                }
            })),
            potion_splash_events: Some(Arc::new(move |event| {
                last.lock().unwrap().push(2);
                assert!(event.extinguish.is_empty());
                let chunk = &event.impact.chunks[&CENTER];
                let expected = if event.cloud.is_some() {
                    "minecraft:air"
                } else {
                    "minecraft:fire"
                };
                assert_eq!(*chunk.block(41, 64, 40).unwrap().name(), expected);
                assert_eq!(*chunk.block(39, 64, 40).unwrap().name(), "minecraft:fire");
                crate::play::PotionSplashReply {
                    potion: event.cloud.is_none(),
                    ..Default::default()
                }
            })),
            ..Default::default()
        },
        false,
    )?;
    let (view, _) = world.watch(CENTER)?;
    let clock = world.live.control(CENTER).unwrap();
    clock.post(crate::tick::Action::Pause).unwrap();
    let live = world.live.clone();
    let residents = world.mobs.clone();
    let items = world.ground.clone();
    let at = [47, 64, 40];
    let mut bottle = Item::new("splash_potion", 1)?;
    bottle.set_potion("water", &registry)?;
    let mut shot = Thrown::launch(
        100,
        1,
        bottle,
        EntityPose {
            pos: [49.5, 64., 40.5],
            ..Default::default()
        },
        1.62,
        &mut LegacyRandomSource::new(91),
    )?;

    world.call(CENTER, move |chunks| -> io::Result<()> {
        let sim = residents.get().unwrap();
        let ground = items.get().unwrap();
        let campfire = BlockState::new("minecraft:soul_campfire")
            .with_property("facing", "east")
            .with_property("signal_fire", "true")
            .with_property("waterlogged", "false")
            .with_property("lit", "true");
        let candle = BlockState::new("minecraft:red_candle")
            .with_property("candles", "4")
            .with_property("waterlogged", "false")
            .with_property("lit", "true");
        let cake = BlockState::new("minecraft:blue_candle_cake").with_property("lit", "true");
        let fire = BlockState::new("minecraft:fire");
        for (p @ [x, y, z], state) in [
            (at, campfire.clone()),
            ([48, 64, 40], fire.clone()),
            ([48, 64, 39], cake.clone()),
            ([49, 64, 40], candle.clone()),
            ([48, 64, 41], BlockState::new("minecraft:soul_fire")),
            ([48, 65, 40], fire.clone()),
        ] {
            let mut data = chunks[&cell(p)].chunk.write().unwrap();
            Arc::make_mut(&mut data).set_block(x, y, z, state).unwrap();
        }
        let mut entity = Compound::new();
        entity.insert("id", Tag::String("minecraft:campfire".into()));
        entity.insert("x", Tag::Int(at[0]));
        entity.insert("y", Tag::Int(at[1]));
        entity.insert("z", Tag::Int(at[2]));
        entity.insert("CookingTimes", Tag::IntArray(vec![10, 0, 0, 0]));
        let payload = Tag::Compound(entity);
        {
            let mut data = chunks[&CENTER].chunk.write().unwrap();
            let mut nbt = (**data).clone().into_nbt();
            nbt.insert("block_entities", Tag::List(vec![payload.clone()]));
            *data = Arc::new(ChunkData::from_nbt(nbt).unwrap());
        }

        shot.hit = Some(Hit::Entity(3));
        assert!(!douse_water(
            sim, chunks, &live, ground, None, &shot, [9; 16]
        )?);
        shot.hit = Some(Hit::Block(at, 5));
        let east = ChunkPos::new(3, 2);
        let token = chunks.get_mut(&east).unwrap().begin_write();
        assert!(douse_water(
            sim, chunks, &live, ground, None, &shot, [9; 16]
        )?);
        assert_eq!(
            chunks[&east].chunk.read().unwrap().block(48, 64, 40),
            Some(&fire)
        );
        drop(token);
        assert!(douse_water(
            sim, chunks, &live, ground, None, &shot, [9; 16]
        )?);
        assert!(!douse_water(
            sim, chunks, &live, ground, None, &shot, [9; 16]
        )?);
        let data = chunks[&CENTER].chunk.read().unwrap();
        assert_eq!(data.block_entities().unwrap(), &[payload]);
        assert_eq!(
            data.block(47, 64, 40),
            Some(&campfire.with_property("lit", "false"))
        );
        let next = chunks[&east].chunk.read().unwrap();
        assert_eq!(
            next.block(48, 64, 39),
            Some(&cake.with_property("lit", "false"))
        );
        assert_eq!(
            next.block(49, 64, 40),
            Some(&candle.with_property("lit", "false"))
        );
        assert_eq!(next.block(48, 65, 40), Some(&fire));
        Ok(())
    })??;
    let positions = view.changes()?.map(|change| change.pos).collect::<Vec<_>>();
    assert_eq!(
        positions,
        [at, [48, 64, 40], [48, 64, 39], [49, 64, 40], [48, 64, 41]]
    );
    // Replay both independent event decisions with actual projectile ticks.
    // A splash vetoed only for water leaves the fire intact. A lingering
    // bottle vetoed only for its cloud still extinguishes it.
    let target = [41, 64, 40];
    world.call(CENTER, move |chunks| {
        let mut chunk = chunks[&CENTER].chunk.write().unwrap();
        for x in [39, 41] {
            Arc::make_mut(&mut chunk)
                .set_block(x, 64, 40, BlockState::new("minecraft:fire"))
                .unwrap();
        }
    })?;
    assert!(clock.is_frozen());
    for (item, remaining) in [
        ("splash_potion", "minecraft:fire"),
        ("lingering_potion", "minecraft:air"),
    ] {
        let mut bottle = Item::new(item, 1)?;
        bottle.set_potion("water", &registry)?;
        let mut shot = Thrown::launch(
            world.allocate_shot()?.unwrap(),
            0,
            bottle,
            EntityPose::default(),
            1.62,
            &mut LegacyRandomSource::new(23),
        )?;
        shot.pose.pos = [40.5, 64.25, 40.5];
        shot.pose.motion = [0., -0.5, 0.];
        let id = shot.id;
        assert!(world.launch_shot(&view, shot, [0; 16])?);
        let sim = world.mobs.clone();
        let live = world.live.clone();
        let ground = world.ground.clone();
        world.call(CENTER, move |chunks| {
            sim.get()
                .unwrap()
                .tick_shots(chunks, &live, ground.get().unwrap(), None)
        })??;
        assert!(
            world
                .shot_snapshot(CENTER)
                .iter()
                .any(|s| s.id == id && s.hit == Some(Hit::Block([40, 63, 40], 1)))
        );
        assert_eq!(*view.block(target).unwrap().name(), remaining);
        assert_eq!(*view.block([39, 64, 40]).unwrap().name(), "minecraft:fire");
    }
    // The first shot's terminal snapshot is retained in the second
    // tick, but neither of its callbacks is repeated.
    assert_eq!(*order.lock().unwrap(), [1, 2, 1, 41, 39, 2]);
    executor.shutdown().unwrap();
    Ok(())
}
