//! Run the live player and connection paths against an in-memory transport.
use super::*;
use crate::consumption::{Consumables, VANILLA_CONSUMABLES};
use crate::crafting::{RecipeBook, VANILLA_RECIPES};
use crate::effects::{Kind, REMOVE_MOB_EFFECT, UPDATE_MOB_EFFECT};
use std::io::Cursor;
use std::sync::atomic::{AtomicBool, Ordering};

fn packets(conn: &mut Socket) -> Vec<Packet> {
    conn.flush_packets().unwrap();
    let transport::Transport::Memory(stream) = conn.stream() else {
        unreachable!()
    };
    let mut client = Connection::new(Cursor::new(stream.get_ref().clone()));
    let mut result = Vec::new();
    while client.stream().position() < stream.position() {
        result.push(client.receive().unwrap());
    }
    result
}

fn eat(player: &mut Player, session: &mut Session<'_>) -> Vec<Packet> {
    let start = packets(session.conn).len();
    // Main hand, sequence zero and zero yaw/pitch.
    player.use_item(session, &[0; 10]).unwrap();
    assert!(player.life.active.is_some());
    for _ in 0..32 {
        player.tick_use(session).unwrap();
    }
    assert!(player.life.active.is_none());
    packets(session.conn).split_off(start)
}

