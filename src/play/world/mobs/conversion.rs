//! ConversionTracker and single-entity villager conversions.
use super::*;

#[cfg(test)]
mod comparison;

impl Mob {
    pub(super) fn conversion_due(&mut self) -> bool {
        let Some(spec) = self.kind.conversion() else {
            return false;
        };
        if self.health <= 0. {
            return false;
        }
        if !self.afflicted() {
            self.affliction_time = -1;
            self.conversion_time = None;
        } else if let Some(remaining) = &mut self.conversion_time {
            // Conversion happens after decrementing zero. Paper restores the
            // full countdown on failure; accepted conversions discard this mob.
            if *remaining == 0 {
                *remaining = 300;
                return true;
            }
            *remaining -= 1;
        } else {
            self.affliction_time += 1;
            if self.affliction_time >= spec.threshold {
                self.conversion_time = Some(300);
            }
        }
        false
    }
}

impl Simulation {
    /// True retires the original. Publish both changes with the normal
    /// owner snapshot so no viewer can see duplicate occupants.
    pub(super) fn convert_mob(
        &self,
        mob: &Mob,
        chunks: &Chunks,
        next: &mut HashMap<ChunkPos, Vec<Mob>>,
    ) -> io::Result<bool> {
        self.convert_at(mob, chunks, next, mob.pose.pos)
    }

