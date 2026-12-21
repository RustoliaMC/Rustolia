use super::*;
use crate::commands::{Command, CommandSet};
use crate::play::{CENTER, Roster, time};

fn native(test: impl FnOnce(&World, &View, &RegistrySnapshot) -> io::Result<()>) -> io::Result<()> {
    native_at(&tempfile::tempdir()?, test)
}

fn native_at(
    root: &tempfile::TempDir,
    test: impl FnOnce(&World, &View, &RegistrySnapshot) -> io::Result<()>,
) -> io::Result<()> {
    let settings = PlaySettings::default();
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(root.path(), settings.rate)?;
    world.registry = Some(registry.clone());
    world.install_ground(
        root.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(root.path(), &registry, &world, None)?);
    let roster = Roster::default();
    world.install_mobs(
        root.path(),
        registry.clone(),
        roster.entities(),
        &settings,
        false,
    )?;
    let (view, _) = world.watch(CENTER)?;
    world
        .live
        .control(CENTER)
        .unwrap()
        .post(crate::tick::Action::Pause)
        .unwrap();
    world.call(CENTER, |_| ())?;
    world.call(CENTER, |_| ())?;
    let result = test(&world, &view, &registry);
    executor.shutdown().unwrap();
    result
}

fn run(world: &World, view: &View, registry: &RegistrySnapshot, input: &str) -> io::Result<i32> {
    let Command::Summon { entity, pos } = CommandSet::all()
        .parse(input, [40.25, 94., 40.75], registry)
        .unwrap()
    else {
        panic!("expected summon")
    };
    world.summon_command(view, &entity, pos)
}

#[test]
fn native_summon_ender_dragon_hover_and_explicit_phase() -> io::Result<()> {
    native(|world, view, registry| {
        let hover = run(world, view, registry, "/summon minecraft:ender_dragon")?;
        let sitting = run(
            world,
            view,
            registry,
            "/summon minecraft:ender_dragon ~ ~ ~ {DragonPhase:6,Health:137f}",
        )?;
        assert!(hover.abs_diff(sitting) >= 9);
        assert!(world.fight_dragon().is_none());
        let dragons = world.dragons();
        assert_eq!(dragons.len(), 2);
        assert_eq!(dragons.iter().find(|d| d.id == hover).unwrap().phase, 10);
        let explicit = dragons.iter().find(|d| d.id == sitting).unwrap();
        assert_eq!((explicit.phase, explicit.health), (6, 137.));
        Ok(())
    })
}

#[test]
fn displays_publish_nested_passengers_and_pack_one_root() -> io::Result<()> {
    native(|world, view, registry| {
        let id = run(
            world,
            view,
            registry,
            r#"/summon block_display ~ ~ ~ {teleport_duration:77,Passengers:[{id:"minecraft:item_display",Passengers:[{id:"minecraft:text_display",text:"top"}]}]}"#,
        )?;
        let actors = world.displays(CENTER.into());
        assert_eq!(actors.len(), 3);
        let root = actors.iter().find(|d| d.id == id).unwrap();
        assert_eq!(root.metadata.as_ref(), [10, 1, 59]);
        let mid = actors.iter().find(|d| d.vehicle == Some(id)).unwrap();
        assert_eq!(root.passengers, [mid.id]);
        let top = actors.iter().find(|d| d.vehicle == Some(mid.id)).unwrap();
        assert_eq!(mid.passengers, [top.id]);
        let saved = world.mobs.get().unwrap().display_records();
        assert_eq!(saved.len(), 1);
        assert!(matches!(saved[0].1.get("Passengers"),Some(Tag::List(seats)) if seats.len()==1));
        Ok(())
    })
}

#[test]
fn frames_retain_fixed_invisible_and_drop_chance() -> io::Result<()> {
    native(|world, view, registry| {
        for (kind, face) in [("item_frame", 2), ("glow_item_frame", 3)] {
            let id = run(
                world,
                view,
                registry,
                &format!(
                    "/summon {kind} ~ ~ ~ {{Facing:{face}b,Fixed:1b,Invisible:1b,ItemDropChance:0.25f}}"
                ),
            )?;
            let actor = world
                .item_frames(CENTER)
                .into_iter()
                .find(|f| f.id == id)
                .unwrap();
            assert!(actor.fixed() && actor.invisible());
            assert_eq!(actor.drop_chance(), 0.25);
            let saved = actor.saved_frame()?;
            assert_eq!(
                saved.get("ItemDropChance"),
                Some(&Tag::Float(0.25f32.to_bits()))
            );
        }
        Ok(())
    })
}

