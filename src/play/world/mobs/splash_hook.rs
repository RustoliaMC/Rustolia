//! Capture owner snapshots before projectile hits and potion or XP events.
//! Candidate player lists are filled by the roster after releasing its lock.
use super::*;
use crate::thrown::{Hit, Thrown};

impl Simulation {
    pub(super) fn splash_hook(
        &self,
        chunks: &Chunks,
        shot: &Thrown,
        shooter: [u8; 16],
        water_only: bool,
    ) -> Option<(&PotionSplashEvents, PotionSplashEvent)> {
        let handler = if water_only {
            self.water_bottle_events.as_ref()?
        } else {
            self.potion_splash_events.as_ref()?
        };
        Some((
            handler,
            PotionSplashEvent {
                impact: self.bottle_impact(chunks, shot, shooter)?,
                cloud: None,
                players: Vec::new(),
                extinguish: Vec::new(),
            },
        ))
    }

    pub(super) fn bottle_event(
        &self,
        chunks: &Chunks,
        shot: &Thrown,
        shooter: [u8; 16],
        xp: i32,
    ) -> (i32, bool) {
        let Some(callback) = &self.xp_bottle_events else {
            return (xp, true);
        };
        self.bottle_impact(chunks, shot, shooter)
            .map_or((0, false), |impact| callback(impact, xp))
    }

    /// The return value controls Projectile.onHitBlock only. Cancelling
    /// that reaction must not cancel the thrown item's own onHit.
    pub(super) fn pre_hit(
        &self,
        chunks: &Chunks,
        shot: &mut Thrown,
        shooter: [u8; 16],
        residents: &[Arc<Vec<Mob>>],
    ) -> bool {
        self.pre_hit_with_vehicle(chunks, shot, shooter, residents, None)
    }

    pub(super) fn pre_hit_with_vehicle(
        &self,
        chunks: &Chunks,
        shot: &mut Thrown,
        shooter: [u8; 16],
        residents: &[Arc<Vec<Mob>>],
        vehicle: Option<&Boat>,
    ) -> bool {
        let Some(callback) = &self.projectile_hit_events else {
            return true;
        };
        let Some(mut event) = self.bottle_impact(chunks, shot, shooter) else {
            return false;
        };
        if let Some(vehicle) = vehicle {
            let key = vehicle.pose.chunk();
            event
                .chunks
                .entry(key)
                .or_insert_with(|| chunks[&key].chunk.read().unwrap().clone());
            event.vehicle = Some(vehicle.snapshot());
        }
        let mob = match event.hit {
            PotionHit::Entity(id) if (FIRST_ID..END_ID).contains(&id) => residents
                .iter()
                .flat_map(|group| group.iter())
                .find(|mob| mob.id == id)
                .map(|mob| HitMob {
                    uuid: mob.uuid,
                    kind: mob.kind.id(),
                    pose: mob.pose,
                    health: mob.health,
                })
                .or_else(|| {
                    self.stand(shot.pose.chunk(), id).map(|stand| {
                        event.stand = Some(crate::play::StandTarget {
                            appearance: stand.appearance,
                            equipment: stand.equipment,
                            fire_ticks: stand.fire_ticks,
                        });
                        HitMob {
                            uuid: stand.uuid,
                            kind: armor_stands::ID,
                            pose: stand.pose,
                            health: stand.health,
                        }
                    })
                })
                .or_else(|| {
                    self.projectile_crystals(chunks, &event.owner, shot.pose.chunk())
                        .into_iter()
                        .find(|crystal| crystal.id == id)
                        .map(|crystal| HitMob {
                            uuid: crystal.uuid,
                            kind: "minecraft:end_crystal",
                            pose: crystal.pose,
                            health: 0.,
                        })
                }),
            _ => None,
        };
        if let Some(target) = &mob {
            let key = target.pose.chunk();
            if let Some(cell) = chunks
                .get(&key)
                .filter(|c| c.editable && !c.copied && event.owner.owns(key))
            {
                event
                    .chunks
                    .entry(key)
                    .or_insert_with(|| cell.chunk.read().unwrap().clone());
            }
        }
        // Projectile.preHitTargetOrDeflectSelf keeps the new position and
        // motion on an entity veto. Block vetoes still run the item's onHit.
        let allowed = callback(event, mob);
        if !allowed && matches!(shot.hit, Some(Hit::Entity(_))) {
            shot.hit = None;
        }
        allowed
    }

