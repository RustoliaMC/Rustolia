//! ConversionTracker and single-entity villager conversions.
use super::*;

#[cfg(test)]
mod comparison;

impl Mob {
    pub(super) fn conversion_due(&mut self) -> bool {
        if self.health <= 0. || self.no_ai {
            return false;
        }
        let Some(spec) = self.kind.conversion() else {
            return false;
        };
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

#[test]
fn no_ai_preserves_environmental_conversion_progress() -> io::Result<()> {
    for kind in [Kind::Zombie, Kind::Husk, Kind::Skeleton] {
        let mut mob = Mob::new(1, kind, EntityPose::default(), false)?;
        let threshold = kind.conversion().unwrap().threshold;
        let contact = |mob: &mut Mob, active| {
            mob.brain.eyes_in_water = active;
            mob.brain.in_powder_snow = active;
        };
        contact(&mut mob, true);
        mob.affliction_time = threshold - 1;
        mob.no_ai = true;
        assert!(!mob.conversion_due());
        assert_eq!(
            (mob.affliction_time, mob.conversion_time),
            (threshold - 1, None)
        );

        mob.no_ai = false;
        assert!(!mob.conversion_due());
        assert_eq!(mob.conversion_time, Some(300));
        mob.conversion_time = Some(1);
        mob.no_ai = true;
        assert!(!mob.conversion_due());
        contact(&mut mob, false);
        assert!(!mob.conversion_due());
        assert_eq!(
            (mob.affliction_time, mob.conversion_time),
            (threshold, Some(1))
        );

        contact(&mut mob, true);
        mob.no_ai = false;
        assert!(!mob.conversion_due());
        assert_eq!(mob.conversion_time, Some(0));
        assert!(mob.conversion_due());

        mob.no_ai = true;
        contact(&mut mob, false);
        assert!(!mob.conversion_due());
        mob.no_ai = false;
        assert!(!mob.conversion_due());
        assert_eq!((mob.affliction_time, mob.conversion_time), (-1, None));
    }
    Ok(())
}

impl Mob {
    pub(super) fn transfer_single_conversion(
        &self,
        converted: &mut Mob,
        keep_equipment: bool,
        preserve_pickup: bool,
    ) {
        converted.fall_distance = self.fall_distance;
        converted.hurt_ticks = self.hurt_ticks;
        converted.damage_cooldown = self.damage_cooldown;
        converted.last_damage = self.last_damage;
        converted.kill_credit = self.kill_credit;
        converted.brain.body_yaw = self.brain.body_yaw;
        converted.effects = self.effects.clone();
        converted.custom_name = self.custom_name.clone();
        converted.custom_name_component = self.custom_name_component.clone();
        converted.name_visible = self.name_visible;
        converted.no_ai = self.no_ai;
        converted.no_gravity = self.no_gravity;
        converted.invulnerable = self.invulnerable;
        converted.silent = self.silent;
        converted.fire_ticks = self.fire_ticks;
        converted.portal_cooldown = self.portal_cooldown;
        converted.scoreboard_tags = self.scoreboard_tags.clone();
        converted.extra_nbt = self
            .extra_nbt
            .as_deref()
            .and_then(|saved| saved.conversion_data())
            .map(Arc::new);
        converted.leash = self.leash.filter(|link| link.holder.is_some());
        converted.gear.left = self.gear.left;
        if keep_equipment {
            converted.gear = self.gear;
            converted.plugin_equipment = self.plugin_equipment.clone();
            converted.drop_chances = self.drop_chances.clone();
            converted.protectors = self.protectors.clone();
            converted.baby_zombie = self.baby_zombie;
        }
        if preserve_pickup {
            converted.can_pick_up = self.can_pick_up;
        }
        if converted.kind == Kind::Stray {
            converted.brain.bow.unarmed = self.brain.bow.unarmed;
        }
        converted.brain.conversion_source = Some((self.id, self.uuid));
        converted.brain.cart = self.brain.cart;
        converted.brain.mob_mount = self.brain.mob_mount;
        converted.brain.previous_rider_id = self.brain.mob_mount.map(|_| self.id);
        converted.set_mob_passenger(self.mob_passenger().or(self.camel.rear_mob));
    }
}

// The first passenger retains its identity. Match pre-conversion IDs so
// nested mounts and riders can both convert during the same owner tick.
pub(super) fn rebind_passengers(next: &mut HashMap<ChunkPos, Vec<Mob>>) {
    let mounts: HashMap<_, _> = next
        .values()
        .flatten()
        .filter_map(|mob| {
            let (old, _) = mob.brain.conversion_source?;
            Some((old, (mob.id, mob.mob_passenger())))
        })
        .collect();
    if mounts.is_empty() {
        return;
    }
    for rider in next.values_mut().flatten() {
        if let Some((mount, first)) = rider.brain.mob_mount.and_then(|id| mounts.get(&id)) {
            let previous = rider.brain.previous_rider_id.unwrap_or(rider.id);
            if *first == Some(previous) {
                rider.brain.mob_mount = Some(*mount);
                rider.brain.boarding_cooldown = 0;
            }
        }
    }
}

impl Simulation {
    pub(super) fn rebind_conversion_vehicles(&self, next: &mut HashMap<ChunkPos, Vec<Mob>>) {
        for mob in next.values_mut().flatten() {
            let Some(old) = mob.brain.conversion_source.take() else {
                continue;
            };
            let Some(vehicle) = mob.brain.cart else {
                continue;
            };
            let key = mob.pose.chunk();
            let neighbors = || {
                (-1..=1).flat_map(move |dz| {
                    (-1..=1).map(move |dx| ChunkPos::new(key.x + dx, key.z + dz))
                })
            };
            let boat_seat = {
                let mut boats = self.boats.lock().unwrap();
                neighbors().any(|key| {
                    boats.get_mut(&key).is_some_and(|group| {
                        group.iter_mut().any(|boat| {
                            boat.id == vehicle && boat.replace_conversion_rider(old, mob)
                        })
                    })
                })
            };
            if boat_seat {
                continue;
            }

            let seat = Some(old);
            let replacement = Some((mob.id, mob.uuid));
            let mut stands = self.stands.lock().unwrap();
            let stand_seat = neighbors().any(|key| {
                let Some(group) = stands.get_mut(&key) else {
                    return false;
                };
                let Some(stand) = group.iter_mut().find(|stand| {
                    stand.id == vehicle && stand.health > 0. && stand.java_nbt.rider == seat
                }) else {
                    return false;
                };
                stand.java_nbt.rider = replacement;
                true
            });
            if stand_seat {
                continue;
            }
            drop(stands);
            if let Some(painting) = self.paintings.lock().unwrap().get_mut(&vehicle)
                && painting.java_nbt.rider == seat
            {
                painting.java_nbt.rider = replacement;
                continue;
            }
            if let Some(frame) = self
                .frames
                .lock()
                .unwrap()
                .values_mut()
                .flatten()
                .find(|frame| frame.id == vehicle && frame.java_nbt.rider == seat)
            {
                frame.java_nbt.rider = replacement;
                continue;
            }
            mob.brain.cart = None;
            mob.brain.boarding_cooldown = 60;
        }
    }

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
        let Some(loaded) = chunks.get(&key).filter(|c| self.gameplay_editable(c)) else {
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
        mob.transfer_single_conversion(
            &mut converted,
            !matches!(kind, Kind::Frog | Kind::Villager | Kind::ZombieVillager),
            matches!(
                kind,
                Kind::Stray | Kind::Drowned | Kind::Zombie | Kind::ZombifiedPiglin
            ),
        );
        if kind == Kind::ZombifiedPiglin {
            converted.baby_zombie = mob.baby();
            converted.brain.piglin.spear = mob
                .main_hand()
                .is_some_and(|it| it.id == "minecraft:golden_spear");
            converted.nether = Some(Box::new(crate::mobs::Nether {
                weapon: mob.main_hand(),
                offhand: mob.offhand(),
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
            // Canvas can make a newly cured baby leave its chicken.
            if self
                .reload
                .get(self.vanilla_fixes.mc200418, |s| s.vanilla_fixes.mc200418)
                && kind == Kind::Villager
                && converted.baby()
            {
                converted.brain.mob_mount = None;
                converted.brain.previous_rider_id = None;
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

#[test]
fn zombification_transfers_resolved_leash_passenger_and_shared_state() -> io::Result<()> {
    alerts::ground_test(false, |sim, _, chunks, key, _| {
        let mut hoglin = sim.spawn(Kind::Hoglin, [40.5, 64., 40.5], false)?;
        let mut passenger = sim.spawn(Kind::Chicken, hoglin.pose.pos, false)?;
        hoglin.link_java_rider(&mut passenger, 0);
        passenger.brain.boarding_cooldown = 60;
        let rider = (passenger.id, passenger.uuid);
        hoglin.leash = Some(crate::mobs::Leash::new([52; 16], Some(17)));
        hoglin.portal_cooldown = 172;
        hoglin.damage_cooldown = 12;
        hoglin.kill_credit = Some(([53; 16], 44));
        let mut next = HashMap::from([(key, vec![passenger])]);
        assert!(sim.convert_mob(&hoglin, chunks, &mut next)?);
        rebind_passengers(&mut next);
        ravager::position_riders(&mut next);
        let group = &next[&key];
        let zoglin = group.iter().find(|mob| mob.kind == Kind::Zoglin).unwrap();
        let passenger = group.iter().find(|mob| mob.kind == Kind::Chicken).unwrap();
        assert_ne!(zoglin.id, hoglin.id);
        assert_ne!(zoglin.uuid, hoglin.uuid);
        assert_eq!(zoglin.leash_holder(), Some(17));
        assert_eq!(zoglin.portal_cooldown, 172);
        assert_eq!(zoglin.damage_cooldown, 12);
        assert_eq!(zoglin.kill_credit, hoglin.kill_credit);
        assert_eq!(zoglin.mob_passenger(), Some(rider.0));
        assert_eq!((passenger.id, passenger.uuid), rider);
        assert_eq!(passenger.brain.mob_mount, Some(zoglin.id));
        assert_eq!(passenger.brain.boarding_cooldown, 0);
        let restored = Mob::load(1, &zoglin.save())?;
        assert_eq!(restored.leash.unwrap().uuid, [52; 16]);
        assert_eq!(restored.portal_cooldown, 172);
        hoglin.leash.as_mut().unwrap().holder = None;
        let mut pending = HashMap::new();
        assert!(sim.convert_mob(&hoglin, chunks, &mut pending)?);
        assert!(pending[&key][0].leash.is_none());
        Ok(())
    })
}

#[test]
fn drowned_conversion_replaces_the_rear_boat_seat_and_keeps_equipment() -> io::Result<()> {
    alerts::ground_test(false, |sim, _, chunks, key, _| {
        let pos = [40.5, 64., 40.5];
        let mut zombie = sim.spawn(Kind::Zombie, pos, false)?;
        let mut other = sim.spawn(Kind::Chicken, pos, false)?;
        let mut boat = Boat::new(sim.allocate()?, [54; 16], "minecraft:oak_boat", zombie.pose);
        boat.link_java_rider(&mut other, 0);
        boat.link_java_rider(&mut zombie, 1);
        let vehicle = boat.id;
        sim.boats.lock().unwrap().insert(key, vec![boat]);
        let item = crate::player_data::Item::new("minecraft:diamond_sword", 1)?;
        zombie.acquired_gear(0, item.clone());
        let mut fields = zombie.save();
        fields.insert(
            "drop_chances",
            crate::nbt::Tag::Compound(
                [("mainhand", crate::nbt::Tag::Float(0.25f32.to_bits()))]
                    .into_iter()
                    .collect(),
            ),
        );
        // Retain the original runtime seat while importing a chance override.
        let mut restored = Mob::load(zombie.id, &fields)?;
        restored.brain.cart = Some(vehicle);
        restored.brain.eyes_in_water = true;
        restored.conversion_time = Some(0);
        assert!(restored.conversion_due());
        let mut next = HashMap::new();
        assert!(sim.convert_mob(&restored, chunks, &mut next)?);
        assert!(sim.has_cart_seat(key, vehicle, &zombie));
        sim.rebind_conversion_vehicles(&mut next);
        let drowned = &next[&key][0];
        assert_eq!(drowned.kind, Kind::Drowned);
        assert_eq!(drowned.equipped_item(0), Some(item));
        assert_eq!(drowned.drop_chance(0), Some(0.25));
        assert_eq!(drowned.brain.cart, Some(vehicle));
        assert!(!sim.has_cart_seat(key, vehicle, &zombie));
        assert!(sim.has_cart_seat(key, vehicle, drowned));
        let boats = sim.boats.lock().unwrap();
        assert_eq!(
            boats[&key][0]
                .mob_seats()
                .map(|seat| seat.0)
                .collect::<Vec<_>>(),
            [other.id, drowned.id]
        );
        Ok(())
    })
}