#[test]
fn crystals_independent_beam_and_base() -> io::Result<()> {
    native(|world, view, registry| {
        let id = run(
            world,
            view,
            registry,
            "/summon end_crystal ~ ~ ~ {ShowBottom:0b,BeamTarget:{X:-4,Y:85,Z:12},Invulnerable:1b}",
        )?;
        let other = run(
            world,
            view,
            registry,
            "/summon end_crystal ~ ~ ~ {ShowBottom:1b,beam_target:[I;1,2,3]}",
        )?;
        let all = world.crystals();
        let c = all.iter().find(|c| c.id == id).unwrap();
        assert!(!c.showing_base && c.invulnerable);
        assert_eq!(c.beam, Some([-4, 85, 12]));
        assert_eq!(c.pose.pos, [40.25, 94., 40.75]);
        let c = all.iter().find(|c| c.id == other).unwrap();
        assert!(c.showing_base);
        assert_eq!(c.beam, Some([1, 2, 3]));
        Ok(())
    })
}

#[test]
fn tnt_block_properties_power_and_fuse_survive_reload() -> io::Result<()> {
    native(|world, view, registry| {
        run(
            world,
            view,
            registry,
            r#"/summon tnt ~ ~ ~ {fuse:37s,explosion_power:7.5f,block_state:{Name:"minecraft:oak_log",Properties:{axis:"x"}}}"#,
        )?;
        let (t, _, _, block) = world.tnt_snapshot(CENTER.into()).pop().unwrap();
        assert_eq!((t.fuse, t.radius), (37, 7.5));
        assert_eq!(
            block,
            registry.block_state_id("minecraft:oak_log", &[("axis", "x")])
        );
        let fields = world.mobs.get().unwrap().tnt.lock().unwrap()[&CENTER][0].save()?;
        let list = Tag::List(vec![Tag::Compound(fields.clone())]);
        let loaded = tnt::Primed::read_all(Some(&list), &mut HashSet::new(), &mut || Ok(23))?;
        assert_eq!(loaded[0].save()?, fields);
        Ok(())
    })
}

#[test]
fn falling_block_chest_tile_and_damage_survive_reload() -> io::Result<()> {
    native(|world, view, registry| {
        run(
            world,
            view,
            registry,
            r#"/summon falling_block ~ ~ ~ {BlockState:{Name:"minecraft:chest"},TileEntityData:{CustomName:"cargo"},DropItem:0b,CancelDrop:1b,HurtEntities:1b,FallHurtAmount:3.5f,FallHurtMax:11}"#,
        )?;
        let fall = world.falling_snapshot(CENTER).pop().unwrap();
        let saved = fall.save()?;
        let loaded = Falling::load(33, &saved)?;
        assert!(loaded.cancel_drop && !loaded.drop_item && loaded.hurt_entities);
        assert_eq!((loaded.hurt, loaded.hurt_max), (3.5, 11));
        assert_eq!(
            loaded.tile.unwrap().get("CustomName"),
            Some(&Tag::String("cargo".into()))
        );
        Ok(())
    })
}

#[test]
fn cloud_custom_particle_effect_and_timing() -> io::Result<()> {
    native(|world, view, registry| {
        run(
            world,
            view,
            registry,
            r#"/summon area_effect_cloud ~ ~ ~ {Duration:50,WaitTime:3,Radius:5f,RadiusPerTick:0.1f,RadiusOnUse:-1f,ReapplicationDelay:9,custom_particle:{type:"minecraft:flame"},potion_contents:{custom_effects:[{id:"minecraft:speed",duration:45,amplifier:1b}]}}"#,
        )?;
        let snapshot = world.cloud_snapshot(CENTER).pop().unwrap();
        assert_eq!(snapshot.radius, 5.);
        assert_eq!(
            world.cloud_particle(&snapshot),
            crate::protocol::particle::options(registry, "minecraft:flame", &Compound::new())
        );
        let fields = world.mobs.get().unwrap().clouds.lock().unwrap()[&CENTER][0].save()?;
        assert_eq!(fields.get("WaitTime"), Some(&Tag::Int(3)));
        assert_eq!(fields.get("ReapplicationDelay"), Some(&Tag::Int(9)));
        assert_eq!(cloud::Resident::load(55, &fields)?.save()?, fields);
        Ok(())
    })
}

