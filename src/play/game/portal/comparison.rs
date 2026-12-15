use super::*;
use crate::gamerules::{Rule, Value};
use std::io::Cursor;

#[test]
fn ineligible_contact_preserves_time_without_testing_the_delay() {
    let mut active = None;
    let pos = [42, 64, 40];
    assert_eq!(
        Processor::tick(&mut active, Some(pos), false, || unreachable!()),
        None
    );
    assert!(active.is_none());
    assert_eq!(Processor::tick(&mut active, Some(pos), true, || 1), None);
    assert_eq!(
        Processor::tick(&mut active, Some(pos), false, || unreachable!()),
        None
    );
    assert_eq!(active.as_ref().unwrap().time, 1);
    assert_eq!(
        Processor::tick(&mut active, Some(pos), true, || 1),
        Some(pos)
    );
}

#[test]
#[ignore = "requires JDK 25, assembled Canvas and the vanilla registry snapshot"]
fn nether_portal_player_contact_and_cooldown_match_canvas() -> io::Result<()> {
    let output = tempfile::tempdir()?;
    let trace = output.path().join("portal.txt");
    let gradle = if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    };
    let status = std::process::Command::new(gradle)
        .args([
            "--quiet",
            "--no-configuration-cache",
            "--console=plain",
            "-I",
            "parity/level/portal.gradle",
            ":canvas-server:rustoliaPortalTrace",
        ])
        .arg(format!("-PrustoliaTrace={}", trace.display()))
        .status()?;
    assert!(status.success());
    let rows = std::fs::read_to_string(trace)?;
    assert_eq!(rows.lines().count(), 146);

    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), TickRate::new(50.).unwrap())?;
    world.registry = Some(registry.clone());
    let roster = Roster::default();
    world.effects.attach(roster.entities())?;
    let profile = Profile {
        name: "Traveler".into(),
        id: [8; 16],
        properties: Vec::new(),
    };
    let slot = roster.reserve(&world, &profile)?.unwrap();
    let time = time::Time::start(dir.path(), &registry, &world, None)?;
    let (view, _) = world.watch(CENTER)?;
    let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
    let settings = PlaySettings::default();
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
    let mut player = Player::default();
    player.client_load.confirm();
    player.pose.pos = [40.5, 64., 40.5];
    session.refresh(&player)?;
    for x in [42, 43, 45, 46] {
        let block = BlockState::new("minecraft:nether_portal").with_property("axis", "x");
        assert!(world.set_block(&session.view, [x, 64, 40], block)?);
    }

    for (tick, row) in rows.lines().enumerate() {
        let [
            x,
            creative,
            normal_delay,
            creative_delay,
            cooldown,
            ready,
            elapsed,
            entry,
        ]: [i32; 8] = row
            .split_ascii_whitespace()
            .map(|s| s.parse::<i32>().unwrap())
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        let rules = time.rules();
        if (normal_delay, creative_delay)
            != (
                rules.players_nether_portal_default_delay,
                rules.players_nether_portal_creative_delay,
            )
        {
            assert_ne!(tick, 0, "default portal delays");
            time.edit_rules(
                &world,
                0,
                vec![
                    (
                        Rule::PlayersNetherPortalDefaultDelay,
                        Value::Int(normal_delay),
                    ),
                    (
                        Rule::PlayersNetherPortalCreativeDelay,
                        Value::Int(creative_delay),
                    ),
                ],
                true,
            )?;
        }
        player.abilities.change_mode(
            if creative == 1 {
                GameMode::Creative
            } else {
                GameMode::Survival
            },
            true,
        );
        let pos = [if x == 0 { 40.5 } else { f64::from(x + 1) }, 64., 40.5];
        player.pose.pos = pos;
        player.tick_hazards(&mut session, false)?;
        assert_eq!(player.pose.pos, pos);
        let (actual_time, actual_x) = player
            .life
            .portal
            .as_ref()
            .map_or((0, 0), |p| (p.time, p.entry[0]));
        let actual_cooldown = player.life.portal_cooldown;
        let actual_ready = if actual_cooldown == PLAYER_DELAY {
            actual_x
        } else {
            0
        };
        assert_eq!(
            (actual_cooldown, actual_ready, actual_time, actual_x),
            (cooldown, ready, elapsed, entry),
            "tick {tick}"
        );
    }
    // The two adjacent blocks both intersect the player. A veto on
    // the first must leave the second eligible, even during cooldown.
    let (send, events) = std::sync::mpsc::channel();
    let listener: PlayerControls = Arc::new(move |_, action| {
        let (x, entering) = match action {
            PlayerControl::PortalInside([x, ..]) => (x, false),
            PlayerControl::PortalEnter([x, ..]) => (x, true),
            _ => return ControlReply::default(),
        };
        send.send((x, entering)).unwrap();
        ControlReply {
            cancelled: (x == 42 && !entering) || (x == 45 && entering) || x == 46,
            ..Default::default()
        }
    });
    session.controls = Some(&listener);
    player.life.portal = None;
    player.life.portal_cooldown = 0;
    player.pose.pos = [43., 64., 40.5];
    player.tick_hazards(&mut session, false)?;
    assert_eq!(
        events.try_iter().collect::<Vec<_>>(),
        [(42, false), (43, false), (43, true)]
    );
    assert_eq!(player.life.portal.as_ref().unwrap().entry, [43, 64, 40]);
    player.life.portal_cooldown = 5;
    player.pose.pos[0] = 46.;
    player.tick_hazards(&mut session, false)?;
    assert_eq!(
        events.try_iter().collect::<Vec<_>>(),
        [(45, false), (45, true), (46, false)]
    );
    assert_eq!(player.life.portal_cooldown, 4);
    player.pose.pos[0] = 43.;
    player.tick_hazards(&mut session, false)?;
    assert_eq!(player.life.portal_cooldown, PLAYER_DELAY - 1);
    executor.shutdown().unwrap();
    Ok(())
}
