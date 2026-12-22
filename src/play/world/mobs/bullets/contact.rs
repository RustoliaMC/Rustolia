//! ShulkerBullet.onHitBlock, onHitEntity and hurtServer.
use super::*;
use crate::protocol::{Packet, put_varint};

pub(super) fn bubble_requests(
    enabled: bool,
    in_water: bool,
    pose: EntityPose,
    local: &mut Vec<(&'static str, Point, Point)>,
) {
    if enabled && in_water {
        let pos = std::array::from_fn(|i| pose.pos[i] - pose.motion[i] * 0.25);
        local.extend([("minecraft:bubble", pos, pose.motion); 4]);
    }
}

#[test]
fn canvas_0108_bullet_bubbles_use_the_moved_position_and_velocity() {
    let pose = EntityPose {
        pos: [8., 64., 1.],
        motion: [2., -0.5, 0.25],
        ..Default::default()
    };
    for (enabled, in_water) in [(false, true), (true, false), (true, true)] {
        let mut requests = Vec::new();
        bubble_requests(enabled, in_water, pose, &mut requests);
        if enabled && in_water {
            assert_eq!(
                requests,
                [("minecraft:bubble", [7.5, 64.125, 0.9375], pose.motion); 4]
            );
        } else {
            assert!(requests.is_empty());
        }
    }
}

impl BulletHit {
    fn damage_mob(
        self,
        registry: &RegistrySnapshot,
        mob: &mut Mob,
        protect: impl FnOnce(&mut Mob),
    ) -> io::Result<bool> {
        let [x, _, z] = self.pose.motion;
        if !mob.hurt_shulker_bullet(registry, self.owner.map(|owner| owner.0), self.id, |mob| {
            sweep::push(mob, [x, z])
        }) {
            return Ok(false);
        }
        mob.record_direct(self.id, "minecraft:shulker_bullet", self.pose.pos);
        protect(mob);
        if mob.health > 0. {
            mob.effects
                .give(crate::effects::Kind::Levitation, Self::levitation())?;
        }
        Ok(true)
    }
}

impl Simulation {
    pub(super) fn hit_bullet_mob(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        id: i32,
        hit: BulletHit,
    ) -> io::Result<()> {
        let mut victim = None;
        self.area_targets(chunks, live, hit.pose.chunk(), |pos, index, mob| {
            if mob.id == id {
                victim = Some(Impact {
                    pos,
                    index,
                    mob: mob.clone(),
                    sequence: mob.damage_sequence,
                });
            }
        });
        let Some(mut impact) = victim else {
            return Ok(());
        };
        if impact
            .mob
            .rejects_projectile(&self.registry, "minecraft:mob_projectile")
        {
            self.publish_impacts(vec![impact], Vec::new());
            return Ok(());
        }
        if hit.damage_mob(&self.registry, &mut impact.mob, |mob| {
            self.check_mob_protection(chunks, mob);
        })? {
            if impact.mob.kind == Kind::Shulker && impact.mob.health > 0. {
                self.publish_shulker_hit(chunks, live, impact)?;
            } else {
                self.publish_area_impacts(chunks, ground, vec![impact])?;
            }
            if self.reload.get(self.mc227337, |s| s.mc227337) {
                self.bullet_feedback(hit.pose.pos, false);
            }
        }
        Ok(())
    }

    pub(super) fn bullet_feedback(&self, at: Point, broken: bool) {
        let (particle, count) = if broken {
            self.play_sound("minecraft:entity.shulker_bullet.hurt", 5, at, 1., 1.);
            ("minecraft:crit", 15)
        } else {
            ("minecraft:explosion", 2)
        };
        if let Some(kind) = self.registry.id("minecraft:particle_type", particle) {
            let mut payload = Vec::with_capacity(56);
            put_varint(&mut payload, kind as usize);
            payload.extend([0, 0]);
            for coord in at {
                payload.extend(coord.to_be_bytes());
            }
            for value in [0.2f32, 0.2, 0.2, 0., 0., 0.] {
                payload.extend(value.to_be_bytes());
            }
            put_varint(&mut payload, count);
            payload.push(0);
            self.players.broadcast(
                at,
                32.,
                Packet {
                    id: PlayerEntities::LEVEL_PARTICLES,
                    payload,
                },
            );
        }
        if !broken {
            self.play_sound("minecraft:entity.shulker_bullet.hit", 5, at, 1., 1.);
        }
    }
}

impl World {
    pub(in crate::play) fn bullet_struck_player(&self, at: Point) {
        if let Some(sim) = self.mobs.get()
            && sim.reload.get(sim.mc227337, |s| s.mc227337)
        {
            sim.bullet_feedback(at, false);
        }
    }

    /// Self-defense uses the same owner, visibility and reach checks as an
    /// attack on a resident. A valid zero-damage swing still resets charge.
    pub(in crate::play) fn break_bullet(
        &self,
        view: &View,
        id: i32,
        eye: Point,
        reach: f64,
        can_damage: bool,
    ) -> io::Result<Option<CollisionBox>> {
        let Some(sim) = self.mobs.get() else {
            return Ok(None);
        };
        if !(FIRST_ID..END_ID).contains(&id) || self.staged_copy() {
            return Ok(None);
        }
        let key = {
            let groups = sim.bullets.lock().unwrap();
            if groups.is_empty() {
                return Ok(None);
            }
            grid(view.center).find(|key| {
                groups
                    .get(key)
                    .is_some_and(|v| v.iter().any(|b| b.id == id))
            })
        };
        let Some(key) = key else {
            return Ok(None);
        };
        let border = self.border_at(sim.clock.game_time());
        let owner = self.live.clone();
        let simulation = self.mobs.clone();
        self.call(view.center, move |chunks| {
            let sim = simulation.get()?;
            if !owner.owns(key) || !chunks.get(&key).is_some_and(|c| c.editable && !c.copied) {
                return None;
            }
            let mut groups = sim.bullets.lock().unwrap();
            let group = groups.get_mut(&key)?;
            let index = group.iter().position(|b| b.id == id)?;
            let bullet = &group[index];
            let bounds = bullet.body();
            let at = bullet.pose.pos;
            let half = border.size / 2.;
            if !roster::combat::reachable(eye, &bounds, reach)
                || !(border.center_x - half..border.center_x + half).contains(&at[0].floor())
                || !(border.center_z - half..border.center_z + half).contains(&at[2].floor())
            {
                return None;
            }
            if can_damage {
                group.remove(index);
                if group.is_empty() {
                    groups.remove(&key);
                }
                drop(groups);
                sim.bullet_feedback(at, true);
            }
            Some(bounds)
        })
    }
}

#[test]
fn shulker_bullet_homes_on_mob_then_damages_and_levitates() -> io::Result<()> {
    let registry = crate::registry::terrain_registry(&[]);
    let mut villager = Mob::new(
        13,
        Kind::Villager,
        EntityPose {
            pos: [1.5, 64., 0.5],
            ..Default::default()
        },
        true,
    )?;
    let target = mob_target(villager.uuid, std::iter::once(&villager)).unwrap();
    let mut bullet = Bullet {
        id: 14,
        uuid: [4; 16],
        owner: 12,
        pose: EntityPose {
            pos: [0.5, 64.5, 0.5],
            ..Default::default()
        },
        ticks: 0,
        portal_cooldown: 0,
        impulse_revision: 0,
        last_deflector: None,
        redirected_contact: None,
        shooter: [5; 16],
        target: Some(villager.uuid),
        left_owner: true,
        direction: None,
        steps: 0,
        delta: [0.; 3],
        random: LegacyRandomSource::new(7),
    };
    bullet.select(None, &target, &registry, &Chunks::default());
    assert!(bullet.delta[0] > 0.);
    let health = villager.health;
    let hit = BulletHit {
        id: bullet.id,
        pose: bullet.pose,
        owner: Some((12, bullet.shooter, EntityPose::default(), 30.)),
    };
    assert!(hit.damage_mob(&registry, &mut villager, |_| {})?);
    assert!(villager.health < health);
    assert_eq!(
        villager
            .effects
            .get(crate::effects::Kind::Levitation)
            .unwrap()
            .current()
            .duration,
        200
    );
    Ok(())
}