#[test]
fn cushion_summon_default_and_custom_color() -> io::Result<()> {
    native(|world, view, registry| {
        let id = run(
            world,
            view,
            registry,
            r#"/summon cushion ~ ~ ~ {color:"blue",CustomName:"Seat"}"#,
        )?;
        let c = world.cushion(CENTER, id).unwrap();
        assert_eq!(c.stack.id, "minecraft:blue_cushion");
        assert_eq!(c.stack.custom_name().as_deref(), Some("Seat"));
        let default = run(world, view, registry, "/summon cushion ~1 ~ ~")?;
        assert_eq!(
            world.cushion(CENTER, default).unwrap().stack.id,
            "minecraft:white_cushion"
        );
        Ok(())
    })
}

#[test]
fn interaction_rejects_malformed_records_and_unowned_clicks() -> io::Result<()> {
    native(|world, view, registry| {
        for fields in [
            "{width:-1f}",
            "{response:2b}",
            "{attack:{player:[I;1],timestamp:4L}}",
            "{interaction:{player:[I;1,2,3,4]}}",
        ] {
            assert!(
                run(
                    world,
                    view,
                    registry,
                    &format!("/summon interaction ~ ~ ~ {fields}")
                )
                .is_err()
            );
        }
        let id = run(
            world,
            view,
            registry,
            "/summon interaction ~ ~ ~ {response:1b,width:3f,height:2f}",
        )?;
        assert_eq!(world.click_interaction(id, [5; 16], true, 55), None);
        assert!(
            world.mobs.get().unwrap().display_records()[0]
                .1
                .get("attack")
                .is_none()
        );
        Ok(())
    })
}

#[test]
fn ominous_summon_and_dispenser_projectile_variants() -> io::Result<()> {
    native(|world, view, registry| {
        let id = run(
            world,
            view,
            registry,
            r#"/summon ominous_item_spawner ~ ~ ~ {item:{id:"minecraft:arrow",count:1},spawn_item_after_ticks:67L}"#,
        )?;
        assert_eq!(world.ominous_snapshot(CENTER)[0].id, id);
        let mut rng = crate::random::LegacyRandomSource::new(12);
        for kind in [
            "snowball",
            "spectral_arrow",
            "egg",
            "experience_bottle",
            "firework_rocket",
        ] {
            let item = Item::new(&format!("minecraft:{kind}"), 1)?;
            let shot = Thrown::ominous(555, id, [1., 2., 3.], item, &mut rng)?;
            assert_eq!(shot.pose.pos, [1., 2., 3.]);
            assert!(shot.pose.motion[1] < 0.);
        }
        Ok(())
    })
}

#[test]
fn operator_packets_edit_only_nearby_command_minecart() -> io::Result<()> {
    native(|world, view, registry| {
        let id = run(
            world,
            view,
            registry,
            r#"/summon command_block_minecart ~ ~ ~ {Command:"say old",LastOutput:"previous"}"#,
        )?;
        let packet = || crate::protocol_game::ServerboundSetCommandMinecartPacket {
            entity_id: id,
            command: "say edited".into(),
            track_output: false,
        };
        world.edit_command_cart(view, [0.; 3], packet())?;
        assert_eq!(
            world.boat_snapshot(CENTER)[0]
                .command_metadata()
                .command
                .as_deref(),
            Some("say old")
        );
        world.edit_command_cart(view, [40., 95., 40.], packet())?;
        let metadata = world.boat_snapshot(CENTER)[0].command_metadata();
        assert_eq!(metadata.command.as_deref(), Some("say edited"));
        assert!(metadata.output.is_none());
        Ok(())
    })
}

#[test]
fn falling_landing_installs_tile_at_actual_position() -> io::Result<()> {
    native(|world, view, registry| {
        assert!(world.set_block(view, [40, 93, 40], BlockState::new("minecraft:stone"))?);
        run(
            world,
            view,
            registry,
            r#"/summon falling_block ~ ~ ~ {BlockState:"minecraft:chest",TileEntityData:{id:"minecraft:furnace",x:300,y:5,z:300,CustomName:"cargo"}}"#,
        )?;
        let mobs = world.mobs.clone();
        let ground = world.ground.clone();
        let live = world.live.clone();
        world.call(CENTER, move |chunks| {
            let sim = mobs.get().unwrap();
            sim.tick_falling(chunks, &live, ground.get().unwrap(), None)
        })??;
        let chunk = view.chunk(CENTER).unwrap();
        let (_, tile) = chunk
            .find_block_entity_id([40, 94, 40], "minecraft:chest")?
            .expect("landed chest");
        assert_eq!(tile.get("CustomName"), Some(&Tag::String("cargo".into())));
        assert_eq!(tile.get("x"), Some(&Tag::Int(40)));
        Ok(())
    })
}

