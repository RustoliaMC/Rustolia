use super::*;
use crate::gamerules::{Rule, Value};
use crate::mobs::Kind;
use crate::nbt::Tag;
use crate::registry::VANILLA_SNAPSHOT;
use crate::terrain::structure::spawner_nbt;
use crate::tick::Action;

const POS: [i32; 3] = [40, 64, 40];
const NEAR: [f64; 3] = [34.5, 64., 40.5];

fn fixture(blocked: bool) -> TestDir {
    let dir = TestDir::new();
    let mut chunk = crate::storage::flat_chunk(CENTER);
    // Keep wandering pigs inside the spawner's inflated box. The player
    // stands outside the enclosure, within activation range.
    for x in 35..=45 {
        for z in 35..=45 {
            if blocked || x == 35 || x == 45 || z == 35 || z == 45 {
                for y in 64..=65 {
                    chunk
                        .set_block(x, y, z, BlockState::new("minecraft:stone"))
                        .unwrap();
                }
            }
        }
    }
    let [x, y, z] = POS;
    chunk
        .set_block(x, y, z, BlockState::new("minecraft:spawner"))
        .unwrap();
    let mut fields = chunk.into_nbt();
    fields.insert("rustolia:terrain", Tag::String("caverns_and_rooms".into()));
    fields.insert(
        "block_entities",
        Tag::List(vec![Tag::Compound(spawner_nbt(POS, Kind::Pig.id()))]),
    );
    Save::open(&dir.0)
        .unwrap()
        .write(&ChunkData::from_nbt(fields).unwrap())
        .unwrap();
    dir
}

fn open(dir: &TestDir) -> (World, Executor, View, roster::Slot) {
    open_with(dir, &PlaySettings::default())
}

fn open_with(dir: &TestDir, settings: &PlaySettings) -> (World, Executor, View, roster::Slot) {
    static REGISTRY: std::sync::OnceLock<Arc<RegistrySnapshot>> = std::sync::OnceLock::new();
    let registry =
        REGISTRY.get_or_init(|| Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap()));
    let (mut world, executor) = World::open(&dir.0, TickRate::new(80.).unwrap()).unwrap();
    world.registry = Some(registry.clone());
    world.difficulty = Some(Arc::new(
        crate::difficulty::SavedDifficulty::open_disposable(
            &dir.0,
            (settings.difficulty, false),
            false,
        )
        .unwrap(),
    ));
    world
        .install_ground(
            &dir.0,
            registry.clone(),
            Default::default(),
            Default::default(),
        )
        .unwrap();
    world.time = Some(time::Time::start(&dir.0, registry, &world, None).unwrap());
    let roster = Roster::default();
    world
        .install_mobs(&dir.0, registry.clone(), roster.entities(), settings, false)
        .unwrap();
    let (view, _) = world.watch(CENTER).unwrap();
    let profile = Profile {
        name: "Alex".to_owned(),
        id: [9; 16],
        properties: Vec::new(),
    };
    let player = roster.reserve(&world, &profile).unwrap().unwrap();
    (world, executor, view, player)
}

fn stage(player: &roster::Slot, pos: [f64; 3], mode: GameMode) {
    player.stage(
        roster::Pose {
            pos,
            ..Default::default()
        },
        Default::default(),
        mode,
        Default::default(),
    );
    player.set_mob_active(true);
}

fn ticks(world: &World, count: usize) {
    for _ in 0..count {
        world.call(CENTER, |_| ()).unwrap();
    }
}

fn delay(view: &View) -> i16 {
    let data = view.chunk(CENTER).unwrap();
    let [Tag::Compound(spawner)] = data.block_entities().unwrap() else {
        panic!("missing spawner");
    };
    let Some(&Tag::Short(delay)) = spawner.get("Delay") else {
        panic!("missing spawner delay");
    };
    let mut expected = spawner_nbt(POS, Kind::Pig.id());
    expected.insert("Delay", Tag::Short(delay));
    assert_eq!(*spawner, expected);
    delay
}

fn wait_for_delay(world: &World, view: &View, ready: impl Fn(i16) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ready(delay(view)) {
        assert!(Instant::now() < deadline, "stuck at delay {}", delay(view));
        ticks(world, 1);
    }
}