    pub(super) fn convert_at(
        &self,
        mob: &Mob,
        chunks: &Chunks,
        next: &mut HashMap<ChunkPos, Vec<Mob>>,
        origin: [f64; 3],
    ) -> io::Result<bool> {
        let key = mob.pose.chunk();
        let Some(loaded) = chunks.get(&key).filter(|c| c.editable && !c.copied) else {
            return Ok(false);
        };
        // ConversionType.SINGLE transfers position, motion, ground state,
        // hurt animation and effects. The new type starts with full health.
        let (kind, reason, sound) = match mob.kind {
            Kind::Tadpole => (Kind::Frog, ConversionReason::Metamorphosis, 0),
            Kind::Skeleton => (Kind::Stray, ConversionReason::Frozen, 1048),
            Kind::Zombie => (Kind::Drowned, ConversionReason::Drowned, 1040),
            Kind::Husk => (Kind::Zombie, ConversionReason::Drowned, 1041),
            Kind::ZombieVillager => (Kind::Villager, ConversionReason::Cured, 1027),
            Kind::Villager => (Kind::ZombieVillager, ConversionReason::Infection, 1026),
            Kind::Piglin | Kind::PiglinBrute => {
                (Kind::ZombifiedPiglin, ConversionReason::PiglinZombified, 0)
            }
            Kind::Hoglin => (Kind::Zoglin, ConversionReason::PiglinZombified, 0),
            _ => return Ok(false),
        };
        let mut converted = self.spawn_at(kind, mob.pose, mob.persistent)?;
        converted.fall_distance = mob.fall_distance;
        if !matches!(kind, Kind::Villager | Kind::ZombieVillager) {
            converted.gear = mob.gear;
            if matches!(kind, Kind::Stray | Kind::Drowned | Kind::Zombie) {
                converted.plugin_equipment = mob.plugin_equipment.clone();
                converted.can_pick_up = mob.can_pick_up;
            }
            converted.baby_zombie = mob.baby_zombie;
        }
        converted.hurt_ticks = mob.hurt_ticks;
        converted.brain.body_yaw = mob.brain.body_yaw;
        if kind == Kind::Stray {
            converted.brain.bow.unarmed = mob.brain.bow.unarmed;
        }
        converted.effects = mob.effects.clone();
        converted.custom_name = mob.custom_name.clone();
        converted.name_visible = mob.name_visible;
        converted.no_ai = mob.no_ai;
        converted.no_gravity = mob.no_gravity;
        converted.invulnerable = mob.invulnerable;
        converted.silent = mob.silent;
        if kind == Kind::ZombifiedPiglin {
            converted.baby_zombie = mob.baby();
            converted.plugin_equipment = mob.plugin_equipment.clone();
            converted.brain.piglin.spear = mob
                .main_hand()
                .is_some_and(|it| it.id == "minecraft:golden_spear");
            converted.nether = Some(Box::new(crate::mobs::Nether {
                weapon: mob.main_hand(),
                ..Default::default()
            }));
        } else if kind == Kind::Zoglin {
            converted.nether.as_mut().unwrap().baby = mob.baby();
        }
        if matches!(kind, Kind::Zoglin | Kind::ZombifiedPiglin) {
            self.conversion_buff(chunks, &mut converted, crate::effects::Kind::Nausea, 200)?;
        }
        if let Some(frog) = &mut converted.frog {
            let [x, y, z] = self
                .biomes
                .zoomed_cell(mob.pose.pos.map(|v| v.floor() as i32));
            let biome = chunks
                .get(&ChunkPos::new(x >> 4, z >> 4))
                .and_then(|c| {
                    c.chunk
                        .read()
                        .unwrap()
                        .biome(x, y, z)
                        .map(|b| b.to_string_lossy())
                })
                .unwrap_or_else(|| "minecraft:plains".to_owned());
            farming::precipitation::with_level_random(|level| {
                frog.initialize(&biome, level);
                Ok(())
            })?;
            converted.persistent = true;
            converted.spawn_origin = Some(crate::mobs::SpawnOrigin::Metamorphosis);
        }
        if kind == Kind::Villager {
            self.finish_cure(chunks, mob, &mut converted)?;
        } else if kind == Kind::ZombieVillager {
            converted.villager.inherit(&mob.villager);
            farming::precipitation::with_level_random(|level| {
                self.equip(&mut converted, level, Some(false));
                Ok(())
            })?;
            converted.baby_zombie = mob.baby();
        }
        let approve = |stage| {
            let Some(listener) = &self.conversion_events else {
                return true;
            };
            let Some(owner) = self.owner.upgrade().filter(|owner| owner.owns(key)) else {
                return false;
            };
            let hit = |actor: &Mob| HitMob {
                uuid: actor.uuid,
                kind: actor.kind.id(),
                pose: actor.pose,
                health: actor.health,
            };
            let chunk = loaded.chunk.read().unwrap().clone();
            listener(ConversionEvent {
                stage,
                reason,
                original_id: mob.id,
                original: hit(mob),
                converted_id: converted.id,
                converted: hit(&converted),
                chunk,
                owner,
            })
        };
        // ConversionTracker finalizes the candidate before either event.
        let at = origin.map(|c| c.floor() as i32);
        if matches!(kind, Kind::Zoglin | Kind::ZombifiedPiglin) {
            let cue = match mob.kind {
                Kind::Hoglin => "minecraft:entity.hoglin.converted_to_zombified",
                Kind::PiglinBrute => "minecraft:entity.piglin_brute.converted_to_zombified",
                _ => "minecraft:entity.piglin.converted_to_zombified",
            };
            if !mob.silent {
                self.play_sound(cue, 5, mob.pose.pos, 1., 1.);
            }
        } else if kind == Kind::Frog {
            self.play_sound(
                "minecraft:entity.tadpole.grow_up",
                6,
                mob.pose.pos,
                0.15,
                1.,
            );
        } else if let Some(cell) = chunks.get(&ChunkPos::new(at[0] >> 4, at[2] >> 4)) {
            cell.effects.level_event(at, sound);
        }
        if !approve(ConversionStage::Transform) {
            return Ok(false);
        }
        if approve(ConversionStage::Spawn) {
            // ConversionType.SINGLE transfers the seat. The optional Canvas
            // cure fix makes a baby villager leave the chicken instead.
            if let Some(mount) = mob.brain.mob_mount
                && !(self
                    .reload
                    .get(self.vanilla_fixes.mc200418, |s| s.vanilla_fixes.mc200418)
                    && kind == Kind::Villager
                    && converted.baby())
            {
                converted.brain.mob_mount = Some(mount);
                converted.brain.previous_rider_id = Some(mob.id);
            }
            next.entry(key).or_default().push(converted);
        }
        Ok(true)
    }
}