#[test]
fn native_summon_displays_frames_crystals_checkpoint_reopen() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    native_at(&root, |world, view, registry| {
        for line in [
            r#"/summon block_display ~ ~ ~ {Passengers:[{id:"minecraft:item_display",Passengers:[{id:"minecraft:interaction",width:4f}]}]}"#,
            "/summon end_crystal ~ ~ ~ {ShowBottom:1b,beam_target:[I;1,70,-4]}",
            "/summon glow_item_frame ~ ~ ~ {Invisible:1b,Fixed:1b,ItemDropChance:0f}",
        ] {
            run(world, view, registry, line)?;
        }
        world.save_ground_and_chunks(crate::play::PearlSave::All)?;
        Ok(())
    })?;
    native_at(&root, |world, _, _| {
        let displays = world.displays(CENTER.into());
        assert_eq!(displays.len(), 3);
        assert_eq!(displays.iter().filter(|d| d.vehicle.is_some()).count(), 2);
        let frames = world.item_frames(CENTER);
        assert_eq!(frames.len(), 1);
        assert!(frames[0].invisible() && frames[0].fixed() && frames[0].drop_chance() == 0.);
        assert!(
            world
                .crystals()
                .iter()
                .any(|c| c.showing_base && c.beam == Some([1, 70, -4]))
        );
        Ok(())
    })
}

#[test]
fn interaction_owner_accepts_nearby_clicks_and_rejects_distant_hits() -> io::Result<()> {
    use crate::play::Profile;
    use crate::properties::GameMode;
    use std::sync::mpsc;
    use std::time::Duration;

    let root = tempfile::tempdir()?;
    let settings = PlaySettings::default();
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(root.path(), settings.rate)?;
    world.registry = Some(registry.clone());
    world.install_ground(
        root.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(root.path(), &registry, &world, None)?);
    let roster = Roster::default();
    world.install_mobs(
        root.path(),
        registry.clone(),
        roster.entities(),
        &settings,
        false,
    )?;
    let (view, _) = world.watch(CENTER)?;
    let profile = Profile {
        name: "Visitor".into(),
        id: [9; 16],
        properties: vec![],
    };
    let slot = roster.reserve(&world, &profile)?.unwrap();
    slot.stage(
        roster::Pose {
            pos: [40., 94., 40.],
            ..Default::default()
        },
        Default::default(),
        GameMode::Survival,
        Default::default(),
    );
    slot.set_mob_active(true);
    let (tx, rx) = mpsc::channel();
    assert!(slot.entity_handle().execute(
        2,
        move |_| {
            let _ = tx.send(());
        },
        None
    ));
    rx.recv_timeout(Duration::from_secs(5)).unwrap();

    let target = run(
        &world,
        &view,
        &registry,
        "/summon interaction ~ ~ ~ {width:2f,height:2f,response:1b}",
    )?;
    let distant = run(
        &world,
        &view,
        &registry,
        "/summon interaction ~10 ~ ~ {width:1f,height:2f}",
    )?;
    assert_eq!(
        world.click_interaction(target, profile.id, false, 60),
        Some(true)
    );
    assert_eq!(
        world.click_interaction(target, profile.id, true, 61),
        Some(true)
    );
    assert_eq!(world.click_interaction(distant, profile.id, true, 62), None);
    let records = world.mobs.get().unwrap().display_records();
    let (_, fields) = records.iter().find(|(id, _)| *id == target).unwrap();
    for (key, time) in [("attack", 61), ("interaction", 60)] {
        let Some(Tag::Compound(event)) = fields.get(key) else {
            panic!("missing click")
        };
        assert_eq!(event.get("timestamp"), Some(&Tag::Long(time)));
        assert_eq!(
            event.get("player"),
            Some(&Tag::IntArray(vec![i32::from_be_bytes([9; 4]); 4]))
        );
    }
    drop(slot);
    executor.shutdown().unwrap();
    Ok(())
}