#[test]
#[ignore = "requires vanilla registry, crafting and consumption snapshots"]
fn stew_veto_restores_the_hand_then_effects_precede_food_and_container_updates() {
    let dir = tempfile::tempdir().unwrap();
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT).unwrap();
    let book = RecipeBook::load(VANILLA_RECIPES, &registry).unwrap();
    let craft = |flower| {
        let grid = ["bowl", "red_mushroom", "brown_mushroom", flower]
            .map(|name| Some(Item::new(name, 1).unwrap()));
        book.resolve(&grid, &registry).unwrap().unwrap().result
    };
    let cancel = AtomicBool::new(true);
    let settings = PlaySettings {
        rate: TickRate::new(100.).unwrap(),
        default_mode: GameMode::Survival,
        consumables: Some(Arc::new(
            Consumables::load(VANILLA_CONSUMABLES, &registry).unwrap(),
        )),
        controls: Some(Arc::new(move |_, event| ControlReply {
            cancelled: matches!(event, PlayerControl::Consume { .. })
                && cancel.swap(false, Ordering::Relaxed),
            ..Default::default()
        })),
        ..Default::default()
    };
    let (world, executor) = World::configured(dir.path(), &settings).unwrap();
    let time = time::Time::start(dir.path(), &registry, &world, None).unwrap();
    let roster = Roster::default();
    let profile = Profile {
        name: "Crafter".into(),
        id: [1; 16],
        properties: Vec::new(),
    };
    let slot = roster.reserve(&world, &profile).unwrap().unwrap();
    let (mut player, _) = Player::load(&world, &profile, &settings, &registry).unwrap();
    let (view, _) = world.watch(world.spawn().chunk()).unwrap();
    let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
    player.confirmed = Some(world.spawn());
    player.waiting = false;
    player.client_load.confirm();
    player.life.state.food = 10;
    player.life.state.saturation = 0.;
    player.inventory[0] = Some(craft("blue_orchid"));
    session.refresh(&player).unwrap();

    let veto = eat(&mut player, &mut session);
    let ids = |packets: &[Packet]| packets.iter().map(|p| p.id).collect::<Vec<_>>();
    assert_eq!(
        ids(&veto),
        [
            101,
            4,
            34,
            0,
            REMOVE_MOB_EFFECT,
            0,
            crate::menu::SET_SLOT,
            106,
            101
        ]
    );
    assert_eq!(
        veto[4].payload,
        Kind::Saturation.remove_packet(slot.id, &registry).unwrap()
    );
    assert_eq!(player.inventory[0], Some(craft("blue_orchid")));
    assert!(player.life.effects.is_empty());
    assert_eq!(player.life.state.food, 10);

    let accepted = eat(&mut player, &mut session);
    assert_eq!(
        ids(&accepted),
        [101, 4, 34, UPDATE_MOB_EFFECT, 106, 110, 101]
    );
    assert_eq!(player.inventory[0], Some(Item::new("bowl", 1).unwrap()));
    assert_eq!(player.life.state.food, 16);
    for _ in 0..7 {
        let events = player.life.effects.tick(0);
        player.effect_events(&mut session, events).unwrap();
    }
    assert!(player.life.effects.is_empty());
    assert_eq!(
        (player.life.state.food, player.life.state.saturation),
        (20, 20.)
    );

    player.inventory[0] = Some(craft("wither_rose"));
    eat(&mut player, &mut session);
    for tick in 1..=140 {
        player.life.cooldown.tick();
        let events = player.life.effects.tick(tick);
        player.effect_events(&mut session, events).unwrap();
        // Java tests the remaining duration before decrementing it.
        let hits = [21, 61, 101].iter().filter(|&&at| tick >= at).count();
        assert_eq!(player.life.state.health, 20. - hits as f32);
    }
    assert!(player.life.effects.is_empty());
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "requires vanilla registry, brewing and consumption snapshots"]
fn potion_drink_override_and_partial_milk_veto_leave_valid_containers() -> io::Result<()> {
    use crate::brewing::{Brewing, VANILLA_BREWING};
    use std::sync::Mutex;

    let dir = tempfile::tempdir()?;
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let settings = PlaySettings {
        rate: TickRate::new(100.).unwrap(),
        default_mode: GameMode::Survival,
        consumables: Some(Arc::new(Consumables::load(VANILLA_CONSUMABLES, &registry)?)),
        controls: Some(Arc::new(move |_, action| {
            let mut reply = ControlReply::default();
            if let PlayerControl::EffectTick {
                kind: Kind::InstantHealth,
                amplifier,
            } = action
            {
                reply.cancelled = amplifier == 1;
            } else if let PlayerControl::EffectChange {
                cause,
                kind,
                old,
                new,
                source,
                clear_all,
                will_override,
            } = action
            {
                log.lock().unwrap().push((kind, cause, source, clear_all));
                if kind == Kind::Speed && old.is_some() && new.is_some() && will_override {
                    reply.life = Some(LifeChange::EffectOverride(false));
                }
                reply.cancelled = kind == Kind::Slowness || (clear_all && kind == Kind::Speed);
            }
            reply
        })),
        ..Default::default()
    };
    let (world, executor) = World::configured(dir.path(), &settings)?;
    world.install_brewing(Arc::new(Brewing::load(VANILLA_BREWING, &registry)?));
    let time = time::Time::start(dir.path(), &registry, &world, None)?;
    let roster = Roster::default();
    let profile = Profile {
        name: "Brewer".into(),
        id: [3; 16],
        properties: Vec::new(),
    };
    let slot = roster.reserve(&world, &profile)?.unwrap();
    let (mut player, _) = Player::load(&world, &profile, &settings, &registry)?;
    let (view, _) = world.watch(world.spawn().chunk())?;
    let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
    player.confirmed = Some(world.spawn());
    player.waiting = false;
    player.client_load.confirm();
    player.life.state.health = 8.;
    for name in [
        "swiftness",
        "strong_swiftness",
        "turtle_master",
        "healing",
        "strong_healing",
    ] {
        let mut drink = Item::new("potion", 1)?;
        drink.set_potion(name, &registry)?;
        player.inventory[0] = Some(drink);
        session.refresh(&player)?;
        eat(&mut player, &mut session);
        assert_eq!(player.inventory[0], Some(Item::new("glass_bottle", 1)?));
    }
    assert_eq!(player.life.state.health, 12.);
    assert_eq!(player.life.effects.level(Kind::Speed), 1);
    assert_eq!(player.life.effects.level(Kind::Slowness), 0);
    assert!(player.life.effects.level(Kind::Resistance) > 0);
    player.inventory[0] = Some(Item::new("milk_bucket", 1)?);
    let packets = eat(&mut player, &mut session);
    assert_eq!(
        packets.iter().filter(|p| p.id == REMOVE_MOB_EFFECT).count(),
        1
    );
    assert_eq!(player.inventory[0], Some(Item::new("bucket", 1)?));
    assert_eq!(player.life.effects.level(Kind::Speed), 1);
    assert_eq!(player.life.effects.level(Kind::Resistance), 0);
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 6);
    assert!(
        seen[..4]
            .iter()
            .all(|&(_, cause, source, all)| cause == EffectCause::PotionDrink
                && source.is_none()
                && !all)
    );
    assert!(
        seen[4..]
            .iter()
            .all(|&(_, cause, source, all)| cause == EffectCause::Milk && source.is_none() && all)
    );
    drop(seen);
    executor.shutdown().unwrap();
    Ok(())
}