#[test]
fn skeleton_freezing_countdown_reset_and_saved_fields() -> io::Result<()> {
    use crate::nbt::Tag;
    let mut mob = Mob::new(1, Kind::Skeleton, EntityPose::default(), false)?;
    let mut older = mob.save();
    older.remove("FreezingTime");
    older.remove("StrayConversionTime");
    let old = Mob::load(2, &older)?;
    assert_eq!((old.affliction_time, old.conversion_time), (0, None));
    assert!(!mob.conversion_due()); // Initial dry contact
    assert_eq!(mob.affliction_time, -1);
    mob.brain.in_powder_snow = true;
    for tick in 1..=441 {
        assert!(!mob.conversion_due());
        match tick {
            1 => assert_eq!(mob.affliction_time, 0),
            140 => assert_eq!((mob.affliction_time, mob.conversion_time), (139, None)),
            141 => assert_eq!((mob.affliction_time, mob.conversion_time), (140, Some(300))),
            440 => assert_eq!(mob.conversion_time, Some(1)),
            441 => assert_eq!(mob.conversion_time, Some(0)),
            _ => {}
        }
    }
    let mut tag = mob.save();
    assert_eq!(tag.get("FreezingTime"), Some(&Tag::Int(140)));
    assert_eq!(tag.get("StrayConversionTime"), Some(&Tag::Int(0)));
    let mut saved = Mob::load(2, &tag)?;
    assert_eq!(
        (saved.affliction_time, saved.conversion_time),
        (140, Some(0))
    );
    // Entity.isInPowderSnow is not in the checkpoint. The first tracker
    // tick sees no contact until the next inside-block scan.
    assert!(!saved.conversion_due());
    assert_eq!((saved.affliction_time, saved.conversion_time), (-1, None));
    assert!(mob.conversion_due());
    assert_eq!(mob.conversion_time, Some(300));
    mob.brain.in_powder_snow = false;
    assert!(!mob.conversion_due());
    assert_eq!((mob.affliction_time, mob.conversion_time), (-1, None));
    tag.insert("StrayConversionTime", Tag::Int(-2));
    assert!(Mob::load(3, &tag).is_err());
    tag.insert("StrayConversionTime", Tag::Int(0));
    tag.insert("id", Tag::String("minecraft:stray".into()));
    let stray = Mob::load(3, &tag)?;
    assert_eq!((stray.affliction_time, stray.conversion_time), (0, None));
    let saved = stray.save();
    for key in ["FreezingTime", "StrayConversionTime"] {
        assert_eq!(saved.get(key), tag.get(key));
    }
    Ok(())
}

