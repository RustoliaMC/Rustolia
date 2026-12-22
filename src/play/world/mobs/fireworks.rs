//! FireworkRocketEntity.dealExplosionDamage. An attached player takes
//! a separate full hit and is then excluded from both visibility rays.
use super::*;
use crate::play::FireworkSource;
use crate::thrown::{Hit as Contact, Kind as ProjectileKind, Thrown};

type Point = [f64; 3];

fn villager_source(mob: &Mob) -> (i32, crate::play::HitMob) {
    (
        mob.id,
        crate::play::HitMob {
            uuid: mob.uuid,
            kind: mob.kind.id(),
            pose: mob.pose,
            health: mob.health,
        },
    )
}

fn exposed_damage(
    center: Point,
    target: Point,
    height: f64,
    base: f32,
    mut exposed: impl FnMut(Point) -> bool,
) -> Option<f32> {
    let diff: Point = std::array::from_fn(|i| target[i] - center[i]);
    if diff.iter().map(|d| d * d).sum::<f64>() > 25. {
        return None;
    }
    let [x, y, z] = target;
    if !exposed(target) && !exposed([x, y + 0.5 * height, z]) {
        return None;
    }
    // distanceToSqr tests doubles but distanceTo narrows the coordinates
    // before the length calculation. The final square root is double.
    let [dx, dy, dz] = diff.map(|v| v as f32);
    let distance = (dx * dx + dy * dy + dz * dz).sqrt();
    Some(base * ((5. - f64::from(distance)) / 5.).max(0.).sqrt() as f32)
}

fn triggers(shot: &mut Thrown, lifetime: i32, stars: u16) -> impl Iterator<Item = Contact> + use<> {
    let contact = shot
        .hit
        .take()
        .filter(|hit| matches!(hit, Contact::Entity(_)) || stars != 0);
    [contact, (shot.ticks > lifetime).then_some(Contact::Fuse)]
        .into_iter()
        .flatten()
}

impl World {
    pub(in crate::play) fn firework_area(
        &self,
        view: &View,
        owner: i32,
        source: FireworkSource,
        base: f32,
    ) -> io::Result<usize> {
        let simulation = self.mobs.clone();
        let ground = self.ground.clone();
        let live = self.live.clone();
        self.call(view.center, move |chunks| {
            let Some(sim) = simulation.get() else {
                return Ok(0);
            };
            let key = source.pose.chunk();
            if !live.owns(key)
                || !chunks.contains_key(&key)
                || sim.players.shot_player(owner, &live) != Some(source.shooter_uuid)
            {
                return Ok(0);
            }
            let Some(ground) = ground.get() else {
                return Ok(0);
            };
            let _checkpoint = sim.rewards.read().unwrap();
            sim.explode_rocket(chunks, ground, owner, source, base, None)
        })?
    }
}

impl Simulation {
    /// CelebrateVillagersSurvivedRaid launches a real, single-burst rocket.
    /// Callback and publication happen after the villager's movement commits.
    pub(super) fn celebration_rocket(
        &self,
        mob: &Mob,
        chunks: &Chunks,
        color: u8,
        duration: u8,
    ) -> io::Result<()> {
        use crate::crafting::fireworks::{Explosion, Fireworks, ROCKET, dye_color};
        use crate::player_data::{DYE_COLORS, Item};
        let Some(owner) = self.owner.upgrade() else {
            return Ok(());
        };
        let key = mob.pose.chunk();
        let Some(cell) = chunks
            .get(&key)
            .filter(|c| c.editable && !c.copied && owner.owns(key))
        else {
            return Ok(());
        };
        let dye = DYE_COLORS[usize::from(color)];
        let rgb = dye_color(&format!("minecraft:{dye}_dye"))
            .ok_or_else(|| invalid("missing firework color"))?;
        let mut item = Item::new(ROCKET, 1)?;
        item.set_fireworks(&Fireworks {
            flight_duration: duration,
            explosions: vec![Explosion {
                shape: 4,
                colors: vec![rgb],
                ..Explosion::default()
            }],
        })?;
        let (uuid, pose, lifetime) = Thrown::rocket_trajectory(mob.eyes(), duration)?;
        let mut shot = Thrown::firework(self.allocate()?, uuid, mob.id, item, pose, lifetime)?;
        shot.villager = true;
        if let Some(callback) = &self.firework_events {
            let chunk = cell.chunk.read().unwrap().clone();
            if !callback(FireworkEvent {
                launch: true,
                rocket: FireworkSource {
                    villager: Some(villager_source(mob)),
                    attached: false,
                    shooter_uuid: mob.uuid,
                    id: shot.id,
                    uuid,
                    pose,
                    item: shot.item.clone(),
                    lifetime,
                    age: 0,
                },
                shooter: mob.id,
                chunk,
                owner,
            })
            .is_some_and(|edit| shot.apply_launch(edit))
            {
                return Ok(());
            }
        }
        let mut flight = thrown::Flight::new(shot, mob.uuid);
        flight.pending_launch = true;
        let mut shots = self.shots.lock().unwrap();
        Arc::make_mut(shots.entry(key).or_default()).push(flight);
        Ok(())
    }