fn pigs(world: &World, spawned: bool) -> Vec<[u8; 16]> {
    let mut ids = Vec::new();
    for group in world.mob_snapshot(CENTER) {
        for mob in group.iter() {
            assert_eq!(mob.kind, Kind::Pig);
            assert_eq!(mob.from_spawner, spawned);
            if spawned {
                let tag = mob.save();
                assert_eq!(tag.get("from_spawner"), Some(&Tag::Byte(1)));
                assert_eq!(tag.get("Paper.FromMobSpawner"), Some(&Tag::Byte(1)));
            }
            ids.push(mob.uuid);
        }
    }
    ids.sort_unstable();
    ids
}

fn events(player: &roster::Slot, successes: usize, reset: bool) {
    let pos = crate::protocol::pack_position(POS).to_be_bytes();
    let mut particles = 0;
    let mut resets = 0;
    for packet in player.effects.drain(false).unwrap() {
        match packet.id {
            47 => {
                assert_eq!(packet.payload[..4], 2004i32.to_be_bytes());
                assert_eq!(packet.payload[4..12], pos);
                particles += 1;
            }
            7 => {
                assert_eq!(packet.payload[..8], pos);
                assert_eq!(packet.payload[8..10], [1, 0]);
                resets += 1;
            }
            _ => {}
        }
    }
    assert_eq!((particles, resets), (successes, usize::from(reset)));
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn spawner_obeys_player_range_rules_and_pause_and_resumes_after_restart() {
    let dir = fixture(false);
    let (world, executor, view, player) = open(&dir);
    ticks(&world, 3);
    assert_eq!(delay(&view), 20);
    stage(&player, [34.5, 84., 40.5], GameMode::Creative);
    ticks(&world, 3);
    assert_eq!(delay(&view), 20);
    stage(&player, NEAR, GameMode::Spectator);
    ticks(&world, 3);
    assert_eq!(delay(&view), 20);

    let rule = |key, value| {
        world
            .time
            .as_ref()
            .unwrap()
            .edit_rules(&world, player.id, vec![(key, Value::Bool(value))], true)
            .unwrap();
    };
    rule(Rule::SpawnerBlocksWork, false);
    stage(&player, NEAR, GameMode::Creative);
    ticks(&world, 3);
    assert_eq!(delay(&view), 20);
    let control = world.live.control(CENTER).unwrap();
    control.post(Action::Pause).unwrap();
    ticks(&world, 2);
    assert!(control.is_frozen());
    // ServerLevel.isSpawnerBlockEnabled ignores the natural spawning rule.
    rule(Rule::SpawnMobs, false);
    rule(Rule::SpawnerBlocksWork, true);
    ticks(&world, 3);
    assert_eq!(delay(&view), 20);
    assert!(world.mob_snapshot(CENTER).is_empty());
    control.post(Action::Play).unwrap();
    wait_for_delay(&world, &view, |d| d > 20);
    player.set_mob_active(false);
    ticks(&world, 2);
    let reset = delay(&view);
    assert!((21..800).contains(&reset));
    let ids = pigs(&world, true);
    assert!((1..=4).contains(&ids.len()));
    events(&player, ids.len(), true);
    drop(player);
    ticks(&world, 3);
    assert_eq!(delay(&view), reset);

    // Release the last subscriber while retaining an adjacent owner. Reload
    // from the unsaved publication, then checkpoint and reload from disk.
    let (next, _) = world.watch(ChunkPos::new(5, 2)).unwrap();
    drop(view);
    world.call(next.center, |_| ()).unwrap();
    let unloaded = world
        .call(next.center, |chunks| !chunks.contains_key(&CENTER))
        .unwrap();
    assert!(unloaded);
    let (again, _) = world.watch(CENTER).unwrap();
    assert_eq!(delay(&again), reset);
    drop((again, next));
    executor.shutdown().unwrap();
    world.save_chunks().unwrap();
    world.save_ground().unwrap();
    drop(world);

    let (world, executor, view, player) = open(&dir);
    assert_eq!(delay(&view), reset);
    assert_eq!(pigs(&world, true), ids);
    stage(&player, NEAR, GameMode::Survival);
    wait_for_delay(&world, &view, |d| d < reset);
    assert_eq!(pigs(&world, true), ids);
    drop((player, view));
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn spawner_retries_obstructed_positions_but_resets_at_nearby_cap() {
    let blocked = fixture(true);
    let (world, executor, view, player) = open(&blocked);
    stage(&player, NEAR, GameMode::Creative);
    wait_for_delay(&world, &view, |d| d == 0);
    ticks(&world, 5);
    assert_eq!(delay(&view), 0);
    assert!(world.mob_snapshot(CENTER).is_empty());
    events(&player, 0, false);
    drop((player, view));
    executor.shutdown().unwrap();

    let crowded = fixture(false);
    let (world, executor, view, player) = open(&crowded);
    for x in [37.5, 39.5, 41.5] {
        for z in [38.5, 42.5] {
            world.summon(&view, Kind::Pig.id(), [x, 64., z]).unwrap();
        }
    }
    let ids = pigs(&world, false);
    assert_eq!(ids.len(), 6);
    stage(&player, NEAR, GameMode::Creative);
    wait_for_delay(&world, &view, |d| d > 20);
    ticks(&world, 1);
    assert_eq!(pigs(&world, false), ids);
    events(&player, 0, true);
    drop((player, view));
    executor.shutdown().unwrap();
}

// Schedule both transitions from the owner. Pause takes effect the tick
// after its callback, so exactly count game ticks pass even on a busy host.
fn advance(world: &World, count: usize) {
    let live = world.live.clone();
    world
        .call(CENTER, move |_| {
            let control = live.control(CENTER).unwrap();
            control.post(Action::Play).unwrap();
            live.schedule(CENTER, count as i64, None, move |_, _| {
                control.post(Action::Pause).unwrap();
            })
            .unwrap();
        })
        .unwrap();
    ticks(world, count + 1);
    assert!(world.live.control(CENTER).unwrap().is_frozen());
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn live_difficulty_gates_eggs_and_summons_and_discards_monsters_on_the_next_tick() {
    use crate::properties::Difficulty;
    use spawner_egg::Reply;
    let dir = fixture(false);
    let (world, executor, view, player) = open(&dir);
    world
        .live
        .control(CENTER)
        .unwrap()
        .post(Action::Pause)
        .unwrap();
    ticks(&world, 2);
    let change = |level| {
        assert!(
            world
                .time
                .as_ref()
                .unwrap()
                .difficulty_command(&world, None, Some(level))
                .unwrap()
                .changed()
        );
        assert_eq!(world.mobs.get().unwrap().difficulty(), level);
    };
    let configure = || {
        world
            .configure_spawner(
                &view,
                POS,
                view.chunk(CENTER).unwrap(),
                player.profile_id,
                Kind::Zombie,
            )
            .unwrap()
    };
    let witch = world.summon_egg(&view, Kind::Witch.id(), NEAR).unwrap();
    world
        .summon(&view, Kind::Pig.id(), [42.5, 64., 40.5])
        .unwrap();
    change(Difficulty::Peaceful);
    assert_eq!(configure(), Reply::Denied);
    assert!(world.summon(&view, Kind::Skeleton.id(), NEAR).is_err());
    assert!(world.summon_egg(&view, Kind::Spider.id(), NEAR).is_err());
    assert!(
        world
            .mob_snapshot(CENTER)
            .iter()
            .any(|g| g.iter().any(|m| m.id == witch))
    );
    advance(&world, 1);
    assert_eq!(pigs(&world, false).len(), 1);
    assert!(world.removed_mob(witch).is_none());
    change(Difficulty::Hard);
    assert_eq!(configure(), Reply::Changed);
    world.summon(&view, Kind::Skeleton.id(), NEAR).unwrap();
    drop((player, view));
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn peaceful_difficulty_checks_saved_monsters_only_when_their_chunk_loads() {
    let dir = TestDir::new();
    let remote = ChunkPos::new(8, 2);
    let (world, executor, view, player) = open(&dir);
    let (away, _) = world.watch(remote).unwrap();
    // The witch is in the fringe, outside the entity-ticking center.
    world
        .summon(&away, Kind::Witch.id(), [104.5, 64., 40.5])
        .unwrap();
    drop((view, player, away));
    executor.shutdown().unwrap();
    world.save_ground().unwrap();
    drop(world);

    let settings = PlaySettings {
        difficulty: crate::properties::Difficulty::Peaceful,
        ..Default::default()
    };
    let (world, executor, _view, _player) = open_with(&dir, &settings);
    assert_eq!(world.mob_snapshot(remote).len(), 1);
    let (_away, _) = world.watch(remote).unwrap();
    assert!(world.mob_snapshot(remote).is_empty());
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn placed_spawner_retargets_without_resetting_delay_and_honors_canvas_cap_bypass() {
    use spawner_egg::Reply;
    for (bypass, reset) in [(false, 300), (true, 40_000)] {
        let dir = TestDir::new();
        let settings = PlaySettings {
            spawner: crate::config::Spawner {
                min_spawn_delay: reset,
                max_spawn_delay: reset,
                spawn_count: 1,
                max_nearby_entities: 1,
                required_player_range: 8,
                disable_max_nearby_entities_check: bypass,
                ..Default::default()
            },
            ..Default::default()
        };
        let (world, executor, view, player) = open_with(&dir, &settings);
        let control = world.live.control(CENTER).unwrap();
        control.post(Action::Pause).unwrap();
        stage(&player, NEAR, GameMode::Creative);
        ticks(&world, 2);
        let current = || view.chunk(CENTER).unwrap();
        let read = || current().spawner(POS).unwrap();
        let configure = |expected, kind| {
            world
                .configure_spawner(&view, POS, expected, player.profile_id, kind)
                .unwrap()
        };
        assert!(!current().supports_spawners());
        assert!(
            world
                .set_block(&view, POS, BlockState::new("minecraft:spawner"))
                .unwrap()
        );
        let placed = read();
        assert!(!placed.has_spawn_data && placed.entity.is_empty());
        assert_eq!(placed.min_spawn_delay, reset);
        assert_eq!(placed.max_spawn_delay, reset);
        assert_eq!(placed.spawn_count, 1);
        assert_eq!(placed.max_nearby_entities, 1);
        assert_eq!(placed.required_player_range, 8);
        assert_eq!(configure(current(), Kind::Cow), Reply::Changed);
        let cow = current();
        assert_eq!(read().delay, 20);
        advance(&world, 20);
        assert_eq!(read().delay, 0);
        // Only the timer changed. Accept the earlier snapshot, retain the
        // live countdown, then reject that same snapshot after retargeting.
        assert_eq!(configure(cow.clone(), Kind::Pig), Reply::Changed);
        assert_eq!(configure(cow, Kind::Sheep), Reply::Denied);
        assert_eq!(read().entity, Kind::Pig.id());
        assert_eq!(read().delay, 0);
        let packets = player.effects.drain(false).unwrap();
        assert!(packets.iter().map(|p| p.id).eq([8, 6, 8, 6]));

        // One pig inside the cap box, confined under the grass so it
        // cannot leave the box or obstruct any valid spawn candidate.
        let air = BlockState::new("minecraft:air");
        assert!(world.set_block(&view, [42, 62, 40], air.clone()).unwrap());
        world
            .summon(&view, Kind::Pig.id(), [42.5, 62., 40.5])
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while read().delay == 0 {
            assert!(
                Instant::now() < deadline,
                "no placement attempt passed spawn rules"
            );
            advance(&world, 1);
        }
        events(&player, usize::from(bypass), true);
        let count = world
            .mob_snapshot(CENTER)
            .iter()
            .map(|group| group.len())
            .sum::<usize>();
        assert_eq!(count, 1 + usize::from(bypass));
        assert_eq!(read().delay, reset);
        assert_eq!(configure(current(), Kind::Cow), Reply::Changed);
        assert_eq!(read().delay, reset);
        let old = current();
        assert!(world.set_block(&view, POS, air).unwrap());
        assert_eq!(configure(old, Kind::Pig), Reply::Denied);
        advance(&world, 1);
        assert!(current().block_entities().unwrap().is_empty());
        drop((player, view));
        executor.shutdown().unwrap();
    }
}
