use super::*;
use crate::auxiliary::EntityChunk;
use crate::level::{BuiltinDimension, MountedJava};
use crate::nbt;
use crate::play::{PlaySettings, Roster};
use crate::registry::VANILLA_SNAPSHOT;
use crate::storage::{Compression, RegionChunk, RegionFile};
use crate::thrown::Kind as Shot;
use std::fs;

const WEST: ChunkPos = ChunkPos::new(-1, 0);
const OWNER: Uuid = [0x11; 16];

// Entity-specific fragments mirror the Java save keys and tag widths. Do
// not derive these from the private checkpoint writers under test.
const RECORDS: &[(&str, &str)] = &[
    (
        "arrow",
        r#"life:12s,shake:3b,inGround:1b,inBlockState:"minecraft:stone",pickup:1b,damage:2.0d,crit:0b,PierceLevel:2b,item:{id:"minecraft:arrow",count:1,Foreign:5},weapon:{id:"minecraft:bow",count:1}"#,
    ),
    (
        "spectral_arrow",
        r#"item:{id:"minecraft:spectral_arrow",count:1},pickup:1b,weapon:{id:"minecraft:bow",count:1},Duration:200,crit:1b"#,
    ),
    (
        "trident",
        r#"item:{id:"minecraft:trident",count:1},damage:8d,pickup:1b,DealtDamage:1b"#,
    ),
    (
        "snowball",
        r#"Item:{id:"minecraft:snowball",count:1,Foreign:{tag:5}}"#,
    ),
    ("egg", r#"Item:{id:"minecraft:blue_egg",count:1}"#),
    (
        "ender_pearl",
        r#"Item:{id:"minecraft:ender_pearl",count:1}"#,
    ),
    (
        "experience_bottle",
        r#"Item:{id:"minecraft:experience_bottle",count:1}"#,
    ),
    (
        "splash_potion",
        r#"Item:{id:"minecraft:splash_potion",count:1,components:{"minecraft:potion_contents":{potion:"minecraft:swiftness"}}}"#,
    ),
    (
        "lingering_potion",
        r#"Item:{id:"minecraft:lingering_potion",count:1,components:{"minecraft:potion_contents":{potion:"minecraft:poison"}}}"#,
    ),
    (
        "fireball",
        r#"acceleration_power:0.1d,ExplosionPower:3b,Item:{id:"minecraft:fire_charge",count:1}"#,
    ),
    (
        "small_fireball",
        r#"acceleration_power:0.1d,Item:{id:"minecraft:fire_charge",count:1}"#,
    ),
    ("dragon_fireball", "acceleration_power:0.1d"),
    ("wither_skull", "acceleration_power:0.1d,dangerous:1b"),
    ("wind_charge", "acceleration_power:0d"),
    ("breeze_wind_charge", "acceleration_power:0d"),
    (
        "firework_rocket",
        r#"FireworksItem:{id:"minecraft:firework_rocket",count:1},Life:5,LifeTime:25,ShotAtAngle:1b"#,
    ),
    ("llama_spit", ""),
    (
        "shulker_bullet",
        "Target:[I;1,2,3,4],Dir:3b,Steps:14,TXD:0.15d,TYD:0d,TZD:0d",
    ),
    ("eye_of_ender", r#"Item:{id:"minecraft:ender_eye",count:1}"#),
    (
        "tnt",
        r#"fuse:47s,block_state:"minecraft:tnt",explosion_power:6f,owner:[I;4,5,6,7]"#,
    ),
    (
        "falling_block",
        r#"BlockState:{Name:"minecraft:sand"},Time:7,DropItem:1b,HurtEntities:0b,FallHurtAmount:2f,FallHurtMax:40,CancelDrop:0b,fall_distance:3.25d"#,
    ),
    (
        "area_effect_cloud",
        r#"Age:12,Duration:600,WaitTime:10,ReapplicationDelay:20,DurationOnUse:0,RadiusOnUse:-0.5f,RadiusPerTick:-0.005f,Radius:2.9f,potion_duration_scale:0.25f,potion_contents:{potion:"minecraft:poison",Foreign:5}"#,
    ),
    (
        "ominous_item_spawner",
        r#"spawn_item_after_ticks:85L,item:{id:"minecraft:arrow",count:1,Foreign:5}"#,
    ),
    (
        "cushion",
        r#"block_pos:[I;-7,64,8],color:"red",CustomName:"Rest""#,
    ),
    ("evoker_fangs", "Warmup:4"),
    (
        "end_crystal",
        "ShowBottom:1b,Invulnerable:1b,beam_target:[I;10,90,30]",
    ),
];

pub(super) fn records() -> io::Result<Vec<Compound>> {
    RECORDS
        .iter()
        .enumerate()
        .map(|(i, &(name, raw))| {
            let mut uuid = [i as u8 + 1; 16];
            uuid[6] = 0x40;
            uuid[8] = 0x80;
            let flying = i < 19;
            let pose = EntityPose {
                pos: [-6.5, 64., 8.5],
                motion: if flying { [0.2, 0.05, -0.1] } else { [0.; 3] },
                ..Default::default()
            };
            let mut fields = EntityRecord::create(&format!("minecraft:{name}"), uuid, pose)?;
            if i < 18 || matches!(name, "evoker_fangs" | "area_effect_cloud") {
                fields.insert("Owner", Tag::IntArray(vec![0x11111111; 4]));
            }
            if i < 18 {
                fields.insert("HasBeenShot", Tag::Byte(1));
                fields.insert("LeftOwner", Tag::Byte(1));
            }
            fields.insert("PortalCooldown", Tag::Int(0));
            fields.insert("Air", Tag::Short(300));
            fields.insert("Fire", Tag::Short(-1));
            fields.insert("Spigot.ticksLived", Tag::Int(5));
            let extra = nbt::snbt::compound("{nested:[{n:9L,raw:[B;1b,-1b]}],ids:[I;1,2,3]}")
                .map_err(io::Error::other)?;
            fields.insert("Foreign", Tag::Compound(extra));
            for (k, v) in nbt::snbt::compound(&format!("{{{raw}}}"))
                .map_err(io::Error::other)?
                .iter()
            {
                fields.insert(k.clone(), v.clone());
            }
            Ok(fields)
        })
        .collect()
}

fn registry() -> io::Result<Arc<RegistrySnapshot>> {
    RegistrySnapshot::load(crate::assets_path::resolve(VANILLA_SNAPSHOT)).map(Arc::new)
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn java_residents_roundtrip_and_reject_malformed_records() -> io::Result<()> {
    let registry = registry()?;
    let load = |data: &Compound| JavaTree::load(data, &registry, &[], BuiltinDimension::Overworld);
    let rows = records()?;
    for (row, (name, _)) in rows.iter().zip(RECORDS) {
        let tree = load(row).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(&tree.canonical()?, row, "{name}");
        let mut ridden = row.clone();
        ridden.insert(
            "Passengers",
            Tag::List(vec![Tag::Compound(rows[0].clone())]),
        );
        assert!(load(&ridden).is_err());
    }
    for (i, key, value) in [
        (0, "pickup", Tag::Byte(9)),
        (3, "Item", Tag::Int(3)),
        (5, "Owner", Tag::IntArray(vec![1; 3])),
        (17, "Steps", Tag::Int(-1)),
        (19, "fuse", Tag::Short(-5)),
        (20, "Time", Tag::Int(-1)),
        (21, "Radius", Tag::Float(f32::NAN.to_bits())),
    ] {
        let mut bad = rows[i].clone();
        bad.insert(key, value);
        assert!(load(&bad).is_err(), "{key}");
    }
    let mut ownerless = rows[3].clone();
    for key in ["Owner", "Spigot.ticksLived", "PortalCooldown", "Item"] {
        ownerless.remove(key);
    }
    assert_eq!(load(&ownerless)?.canonical()?, ownerless);
    Ok(())
}

#[test]
#[ignore = "requires the vanilla registry and brewing snapshots"]
fn java_residents_activate_checkpoint_and_reopen() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::rename(
        crate::play::world::tests::java_world(root),
        root.join("region"),
    )?;
    fs::write(root.join("session.lock"), b"mounted world")?;
    let entities = root.join("entities");
    fs::create_dir(&entities)?;
    let rows = records()?;
    let mut chunk = EntityChunk::new(WEST);
    for row in &rows {
        chunk.insert(row.clone())?;
    }
    let opaque = EntityRecord::create(
        "example:unknown",
        [99; 16],
        EntityPose {
            pos: [-5., 66., 1.],
            ..Default::default()
        },
    )?;
    chunk.insert(opaque.clone())?;
    crate::storage::replace_inline(
        &entities,
        RegionChunk {
            chunk: WEST,
            timestamp: 1,
            compression: Compression::Deflate,
            bytes: &nbt::write_file(chunk.as_nbt()).map_err(io::Error::other)?,
        },
    )?;
    let registry = registry()?;
    let settings = PlaySettings {
        brewing: Some(Arc::new(crate::brewing::Brewing::load(
            crate::brewing::VANILLA_BREWING,
            &registry,
        )?)),
        ..Default::default()
    };
    let roster = Roster::default();
    let path = entities.join("r.-1.0.mca");
    for round in 0..2 {
        let before = fs::read(&path)?;
        let (mut world, executor) = World::open_java(MountedJava::primary(root)?, &settings)?;
        world.registry = Some(registry.clone());
        world.time = Some(crate::play::time::Time::start(
            root, &registry, &world, None,
        )?);
        world.install_ground(
            root,
            registry.clone(),
            settings.drop_settings,
            settings.orb_settings,
        )?;
        world.install_mobs(root, registry.clone(), roster.entities(), &settings, false)?;
        let world = Arc::new(world);
        world.bind_projectile_gateways();
        let sim = world.mobs.get().unwrap();
        world.ground.get().unwrap().activate_java_entities(sim)?;
        let flights = sim.shots.lock().unwrap();
        let active = &flights[&WEST];
        assert_eq!(active.len(), 17 - round);
        for f in active.iter() {
            let shot = &f.shot;
            assert_eq!(f.shooter, OWNER);
            assert_eq!(
                shot.kind.id(),
                format!("minecraft:{}", RECORDS[shot.uuid[0] as usize - 1].0)
            );
            assert_eq!(shot.pose.motion, [0.2, 0.05, -0.1]);
            assert!(shot.left_owner);
            assert_eq!(shot.ticks, 5 + round as i32);
            match shot.kind {
                Shot::Arrow(a) if a.trident => assert!(a.dealt_damage),
                Shot::Arrow(a) if a.spectral => assert!(a.critical),
                Shot::Arrow(a) => assert!(a.embedded && a.shake == 3 && a.life == 12),
                Shot::LargeFireball { power, .. } => assert_eq!(power, 3),
                Shot::WitherSkull { dangerous } => assert!(dangerous),
                Shot::Firework { lifetime, .. } => assert!(lifetime == 25 && shot.shot_at_angle),
                Shot::Egg => assert_eq!(shot.item.id, "minecraft:blue_egg"),
                _ => {}
            }
        }
        drop(flights);
        let t = sim.tnt.lock().unwrap()[&WEST][0];
        assert_eq!((t.fuse, t.radius), (47 - round as i32, 6.));
        assert_eq!(sim.bullets.lock().unwrap()[&WEST].len(), 1);
        assert_eq!(sim.eyes.lock().unwrap()[&WEST].len(), 1);
        assert_eq!(sim.falls.lock().unwrap()[&WEST][0].ticks, 7 + round as i32);
        let clouds = world.cloud_snapshot(WEST);
        assert_eq!(clouds.len(), 1);
        assert_eq!((clouds[0].age, clouds[0].radius), (12, 2.9));
        let crystals = world.crystals();
        assert_eq!(crystals.len(), 1);
        assert!(crystals[0].showing_base && crystals[0].invulnerable);
        assert_eq!(crystals[0].beam, Some([10, 90 + round as i32, 30]));
        assert!(!root.join("data/rustolia/placed_crystals.dat").exists());
        assert_eq!(world.fang_snapshot(WEST.into())[0].warmup, 4);
        assert_eq!(
            world.cushions(WEST.into())[0].stack.id,
            "minecraft:red_cushion"
        );
        assert_eq!(world.ominous_snapshot(WEST)[0].item.id, "minecraft:arrow");
        world.save_ground()?;
        assert_eq!(fs::read(&path)?, before);
        if round == 0 {
            let mut shots = sim.shots.lock().unwrap();
            for f in Arc::make_mut(shots.get_mut(&WEST).unwrap()) {
                f.shot.ticks += 1;
                f.shot.pose.pos[0] += 0.2;
                if f.shot.kind == Shot::Experience {
                    f.shot.hit = Some(crate::thrown::Hit::Fuse);
                }
            }
            drop(shots);
            sim.set_respawn_beams(&[crystals[0].uuid], Some([10, 91, 30]));
            sim.tnt.lock().unwrap().get_mut(&WEST).unwrap()[0].fuse -= 1;
            Arc::make_mut(sim.falls.lock().unwrap().get_mut(&WEST).unwrap())[0].ticks += 1;
            world.save_ground()?;
            assert_ne!(fs::read(&path)?, before);
        }
        executor.shutdown().unwrap();
        let raw = RegionFile::open(&entities, WEST.into())?
            .read(WEST)?
            .unwrap();
        let disk = EntityChunk::from_nbt(
            WEST,
            nbt::read_file(&raw, nbt::Limits::uncompressed()).map_err(io::Error::other)?,
        )?;
        assert_eq!(disk.entity_count(), rows.len());
        let Some(Tag::List(tags)) = disk.as_nbt().get("Entities") else {
            panic!()
        };
        assert!(tags.contains(&Tag::Compound(opaque.clone())));
        for entry in tags {
            let Tag::Compound(fields) = entry else {
                panic!()
            };
            let record = EntityRecord::read(fields)?;
            if record.uuid == [99; 16] {
                continue;
            }
            let mut expected = rows[record.uuid[0] as usize - 1].clone();
            assert_ne!(record.id, "minecraft:experience_bottle");
            if record.uuid[0] <= 17 {
                expected.insert("Spigot.ticksLived", Tag::Int(6));
                expected.insert(
                    "Pos",
                    Tag::List([-6.3f64, 64., 8.5].map(|v| Tag::Double(v.to_bits())).into()),
                );
                if record.id == "minecraft:firework_rocket" {
                    expected.insert("Life", Tag::Int(6));
                }
            } else if record.id == "minecraft:end_crystal" {
                expected.insert("beam_target", Tag::IntArray(vec![10, 91, 30]));
            } else if record.id == "minecraft:tnt" {
                expected.insert("fuse", Tag::Short(46));
            } else if record.id == "minecraft:falling_block" {
                expected.insert("Time", Tag::Int(8));
                expected.insert("Spigot.ticksLived", Tag::Int(8));
            }
            assert_eq!(fields, &expected, "{}", record.id);
        }
        assert!(!root.join("rustolia.mobs.dat").exists());
    }
    Ok(())
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn shulker_dye_and_ownerless_projectiles_survive_java_adoption() -> io::Result<()> {
    let registry = registry()?;
    let load = |data: &Compound| JavaTree::load(data, &registry, &[], BuiltinDimension::Nether);
    let pose = EntityPose {
        pos: [1.5, 64., 0.5],
        ..Default::default()
    };
    let mut shulker = Mob::new(1, Kind::Shulker, pose, true)?.save();
    for dye in 0..=16 {
        shulker.insert("Color", Tag::Byte(dye));
        let tree = load(&shulker)?;
        let Entity::Mob(mob) = &tree.entity else {
            unreachable!()
        };
        assert_eq!(mob.shulker_color(), dye as u8);
        assert_eq!(tree.canonical()?.get("Color"), Some(&Tag::Byte(dye)));
    }
    for id in [
        "minecraft:llama_spit",
        "minecraft:ender_pearl",
        "minecraft:spectral_arrow",
        "minecraft:firework_rocket",
    ] {
        let mut fields = EntityRecord::create(id, [8; 16], pose)?;
        if id == "minecraft:spectral_arrow" {
            fields.insert("Duration", Tag::Int(57));
        }
        let tree = load(&fields)?;
        assert_eq!(tree.canonical()?, fields);
        let Entity::Resident(actor) = tree.entity else {
            unreachable!()
        };
        let Resident::Flight(shot, shooter) = *actor.pending.unwrap() else {
            unreachable!()
        };
        assert_eq!(shooter, [0; 16]);
        match shot.kind {
            Shot::Arrow(a) => assert_eq!(a.duration, 57),
            Shot::Pearl => assert_eq!(shot.dimension, BuiltinDimension::Nether),
            Shot::Spit | Shot::Firework { lifetime: 0, .. } => (),
            _ => panic!("unexpected projectile"),
        }
    }
    Ok(())
}

#[test]
fn spawner_minecart_preserves_nested_passengers() -> io::Result<()> {
    let registry = registry()?;
    let mut fields = EntityRecord::create(Boat::SPAWNER_CART, [4; 16], EntityPose::default())?;
    let mut rider = EntityRecord::create("minecraft:armor_stand", [5; 16], EntityPose::default())?;
    let mut label = EntityRecord::create("minecraft:text_display", [6; 16], EntityPose::default())?;
    label.insert("text", Tag::String("label".into()));
    rider.insert("Passengers", Tag::List(vec![Tag::Compound(label)]));
    fields.insert("Passengers", Tag::List(vec![Tag::Compound(rider)]));
    let tree = JavaTree::load(&fields, &registry, &[], BuiltinDimension::Overworld)?;
    assert_eq!(
        tree.canonical()?.get("Passengers"),
        fields.get("Passengers")
    );
    Ok(())
}