#[test]
fn zombie_drowning_countdown_matches_java_water_timer() -> io::Result<()> {
    use crate::nbt::Tag;
    // Zombie and Husk share the drowned timer: 600 ticks with the eyes
    // submerged to begin, then a 300-tick conversion. `conversion_due`
    // returns true once the countdown finishes a zero tick.
    let mut mob = Mob::new(1, Kind::Zombie, EntityPose::default(), false)?;
    assert_eq!(mob.kind.conversion().unwrap().threshold, 600);
    assert_eq!((mob.affliction_time, mob.conversion_time), (0, None));
    // Dry contact: the tracker resets because the mob is not afflicted.
    assert!(!mob.conversion_due());
    assert_eq!((mob.affliction_time, mob.conversion_time), (-1, None));
    mob.brain.eyes_in_water = true;
    for tick in 1..=901 {
        assert!(!mob.conversion_due());
        match tick {
            1 => assert_eq!((mob.affliction_time, mob.conversion_time), (0, None)),
            600 => assert_eq!((mob.affliction_time, mob.conversion_time), (599, None)),
            601 => assert_eq!((mob.affliction_time, mob.conversion_time), (600, Some(300))),
            900 => assert_eq!(mob.conversion_time, Some(1)),
            901 => assert_eq!(mob.conversion_time, Some(0)),
            _ => {}
        }
    }
    // The countdown completes on the tick after it reaches zero; Paper
    // restores the full countdown so a rejected conversion can retry.
    assert!(mob.conversion_due());
    assert_eq!(mob.conversion_time, Some(300));
    // Leaving the water clears both counters on the next tracker tick.
    mob.brain.eyes_in_water = false;
    assert!(!mob.conversion_due());
    assert_eq!((mob.affliction_time, mob.conversion_time), (-1, None));
    // A Husk uses the identical timer and saved-field names.
    let mut husk = Mob::new(2, Kind::Husk, EntityPose::default(), false)?;
    husk.brain.eyes_in_water = true;
    for _ in 1..=600 {
        husk.conversion_due();
    }
    assert_eq!(
        (husk.affliction_time, husk.conversion_time),
        (600, Some(300))
    );
    let tag = husk.save();
    assert_eq!(tag.get("InWaterTime"), Some(&Tag::Int(600)));
    assert_eq!(tag.get("DrownedConversionTime"), Some(&Tag::Int(300)));
    // A dead mob never advances the tracker.
    let mut drowned = Mob::new(3, Kind::Zombie, EntityPose::default(), false)?;
    drowned.brain.eyes_in_water = true;
    drowned.health = 0.;
    assert!(!drowned.conversion_due());
    assert_eq!(
        (drowned.affliction_time, drowned.conversion_time),
        (0, None)
    );
    Ok(())
}

