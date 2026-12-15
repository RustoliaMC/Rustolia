//! Zombie and spider passengers share the vehicle's ownership and checkpoint.
//! Resolve existing chickens only in already loaded owner groups.
use super::*;
use crate::mobs::SpawnOrigin;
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
