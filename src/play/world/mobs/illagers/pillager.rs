//! RangedCrossbowAttackGoal and PatrollingMonster.LongDistancePatrolGoal.
//! All projectile and path decisions observe the owner's active terrain.
use super::*;
use crate::nbt::{Compound, Tag};
use crate::player_data::Item;

impl Mob {
    pub(in crate::play::world::mobs) fn save_inventory(&self, tag: &mut Compound) {
        if let Some(stacks) = &self.pillager_inventory {
            tag.insert(
                "Inventory",
                Tag::List(stacks.iter().map(|s| s.compound(None)).collect()),
            );
        }
    }

    pub(in crate::play::world::mobs) fn restore_inventory(
        &mut self,
        entries: &[Tag],
    ) -> io::Result<()> {
        if self.kind != Kind::Pillager || entries.len() > 5 {
            return Err(invalid("invalid pillager inventory size"));
        }
        let stacks = entries
            .iter()
            .map(|entry| {
                let Tag::Compound(stack) = entry else {
                    return Err(invalid("invalid pillager inventory stack"));
                };
                Item::parse(stack)
            })
            .collect::<io::Result<Vec<_>>>()?;
        self.pillager_inventory = (!stacks.is_empty()).then(|| stacks.into());
        Ok(())
    }
}

