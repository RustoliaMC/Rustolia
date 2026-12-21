use super::*;
use crate::crafting::stew;
use crate::entity_animals_variants::cow::StewEffect;
use crate::protocol::put_varint;

pub(super) fn milk_bowl(mob: &mut Mob) -> io::Result<(Item, &'static str)> {
    if mob.extra_nbt.is_some()
        && let Some(tag) = mob.save().get("stew_effects")
    {
        let effects = stew::StewEffect::parse_all(tag, None)
            .ok_or_else(|| invalid("invalid mooshroom stew effects"))?;
        let mut item = Item::new(stew::ITEM, 1)?;
        item.set_stew_effects(effects);
        Arc::make_mut(mob.extra_nbt.as_mut().unwrap()).remove("stew_effects");
        Ok((item, "minecraft:entity.mooshroom.suspicious_milk"))
    } else {
        Ok((
            Item::new("minecraft:mushroom_stew", 1)?,
            "minecraft:entity.mooshroom.milk",
        ))
    }
}

pub(super) fn feed(sim: &Simulation, mob: &mut Mob, flower: StewEffect) -> io::Result<bool> {
    // The mob codec preserves Java's stew_effects in the opaque overlay.
    // Rebuild only that overlay, keeping the live brain and movement intact.
    let mut saved = mob.save();
    let accepted = saved.get("stew_effects").is_none();
    let name = if accepted {
        "minecraft:effect"
    } else {
        "minecraft:smoke"
    };
    let kind = sim
        .registry
        .id("minecraft:particle_type", name)
        .ok_or_else(|| invalid("missing mooshroom particle"))?;
    let mut payload = Vec::new();
    put_varint(&mut payload, kind as usize);
    if accepted {
        // SpellParticleOption streams the ARGB color and power before the position.
        payload.extend((-1_i32).to_be_bytes());
        payload.extend(1_f32.to_be_bytes());
        let effect = stew::StewEffect::new(&flower.effect, flower.duration_ticks)
            .ok_or_else(|| invalid("invalid flower effect"))?;
        saved.insert("stew_effects", effect.to_nbt());
        mob.extra_nbt = Mob::load(mob.id, &saved)?.extra_nbt;
        sim.play_sound("minecraft:entity.mooshroom.eat", 6, mob.pose.pos, 2., 1.);
    }
    payload.extend([0, 0]);
    let mut origin = mob.pose.pos;
    origin[1] += mob.dimensions()[1] * 0.5;
    for coord in origin {
        payload.extend(coord.to_be_bytes());
    }
    for value in [0.5_f32, 0., 0.5, 0., 0.2, 0.] {
        payload.extend(value.to_be_bytes());
    }
    payload.extend([if accepted { 4 } else { 2 }, 2]);
    sim.players.broadcast(
        origin,
        32.,
        Packet {
            id: PlayerEntities::LEVEL_PARTICLES,
            payload,
        },
    );
    Ok(accepted)
}

#[test]
fn mooshroom_bowl_flower_and_bucket_dispatch() -> io::Result<()> {
    use crate::entity_animals_variants::cow::MushroomVariant;
    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(root.path(), TickRate::default())?;
    let roster = Roster::default();
    world.registry = Some(registry.clone());
    world.install_ground(
        root.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(root.path(), &registry, &world, None)?);
    world.install_mobs(
        root.path(),
        registry,
        roster.entities(),
        &PlaySettings::default(),
        false,
    )?;
    let key = ChunkPos::new(2, 2);
    let (view, _) = world.watch(key)?;
    let actor = roster
        .reserve(
            &world,
            &crate::play::Profile {
                name: "Alex".into(),
                id: [9; 16],
                properties: Vec::new(),
            },
        )?
        .unwrap();
    world
        .live
        .control(key)
        .unwrap()
        .post(crate::tick::Action::Pause)
        .unwrap();
    world.call(key, |_| ())?;
    let mobs = world.mobs.clone();
    let ids = world.call(key, move |_| -> io::Result<_> {
        let sim = mobs.get().unwrap();
        let mut ids = Vec::new();
        for kind in [
            Kind::Mooshroom,
            Kind::Mooshroom,
            Kind::Mooshroom,
            Kind::CopperGolem,
        ] {
            let mut mob = sim.spawn(kind, [40., 64., 41.], false)?;
            if !ids.is_empty() {
                mob.mooshroom_variant = MushroomVariant::Brown;
            }
            if ids.len() == 2 {
                mob.age = -24000;
            }
            ids.push(mob.id);
            sim.state.lock().unwrap().insert(mob);
        }
        Ok(ids)
    })??;
    let interact = |entity, action, id| {
        world.use_animal(
            &view,
            AnimalUse {
                entity,
                eye: [40., 65., 39.],
                reach: 6.,
                actor: &actor,
                origin: [40., 64., 39.],
                offhand: false,
                stack: &Item::new(id, 1)?,
                action,
            },
        )
    };
    use AnimalAction::*;
    let bowl = |id| -> io::Result<Item> {
        let Some((BucketReply::Replace(Some(item)), _)) = interact(id, Bowl, "bowl")? else {
            panic!("expected a filled bowl")
        };
        Ok(item)
    };
    for &id in &ids[..2] {
        assert_eq!(bowl(id)?.id, "minecraft:mushroom_stew");
        assert_eq!(
            interact(id, Milk, "bucket")?,
            Some((BucketReply::Allow, true))
        );
    }
    assert!(interact(ids[0], Feed, "allium")?.is_none());
    assert!(interact(ids[1], Feed, "allium")?.is_some());
    assert!(interact(ids[1], Feed, "poppy")?.is_none());
    assert!(interact(ids[1], Milk, "bucket")?.is_some());
    let stew = bowl(ids[1])?;
    assert_eq!(stew.id, stew::ITEM);
    let effects =
        stew::StewEffect::parse_all(stew.components().get(stew::COMPONENT).unwrap(), None).unwrap();
    assert_eq!(
        effects,
        [stew::StewEffect::new("minecraft:fire_resistance", 60).unwrap()]
    );
    assert_eq!(bowl(ids[1])?.id, "minecraft:mushroom_stew");
    for (action, id) in [(Bowl, "bowl"), (Milk, "bucket"), (Feed, "poppy")] {
        assert!(interact(ids[2], action, id)?.is_none());
    }
    assert!(interact(ids[3], Wax, "honeycomb")?.is_some());
    assert!(interact(ids[3], Scrape, "iron_pickaxe")?.is_none());
    assert!(interact(ids[3], Scrape, "copper_axe")?.is_some());
    assert!(interact(ids[3], Scrape, "diamond_axe")?.is_none());
    executor.shutdown().unwrap();
    Ok(())
}
