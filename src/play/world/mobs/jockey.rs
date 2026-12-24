//! Zombie and spider passengers share the vehicle's ownership and checkpoint.
//! Resolve existing chickens only in already loaded owner groups.
use super::*;
use crate::commands::data::Selector;
use crate::mobs::SpawnOrigin;
use crate::play::game::command::{mailbox::harm::Hit as ContactHit, targets::Target};
use crate::random::RandomSource;

impl Simulation {
    fn existing_chicken(&self, mut rider: Mob) {
        let Some(owner) = self.owner.upgrade() else {
            self.state.lock().unwrap().insert(rider);
            return;
        };
        let mut search = rider.body(rider.pose.pos);
        for (axis, radius) in [5., 3., 5.].into_iter().enumerate() {
            search.min[axis] -= radius;
            search.max[axis] += radius;
        }
        let cells: Vec<_> = grid(rider.pose.chunk())
            .filter(|&p| owner.owns(p))
            .collect();
        let mut state = self.state.lock().unwrap();
        for pos in cells {
            let Some(group) = state.by_chunk.get_mut(&pos) else {
                continue;
            };
            let Some(index) = group.iter().position(|m| {
                m.kind == Kind::Chicken
                    && m.health > 0.
                    && m.mob_passenger().is_none()
                    && m.brain.cart.is_none()
                    && search.intersects_entity(&m.body(m.pose.pos))
            }) else {
                continue;
            };
            if Arc::make_mut(group)[index].mount_jockey(&mut rider) {
                break;
            }
        }
        state.insert(rider);
    }

    pub(super) fn ruin_drowned_mount(
        &self,
        mob: &mut Mob,
        chunk: &ChunkData,
        generator: Option<&crate::generation::Generator>,
        random: &mut impl RandomSource,
    ) -> io::Result<Option<Mob>> {
        if !mob.main_hand().is_some_and(|item| item.id == "minecraft:trident")
            || random.next_float() >= 0.5
            || mob.baby()
        {
            return Ok(None);
        }
        let point = mob.pose.pos.map(|coord| coord.floor() as i32);
        let biome_pos @ [x, y, z] = self.biomes.zoomed_cell(point);
        let biome = if let Some(name) = chunk.biome(x, y, z) {
            name.to_string_lossy()
        } else if let Some(generator) = generator {
            generator.generated_biome(biome_pos)?.to_owned()
        } else if let Some(name) = chunk.biome(point[0], point[1], point[2]) {
            name.to_string_lossy()
        } else {
            return Ok(None);
        };
        let table = "minecraft:worldgen/biome";
        let biome_id = self.registry.id(table, &biome);
        let tagged = |tag, fallback| -> io::Result<bool> {
            Ok(self.registry.tag_ids(table, tag)?.map_or(fallback, |ids| {
                biome_id.is_some_and(|id| ids.contains(&id))
            }))
        };
        if tagged(
            "minecraft:more_frequent_drowned_spawns",
            matches!(biome.as_str(), "minecraft:river" | "minecraft:frozen_river"),
        )? {
            return Ok(None);
        }
        let mut mount = self.spawn_at(Kind::ZombieNautilus, mob.pose, true)?;
        let coral = tagged(
            "minecraft:spawns_coral_variant_zombie_nautilus",
            biome == "minecraft:warm_ocean",
        )?;
        // The priority selector draws even when only the winning variant remains.
        random.next_bounded(1);
        mount.nautilus.variant = u8::from(coral);
        mount.nautilus.hunt = random.next_int_inclusive(2400, 3600);
        mount.spawn_traits(random);
        Ok(mount.mount_jockey(mob).then_some(mount))
    }