    pub(super) fn rocket_villager(
        &self,
        shot: &Thrown,
        uuid: [u8; 16],
        live: &TickWorld,
    ) -> Option<(i32, crate::play::HitMob)> {
        if !shot.villager || shot.owner == 0 {
            return None;
        }
        self.mob_snapshot(shot.pose.chunk())
            .iter()
            .flat_map(|group| group.iter())
            .find(|m| {
                m.id == shot.owner
                    && m.uuid == uuid
                    && m.kind == Kind::Villager
                    && live.owns(m.pose.chunk())
            })
            .map(villager_source)
    }

    // Both callers hold the rewards guard; never reacquire the read
    // side while a save may already be waiting for its write side.
    fn explode_rocket(
        &self,
        chunks: &Chunks,
        ground: &ground::Ground,
        owner: i32,
        source: FireworkSource,
        base: f32,
        attached_id: Option<i32>,
    ) -> io::Result<usize> {
        let Some(live) = self.owner.upgrade() else {
            return Ok(0);
        };
        let key = source.pose.chunk();
        let center = source.pose.pos;
        // Memoize only columns actually crossed by one of the rays.
        let mut terrain = HashMap::new();
        let mut damage = |pos: Point, height: f64| {
            exposed_damage(center, pos, height, base, |to| {
                let path = crate::targeting::clip_path(&self.registry, center, to, |[x, y, z]| {
                    let cell = ChunkPos::new(x >> 4, z >> 4);
                    let chunk = terrain
                        .entry(cell)
                        .or_insert_with(|| {
                            chunks
                                .get(&cell)
                                .filter(|_| live.owns(cell))
                                .map(|c| c.chunk.read().unwrap().clone())
                        })
                        .as_ref()?;
                    let floor = chunk.min_section_y() * 16;
                    if y < floor || y >= floor + chunk.sections().len() as i32 * 16 {
                        return self.registry.default_block_state("minecraft:air");
                    }
                    self.registry.block_id(chunk.block(x, y, z)?)
                });
                matches!(path, Some(None))
            })
        };
        // Keep packet attribution separate from player XP and scoreboard credit.
        let cause = source.villager.as_ref().map_or(owner, |(id, _)| *id);
        let mut impacts = Vec::new();
        self.area_targets(chunks, &live, key, |pos, index, target| {
            let at = target.pose.pos;
            let Some(amount) = (attached_id == Some(target.id))
                .then_some(base)
                .or_else(|| damage(at, target.body([0.; 3]).max[1]))
            else {
                return;
            };
            let mut mob = target.clone();
            if mob.hurt_firework(&self.registry, amount, source.id, cause, |mob| {
                sweep::push(mob, [center[0] - at[0], center[2] - at[2]]).map(|v| -v)
            }) {
                mob.record_direct(source.id, "minecraft:firework_rocket", source.pose.pos);
                impacts.push(Impact {
                    pos,
                    index,
                    mob,
                    sequence: target.damage_sequence,
                });
            }
        });

        if owner != 0 {
            for impact in &mut impacts {
                impact.mob.credit_player_hit(source.shooter_uuid);
            }
        }
        for impact in &mut impacts {
            self.check_mob_protection(chunks, &mut impact.mob);
        }
        let kills = impacts.iter().filter(|hit| hit.mob.health <= 0.).count();
        self.publish_area_impacts(chunks, ground, impacts)?;
        let attached = source.attached;
        let attacker = self.players.firework_hits(
            &live,
            owner,
            source,
            attached_id.map(|id| (id, base)),
            damage,
        );
        if !attached && let Some(player) = attacker {
            for _ in 0..kills {
                self.clock.score_mob_kill(&player.name);
            }
        }
        Ok(kills)
    }

