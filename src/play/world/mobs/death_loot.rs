//! Exercise the owner-side damage and reward path with a datapack whose
//! drops distinguish the killing blow from the player who earned credit.
use super::*;
use crate::datapack::{DataPackOverlay, tests::write_pack};
use crate::player_data::Item;
use crate::random::{RandomSource, XoroshiroRandomSource};
use crate::thrown::{Hit as Contact, Thrown};
use serde_json::json;

fn table() -> String {
    let entity = |target, kind| json!({"type":"minecraft:entity_properties","entity":target,"predicate":{"minecraft:entity_type":kind}});
    let mut pools = Vec::new();
    for (damage, tag, direct, item) in [
        (
            "minecraft:player_attack",
            "#minecraft:is_player_attack",
            Some("minecraft:player"),
            "minecraft:apple",
        ),
        (
            "minecraft:arrow",
            "#minecraft:is_projectile",
            Some("minecraft:arrow"),
            "minecraft:diamond",
        ),
        (
            "minecraft:mob_attack",
            "minecraft:mob_attack",
            Some("minecraft:wolf"),
            "minecraft:emerald",
        ),
        (
            "minecraft:fall",
            "#minecraft:is_fall",
            None,
            "minecraft:gold_ingot",
        ),
        (
            "minecraft:player_explosion",
            "#minecraft:is_explosion",
            Some("minecraft:tnt"),
            "minecraft:iron_ingot",
        ),
    ] {
        let mut conditions = vec![
            json!({"type":"minecraft:killed_by_player"}),
            entity("this", "minecraft:skeleton"),
            entity("attacker", "minecraft:player"),
            entity("attacking_player", "minecraft:player"),
            json!({"type":"minecraft:damage_source_properties","predicate":{
                "tags":[{"id":damage,"expected":true},{"id":tag,"expected":true}],
                "source_entity":{"minecraft:entity_type":"minecraft:player"}
            }}),
        ];
        if let Some(kind) = direct {
            conditions.push(entity("direct_attacker", kind));
            conditions.push(json!({"type":"minecraft:damage_source_properties","predicate":{"direct_entity":{"minecraft:entity_type":kind},"is_direct":kind == "minecraft:player"}}));
        } else {
            conditions.push(json!({"type":"minecraft:inverted","term":{"type":"minecraft:entity_properties","entity":"direct_attacker","predicate":{}}}));
        }
        pools.push(json!({
            "rolls":1,"bonus_rolls":1,"condition":{"type":"minecraft:all_of","terms":conditions},
            "entries":[{"type":"minecraft:item","name":item,"modifier":{"type":"minecraft:enchanted_count_increase","enchantment":"minecraft:looting","count":1}}]
        }));
    }
    json!({"type":"minecraft:entity","pools":pools}).to_string()
}