impl Goals<'_> {
    pub(super) fn pillager(
        &mut self,
        mob: &mut Mob,
        chunks: &Chunks,
        prey: Option<Target>,
    ) -> io::Result<Steering> {
        if let Some(steering) = self.avoid_creaking(mob) {
            return Ok(steering);
        }
        let equipped = mob
            .plugin_equipment_slot(0)
            .map_or_else(|| mob.hand_item(0), Option::as_ref)
            .filter(|item| item.id == "minecraft:crossbow");
        let quick_charge = equipped.map_or(mob.brain.raid_enchant, |item| {
            item.enchantment("quick_charge").min(3)
        });
        let preloaded = equipped.is_some_and(|item| {
            crate::item_behaviors_inventory::charged::read(item).is_ok_and(|ammo| !ammo.is_empty())
        });
        let mut random = mob.brain.rng();
        let Some(p) = mob.pillager.as_deref_mut() else {
            return Ok(IDLE);
        };
        p.cooldown = p.cooldown.saturating_sub(1);
        let Some(enemy) = prey.filter(|_| p.damage < 465) else {
            p.see_time = 0;
            p.charging = 0;
            p.redirect = 0;
            p.pace = 0.;
            mob.brain.pursuing = false;
            return self.patrol(mob, chunks);
        };
        mob.brain.pursuing = true;
        let visible = mob.brain.unseen_ticks == 0;
        if visible != (p.see_time > 0) {
            p.see_time = 0;
        }
        p.see_time = p.see_time.saturating_add(if visible { 1 } else { -1 });
        let chase = (distance(mob.pose.pos, enemy.pos) > 64. || p.see_time < 5) && p.delay == 0;
        let goal = if chase {
            p.redirect = p.redirect.saturating_sub(1);
            let refresh = p.redirect == 0 || p.waypoint.is_none();
            if refresh {
                p.redirect = (20 + random.next_bounded(21)) as u8;
                p.waypoint = Some(enemy.pos);
            }
            p.pace = if p.charging == 0 && !p.loaded {
                1.
            } else {
                0.5
            };
            // Only ask the pathfinder once per navigation request.
            refresh.then(|| (p.waypoint.unwrap(), eye(enemy)))
        } else {
            p.redirect = 0;
            p.waypoint = None;
            mob.brain.path.clear();
            mob.brain.target = None;
            None
        };
        let mut shoot = false;
        if preloaded {
            p.loaded = true;
            p.charging = 0;
        }
        if p.loaded {
            if p.delay > 0 {
                p.delay -= 1;
            } else if visible {
                shoot = true;
                p.loaded = false;
            }
        } else if p.charging == 0 {
            if !chase {
                p.charging = 1;
            }
        } else {
            // The first use tick is elapsed time zero.
            let elapsed = p.charging;
            p.charging += 1;
            let duration = 25 - quick_charge * 5;
            match elapsed {
                t if t == duration / 5 => self.sim.play_sound(
                    match quick_charge {
                        1 => "minecraft:item.crossbow.quick_charge_1",
                        2 => "minecraft:item.crossbow.quick_charge_2",
                        3 => "minecraft:item.crossbow.quick_charge_3",
                        _ => "minecraft:item.crossbow.loading_start",
                    },
                    7,
                    mob.pose.pos,
                    0.5,
                    1.,
                ),
                13 if quick_charge == 0 => self.sim.play_sound(
                    "minecraft:item.crossbow.loading_middle",
                    7,
                    mob.pose.pos,
                    0.5,
                    1.,
                ),
                t if t == duration => {
                    p.charging = 0;
                    p.loaded = true;
                    p.delay = (20 + random.next_bounded(20)) as u8;
                    let pitch =
                        1. / (self.sim.sound_seed.lock().unwrap().next_float() * 0.5 + 1.) + 0.2;
                    self.sim.play_sound(
                        "minecraft:item.crossbow.loading_end",
                        5,
                        mob.pose.pos,
                        1.,
                        pitch,
                    );
                }
                _ => {}
            }
        }
        mob.brain.random = random.state().seed;
        if shoot {
            self.sim
                .play_sound("minecraft:item.crossbow.shoot", 5, mob.pose.pos, 1., 1.);
            if self.sim.mob_projectile(chunks, self.live, mob, enemy)? {
                mob.pillager.as_deref_mut().unwrap().damage += 1;
            }
            mob.brain.no_action_time = 0;
        }
        let steering = mob.steer(&self.sim.registry, self.block, &[], goal);
        mob.face_player(enemy, false);
        Ok(steering)
    }

    fn height(&self, chunks: &Chunks, x: i32, z: i32) -> io::Result<Option<[i32; 3]>> {
        let key = ChunkPos::new(x >> 4, z >> 4);
        let Some(cell) = chunks.get(&key).filter(|_| self.live.owns(key)) else {
            return Ok(None);
        };
        let data = cell.chunk.read().unwrap().clone();
        let y = population::surface_without_leaves(&data, &self.sim.registry, x, z)?;
        Ok(Some([x, y, z]))
    }

    fn patrol(&mut self, mob: &mut Mob, chunks: &Chunks) -> io::Result<Steering> {
        let p = mob.pillager.as_deref_mut().unwrap();
        let Some(target) = p
            .target
            .filter(|_| p.patrolling && p.cooldown == 0 && mob.brain.raid.is_none())
        else {
            return Ok(mob.steer(&self.sim.registry, self.block, self.players, None));
        };
        let pos = mob.pose.pos;
        let leader = p.leader;
        p.pace = if leader { 0.595 } else { 0.7 };
        if !mob.brain.path.is_empty() {
            return Ok(mob.steer(&self.sim.registry, self.block, &[], None));
        }
        let companions: Vec<_> = self
            .nearby(mob.pose.chunk())
            .filter(|m| {
                m.id != mob.id
                    && m.kind == Kind::Pillager
                    && m.brain.raid.is_none()
                    && (0..3).all(|axis| {
                        (m.pose.pos[axis] - pos[axis]).abs()
                            < 16. + m.dimensions()[usize::from(axis == 1)]
                    })
            })
            .map(|m| m.id)
            .collect();
        if companions.is_empty() {
            p.patrolling = false;
            return Ok(IDLE);
        }
        let mut random = mob.brain.rng();
        if leader && distance(pos, target.map(|x| f64::from(x) + 0.5)) < 100. {
            p.target = Some(random_target(pos.map(|v| v.floor() as i32), &mut random));
            mob.brain.random = random.state().seed;
            return Ok(IDLE);
        }
        let [x, y, z] = target.map(f64::from);
        let [dx, dy, dz] = [pos[0] - x - 0.5, pos[1] - y, pos[2] - z - 0.5];
        // yRot takes radians, including the literal 90 used by this goal.
        let (sin, cos) = crate::physics::sin_cos_radians(90.);
        let [sin, cos] = [sin, cos].map(f64::from);
        let delta = [
            (dx * cos + dz * sin) * 0.4 - dx,
            dy * -0.6,
            (dz * cos - dx * sin) * 0.4 - dz,
        ];
        let scale = 10. / distance(delta, [0.; 3]).sqrt().max(1e-5);
        let x = (pos[0] + delta[0] * scale).floor() as i32;
        let z = (pos[2] + delta[2] * scale).floor() as i32;
        if let Some(cell) = self.height(chunks, x, z)? {
            let to = cell.map(f64::from);
            mob.brain.pursuing = true;
            let output = mob.steer(&self.sim.registry, self.block, &[], Some((to, to)));
            mob.brain.pursuing = false;
            if !mob.brain.path.is_empty() {
                if leader {
                    self.orders
                        .extend(companions.into_iter().map(|id| (id, cell)));
                }
                return Ok(output);
            }
        }
        // Keep the fallback target inside the loaded terrain as well.
        let mut random = mob.brain.rng();
        let x = pos[0].floor() as i32 + random.next_bounded(16) - 8;
        let z = pos[2].floor() as i32 + random.next_bounded(16) - 8;
        mob.brain.random = random.state().seed;
        mob.pillager.as_deref_mut().unwrap().cooldown = 200;
        let fallback = self.height(chunks, x, z)?.map(|p| {
            let point = p.map(f64::from);
            (point, point)
        });
        Ok(mob.steer(&self.sim.registry, self.block, &[], fallback))
    }
}