    /// Decide both rolls before inserting the primary mob. The zombie's
    /// independent second attempt was selected during equipment setup.
    pub(super) fn insert_spawn(
        &self,
        mut mob: Mob,
        chunk: impl FnOnce() -> Arc<ChunkData>,
        random: &mut impl RandomSource,
    ) -> io::Result<Option<crate::registry::CollisionBox>> {
        // Drowned.finalizeSpawn rolls after equipment, including the
        // optional shell. Only adult trident bearers outside rivers mount.
        if mob.kind == Kind::Drowned
            && mob.spawn_origin == Some(SpawnOrigin::Natural)
            && mob
                .main_hand()
                .is_some_and(|item| item.id == "minecraft:trident")
            && random.next_float() < 0.5
            && !mob.baby()
        {
            let base = chunk();
            let [x, y, z] = mob.pose.pos.map(|v| v.floor() as i32);
            let biome = base.biome(x, y, z);
            let mut body = None;
            if let Some(name) =
                biome.filter(|b| **b != "minecraft:river" && **b != "minecraft:frozen_river")
            {
                let mut mount = self.spawn_at(Kind::ZombieNautilus, mob.pose, false)?;
                mount.nautilus.variant = u8::from(*name == "minecraft:warm_ocean");
                mount.spawn_origin = Some(SpawnOrigin::Natural);
                if self.approve_creature(&mount, events::CreatureSpawnReason::Natural, || base)
                    && mount.mount_jockey(&mut mob)
                {
                    body = Some(mount.body(mount.pose.pos));
                    let mut state = self.state.lock().unwrap();
                    state.insert(mount);
                    state.insert(mob);
                    return Ok(body);
                }
            }
            self.state.lock().unwrap().insert(mob);
            return Ok(body);
        }
        let extra = if mob.baby_zombie && mob.kind.zombie() {
            match mob.brain.jockey.take() {
                Some(false) => {
                    self.existing_chicken(mob);
                    return Ok(None);
                }
                Some(true) => Some(Kind::Chicken),
                None => None,
            }
        } else if mob.kind == Kind::ZombieHorse
            && matches!(mob.spawn_origin, Some(SpawnOrigin::Natural))
        {
            Some(Kind::Zombie)
        } else if mob.kind == Kind::Spider && random.next_bounded(100) == 0 {
            Some(Kind::Skeleton)
        } else {
            None
        };
        let Some(kind) = extra else {
            self.state.lock().unwrap().insert(mob);
            return Ok(None);
        };
        let base = chunk();
        let mut other = self.spawn_at(kind, mob.pose, false)?;
        let reason = if kind == Kind::Chicken {
            let [x, y, z] = mob.pose.pos.map(|v| v.floor() as i32);
            if let Some(name) = base.biome(x, y, z) {
                self.wild_variant(&mut other, &name.to_string_lossy(), random)?;
            }
            other.chicken_jockey = true;
            other.spawn_origin = Some(SpawnOrigin::Mount);
            events::CreatureSpawnReason::Mount
        } else {
            self.equip(&mut other, random, None);
            if mob.kind == Kind::ZombieHorse {
                other.jockey_spear();
            }
            other.from_spawner = mob.from_spawner;
            other.spawn_origin = mob.spawn_origin;
            if mob.from_spawner {
                events::CreatureSpawnReason::Spawner
            } else if matches!(mob.spawn_origin, Some(SpawnOrigin::Natural)) {
                events::CreatureSpawnReason::Natural
            } else {
                events::CreatureSpawnReason::Default
            }
        };
        let allowed = self.approve_creature(&other, reason, || base);
        let mut state = self.state.lock().unwrap();
        let mut body = None;
        if allowed {
            if kind == Kind::Chicken {
                other.mount_jockey(&mut mob);
            } else {
                mob.mount_jockey(&mut other);
            }
            body = Some(other.body(other.pose.pos));
            state.insert(other);
        }
        state.insert(mob);
        Ok(body)
    }
}

fn stab_damage(
    mob: &Mob,
    mount: Option<&Mob>,
    target: [f64; 3],
    velocity: [f64; 3],
) -> Option<f32> {
    let from = mob.eyes();
    let delta: [f64; 3] = std::array::from_fn(|i| target[i] - from[i]);
    let range = delta[0].hypot(delta[1]).hypot(delta[2]);
    if mount.is_none() {
        // AttackRange.mobFactor halves the normal reach for a mob. Include
        // the target half-width and the weapon's hitbox margin.
        if !(0.875..=2.675).contains(&range) {
            return None;
        }
        let speed = (0..3).map(|i| mob.pose.motion[i] * delta[i]).sum::<f64>() * 20. / range;
        let target_speed = (0..3).map(|i| velocity[i] * delta[i]).sum::<f64>() * 20. / range;
        return mob.spear_stab(speed, target_speed);
    }
    if !(2.0..=4.5).contains(&range) {
        return None;
    }
    if let Some(damage) = mob.piglin_spear_damage() {
        return Some(damage);
    }
    if !matches!(mob.kind, Kind::Husk | Kind::Zombie)
        || mob.equipped_item(0)?.id != "minecraft:iron_spear"
    {
        return None;
    }
    let mount = mount.filter(|m| {
        m.health > 0. && m.mob_passenger() == Some(mob.id) && mob.brain.mob_mount == Some(m.id)
    })?;
    let speed = (0..3).map(|i| mount.pose.motion[i] * delta[i]).sum::<f64>() * 20. / range;
    let bonus = if mount.kind == Kind::CamelHusk && speed >= 4.6 {
        (speed * 0.95).floor()
    } else {
        0.
    };
    Some((5. + mob.effects.attack_damage_modifier() + bonus).max(0.) as f32)
}