fn count(items: &[Item], name: &str) -> usize {
    items
        .iter()
        .filter(|i| i.id == name)
        .map(|i| usize::from(i.count))
        .sum()
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn indirect_deaths_resolve_live_hand_luck_source_and_credit_expiry() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    write_pack(
        root.path(),
        "combat",
        None,
        &[("minecraft/loot_table/entities/skeleton.json", &table())],
    )?;
    let packs = DataPackOverlay::discover(root.path(), &[], &[])?;
    assert!(packs.diagnostics.is_empty(), "{:?}", packs.diagnostics);
    let registry = Arc::new(
        RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?
            .with_datapacks(&packs.overlay)?,
    );
    let loot = crate::loot::LootTables::default().with_datapacks(&packs.overlay, &registry);
    assert!(loot.contains_datapack_table("minecraft:entities/skeleton"));
    let (send, events) = std::sync::mpsc::channel();
    let settings = PlaySettings {
        loot: Some(Arc::new(loot)),
        mob_death_events: Some(Arc::new(move |event| {
            send.send((
                event.damage_type,
                event.projectile,
                event.drops.to_vec(),
                event.experience,
            ))
            .unwrap();
            None
        })),
        ..Default::default()
    };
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
    world.install_mobs(root.path(), registry, roster.entities(), &settings, false)?;
    let (_view, _) = world.watch(CENTER)?;
    let uuid = [9; 16];
    let slot = roster
        .reserve(
            &world,
            &Profile {
                name: "Archer".into(),
                id: uuid,
                properties: vec![],
            },
        )?
        .unwrap();
    let owner = slot.id;
    let pos = [40.5, 64., 40.5];
    let pose = roster::Pose {
        pos,
        ..Default::default()
    };
    let stage = |item: Item| {
        let mut gear: roster::Equipment = Default::default();
        gear[0] = Some(item);
        slot.stage(pose, gear, GameMode::Survival, Default::default());
    };
    slot.move_to(CENTER)?;
    slot.set_mob_active(true);
    let mut attrs = crate::attributes::Attributes::default();
    attrs.set(crate::attributes::Key::Luck, 2.);
    slot.remember_attributes(&attrs);
    let bow = Item::new("minecraft:bow", 1)?;
    stage(bow.clone());
    let mut shot = Thrown::bow(
        800,
        owner,
        EntityPose {
            pos,
            motion: [0., 0., 3.],
            ..Default::default()
        },
        bow,
        false,
        false,
        Item::new("minecraft:arrow", 1)?,
    )?;
    let mut sword = Item::new("minecraft:diamond_sword", 1)?;
    sword.set_exact_levels(
        "minecraft:enchantments",
        [("minecraft:looting", crate::nbt::Tag::Int(3))]
            .into_iter()
            .collect(),
    );
    stage(sword);
    let (done, ready) = std::sync::mpsc::channel();
    assert!(slot.entity_handle().execute(
        2,
        move |_| {
            let _ = done.send(());
        },
        None
    ));
    ready.recv_timeout(Duration::from_secs(5)).unwrap();
    let simulation = world.mobs.clone();
    let live = world.live.clone();
    let ground = world.ground.clone();
    let (credited, seed) = world.call(CENTER, move |chunks| -> io::Result<_> {
        let sim = simulation.get().unwrap();
        let ground = ground.get().unwrap();
        let mut victim = sim.spawn(Kind::Skeleton, pos, false)?;
        victim.health = 1.;
        shot.hit = Some(Contact::Entity(victim.id));
        sim.state.lock().unwrap().insert(victim);
        sim.finish_arrow(
            chunks,
            &live,
            ground,
            &mut shot,
            uuid,
            &mut Vec::new(),
            |_, _, _| Ok(None),
        )?;

        let mut wolf = sim.spawn(Kind::Wolf, [40., 64., 40.5], false)?;
        wolf.wolf.owner = Some(uuid);
        let mut victim = sim.spawn(Kind::Skeleton, pos, false)?;
        victim.health = 1.;
        let strike = crate::mobs::Strike {
            kind: wolf.kind,
            dimensions: wolf.dimensions(),
            damage: 4.,
            target: victim.id,
            source: wolf.id,
            uuid: wolf.uuid,
            pose: wolf.pose,
            health: wolf.health,
            burning: false,
            armed: false,
            trial_knockback: false,
            baby_zombie: false,
        };
        let mut next = HashMap::from([(CENTER, vec![wolf, victim])]);
        let mut deaths = Vec::new();
        let block = |_, _, _| sim.registry.default_block_state("minecraft:air");
        let pack = wolf::Pack::new(sim, chunks, &live, &block, &[], &[]);
        pack.resolve(&mut next, &mut vec![strike], &mut deaths, &mut Vec::new())?;
        assert_eq!(deaths.len(), 1);
        sim.loot(chunks, ground, &mut deaths)?;

        let mut melee = sim.spawn(Kind::Skeleton, pos, false)?;
        assert!(sim.player_damage(&mut melee, 100., [0.; 2], owner));
        melee.credit_player_hit(uuid);
        sim.loot(chunks, ground, [&mut melee])?;

        let mut target = sim.spawn(Kind::Skeleton, pos, false)?;
        let id = target.id;
        sim.state.lock().unwrap().insert(target.clone());
        let (cell, index, _) = sim.target(chunks, CENTER, id, pos, 2.).unwrap();
        let sequence = target.damage_sequence;
        assert!(sim.player_damage(&mut target, 1., [0.; 2], owner));
        sim.commit_impacts(
            chunks,
            Some(ground),
            Some(uuid),
            vec![Impact {
                pos: cell,
                index,
                mob: target,
                sequence,
            }],
        )?;
        let (_, _, mut target) = sim.target(chunks, CENTER, id, pos, 2.).unwrap();
        for _ in 0..99 {
            target.advance_damage();
        }
        assert_eq!(target.kill_credit, Some((uuid, 1)));
        let mut expired = target.clone();
        expired.advance_damage();
        assert_eq!(expired.kill_credit, None);
        for mob in [&mut target, &mut expired] {
            assert!(mob.command_damage(&sim.registry, 40., "minecraft:fall", None, None));
            assert_eq!(mob.attacker, None);
            sim.loot(chunks, ground, [mob])?;
        }
        // Constant providers and one entry per pool take no random draws.
        // This roll lies strictly between the ordinary and Looting III cutoffs.
        let seed = (0..10000)
            .find(|&s| (0.085..0.115).contains(&XoroshiroRandomSource::new(s).next_float()))
            .unwrap();
        let (boosted, _) = sim.death_rewards(&target, &mut XoroshiroRandomSource::new(seed))?;
        assert_eq!(count(&boosted, "minecraft:bow"), 1);
        let mut victim = sim.spawn(Kind::Skeleton, pos, false)?;
        victim.health = 1.;
        sim.state.lock().unwrap().insert(victim);
        let source = crate::play::TntSource {
            minecart: false,
            id: 801,
            uuid: [8; 16],
            pose: EntityPose {
                pos,
                ..Default::default()
            },
            fuse: 0,
            radius: 2.,
            player: owner,
        };
        sim.damaging_blast(
            chunks,
            &live,
            ground,
            pos,
            crate::play::world::farming::blast::BlastSource::Tnt {
                source,
                owner: Some(uuid),
                radius: 2.,
                fire: false,
                visual: false,
                used_portal: false,
            },
            0,
        )?;
        Ok((target, seed))
    })??;
    for (cause, projectile, item) in [
        ("minecraft:arrow", Some(800), "minecraft:diamond"),
        ("minecraft:mob_attack", None, "minecraft:emerald"),
        ("minecraft:player_attack", None, "minecraft:apple"),
        ("minecraft:fall", None, "minecraft:gold_ingot"),
    ] {
        let (damage, source, items, xp) = events.try_recv().unwrap();
        assert_eq!((damage, source), (cause, projectile));
        assert_eq!(count(&items, item), 12, "{cause} {items:?}");
        assert!(xp > 0);
    }
    let (damage, _, items, xp) = events.try_recv().unwrap();
    assert_eq!(damage, "minecraft:fall");
    assert!(items.is_empty());
    assert_eq!(xp, 0);
    let (damage, source, items, _) = events.try_recv().unwrap();
    assert_eq!((damage, source), ("minecraft:player_explosion", Some(801)));
    assert_eq!(count(&items, "minecraft:iron_ingot"), 12);
    stage(Item::new("minecraft:bow", 1)?);
    let sim = world.mobs.get().unwrap();
    let (plain, _) = sim.death_rewards(&credited, &mut XoroshiroRandomSource::new(seed))?;
    assert_eq!(count(&plain, "minecraft:bow"), 0);
    assert_eq!(count(&plain, "minecraft:gold_ingot"), 3);
    drop(slot);
    executor.shutdown().unwrap();
    Ok(())
}
