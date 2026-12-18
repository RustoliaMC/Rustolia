//! SpawnEggItemBehavior and the armor stand branch of DispenseItemBehavior.
//! Nothing becomes visible until the dispenser inventory has committed.
use super::*;
use crate::mobs::SpawnOrigin;
use crate::player_data::Item;
use crate::random::RandomSource;

mod equipment;

impl Simulation {
    // Share finalized equipment, variants and supported component handling
    // with the player egg and command paths.
    pub(super) fn prepare_summon(
        &self,
        kind: Kind,
        pos: [f64; 3],
        spawn_biome: Option<String>,
        wool_color: u8,
        custom: Option<String>,
    ) -> io::Result<Mob> {
        let mut mob = self.spawn(kind, pos, false)?;
        if let Some(cube) = &mut mob.sulfur_cube {
            cube.size = 2;
            mob.health = mob.max_health();
        }
        if kind == Kind::Parrot {
            farming::precipitation::with_level_random(|level| {
                mob.finalize_parrot(level);
                Ok(())
            })?;
        }
        if kind.nether() {
            farming::precipitation::with_level_random(|random| mob.finalize_nether(false, random))?;
        }
        if kind.finalize_equipment() {
            farming::precipitation::with_level_random(|random| {
                self.equip(&mut mob, random, None);
                Ok(())
            })?;
        }
        if kind.camel() {
            mob.camel.stand_at(self.clock.game_time());
        } else if kind.horse_family() {
            farming::precipitation::with_level_random(|level| Ok(mob.roll_horse(level, None)))?;
        }
        if kind == Kind::Cat {
            let full_moon = self.clock.moon().1 >= 0.9;
            farming::precipitation::with_level_random(|level| {
                mob.cat.initialize(level, full_moon);
                Ok(())
            })?;
        }
        if let Some(biome) = spawn_biome {
            if kind == Kind::ZombieNautilus {
                mob.nautilus.variant = u8::from(biome == "minecraft:warm_ocean");
            } else if matches!(kind, Kind::Villager | Kind::ZombieVillager) {
                mob.villager.biome = crate::mobs::Villager::for_biome(&biome);
            } else if kind.wild_group() {
                farming::precipitation::with_level_random(|level| {
                    Ok(mob.finalize_wild(&biome, None, level))
                })?;
            } else if let Some(frog) = &mut mob.frog {
                farming::precipitation::with_level_random(|level| {
                    frog.initialize(&biome, level);
                    Ok(())
                })?;
            } else {
                farming::precipitation::with_level_random(|level| {
                    Ok(mob.wolf.finalize(level, &biome, None))
                })?;
            }
        }
        mob.wool_color = wool_color;
        if custom.is_some() {
            mob.apply_custom_name(custom);
        }
        Ok(mob)
    }

    pub(in crate::play::world) fn dispensed_stand(
        &self,
        at: [i32; 3],
        face: usize,
        item: &Item,
    ) -> io::Result<Option<ArmorStand>> {
        if crate::menu::metadata(&self.registry, item).is_err()
            || (item.components().get(crate::anvil::CUSTOM_NAME).is_some()
                && item.custom_name().is_none())
        {
            return Ok(None);
        }
        let Ok(appearance) = item.stand_appearance() else {
            return Ok(None);
        };
        if !appearance.valid() {
            return Ok(None);
        }
        let [x, y, z] = at.map(f64::from);
        // EntityType.create draws a random yaw; the armor stand post-spawn
        // processor replaces that yaw with Direction.toYRot.
        farming::precipitation::with_level_random(|r| Ok(r.next_float()))?;
        let mut stand = ArmorStand::new(
            self.allocate()?,
            EntityPose {
                pos: [x + 0.5, y, z + 0.5],
                rotation: [[270., 270., 180., 0., 90., 270.][face], 0.],
                ..Default::default()
            },
        )?;
        stand.appearance = appearance;
        stand.name = item.custom_name();
        Ok(Some(stand))
    }

    pub(in crate::play::world) fn publish_dispensed_stand(&self, stand: ArmorStand) {
        self.stands
            .lock()
            .unwrap()
            .entry(stand.pose.chunk())
            .or_default()
            .push(stand);
    }

