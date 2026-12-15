mod movement;
use super::*;
use crate::registry::{CollisionBox, VANILLA_SNAPSHOT};
use pickup::Attempt;
use std::thread;

const EAST: ChunkPos = ChunkPos::new(98, 2);
const BRIDGE: ChunkPos = ChunkPos::new(50, 2);
const WAIT: Duration = Duration::from_secs(5);

fn open(root: &Path) -> (World, Executor) {
    static REGISTRY: std::sync::OnceLock<Arc<RegistrySnapshot>> = std::sync::OnceLock::new();
    let registry = REGISTRY
        .get_or_init(|| Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap()))
        .clone();
    let (world, executor) = World::open(root, TickRate::new(80.).unwrap()).unwrap();
    world
        .install_ground(root, registry, Default::default(), Default::default())
        .unwrap();
    (world, executor)
}

fn player(world: &World, roster: &Roster, name: &str) -> roster::Slot {
    let profile = crate::protocol::Profile::offline(name).unwrap();
    roster
        .reserve(
            world,
            &Profile {
                name: profile.name,
                id: profile.id,
                properties: Vec::new(),
            },
        )
        .unwrap()
        .unwrap()
}

fn area(pos: [f64; 3]) -> PickupArea {
    PickupArea::new(CollisionBox::standing(pos))
}

fn empty() -> Inventory {
    std::array::from_fn(|_| None)
}

fn diamonds(n: u8) -> Item {
    Item::new("diamond", n).unwrap()
}

fn room(n: u8) -> Inventory {
    std::array::from_fn(|i| (i < 36).then(|| diamonds(if i == 0 { 64 - n } else { 64 })))
}

fn until(message: &str, ready: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !ready() {
        assert!(Instant::now() < deadline, "{message}");
        thread::sleep(Duration::from_millis(1));
    }
}

// Park the live owner after it has detached its current requests. The next
// requests are routed by location only after it releases its topology claim.
fn hold<'scope>(
    scope: &'scope thread::Scope<'scope, '_>,
    world: &'scope World,
    center: ChunkPos,
) -> mpsc::Sender<()> {
    let (entered, ready) = mpsc::channel();
    let (release, wait) = mpsc::channel();
    scope.spawn(move || {
        world
            .call(center, move |_| {
                entered.send(()).unwrap();
                wait.recv_timeout(WAIT).unwrap();
            })
            .unwrap();
    });
    ready.recv_timeout(WAIT).unwrap();
    release
}

fn queued(world: &World, count: usize) {
    until("request was not queued", || {
        world.requests.lock().unwrap().len() == count
    });
}