    pub(super) fn finish_firework(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        shot: &mut Thrown,
        shooter_uuid: [u8; 16],
    ) -> io::Result<()> {
        let ProjectileKind::Firework {
            lifetime, stars, ..
        } = shot.kind
        else {
            return Ok(());
        };
        let key = shot.pose.chunk();
        debug_assert!(live.owns(key));

        let owner =
            if !shot.villager && self.players.shot_player(shot.owner, live) == Some(shooter_uuid) {
                shot.owner
            } else {
                0
            };
        // An impact happens before Life++, so a veto still allows this
        // tick's subsequent fuse check, with the incremented life.
        for trigger in triggers(shot, lifetime, stars) {
            let age = if trigger == Contact::Fuse {
                shot.ticks
            } else {
                shot.ticks - 1
            };
            let source = FireworkSource {
                villager: self.rocket_villager(shot, shooter_uuid, live),
                attached: shot.attached_id != 0,
                shooter_uuid,
                id: shot.id,
                uuid: shot.uuid,
                pose: shot.pose,
                item: shot.item.clone(),
                lifetime,
                age,
            };
            if let Some(callback) = &self.firework_events {
                let Some(runtime) = self.owner.upgrade() else {
                    return Ok(());
                };
                let chunk = chunks[&key].chunk.read().unwrap().clone();
                if callback(FireworkEvent {
                    launch: false,
                    rocket: source.clone(),
                    shooter: source.villager.as_ref().map_or(owner, |(id, _)| *id),
                    chunk,
                    owner: runtime,
                })
                .is_none()
                {
                    continue;
                }
            }
            if stars != 0 {
                self.explode_rocket(
                    chunks,
                    ground,
                    owner,
                    source,
                    5. + 2. * f32::from(stars),
                    (shot.attached_id != 0).then_some(shot.attached_id),
                )?;
            }
            shot.hit = Some(trigger);
            break;
        }
        if shot.ticks == 1 {
            const AMBIENT: u8 = 8;
            self.play_sound(
                "minecraft:entity.firework_rocket.launch",
                AMBIENT,
                shot.pose.pos,
                3.,
                1.,
            );
        }
        Ok(())
    }
}

#[test]
fn fireworks_attached_checkpoint_and_summoned_fuse() -> io::Result<()> {
    use crate::nbt::{Compound, Tag};
    use crate::player_data::Item;
    let registry = crate::registry::terrain_registry(&[]);
    let name = "minecraft:firework_rocket";
    let item = Item::new(name, 1)?;
    let (uuid, pose, lifetime) = Thrown::rocket_trajectory([0., 64., 0.], 1)?;
    assert_eq!(lifetime, Thrown::boost_lifetime(uuid, &item));
    let mut rocket = Thrown::firework(2, uuid, 1, item.clone(), pose, lifetime)?;
    rocket.attached_to = Some([3; 16]);
    rocket.attached_id = 1;
    rocket.ticks = 4;
    let data = rocket.save([3; 16])?;
    let (loaded, shooter) = Thrown::load(4, &data)?;
    assert_eq!(loaded.attached_to, Some(shooter));
    assert_eq!(loaded.attached_id, 0);
    assert_eq!(loaded.save(shooter)?, data);
    let fields: Compound = [
        ("Life", Tag::Int(4)),
        ("LifeTime", Tag::Int(5)),
        ("ShotAtAngle", Tag::Byte(1)),
        ("FireworksItem", item.compound(None)),
    ]
    .into_iter()
    .collect();
    let mut shot = Thrown::summon(
        5,
        uuid,
        ProjectileKind::command(name).unwrap(),
        pose,
        fields.clone(),
        None,
        &registry,
    )?;
    let saved = shot.save([0; 16])?;
    for (key, value) in fields.iter() {
        assert_eq!(saved.get_utf16(key.as_utf16()), Some(value));
    }
    let ProjectileKind::Firework {
        lifetime, stars, ..
    } = shot.kind
    else {
        unreachable!()
    };
    shot.ticks += 1;
    assert_eq!(triggers(&mut shot, lifetime, stars).next(), None);
    shot.ticks += 1;
    assert_eq!(
        triggers(&mut shot, lifetime, stars).collect::<Vec<_>>(),
        [Contact::Fuse]
    );
    Ok(())
}
