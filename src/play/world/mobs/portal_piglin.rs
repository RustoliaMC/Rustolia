//! NetherPortalBlock.randomTick. Each sampled portal cell is an independent
//! attempt. NaturalSpawn limits and the ground spawner's range do not apply.
use super::*;
use crate::random::RandomSource;

impl Simulation {
    pub(in crate::play::world) fn portal_spawn(
        &self,
        [x, mut y, z]: [i32; 3],
        chunk: &Arc<ChunkData>,
        random: &mut impl RandomSource,
    ) -> io::Result<Option<Mob>> {
        if !self.enable_zombie_pigmen_portal_spawns
            || self.dimension != crate::level::BuiltinDimension::Overworld
        {
            return Ok(None);
        }
        let rules = self.clock.rules();
        let difficulty = self.difficulty();
        if !rules.spawn_mobs
            || !rules.spawn_monsters
            || difficulty == Difficulty::Peaceful
            || random.next_bounded(2000) >= difficulty as i32
        {
            return Ok(None);
        }
        let center = chunk.pos();
        let near = self.players.mob_targets().into_iter().any(|player| {
            let dx = f64::from(center.x * 16 + 8) - player.pos[0];
            let dz = f64::from(center.z * 16 + 8) - player.pos[2];
            dx * dx + dz * dz < 16384.
        });
        if !near {
            return Ok(None);
        }
        while chunk
            .block(x, y, z)
            .is_some_and(|state| *state.name() == "minecraft:nether_portal")
        {
            y -= 1;
            if y < self.dimension.build_range().start {
                return Ok(None);
            }
        }
        if !population::portal_floor(chunk, &self.registry, [x, y, z])? {
            return Ok(None);
        }
        let mut mob = farming::precipitation::with_level_random(|level| {
            let angle = level.next_float() * 360.;
            let pose = EntityPose {
                pos: [f64::from(x) + 0.5, f64::from(y + 1), f64::from(z) + 0.5],
                rotation: [if angle >= 180. { angle - 360. } else { angle }, 0.],
                ..Default::default()
            };
            let mut mob = self.spawn_at(Kind::ZombifiedPiglin, pose, false)?;
            self.equip(&mut mob, level, None);
            Ok(mob)
        })?;
        if !self.approve_creature(&mob, events::CreatureSpawnReason::NetherPortal, || {
            chunk.clone()
        }) {
            return Ok(None);
        }
        mob.brain.piglin.portal = true;
        mob.brain.piglin.unaware = self.nerf_pigmen_from_nether_portals;
        mob.portal_cooldown = 300;
        Ok(Some(mob))
    }

    pub(in crate::play::world) fn publish_block_spawns(&self, pending: Vec<Mob>) {
        if !pending.is_empty() {
            let mut summons = Vec::new();
            let mut copper = Vec::new();
            let mut state = self.state.lock().unwrap();
            for mob in pending {
                if mob.kind == Kind::CopperGolem && !mob.silent {
                    copper.push(mob.pose.pos);
                }
                if matches!(mob.kind, Kind::Wither | Kind::IronGolem | Kind::SnowGolem) {
                    let distance = if mob.kind == Kind::Wither { 50. } else { 5. };
                    let mut bounds = mob.body(mob.pose.pos);
                    bounds.min = bounds.min.map(|n| n - distance);
                    bounds.max = bounds.max.map(|n| n + distance);
                    summons.push((mob.kind.id(), bounds));
                }
                state.insert(mob);
            }
            drop(state);
            for at in copper {
                self.play_sound("minecraft:entity.copper_golem.spawn", 6, at, 1., 1.);
            }
            if !summons.is_empty()
                && let Some(owner) = self.owner.upgrade()
            {
                for (kind, bounds) in summons {
                    self.players.summoned(&owner, kind, Some(bounds));
                }
            }
        }
    }
}