impl Simulation {
    // Player contacts are polled by the player owner. Resolve resident
    // contacts once, after both parties have completed movement.
    pub(super) fn resident_spears(
        &self,
        chunks: &Chunks,
        next: &mut HashMap<ChunkPos, Vec<Mob>>,
        deaths: &mut Vec<Mob>,
        silverfish: &mut Vec<Mob>,
    ) -> io::Result<()> {
        let mut contacts = Vec::new();
        for (&key, group) in next.iter() {
            for (index, mob) in group.iter().enumerate() {
                if !mob.spear_ready() {
                    continue;
                }
                let Some(id) = mob.brain.prey.filter(|id| (FIRST_ID..END_ID).contains(id)) else {
                    continue;
                };
                let Some((cell, j, victim)) = grid(key).find_map(|cell| {
                    next.get(&cell)?
                        .iter()
                        .enumerate()
                        .find(|(_, m)| m.id == id && m.health > 0. && !m.invulnerable)
                        .map(|(j, m)| (cell, j, m))
                }) else {
                    continue;
                };
                let mount = mob
                    .brain
                    .mob_mount
                    .and_then(|id| group.iter().find(|m| m.id == id));
                if let Some(amount) = stab_damage(mob, mount, victim.eyes(), victim.pose.motion)
                    && self.spear_visible(chunks, mob, victim.eyes())
                {
                    contacts.push((key, index, cell, j, amount));
                }
            }
        }
        for (key, index, cell, j, amount) in contacts {
            let source = &mut next.get_mut(&key).unwrap()[index];
            if source.health <= 0. {
                continue;
            }
            source.brain.attack_delay = 10;
            let id = source.id;
            let [x, _, z] = source.pose.pos;
            let victim = &mut next.get_mut(&cell).unwrap()[j];
            if victim.health <= 0. {
                continue;
            }
            let push = sweep::push(victim, [victim.pose.pos[0] - x, victim.pose.pos[2] - z]);
            let sequence = victim.damage_sequence;
            if victim.hurt_by_mob(&self.registry, amount, push, id) {
                self.hurt_effects(chunks, victim, sequence, silverfish)?;
                if victim.health <= 0. {
                    deaths.push(victim.clone());
                }
            }
        }
        Ok(())
    }

    fn spear_visible(&self, chunks: &Chunks, mob: &Mob, eye: [f64; 3]) -> bool {
        crate::targeting::clear_path(&self.registry, mob.eyes(), eye, |[x, y, z]| {
            let data = chunks
                .get(&ChunkPos::new(x >> 4, z >> 4))?
                .chunk
                .read()
                .unwrap();
            self.registry.block_id(data.block(x, y, z)?)
        }) == Some(true)
    }

    pub(super) fn spear_contact(
        &self,
        chunks: &Chunks,
        mob: &Mob,
        group: &[Mob],
        player: i32,
        eye: [f64; 3],
    ) -> Option<ContactHit> {
        if !mob.spear_ready() || mob.brain.prey != Some(player) {
            return None;
        }
        let mount = mob
            .brain
            .mob_mount
            .and_then(|id| group.iter().find(|m| m.id == id));
        let amount = stab_damage(
            mob,
            mount,
            eye,
            self.players
                .plugin_player_velocity(player)
                .unwrap_or_default(),
        )?;
        if !self.spear_visible(chunks, mob, eye) {
            return None;
        }
        let mut source = None;
        Selector::Uuid(mob.uuid).consider(
            &mut source,
            eye,
            mob.pose.pos,
            mob.id,
            mob.uuid,
            mob.kind.id(),
            None,
        );
        let actor = Target {
            actor: source?,
            player: None,
            dimension: self.dimension,
        };
        let mut state = self.state.lock().unwrap();
        let members = state.by_chunk.get_mut(&mob.pose.chunk())?;
        let current = Arc::make_mut(members).iter_mut().find(|m| {
            m.id == mob.id
                && m.uuid == mob.uuid
                && m.health > 0.
                && m.spear_ready()
                && m.brain.prey == Some(player)
        })?;
        current.brain.attack_delay = 10;
        Some(ContactHit {
            kind: "minecraft:spear",
            amount,
            kill: false,
            direct: Some(actor.clone()),
            cause: Some(actor),
            at: None,
        })
    }
}

