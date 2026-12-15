use super::*;
use crate::protocol::sound;
use std::io::Cursor;

#[test]
fn known_movement_expires_at_the_end_of_an_idle_client_tick() {
    let mut player = Player::default();
    player.pose.grounded = true;
    let sword = "minecraft:iron_sword";
    assert!(player.can_sweep(sword));
    assert!(!player.can_sweep("minecraft:iron_axe"));
    player.attack.moved([0.; 3], [0.3, 0., 0.]);
    player.attack.client_tick_end();
    assert!(!player.can_sweep(sword));
    player.attack.client_tick_end();
    assert!(player.can_sweep(sword));
    player.motion.sprint = true;
    assert!(!player.can_sweep(sword));
    player.motion.sprint = false;
    player.pose.grounded = false;
    assert!(!player.can_sweep(sword));
}

#[test]
#[ignore = "requires vanilla registry snapshot"]
fn canvas_disables_secondary_sword_hits_and_sweep_feedback_only() -> io::Result<()> {
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let sound_id = |key| registry.id("minecraft:sound_event", key).unwrap() + 1;
    let particle = registry
        .id("minecraft:particle_type", "minecraft:sweep_attack")
        .unwrap();
    for disabled in [false, true] {
        let root = tempfile::tempdir()?;
        let mut settings = PlaySettings::default();
        settings.combat.disable_sweeping_edge = disabled;
        let (mut world, executor) = World::open(root.path(), TickRate::new(50.).unwrap())?;
        let roster = Roster::default();
        world.combat = settings.combat.clone();
        world.registry = Some(registry.clone());
        world.effects.attach(roster.entities())?;
        world.install_ground(
            root.path(),
            registry.clone(),
            Default::default(),
            Default::default(),
        )?;
        let time = time::Time::start(root.path(), &registry, &world, None)?;
        world.time = Some(time.clone());
        world.install_mobs(
            root.path(),
            registry.clone(),
            roster.entities(),
            &settings,
            false,
        )?;
        let profile = Profile {
            name: "Alex".into(),
            id: [3; 16],
            properties: Vec::new(),
        };
        let slot = roster.reserve(&world, &profile)?.unwrap();
        let (view, _) = world.watch(CENTER)?;
        let clock = world.live.control(CENTER).unwrap();
        clock.post(crate::tick::Action::Pause).unwrap();
        let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
        let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
        let mut player = Player {
            waiting: false,
            ..Default::default()
        };
        player.client_load.confirm();
        player.abilities.change_mode(GameMode::Survival, true);
        player.pose = Pose {
            pos: [47.5, 64., 40.5],
            rotation: [0.; 2],
            grounded: true,
        };
        session.refresh(&player)?;
        let mut sword = Item::new("diamond_sword", 1)?;
        sword.set_enchantment("sweeping_edge", 3, &registry)?;
        sword.set_enchantment("sharpness", 1, &registry)?;
        player.attack.held = Some(sword.id.clone());
        player.attack.since = Some(slot.tick() - 20);
        player.inventory[0] = Some(sword);
        let summon = |kind, pos| world.summon(&session.view, kind, pos);
        let primary = summon("minecraft:cow", [47.5, 64., 42.5])?;
        let across_seam = summon("minecraft:pig", [48.5, 64., 42.5])?;
        let chicken = summon("minecraft:chicken", [46.5, 64., 42.5])?;
        let at_limit = summon("minecraft:pig", [47.5, 64., 43.5])?;
        let outside_box = summon("minecraft:pig", [45.4, 64., 40.5])?;
        assert!(clock.is_frozen());

        let mut payload = Vec::new();
        put_varint(&mut payload, primary as usize);
        player.handle(Packet { id: 1, payload }, &mut session)?;
        let groups = world.mob_snapshot(CENTER);
        let mob = |id| {
            groups
                .iter()
                .flat_map(|group| group.iter())
                .find(|m| m.id == id)
                .unwrap()
        };
        assert_eq!(mob(primary).health, 2.);
        // 1 + (3/4) * 7 + 1 sharpness, independent of the primary's loss.
        assert_eq!(mob(across_seam).health, if disabled { 10. } else { 2.75 });
        assert_eq!(mob(across_seam).pose.motion[2] > 0., !disabled);
        assert_eq!(mob(chicken).health, if disabled { 4. } else { 0. });
        assert_eq!(
            mob(chicken).kill_credit,
            (!disabled).then_some((profile.id, 100))
        );
        assert_eq!(mob(at_limit).health, 10.);
        assert_eq!(mob(outside_box).health, 10.);
        assert_eq!(player.inventory[0].as_ref().unwrap().damage(), 1);
        assert_eq!(player.life.state.exhaustion, 0.1);

        session.conn.flush_packets()?;
        let transport::Transport::Memory(stream) = session.conn.stream() else {
            unreachable!()
        };
        let mut client = Connection::new(Cursor::new(stream.get_ref().clone()));
        let (mut sweeps, mut particles) = (0, 0);
        while client.stream().position() < stream.position() {
            let packet = client.receive()?;
            let mut body = packet.payload.as_slice();
            if packet.id == sound::SOUND {
                let id = varint(&mut body, 5)?;
                assert_ne!(id, sound_id("minecraft:entity.player.attack.strong"));
                if id == sound_id("minecraft:entity.player.attack.sweep") {
                    sweeps += 1;
                }
            } else if packet.id == 48 && varint(&mut body, 5)? == particle {
                particles += 1;
                assert_eq!(&body[body.len() - 2..], &[0, 0]);
            }
        }
        let expected = i32::from(!disabled);
        assert_eq!((sweeps, particles), (expected, expected));
        executor.shutdown().unwrap();
    }
    Ok(())
}
