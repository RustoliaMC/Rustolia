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

fn stab_damage(mob: &Mob, mount: Option<&Mob>, target: [f64; 3]) -> Option<f32> {
    let from = mob.eyes();
    let delta: [f64; 3] = std::array::from_fn(|i| target[i] - from[i]);
    let range = delta[0].hypot(delta[1]).hypot(delta[2]);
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
    pub(super) fn spear_contact(
        &self,
        chunks: &Chunks,
        mob: &Mob,
        group: &[Mob],
        player: i32,
        eye: [f64; 3],
    ) -> Option<ContactHit> {
        if mob.no_ai
            || mob.health <= 0.
            || mob.brain.prey != Some(player)
            || mob.brain.attack_delay > 0
        {
            return None;
        }
        let mount = mob
            .brain
            .mob_mount
            .and_then(|id| group.iter().find(|m| m.id == id));
        let amount = stab_damage(mob, mount, eye)?;
        if crate::targeting::clear_path(&self.registry, mob.eyes(), eye, |[x, y, z]| {
            let data = chunks
                .get(&ChunkPos::new(x >> 4, z >> 4))?
                .chunk
                .read()
                .unwrap();
            self.registry.block_id(data.block(x, y, z)?)
        }) != Some(true)
        {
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
                && m.brain.attack_delay == 0
                && m.brain.prey == Some(player)
        })?;
        current.brain.attack_delay = 20;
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
    assert_eq!(stab_damage(&rider, Some(&camel), eye), Some(5.));
    camel.pose.motion[2] = 0.5;
    assert_eq!(stab_damage(&rider, Some(&camel), eye), Some(14.));
    eye[2] += 1.;
    assert_eq!(stab_damage(&rider, Some(&camel), eye), None);
    Ok(())
}