#[test]
fn mounted_spear_only_adds_forward_camel_speed() -> io::Result<()> {
    let mut camel = Mob::new(1, Kind::CamelHusk, Default::default(), false)?;
    let mut rider = Mob::new(2, Kind::Husk, Default::default(), false)?;
    rider.jockey_spear();
    assert!(camel.mount_jockey(&mut rider));
    let mut eye = rider.eyes();
    eye[2] += 4.;
    assert_eq!(stab_damage(&rider, Some(&camel), eye, [0.; 3]), Some(5.));
    camel.pose.motion[2] = 0.5;
    assert_eq!(stab_damage(&rider, Some(&camel), eye, [0.; 3]), Some(14.));
    eye[2] += 1.;
    assert_eq!(stab_damage(&rider, Some(&camel), eye, [0.; 3]), None);
    Ok(())
}

#[test]
fn spear_cycle_gates_contact_and_releases_the_hand() -> io::Result<()> {
    for (kind, weapon) in [
        (Kind::Zombie, "iron_spear"),
        (Kind::Husk, "iron_spear"),
        (Kind::ZombifiedPiglin, "iron_spear"),
        (Kind::ZombifiedPiglin, "golden_spear"),
        (Kind::Piglin, "golden_spear"),
    ] {
        let mut mob = Mob::new(1, kind, Default::default(), false)?;
        let item = crate::player_data::Item::new(weapon, 1)?;
        if kind == Kind::ZombifiedPiglin {
            mob.nether.get_or_insert_default().weapon = Some(item);
            mob = Mob::load(1, &mob.save())?;
        } else {
            mob.plugin_equipment.get_or_insert_with(Default::default)[0] = Some(Some(item));
        }
        let mut target = illagers::target(&Mob::new(2, Kind::Zombie, Default::default(), false)?);
        mob.brain.prey = Some(target.id);
        let mut random = mob.brain.rng();
        target.pos[0] = 11.;
        assert_eq!(mob.spear_goal(target, &mut random).unwrap().0, target.pos);
        assert!(!mob.using_spear());
        target.pos[0] = 2.;
        mob.pose.motion[0] = 0.2;
        let mut eye = mob.eyes();
        eye[0] += 2.;
        mob.spear_goal(target, &mut random);
        assert!(mob.using_spear());
        assert_eq!(stab_damage(&mob, None, eye, [0.; 3]), None);
        for _ in 0..14 {
            mob.spear_goal(target, &mut random);
        }
        let hit = stab_damage(&mob, None, eye, [0.; 3]).unwrap();
        assert!(hit > 0.);
        assert!(stab_damage(&mob, None, eye, [-0.2, 0., 0.]).unwrap() > hit);
        target.pos[0] = 1.;
        assert!(mob.spear_goal(target, &mut random).unwrap().0[0] < -4.);
        for tick in 0..300 {
            mob.ticks = tick;
            let point = mob.spear_goal(target, &mut random).unwrap().0;
            if !mob.using_spear() {
                assert!(point[0] < -7.);
                mob.pose.pos = point;
                mob.spear_goal(target, &mut random);
                break;
            }
        }
        assert!(mob.brain.spear_goal.is_none());
        assert_eq!(stab_damage(&mob, None, eye, [0.; 3]), None);
    }
    Ok(())
}

#[test]
fn jockey_spider_does_not_start_melee_until_passenger_leaves() -> io::Result<()> {
    alerts::with_owner(|sim, _, _, _| {
        let mut spider = sim.spawn(Kind::Spider, [40., 64., 40.], false)?;
        let mut skeleton = sim.spawn(Kind::Skeleton, [40., 64., 40.], false)?;
        let target = illagers::target(&sim.spawn(Kind::IronGolem, [41., 64., 40.], false)?);
        spider.pose.grounded = true;
        spider.brain.spider_dark = true;
        spider.brain.prey = Some(target.id);
        assert!(spider.mount_jockey(&mut skeleton));
        let air = sim.registry.default_block_state("minecraft:air");
        let stone = sim.registry.default_block_state("minecraft:stone");
        let flat = |_, y, _| if y < 64 { stone } else { air };
        assert!(
            spider
                .steer(&sim.registry, &flat, &[target], None)
                .2
                .is_none()
        );
        assert!(!spider.brain.pursuing);
        spider.set_mob_passenger(None);
        assert!(
            spider
                .steer(&sim.registry, &flat, &[target], None)
                .2
                .is_some()
        );
        Ok(())
    })
}