fn random_target([x, y, z]: [i32; 3], random: &mut impl RandomSource) -> [i32; 3] {
    [
        x + random.next_bounded(1000) - 500,
        y,
        z + random.next_bounded(1000) - 500,
    ]
}

#[test]
fn five_slot_inventory_round_trips_components_and_rejects_overflow() -> io::Result<()> {
    let mut fields = Mob::new(1, Kind::Pillager, Default::default(), false)?.save();
    let mut tool = Item::new("minecraft:diamond_pickaxe", 1)?;
    tool.set_damage(17)?;
    let mut entries = [
        Item::new("minecraft:stone", 47)?,
        Item::new("minecraft:emerald", 2)?,
        tool,
        Item::new("minecraft:apple", 11)?,
        Item::new("minecraft:arrow", 64)?,
    ]
    .map(|s| s.compound(None))
    .to_vec();
    fields.insert("Inventory", Tag::List(entries.clone()));
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let tree = store::JavaTree::load(
        &fields,
        &registry,
        &[],
        crate::level::BuiltinDimension::Overworld,
    )?;
    assert_eq!(tree.canonical()?, fields);
    let mob = Mob::load_resident(2, &fields)?;
    assert_eq!(mob.save_resident(), fields);
    assert_eq!(mob.pillager_inventory.as_ref().unwrap()[2].damage(), 17);
    let root = tempfile::tempdir()?;
    std::fs::write(
        root.path().join("rustolia.flat"),
        b"Rustolia disposable flat world v1\n",
    )?;
    let store = store::Store::open(root.path())?;
    store.load(|| unreachable!())?;
    store.save(&[mob], &HashSet::new(), &HashSet::new(), &[], &[])?;
    let (loaded, ..) = store.load(|| Ok(3))?;
    assert_eq!(loaded[0].save_resident(), fields);
    entries.push(entries[0].clone());
    fields.insert("Inventory", Tag::List(entries));
    assert!(Mob::load_resident(4, &fields).is_err());
    Ok(())
}
