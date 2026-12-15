use super::*;
use std::io::Cursor;
use std::sync::mpsc;

fn stack(name: &str, count: u8) -> Option<Item> {
    Some(Item::new(name, count).unwrap())
}

#[test]
#[ignore = "requires vanilla registry snapshot"]
fn cauldron_wash_respects_veto_and_creative_box_copies() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let dir = tempfile::tempdir().unwrap();
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT).unwrap());
    let (mut world, executor) = World::open(dir.path(), TickRate::new(50.).unwrap()).unwrap();
    world.registry = Some(registry.clone());
    let veto = AtomicBool::new(true);
    let (send, reasons) = mpsc::channel();
    world.bucket_events = Some(Arc::new(|_| panic!("washing fired a bucket event")));
    world.cauldron_events = Some(Arc::new(move |event, reason| {
        send.send(reason).unwrap();
        (!veto.swap(false, Ordering::Relaxed)).then_some(event.new)
    }));
    let time = time::Time::start(dir.path(), &registry, &world, None).unwrap();
    let profile = Profile {
        name: "Wash".into(),
        id: [2; 16],
        properties: Vec::new(),
    };
    let roster = Roster::default();
    let slot = roster.reserve(&world, &profile).unwrap().unwrap();
    let settings = PlaySettings {
        default_mode: GameMode::Survival,
        ..Default::default()
    };
    let (mut player, _) = Player::load(&world, &profile, &settings, &registry).unwrap();
    let center = world.spawn().chunk();
    let (view, _) = world.watch(center).unwrap();
    let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
    session.revisions.insert(center, 0);
    player.confirmed = Some(world.spawn());
    player.waiting = false;
    player.client_load.confirm();
    player.selected = 0;
    player.inventory.fill(None);
    let pos = [42, 64, 40];
    let water =
        |n: u8| BlockState::new("minecraft:water_cauldron").with_property("level", n.to_string());
    let wash = |p: &mut Player, s: &mut Session<'_>, n, hand| {
        p.use_cauldron(s, pos, &water(n), hand, 1).unwrap()
    };
    assert!(world.set_block(&session.view, pos, water(3)).unwrap());
    let mut plain = Item::new("leather_boots", 1).unwrap();
    plain.set_custom_name(Some("Walker")).unwrap();
    plain.set_damage(12).unwrap();
    let mut dyed = plain.clone();
    dyed.set_dyed_color(0x123456);
    player.inventory[40] = Some(dyed.clone());
    assert!(wash(&mut player, &mut session, 3, 1));
    assert_eq!(player.inventory[40], Some(dyed.clone()));
    assert_eq!(session.view.block(pos), Some(water(3)));
    for (mode, n) in [(GameMode::Survival, 3), (GameMode::Creative, 2)] {
        player.abilities.change_mode(mode, true);
        player.inventory[40] = Some(dyed.clone());
        assert!(wash(&mut player, &mut session, n, 1));
        assert_eq!(player.inventory[40], Some(plain.clone()));
        assert_eq!(session.view.block(pos), Some(water(n - 1)));
    }
    assert!(!wash(&mut player, &mut session, 1, 1));
    let mut colored = Item::new("light_blue_shulker_box", 1).unwrap();
    colored.set_custom_name(Some("Parcel")).unwrap();
    let mut clean = colored.clone();
    clean.id = "minecraft:shulker_box".into();
    let mut unsupported = colored.clone();
    unsupported.set_number("minecraft:container", 1).unwrap();
    for item in [
        unsupported,
        Item::new("red_shulker_box", 2).unwrap(),
        Item::new("white_banner", 3).unwrap(),
    ] {
        player.inventory[0] = Some(item.clone());
        assert!(!wash(&mut player, &mut session, 1, 0));
        assert_eq!(player.inventory[0], Some(item));
    }
    player.inventory[0] = Some(colored.clone());
    player.abilities.change_mode(GameMode::Survival, true);
    assert!(wash(&mut player, &mut session, 1, 0));
    assert_eq!(player.inventory[0], Some(clean.clone()));
    assert_eq!(
        session.view.block(pos),
        Some(BlockState::new("minecraft:cauldron"))
    );
    assert!(world.set_block(&session.view, pos, water(3)).unwrap());
    player.abilities.change_mode(GameMode::Creative, true);
    player.inventory[40] = Some(colored.clone());
    for level in [3, 2] {
        assert!(wash(&mut player, &mut session, level, 1));
        assert_eq!(player.inventory[40], Some(colored.clone()));
    }
    assert!(
        player.inventory[..3]
            .iter()
            .all(|s| s.as_ref() == Some(&clean))
    );
    player.inventory[3..36].fill(stack("stone", 64));
    let before = player.inventory.clone();
    assert!(wash(&mut player, &mut session, 1, 1));
    assert_eq!(player.inventory, before);
    assert_eq!(
        session.view.block(pos),
        Some(BlockState::new("minecraft:cauldron"))
    );
    assert!(
        reasons.try_iter().eq([Reason::ArmorWash; 3]
            .into_iter()
            .chain([Reason::ShulkerWash; 4]))
    );
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "requires vanilla registry snapshot"]
fn cauldron_overflow_drop_event_sees_spent_hand_and_respects_cancellation_and_replacement() {
    let dir = tempfile::tempdir().unwrap();
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT).unwrap());
    let roster = Roster::default();
    let players = roster.entities();
    let (send, recv) = mpsc::channel();
    let settings = PlaySettings {
        rate: TickRate::new(50.).unwrap(),
        default_mode: GameMode::Survival,
        player_details: true,
        controls: Some(Arc::new(move |id, event| {
            let PlayerControl::DropItem(drop) = event else {
                return ControlReply::default();
            };
            let details = players.details(id).unwrap();
            let count = details.inventory[40].as_ref().unwrap().count;
            send.send((drop, count)).unwrap();
            match count {
                3 => ControlReply {
                    cancelled: true,
                    ..Default::default()
                },
                2 => ControlReply {
                    cancelled: true,
                    ground_item: stack("diamond", 2),
                    ..Default::default()
                },
                1 => ControlReply {
                    ground_item: stack("gold_ingot", 2),
                    ..Default::default()
                },
                _ => unreachable!(),
            }
        })),
        ..Default::default()
    };
    let (mut world, executor) = World::configured(dir.path(), &settings).unwrap();
    world.registry = Some(registry.clone());
    world
        .install_ground(
            dir.path(),
            registry.clone(),
            Default::default(),
            Default::default(),
        )
        .unwrap();
    let time = time::Time::start(dir.path(), &registry, &world, None).unwrap();
    let profile = Profile {
        name: "Fill".into(),
        id: [1; 16],
        properties: Vec::new(),
    };
    let slot = roster.reserve(&world, &profile).unwrap().unwrap();
    let (mut player, _) = Player::load(&world, &profile, &settings, &registry).unwrap();
    let center = world.spawn().chunk();
    let (view, _) = world.watch(center).unwrap();
    let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
    session.revisions.insert(center, 0);
    player.confirmed = Some(world.spawn());
    player.waiting = false;
    player.client_load.confirm();
    player.inventory[..36].fill(stack("stone", 64));
    player.selected = 3;
    player.inventory[1] = stack("diamond", 63);
    player.inventory[3] = stack("diamond", 60);
    player.inventory[40] = stack("glass_bottle", 4);
    session.refresh(&player).unwrap();

    let pos = [42, 64, 40];
    let water = |level: u8| {
        BlockState::new("minecraft:water_cauldron").with_property("level", level.to_string())
    };
    assert!(world.set_block(&session.view, pos, water(3)).unwrap());
    for level in [3, 2, 1] {
        assert!(
            player
                .use_cauldron(&mut session, pos, &water(level), 1, 1)
                .unwrap()
        );
        let (drop, remaining) = recv.try_recv().unwrap();
        assert_eq!(remaining, level);
        assert_eq!(player.inventory[40], stack("glass_bottle", level));
        assert_eq!(drop.thrower(), None);
        assert_eq!(drop.pickup_delay(), 40);
        assert_eq!(
            drop.item().unwrap().potion().as_deref(),
            Some("minecraft:water")
        );
        let drops = world.drops(center, 0).items;
        if level > 1 {
            assert!(drops.is_empty());
            assert_eq!(session.view.block(pos), Some(water(level - 1)));
            // Bukkit refunds a replacement in storage order, starting before
            // the selected slot. An unchanged potion has nowhere to fit.
            let returned = u8::from(level == 2);
            assert_eq!(player.inventory[1], stack("diamond", 63 + returned));
            assert_eq!(player.inventory[3], stack("diamond", 60 + returned));
        } else {
            assert_eq!(
                session.view.block(pos),
                Some(BlockState::new("minecraft:cauldron"))
            );
            assert_eq!(drops.len(), 1);
            let published = &drops[&drop.id()];
            assert_eq!(published.uuid(), drop.uuid());
            assert_eq!(published.item(), stack("gold_ingot", 2).as_ref());
            assert_eq!(published.thrower(), None);
        }
    }

    // A main-hand bucket with no installed listener uses the same metadata.
    session.controls = None;
    player.inventory[3] = stack("bucket", 2);
    assert!(world.set_block(&session.view, pos, water(3)).unwrap());
    assert!(
        player
            .use_cauldron(&mut session, pos, &water(3), 0, 1)
            .unwrap()
    );
    assert_eq!(player.inventory[3], stack("bucket", 1));
    let drops = world.drops(center, 0).items;
    assert_eq!(drops.len(), 2);
    let bucket = drops
        .values()
        .find(|d| d.item() == stack("water_bucket", 1).as_ref())
        .unwrap();
    assert_eq!(bucket.thrower(), None);
    assert!(recv.try_recv().is_err());
    executor.shutdown().unwrap();
}