#[test]
fn zombie_spear_steering_delivers_one_resident_hit_after_windup() -> io::Result<()> {
    alerts::with_owner(|sim, _, chunks, key| {
        let mut zombie = sim.spawn(Kind::Zombie, [40., 160., 40.], false)?;
        let villager = sim.spawn(Kind::Villager, [42., 160., 40.], false)?;
        let target = illagers::target(&villager);
        zombie.jockey_spear();
        zombie.pose.grounded = true;
        zombie.pose.motion[0] = 0.2;
        zombie.brain.prey = Some(target.id);
        let air = sim.registry.default_block_state("minecraft:air");
        let stone = sim.registry.default_block_state("minecraft:stone");
        let flat = |_, y, _| if y < 160 { stone } else { air };
        let health = villager.health;
        let mut next = HashMap::from([(key, vec![zombie, villager])]);
        for tick in 1..=16 {
            let mob = &mut next.get_mut(&key).unwrap()[0];
            mob.ticks = tick;
            assert!(mob.steer(&sim.registry, &flat, &[target], None).2.is_none());
            assert!(mob.using_spear());
            sim.resident_spears(chunks, &mut next, &mut Vec::new(), &mut Vec::new())?;
            if tick == 1 {
                assert_eq!(next[&key][1].health, health);
            }
        }
        let group = &mut next.get_mut(&key).unwrap();
        assert!(group[1].health < health);
        assert_eq!(group[1].attacker, Some(group[0].id));
        assert!(group[0].brain.attack_delay > 0);
        group[0].brain.prey = None;
        group[0].steer(&sim.registry, &flat, &[], None);
        assert!(!group[0].using_spear());
        assert!(group[0].brain.spear_goal.is_none());
        Ok(())
    })
}

#[test]
fn ruin_drowned_can_mount_persistent_nautilus_only_outside_rivers() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    decorations::tests::with_world(&root, &PlaySettings::default(), |world, _, _| {
        let sim = world.mobs.get().unwrap();
        let pos = [40.5, 62., 40.5];
        for biome in ["minecraft:river", "minecraft:warm_ocean"] {
            let chunk = ChunkData::new_flat(
                crate::play::CENTER,
                -4,
                24,
                &[(384, BlockState::new("minecraft:water"))],
                biome,
            ).map_err(io::Error::other)?;
            let mut mob = sim.spawn(Kind::Drowned, pos, true)?;
            let mut random = crate::random::LegacyRandomSource::new(109);
            sim.equip_spawn(&mut mob, &mut random, None, true);
            assert_eq!(mob.main_hand().unwrap().id, "minecraft:trident");
            assert!(random.clone().next_float() < 0.5);
            let mount = sim.ruin_drowned_mount(&mut mob, &chunk, None, &mut random)?;
            if biome == "minecraft:river" {
                assert!(mount.is_none());
                assert!(mob.brain.mob_mount.is_none());
            } else {
                let mount = mount.expect("eligible structure mount");
                assert!(mount.persistent);
                assert_eq!(mount.nautilus.variant, 1);
                assert_eq!(mount.mob_passenger(), Some(mob.id));
                assert_eq!(mob.brain.mob_mount, Some(mount.id));
                let expected = [mount.uuid, mob.uuid];
                {
                    let mut state = sim.state.lock().unwrap();
                    state.insert(mount);
                    state.insert(mob);
                }
                world.save_ground_and_chunks(crate::play::PearlSave::All)?;
                let checkpoint = store::Store::open(root.path())?;
                let (restored, ..) = checkpoint.load(|| Ok(1))?;
                assert_eq!(restored.iter().map(|mob| mob.uuid).collect::<Vec<_>>(), expected);
                assert!(restored[0].persistent);
                assert_eq!(restored[0].mob_passenger(), Some(restored[1].id));
            }
        }
        Ok(())
    })
}