fn attempt(drop: &GroundItem, inventory: Inventory) -> Attempt {
    Attempt {
        cell: drop.chunk(),
        id: drop.id(),
        area: area(drop.pos()),
        inventory,
        selected: 0,
        mode: GameMode::Survival,
    }
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn queued_drops_merge_competing_pickups_split_and_restore_the_remainder_once() {
    let dir = tempfile::tempdir().unwrap();
    let (world, executor) = open(dir.path());
    let roster = Roster::default();
    let west = world.watch(CENTER).unwrap().0;
    let east = world.watch(EAST).unwrap().0;
    let peers = ["First", "Second", "Third", "Fourth"].map(|name| player(&world, &roster, name));
    let [one, two, three, four] = peers;
    three.move_to(EAST).unwrap();
    four.move_to(EAST).unwrap();
    let winner = three.id;
    let live = &world.live;
    assert_ne!(live.owner(CENTER), live.owner(EAST));
    let bridge = (-3..=3)
        .map(|i| ChunkPos::new(BRIDGE.x, BRIDGE.z + 16 * i))
        .collect::<Vec<_>>();
    // Dispatch on both owners, then bridge the running owners. Neither may
    // claim the other's queued work until the merged replacement runs.
    let w = &world;
    thread::scope(|scope| {
        let left = hold(scope, w, CENTER);
        let right = hold(scope, w, EAST);
        for (center, count) in [(CENTER, 13), (EAST, 7)] {
            let view = w.watch(center).unwrap().0;
            scope.spawn(move || {
                w.drop_stacks(
                    &view,
                    None,
                    Source::Block([center.x * 16 + 8, 64, 40]),
                    vec![diamonds(count)],
                )
                .unwrap();
            });
        }
        queued(w, 2);
        for &cell in &bridge {
            live.load(cell).unwrap();
        }
        left.send(()).unwrap();
        right.send(()).unwrap();
    });
    assert_eq!(live.owner(CENTER), live.owner(EAST));
    assert!(live.owner(CENTER).is_some());
    let [first, second] = [CENTER, EAST].map(|center| {
        until("pickup delay did not expire", || {
            let drops = w.drops(center, 0);
            drops.items.len() == 1
                && drops
                    .items
                    .values()
                    .all(|item| item.pickup_delay() == 0 && item.age() >= 25)
        });
        w.drops(center, 0).items.into_values().next().unwrap()
    });
    assert_eq!(first.item(), Some(&diamonds(13)));
    assert_eq!(second.item(), Some(&diamonds(7)));
    assert_ne!(first.uuid(), second.uuid());
    let remaining = first.uuid();
    // Queue competing attempts against one snapshot on the merged owner.
    // West has two partial pickups, east a winner and a stale second attempt.
    let west_area = area(first.pos());
    let east_area = area(second.pos());
    let west_attempt = attempt(&first, room(3));
    let east_attempt = attempt(&second, empty());
    let west_copy = w.watch(CENTER).unwrap().0;
    let east_copy = w.watch(EAST).unwrap().0;
    thread::scope(|scope| {
        let release = hold(scope, w, CENTER);
        let a = scope.spawn(move || w.pick_up(&west_copy, &one, west_area, room(2), 0).unwrap());
        queued(w, 1);
        let b = scope.spawn(move || {
            let live = w.live.clone();
            let controls: PlayerControls = Arc::new(move |_, action| {
                assert!(live.owns(CENTER));
                assert!(!live.owns(EAST));
                let PlayerControl::PickupItem { item, remaining } = action else {
                    panic!()
                };
                assert_eq!(item.item(), Some(&diamonds(11)));
                assert_eq!(remaining, 8);
                ControlReply::default()
            });
            w.pick_up_controlled(&west, &two, west_attempt, &controls)
                .unwrap()
                .0
        });
        queued(w, 2);
        let c = scope.spawn(move || {
            w.pick_up(&east_copy, &three, east_area, empty(), 0)
                .unwrap()
        });
        queued(w, 3);
        let d = scope.spawn(move || {
            let controls: PlayerControls =
                Arc::new(|_, _| panic!("stale pickup fired a new event"));
            w.pick_up_controlled(&east, &four, east_attempt, &controls)
                .unwrap()
                .0
        });
        queued(w, 4);
        for &cell in &bridge {
            live.unload(cell).unwrap();
        }
        release.send(()).unwrap();
        assert_eq!(a.join().unwrap(), room(0));
        assert_eq!(b.join().unwrap(), room(0));
        assert_eq!(c.join().unwrap()[0], Some(diamonds(7)));
        assert_eq!(d.join().unwrap(), empty());
    });
    let received = w.drops(CENTER, 0);
    assert_eq!(received.items[&first.id()].item(), Some(&diamonds(8)));
    assert!(w.drops(EAST, 0).items.is_empty());
    assert_eq!(received.collected, [(second.id(), winner, 7)]);
    assert_eq!(first.item(), Some(&diamonds(13)));
    executor.shutdown().unwrap();
    world.save_ground().unwrap();
    drop(world);

    let (world, executor) = open(dir.path());
    assert!(world.drops(EAST, 0).items.is_empty());
    let view = world.watch(CENTER).unwrap().0;
    let slot = player(&world, &roster, "Restart");
    let loaded = world.drops(CENTER, 0);
    assert_eq!(loaded.items.len(), 1);
    let stack = loaded.items.values().next().unwrap();
    assert_eq!(stack.uuid(), remaining);
    assert_eq!(stack.item(), Some(&diamonds(8)));
    assert_eq!(
        world
            .pick_up(&view, &slot, area(stack.pos()), empty(), 0)
            .unwrap()[0],
        Some(diamonds(8))
    );
    assert_eq!(world.drops(CENTER, 0).collected, [(stack.id(), slot.id, 8)]);
    drop((view, slot));
    executor.shutdown().unwrap();
    world.save_ground().unwrap();
    drop(world);
    let (world, executor) = open(dir.path());
    for center in [CENTER, EAST] {
        assert!(world.drops(center, 0).items.is_empty());
    }
    executor.shutdown().unwrap();
}

fn hovering(ground: &Ground, pos: [f64; 3], stack: Item) -> GroundItem {
    let id = ground.id().unwrap();
    let saved = GroundItem::new(
        id,
        i128::from(id).to_be_bytes(),
        stack,
        pos,
        [0.; 3],
        &ground.registry,
    )
    .unwrap();
    let mut tag = saved.to_nbt().unwrap();
    tag.insert("NoGravity", Tag::Byte(1));
    GroundItem::from_nbt(id, &tag, &ground.registry).unwrap()
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn owner_and_controlled_pickups_follow_canvas_region_chunk_and_section_order() {
    let dir = tempfile::tempdir().unwrap();
    let (world, executor) = open(dir.path());
    let center = ChunkPos::new(0, 1);
    let view = world.watch(center).unwrap().0;
    let slot = player(&world, &Roster::default(), "Order");
    slot.move_to(center).unwrap();
    let area = area([0., 80., 16.]);
    let positions = include_str!("../../../../parity/drops/pickup-order.tsv")
        .lines()
        .map(|row| {
            let mut fields = row.split_whitespace();
            let index: usize = fields.next().unwrap().parse().unwrap();
            let pos: [f64; 3] = std::array::from_fn(|_| fields.next().unwrap().parse().unwrap());
            (index, pos)
        })
        .collect::<Vec<_>>();
    let names = [
        "stone",
        "dirt",
        "coal",
        "diamond",
        "gold_ingot",
        "emerald",
        "book",
    ];
    let expected = positions
        .iter()
        .map(|&(n, _)| Item::new(names[n - 1], 1).unwrap())
        .collect::<Vec<_>>();
    for controlled in [false, true] {
        let ground = world.ground.clone();
        let mut by_id = positions.clone();
        by_id.sort_unstable_by_key(|&(id, _)| id);
        let ids = world
            .call(center, move |_| {
                let ground = ground.get().unwrap();
                let batch = by_id
                    .iter()
                    .map(|&(n, pos)| hovering(ground, pos, Item::new(names[n - 1], 1).unwrap()))
                    .collect::<Vec<_>>();
                let ids = batch.iter().map(GroundItem::id).collect::<Vec<_>>();
                ground.publish(batch);
                ids
            })
            .unwrap();
        let snapshot = world.drops(center, 0);
        let inventory = if controlled {
            let mut matches = snapshot.items.values().collect::<Vec<_>>();
            matches.sort_unstable_by_key(|item| pickup::order(item));
            let controls: PlayerControls = Arc::new(|_, _| ControlReply::default());
            let mut inventory = empty();
            for item in matches {
                let mut request = attempt(item, inventory);
                request.area = area;
                inventory = world
                    .pick_up_controlled(&view, &slot, request, &controls)
                    .unwrap()
                    .0;
            }
            inventory
        } else {
            world.pick_up(&view, &slot, area, empty(), 0).unwrap()
        };
        assert_eq!(
            inventory.into_iter().flatten().collect::<Vec<_>>(),
            expected
        );
        let after = world.drops(center, snapshot.sequence);
        assert!(after.items.is_empty());
        let takes = positions
            .iter()
            .map(|&(n, _)| (ids[n - 1], slot.id, 1))
            .collect::<Vec<_>>();
        assert_eq!(after.collected, takes);
    }
    drop((view, slot));
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn stale_detached_moving_retired_and_out_of_view_players_cannot_exchange_items() {
    let dir = tempfile::tempdir().unwrap();
    let (world, executor) = open(dir.path());
    let roster = Roster::default();
    let view = world.watch(CENTER).unwrap().0;
    let remote = ChunkPos::new(CENTER.x + 4, CENTER.z);
    let nearby = world.watch(remote).unwrap().0;
    assert_eq!(world.live.owner(CENTER), world.live.owner(remote));
    let pos = [40.5, 64., 40.5];
    let ground = world.ground.clone();
    let [local, distant] = world
        .call(CENTER, move |_| {
            let ground = ground.get().unwrap();
            let drops = [
                hovering(ground, pos, diamonds(13)),
                hovering(ground, [104.5, 64., 40.5], diamonds(18)),
            ];
            ground.publish(drops.to_vec());
            drops
        })
        .unwrap();
    let never: PlayerControls = Arc::new(|_, _| panic!("stale player event"));
    let mover = player(&world, &roster, "Mover");
    let source = Thrower {
        uuid: mover.profile_id,
        pos,
        rotation: [0.; 2],
        eye_height: 1.62,
    };
    // A merged region can own chunks outside this particular player's view.
    let result = world
        .pick_up_controlled(&view, &mover, attempt(&distant, empty()), &never)
        .unwrap();
    assert_eq!(result.0, empty());
    let mut bad = attempt(&local, empty());
    bad.selected = 9;
    assert!(
        world
            .pick_up_controlled(&view, &mover, bad, &never)
            .is_err()
    );
    let detached = mover.detach_for_respawn(&world.live).unwrap();
    assert!(world.pick_up(&view, &mover, area(pos), empty(), 0).is_err());
    assert!(
        world
            .throw_controlled(&view, &mover, source, diamonds(8), &never)
            .is_err()
    );
    assert!(
        world
            .drop_stacks(
                &view,
                Some(&mover),
                Source::Player(source),
                vec![diamonds(8)]
            )
            .is_err()
    );
    drop(detached);

    // Listeners may queue a transfer, rewrite a stack, or retire the player.
    // None of these callbacks may commit to a player who has left this owner.
    let handle = mover.entity_handle();
    let switch: PlayerControls = Arc::new(move |_, _| {
        assert!(handle.request_move(remote));
        ControlReply {
            ground_item: Some(diamonds(32)),
            ..Default::default()
        }
    });
    assert!(
        world
            .pick_up_controlled(&view, &mover, attempt(&local, empty()), &switch)
            .is_err()
    );
    until("collector transfer", || {
        mover.require_location(remote).is_ok()
    });
    assert!(world.pick_up(&view, &mover, area(pos), empty(), 0).is_err());
    let retire = player(&world, &roster, "Quit");
    let handle = retire.entity_handle();
    let quit: PlayerControls = Arc::new(move |_, _| {
        assert!(handle.request_retire());
        ControlReply::default()
    });
    let source = Thrower {
        uuid: retire.profile_id,
        ..source
    };
    assert!(
        world
            .throw_controlled(&view, &retire, source, diamonds(8), &quit)
            .is_err()
    );
    let drops = world.drops(CENTER, 0);
    assert!(drops.collected.is_empty());
    assert_eq!(drops.items.len(), 1);
    assert_eq!(drops.items[&local.id()].item(), Some(&diamonds(13)));
    assert_eq!(
        world.drops(remote, 0).items[&distant.id()].item(),
        Some(&diamonds(18))
    );

    let other = player(&world, &roster, "Other");
    world
        .award_experience(
            &view,
            pos,
            vec![1],
            crate::experience::OrbOrigin::BlockBreak(None),
        )
        .unwrap();
    let handle = other.entity_handle();
    let quit: PlayerControls = Arc::new(move |_, action| {
        assert!(matches!(action, PlayerControl::PickupExperience { .. }));
        assert!(handle.request_retire());
        ControlReply::default()
    });
    assert!(
        world
            .pick_up_experience(&view, &other, area(pos), Some(&quit))
            .is_err()
    );
    let remaining = world.drops(CENTER, 0);
    assert_eq!(remaining.orbs.len(), 1);
    assert!(remaining.collected.is_empty());
    drop((view, nearby, mover, retire, other));
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn canvas_partial_pickup_keeps_survival_remainder_and_consumes_creative_overflow() {
    let dir = tempfile::tempdir().unwrap();
    let (world, executor) = open(dir.path());
    let view = world.watch(CENTER).unwrap().0;
    let slot = player(&world, &Roster::default(), "Partial");
    let pos = [40.5, 64., 40.5];
    for controlled in [false, true] {
        for mode in [GameMode::Survival, GameMode::Creative] {
            let ground = world.ground.clone();
            let entity = world
                .call(CENTER, move |_| {
                    let ground = ground.get().unwrap();
                    let entity = hovering(ground, pos, diamonds(13));
                    ground.publish(vec![entity.clone()]);
                    entity
                })
                .unwrap();
            let collect = |inventory| {
                if controlled {
                    let controls: PlayerControls = Arc::new(|_, _| ControlReply::default());
                    let mut request = attempt(&entity, inventory);
                    request.mode = mode;
                    world
                        .pick_up_controlled(&view, &slot, request, &controls)
                        .unwrap()
                        .0
                } else {
                    world
                        .pick_up_mode(&view, &slot, area(pos), inventory, 0, mode)
                        .unwrap()
                }
            };
            let before = world.drops(CENTER, 0).sequence;
            assert_eq!(collect(room(2)), room(0));
            if mode == GameMode::Survival {
                let remaining = world.drops(CENTER, before);
                assert!(remaining.collected.is_empty());
                assert_eq!(remaining.items[&entity.id()].item(), Some(&diamonds(11)));
                assert_eq!(collect(room(0)), room(0));
                let full = world.drops(CENTER, before);
                assert_eq!(full.items[&entity.id()].pickup_delay(), -1);
                assert!(full.collected.is_empty());
                assert_eq!(collect(empty())[0], Some(diamonds(11)));
            }
            let after = world.drops(CENTER, before);
            assert!(after.items.is_empty());
            let count = if mode == GameMode::Creative { 13 } else { 11 };
            assert_eq!(after.collected, [(entity.id(), slot.id, count)]);
        }
    }
    drop((slot, view));
    executor.shutdown().unwrap();
}