    // EntityType.getYOffset with movedUp=false clips a downward step
    // against this cell only. MobBucketItem also requests this alignment.
    pub(super) fn spawn_center(
        &self,
        data: &ChunkData,
        at @ [x, y, z]: [i32; 3],
        kind: Kind,
        align: bool,
    ) -> Option<[f64; 3]> {
        let mut pos = [x as f64 + 0.5, y as f64, z as f64 + 0.5];
        if align {
            let meta = self.registry.chunk_metadata(data.block(x, y, z)?)?;
            if meta.dynamic_shape {
                return None;
            }
            let boxes = meta
                .collision
                .iter()
                .map(|s| s.translated(at.map(f64::from)))
                .collect::<Vec<_>>();
            pos[1] += 1.;
            pos[1] += crate::physics::collide(kind.body(pos), [0., -1., 0.], &boxes)[1];
        }
        self.dimension
            .build_range()
            .contains(&(pos[1].floor() as i32))
            .then_some(pos)
    }

    pub(in crate::play::world) fn dispensed_egg(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        at: [i32; 3],
        face: usize,
        kind: Kind,
        item: &Item,
    ) -> io::Result<Option<Mob>> {
        let Ok(custom) = item.spawn_egg_name() else {
            return Ok(None);
        };
        if !self.allowed(kind)
            || self
                .registry
                .id("minecraft:entity_type", kind.id())
                .is_none()
        {
            return Ok(None);
        }
        let key = ChunkPos::new(at[0] >> 4, at[2] >> 4);
        let data = chunks[&key].chunk.read().unwrap().clone();
        let Some(pos) = self.spawn_center(&data, at, kind, face != 1) else {
            return Ok(None);
        };
        let mut mob = if kind.cube_size().is_some() {
            let mut slime = self.summon_cube(kind, pos, true)?;
            if custom.is_some() {
                slime.apply_custom_name(custom);
            }
            if !self.approve_slime(&slime, SlimeSpawnReason::DispenseEgg, || data) {
                return Ok(None);
            }
            slime
        } else {
            // Never generate a missing edge biome during block ticks.
            let mut biome = None;
            let mut wool = 0;
            if matches!(
                kind,
                Kind::Wolf
                    | Kind::Frog
                    | Kind::Rabbit
                    | Kind::Fox
                    | Kind::Panda
                    | Kind::Ocelot
                    | Kind::PolarBear
                    | Kind::Armadillo
                    | Kind::Goat
                    | Kind::Villager
                    | Kind::ZombieVillager
                    | Kind::ZombieNautilus
                    | Kind::Sheep
            ) {
                let cell @ [bx, by, bz] = self.biomes.zoomed_cell(pos.map(|d| d.floor() as i32));
                let key = ChunkPos::new(bx >> 4, bz >> 4);
                let Some(loaded) = chunks.get(&key).filter(|_| live.owns(key)) else {
                    return Ok(None);
                };
                let chunk = loaded.chunk.read().unwrap().clone();
                let Some(value) = chunk.biome(bx, by, bz) else {
                    return Ok(None);
                };
                if kind == Kind::Sheep {
                    wool = self.sheep_color(cell, Some(&chunk), None, &mut reward_random()?)?;
                } else {
                    biome = Some(value.to_string_lossy().to_string());
                }
            }
            let mut mob = self.prepare_summon(kind, pos, biome, wool, custom)?;
            self.egg_spawn(&mut mob)?;
            if !self.approve_creature(&mob, events::CreatureSpawnReason::DispenseEgg, || data) {
                return Ok(None);
            }
            mob
        };
        mob.spawn_origin = Some(SpawnOrigin::DispenseEgg);
        Ok(Some(mob))
    }

    pub(in crate::play::world) fn publish_dispensed_mob(
        &self,
        chunks: &Chunks,
        mut mob: Mob,
    ) -> io::Result<()> {
        self.play_ambient(&mut mob);
        let key = mob.pose.chunk();
        farming::precipitation::with_level_random(|random| {
            self.insert_spawn(mob, || chunks[&key].chunk.read().unwrap().clone(), random)
        })?;
        Ok(())
    }
}