    pub(super) fn target_hit(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        shot: &Thrown,
        shooter: [u8; 16],
        contact: Hit,
        point: [f64; 3],
    ) -> io::Result<bool> {
        let Hit::Block(at, face) = contact else {
            return Ok(false);
        };
        let mut strength = crate::redstone::target_strength(face, point);
        if let Some(callback) = &self.target_hit_events {
            let Some(value @ 0..=15) = self
                .projectile_snapshot(chunks, shot, shooter, contact)
                .and_then(|event| callback(event, strength))
            else {
                return Ok(false);
            };
            strength = value;
        }
        let Some(circuit) = self.circuit.upgrade() else {
            return Ok(false);
        };
        let Some(power) = circuit.get() else {
            return Ok(false);
        };
        if matches!(shot.kind, crate::thrown::Kind::Arrow(_)) {
            power.arrow_hit(chunks, ground, at, strength)
        } else {
            power.target_hit(chunks, ground, at, strength)
        }
    }

    fn bottle_impact(
        &self,
        chunks: &Chunks,
        shot: &Thrown,
        shooter: [u8; 16],
    ) -> Option<BottleImpact> {
        self.projectile_snapshot(chunks, shot, shooter, shot.hit?)
    }

    pub(super) fn projectile_snapshot(
        &self,
        chunks: &Chunks,
        shot: &Thrown,
        shooter: [u8; 16],
        contact: Hit,
    ) -> Option<BottleImpact> {
        let owner = self.owner.upgrade()?;
        let mut snapshots = HashMap::new();
        let mut capture = |key| {
            if let Some(cell) = chunks
                .get(&key)
                .filter(|cell| cell.editable && !cell.copied && owner.owns(key))
            {
                snapshots
                    .entry(key)
                    .or_insert_with(|| cell.chunk.read().unwrap().clone());
            }
        };
        capture(shot.pose.chunk());
        let hit = match contact {
            Hit::Block(pos, face) | Hit::Border(pos, face) => {
                capture(ChunkPos::new(pos[0] >> 4, pos[2] >> 4));
                PotionHit::Block(pos, face)
            }
            Hit::Entity(id) => PotionHit::Entity(id),
            Hit::Fuse => return None,
        };
        let decoration = match contact {
            Hit::Entity(id) => self.decoration(id, shot.pose.chunk()).and_then(|d| {
                let target = d.target().ok()?;
                let [x, _, z] = target.pos;
                capture(ChunkPos::new(x >> 4, z >> 4));
                capture(target.pose.chunk());
                Some(target)
            }),
            _ => None,
        };
        let spit = shot.kind == crate::thrown::Kind::Spit;
        let thrower = if (shot.witch || shot.snow_golem || spit) && shot.owner != 0 {
            self.mob_snapshot(shot.pose.chunk())
                .iter()
                .flat_map(|g| g.iter())
                .find(|m| {
                    ((shot.witch && m.kind == Kind::Witch)
                        || (shot.snow_golem && m.kind == Kind::SnowGolem)
                        || (spit && m.kind.llama()))
                        && m.id == shot.owner
                        && m.uuid == shooter
                        && owner.owns(m.pose.chunk())
                })
                .map(|m| {
                    capture(m.pose.chunk());
                    (
                        m.id,
                        crate::play::HitMob {
                            uuid: m.uuid,
                            kind: m.kind.id(),
                            pose: m.pose,
                            health: m.health,
                        },
                    )
                })
        } else {
            None
        };
        let villager = self.rocket_villager(shot, shooter, &owner);
        let fireball = self.fireball_hit(shot, shooter);
        if let Some(mob) = fireball.as_ref().and_then(|hit| hit.shooter_mob.as_ref()) {
            capture(mob.pose.chunk());
        }
        if let Some((_, source)) = &villager {
            capture(source.pose.chunk());
        }
        let shooter_id = if shot.villager {
            villager.as_ref().map_or(0, |(id, _)| *id)
        } else {
            shot.owner
        };
        Some(BottleImpact {
            spit,
            llama: if spit { thrower.clone() } else { None },
            vehicle: None,
            decoration,
            stand: None,
            witch: if shot.witch { thrower.clone() } else { None },
            snow_golem: if shot.snow_golem { thrower } else { None },
            rocket: match shot.kind {
                crate::thrown::Kind::Firework { lifetime, .. } => {
                    Some(crate::play::FireworkSource {
                        villager,
                        attached: false,
                        shooter_uuid: shooter,
                        id: shot.id,
                        uuid: shot.uuid,
                        pose: shot.pose,
                        item: shot.item.clone(),
                        lifetime,
                        age: shot.ticks - 1,
                    })
                }
                _ => None,
            },
            wind: self.wind_source(shot, shooter),
            arrow: self.arrow_source(shot, shooter),
            fireball,
            projectile: shot.id,
            uuid: shot.uuid,
            shooter: shooter_id,
            shooter_uuid: (shooter != [0; 16]).then_some(shooter),
            left_shooter: shot.left_owner,
            pose: shot.pose,
            item: shot.item.clone(),
            ticks: shot.ticks,
            hit,
            chunks: snapshots,
            owner,
        })
    }
}