#[test]
fn converted_stray_uses_player_only_slowness_pool() -> io::Result<()> {
    let mut mob = Mob::new(1, Kind::Stray, EntityPose::default(), true)?;
    // Freeze conversion preserves the skeleton's equipment. Use an
    // unequipped Stray to isolate its base XP and mob loot pools.
    mob.brain.bow.unarmed = true;
    let restored = Mob::load(2, &mob.save())?;
    assert_eq!(restored.kind, Kind::Stray);
    assert_eq!(restored.uuid, mob.uuid);
    assert!(restored.main_hand().is_none());
    let mut random = crate::random::XoroshiroRandomSource::new(0);
    for player in [false, true] {
        let mut tipped = 0;
        for _ in 0..32 {
            let (drops, xp) = restored.death_drops(
                &mut random,
                crate::mobs::LootCredit {
                    player_kill: player,
                    ..Default::default()
                },
                None,
            )?;
            assert_eq!(xp, if player { 5 } else { 0 });
            for item in drops {
                if item.id == "minecraft:tipped_arrow" {
                    assert_eq!(item.potion().as_deref(), Some("minecraft:slowness"));
                    assert_eq!(item.count, 1);
                    assert!(crate::menu::supported(&item));
                    tipped += 1;
                } else {
                    assert!(matches!(
                        item.id.as_str(),
                        "minecraft:arrow" | "minecraft:bone"
                    ));
                }
            }
        }
        assert_eq!(tipped > 0, player);
    }
    Ok(())
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn skeleton_and_husk_conversion_replaces_identity_and_respects_both_vetoes() -> io::Result<()> {
    use ConversionStage::{Spawn, Transform};
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), TickRate::new(40.).unwrap())?;
    world.registry = Some(registry.clone());
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(dir.path(), &registry, &world, None)?);
    let (send, events) = mpsc::channel();
    let settings = PlaySettings {
        conversion_events: Some(Arc::new(move |event| {
            assert!(event.owner.owns(event.chunk.pos()));
            assert_eq!(event.chunk.pos(), event.original.pose.chunk());
            assert_ne!(event.original_id, event.converted_id);
            assert_ne!(event.original.uuid, event.converted.uuid);
            let (reason, from, to) = if event.original.pose.pos[0] >= 45. {
                (
                    ConversionReason::Drowned,
                    "minecraft:husk",
                    "minecraft:zombie",
                )
            } else {
                (
                    ConversionReason::Frozen,
                    "minecraft:skeleton",
                    "minecraft:stray",
                )
            };
            assert_eq!(
                (event.reason, event.original.kind, event.converted.kind),
                (reason, from, to)
            );
            assert_eq!((event.original.health, event.converted.health), (4., 20.));
            assert_eq!(event.original.pose, event.converted.pose);
            let x = event.original.pose.pos[0] as i32;
            send.send((x, event.stage, event.converted_id)).unwrap();
            !matches!((x, event.stage), (39, Transform) | (41, Spawn))
        })),
        ..Default::default()
    };
    let roster = Roster::default();
    world.install_mobs(dir.path(), registry, roster.entities(), &settings, false)?;
    let (view, _) = world.watch(CENTER)?;
    for x in [39, 41, 43] {
        assert!(world.set_block(&view, [x, 64, 40], BlockState::new("minecraft:powder_snow"))?);
    }
    // Only the eyes are in water. Zombie.tick reads that contact before
    // deciding whether the countdown can complete on this tick.
    let water = BlockState::new("minecraft:water").with_property("level", "0");
    assert!(world.set_block(&view, [45, 65, 40], water)?);
    let simulation = world.mobs.clone();
    let ids = world.call(CENTER, move |_| -> io::Result<_> {
        let sim = simulation.get().unwrap();
        let mut ids = Vec::new();
        let mut state = sim.state.lock().unwrap();
        for x in [39.5, 41.5, 43.5] {
            let mut mob = sim.spawn(Kind::Skeleton, [x, 64., 40.5], true)?;
            mob.health = 4.;
            mob.brain.in_powder_snow = true;
            mob.affliction_time = 140;
            mob.conversion_time = Some(0);
            ids.push(mob.id);
            state.insert(mob);
        }
        let mut husk = sim.spawn(Kind::Husk, [45.5, 64., 40.5], true)?;
        assert!(!husk.daylight_check(6000));
        husk.health = 4.;
        husk.affliction_time = 600;
        husk.conversion_time = Some(0);
        ids.push(husk.id);
        state.insert(husk);
        Ok(ids)
    })??;
    let mut results = Vec::new();
    for _ in 0..7 {
        results.push(events.recv_timeout(Duration::from_secs(3)).unwrap());
    }
    results.sort_by_key(|e| e.0);
    assert_eq!(
        results.iter().map(|e| (e.0, e.1)).collect::<Vec<_>>(),
        [
            (39, Transform),
            (41, Transform),
            (41, Spawn),
            (43, Transform),
            (43, Spawn),
            (45, Transform),
            (45, Spawn)
        ]
    );
    assert_eq!(results[1].2, results[2].2);
    assert_eq!(results[3].2, results[4].2);
    world.call(CENTER, |_| ())?;
    let groups = world.mob_snapshot(CENTER);
    let all = groups
        .iter()
        .flat_map(|group| group.iter())
        .collect::<Vec<_>>();
    assert_eq!(all.len(), 3);
    assert_eq!(results[5].2, results[6].2);
    assert!(
        all.iter()
            .any(|m| m.id == results[6].2 && m.kind == Kind::Zombie && m.persistent)
    );
    assert!(
        all.iter()
            .any(|m| m.id == ids[0] && m.kind == Kind::Skeleton && m.conversion_time.is_some())
    );
    assert!(
        all.iter()
            .any(|m| m.id == results[4].2 && m.kind == Kind::Stray && m.persistent)
    );
    assert!(ids.iter().all(|id| world.removed_mob(*id).is_none()));
    executor.shutdown().unwrap();
    Ok(())
}
