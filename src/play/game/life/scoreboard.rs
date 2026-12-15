use super::*;
use crate::config::Autosave;
use crate::level::read_gzip;
use crate::nbt::{Compound, Tag};
use std::fs;
use std::io::Cursor;
use std::sync::atomic::{AtomicBool, Ordering};

// PlayerScores is a map packed as an unordered list. Keep the full
// compounds for comparison, including the presence of optional fields.
fn normalized(path: &Path) -> io::Result<Compound> {
    let mut root = read_gzip(path)?;
    let Some(Tag::Compound(data)) = root.get_mut("data") else {
        panic!()
    };
    let Some(Tag::List(scores)) = data.get_mut("PlayerScores") else {
        panic!()
    };
    scores.sort_by_cached_key(|entry| {
        let Tag::Compound(row) = entry else { panic!() };
        ["Name", "Objective"].map(|key| {
            let Some(Tag::String(id)) = row.get(key) else {
                panic!()
            };
            id.clone()
        })
    });
    Ok(root)
}

#[test]
#[ignore = "requires JDK 25, assembled Canvas classes and the vanilla registry snapshot"]
fn scoreboard_criteria_autosaves_and_deaths_match_canvas() -> io::Result<()> {
    let trace = tempfile::tempdir()?;
    let dir = trace.path();
    let gradle = if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    };
    let output = std::process::Command::new(gradle)
        .args([
            "--quiet",
            "--console=plain",
            "--no-configuration-cache",
            "-I",
            "parity/level/scoreboard.gradle",
            ":canvas-server:rustoliaScoreboardTrace",
        ])
        .arg(format!("-PrustoliaTrace={}", dir.display()))
        .output()?;
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let root = dir.join("world");
    let (world, executor) = World::open(&root, TickRate::default())?;
    executor.shutdown().unwrap();
    drop(world);
    let file = root.join("data/minecraft/scoreboard.dat");
    fs::create_dir_all(file.parent().unwrap())?;
    fs::copy(dir.join("seed.dat"), &file)?;
    let seed = fs::read(&file)?;
    let disabled = Autosave {
        autosave_scoreboards: false,
        ..Default::default()
    };
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let veto = AtomicBool::new(true);
    let settings = PlaySettings {
        default_mode: GameMode::Survival,
        controls: Some(Arc::new(move |_, action| {
            let mut reply = ControlReply::default();
            if matches!(action, PlayerControl::Death(_)) {
                reply.cancelled = veto.swap(false, Ordering::Relaxed);
            }
            reply
        })),
        ..Default::default()
    };
    let server = LocalServer::with_settings(&root, 0, registry.clone(), settings.clone())?;
    {
        let world = &server.world;
        let profile = Profile {
            name: "Victim".into(),
            id: crate::protocol::Profile::offline("Victim")?.id,
            properties: Vec::new(),
        };
        let slot = server.roster.reserve(world, &profile)?.unwrap();
        let (mut player, _) = Player::load(world, &profile, &settings, &registry)?;
        let (view, _) = world.watch(world.spawn().chunk())?;
        let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
        let mut session = Session::new(
            &mut conn,
            &registry,
            world,
            &slot,
            &server.time,
            &settings,
            view,
        );
        player.confirmed = Some(world.spawn());
        player.waiting = false;
        player.client_load.confirm();
        player.life.state.health = 8.25;
        player.life.state.food = 8;
        player.life.exposure.air = -1;
        player.life.armor.armor = 3;
        player.experience.total = 16_777_217;
        player.life.effects.drink(&[crate::brewing::Effect {
            effect: "minecraft:absorption".into(),
            duration: 40,
            amplifier: 0,
            ambient: false,
            visible: true,
            icon: true,
            instant: false,
        }])?;
        session.refresh(&player)?;
        player.tick_life(&mut session, &settings)?;
        server.autosave(&disabled)?;
        assert_eq!(fs::read(&file)?, seed);
        server.autosave(&Autosave::default())?;
        assert_eq!(normalized(&file)?, normalized(&dir.join("alive.dat"))?);
        // An event cancellation revives the player without touching deaths.
        player.hurt(&mut session, "fall", 40.)?;
        assert!(!player.dead());
        server.autosave(&Autosave::default())?;
        assert_eq!(normalized(&file)?, normalized(&dir.join("alive.dat"))?);
        player.life.cooldown = Default::default();
        player.hurt(&mut session, "fall", 40.)?;
        assert!(player.dead());
        server.autosave(&disabled)?;
        assert_eq!(normalized(&file)?, normalized(&dir.join("alive.dat"))?);
        server.save_all(false)?;
        assert_eq!(normalized(&file)?, normalized(&dir.join("dead.dat"))?);
    }
    server.shutdown()?;
    let server = LocalServer::start(&root, 0, registry)?;
    server.time.score_death("Victim");
    server.autosave(&disabled)?;
    assert_eq!(normalized(&file)?, normalized(&dir.join("dead.dat"))?);
    server.shutdown()?;
    assert_eq!(normalized(&file)?, normalized(&dir.join("reopened.dat"))?);
    Ok(())
}
