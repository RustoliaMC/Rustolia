use super::*;
use crate::chunk::BlockState;
use crate::mobs::Mob;
use crate::region::ChunkPos;

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn strider_population_under_the_nether_ceiling() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let terrain = |floor| {
        ChunkData::new_flat(
            ChunkPos::new(0, 0),
            0,
            16,
            &[
                (32, BlockState::new(floor)),
                (95, BlockState::new("minecraft:air")),
                (1, BlockState::new("minecraft:bedrock")),
            ],
            "minecraft:nether_wastes",
        )
        .unwrap()
    };
    let ocean = terrain("minecraft:lava");
    let other = terrain("minecraft:netherrack");
    let run = |chunk, dimension, seed| {
        animals(chunk, &registry, seed, dimension, || {
            panic!("unexpected biome lookup")
        })
    };
    use BuiltinDimension::{End, Nether};
    assert!(run(&ocean, End, 4115)?.is_empty());
    assert!(run(&other, Nether, 4115)?.is_empty());

    // JDK 25 WorldgenRandom, MobSpawnSettings and NaturalSpawner with
    // getHeight=128, bedrock at 127 and a lava surface at 31.
    let edge = f64::from(0.9f32);
    for (seed, expected) in [
        (4115, &[(11., edge, 143.2464), (11., 1., 349.81955)][..]),
        (4162, &[(15., edge, 304.38254)][..]),
        (4165, &[(9., edge, 336.88828)][..]),
        (4168, &[(edge, 12., 42.247883), (1., 9., 143.43681)][..]),
    ] {
        let band = run(&ocean, Nether, seed)?;
        assert_eq!(band.len(), expected.len(), "seed={seed}");
        for (i, ((kind, pose, first), &(x, z, yaw))) in band.into_iter().zip(expected).enumerate() {
            assert_eq!((kind, first), (Kind::Strider, i == 0));
            assert_eq!(pose.pos, [x, 31., z]);
            assert_eq!(pose.rotation, [yaw, 0.]);
            let mob = Mob::new(1, kind, pose, false)?;
            let reloaded = Mob::load(2, &mob.save())?;
            assert_eq!(reloaded.kind, kind);
            assert_eq!(reloaded.pose.pos, pose.pos);
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn strider_lava_contact_and_water_vulnerability() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let mut mob = Mob::new(
        1,
        Kind::Strider,
        EntityPose {
            pos: [4.5, 31., 4.5],
            ..Default::default()
        },
        false,
    )?;
    let cell = |name| {
        let id = registry.default_block_state(name).unwrap();
        move |_, y, _| (y == 31).then_some(id)
    };
    let water = cell("minecraft:water");
    let lava = cell("minecraft:lava");
    mob.strider_temperature(&registry, &water, |_, _| true);
    assert!(mob.brain.cold);
    mob.strider_temperature(&registry, &lava, |_, _| true);
    assert!(!mob.brain.cold);
    mob.fall_distance = 24.;
    let old = mob.clone();
    mob.environment(&registry, None, &lava, &old, |_, _, _| unreachable!())?;
    assert!(mob.brain.in_lava);
    assert_eq!(
        (mob.health, mob.fire_ticks, mob.fall_distance),
        (20., 0, 0.)
    );
    let old = mob.clone();
    mob.environment(&registry, None, &water, &old, |_, _, _| unreachable!())?;
    assert_eq!((mob.health, mob.damage_type), (19., "minecraft:drown"));
    assert!(!mob.brain.in_lava);
    Ok(())
}
