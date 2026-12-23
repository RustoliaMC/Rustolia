//! ShulkerBullet residents. A region owns the entire flight step, including
//! collision and removal. Player damage is delivered to the victim's life.
use super::*;
use crate::mobs::Target;
use crate::random::{LegacyRandomSource, RandomSource};
use crate::registry::CollisionBox;

mod contact;
mod motion;
mod saved;

type Point = [f64; 3];
type Pos = [i32; 3];

#[derive(Clone, Debug)]
pub(in crate::play) struct Bullet {
    pub id: i32,
    pub uuid: [u8; 16],
    pub owner: i32,
    pub pose: EntityPose,
    pub ticks: i32,
    pub(super) portal_cooldown: i32,
    pub impulse_revision: u32,
    last_deflector: Option<[u8; 16]>,
    redirected_contact: Option<i32>,
    shooter: [u8; 16],
    target: Option<[u8; 16]>,
    left_owner: bool,
    direction: Option<u8>,
    steps: i32,
    delta: Point,
    random: LegacyRandomSource,
}

impl Bullet {
    pub(super) fn from_source(
        id: i32,
        uuid: [u8; 16],
        owner: i32,
        shooter: [u8; 16],
        pose: EntityPose,
    ) -> Self {
        Self {
            id,
            uuid,
            owner,
            shooter,
            pose,
            ticks: 0,
            portal_cooldown: 0,
            impulse_revision: 0,
            last_deflector: None,
            redirected_contact: None,
            target: None,
            left_owner: false,
            direction: None,
            steps: 0,
            delta: [0.; 3],
            random: LegacyRandomSource::new(i64::from_be_bytes(uuid[..8].try_into().unwrap())),
        }
    }

    pub(super) fn portal_actor(&self) -> crate::play::PortalActor {
        crate::play::PortalActor::Bullet {
            shooter: self.shooter,
            target: self.target,
            ticks: self.ticks,
            left_owner: self.left_owner,
        }
    }

    pub(super) fn in_level(&self, id: i32, pose: EntityPose) -> Self {
        let mut bullet = self.clone();
        bullet.id = id;
        bullet.pose = pose;
        bullet.owner = 0;
        bullet.last_deflector = None;
        bullet.redirected_contact = None;
        bullet.impulse_revision = 0;
        bullet
    }
}

#[derive(Clone, Copy)]
pub(in crate::play) struct BulletHit {
    pub id: i32,
    pub pose: EntityPose,
    pub owner: Option<(i32, [u8; 16], EntityPose, f32)>,
}

impl BulletHit {
    pub(in crate::play) fn levitation() -> crate::effects::Details {
        crate::effects::Details {
            duration: 200,
            amplifier: 0,
            ambient: false,
            visible: true,
            icon: true,
        }
    }
}

fn mob_target<'a>(uuid: [u8; 16], mut residents: impl Iterator<Item = &'a Mob>) -> Option<Target> {
    residents
        .find(|m| m.uuid == uuid && m.health > 0.)
        .map(illagers::target)
}

fn block(registry: &RegistrySnapshot, chunks: &Chunks, [x, y, z]: Pos) -> Option<u32> {
    let loaded = chunks.get(&ChunkPos::new(x >> 4, z >> 4))?;
    if !loaded.editable || loaded.copied {
        return None;
    }
    let chunk = loaded.chunk.read().unwrap();
    let min = chunk.min_section_y() * 16;
    if y < min || y >= min + 16 * chunk.sections().len() as i32 {
        return registry.default_block_state("minecraft:air");
    }
    registry.block_id(chunk.block(x, y, z)?)
}

impl Simulation {
    pub(super) fn fire_shulker(
        &self,
        mob: &mut Mob,
        target: &Target,
        chunks: &Chunks,
    ) -> io::Result<()> {
        let Some(live) = self.owner.upgrade() else {
            return Ok(());
        };
        let Some(target_uuid) = self.players.shot_player(target.id, &live).or_else(|| {
            self.mob_snapshot(mob.pose.chunk())
                .iter()
                .flat_map(|group| group.iter())
                .find(|other| {
                    other.id == target.id && other.health > 0. && live.owns(other.pose.chunk())
                })
                .map(|other| other.uuid)
        }) else {
            return Ok(());
        };
        let body = mob.body(mob.pose.pos);
        let pose = EntityPose {
            pos: std::array::from_fn(|i| (body.min[i] + body.max[i]) * 0.5),
            ..Default::default()
        };
        let key = pose.chunk();
        if !live.owns(key) || !chunks.get(&key).is_some_and(|c| c.editable && !c.copied) {
            return Ok(());
        }
        let mut uuid = [0; 16];
        getrandom::fill(&mut uuid).map_err(io::Error::other)?;
        uuid[6] = (uuid[6] & 15) | 64;
        uuid[8] = (uuid[8] & 63) | 128;
        let mut bullet = Bullet::from_source(self.allocate()?, uuid, mob.id, mob.uuid, pose);
        bullet.target = Some(target_uuid);
        bullet.select(Some(mob.brain.shulker_face), target, &self.registry, chunks);
        self.bullets
            .lock()
            .unwrap()
            .entry(key)
            .or_default()
            .push(bullet);
        Ok(())
    }

    /// Start before mob AI so a newly spawned bullet waits one tick.
    pub(in crate::play::world) fn tick_bullets(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
    ) -> io::Result<()> {
        let _checkpoint = self.rewards.read().unwrap();
        let mut groups = {
            let shots = self.bullets.lock().unwrap();
            chunks.entity_groups(live, &shots)
        };
        if groups.is_empty() {
            return Ok(());
        }
        groups.sort_unstable_by_key(|(key, _)| *key);
        let peaceful = self.difficulty() == Difficulty::Peaceful;
        let water_bubbles = self
            .reload
            .get(self.vanilla_fixes.mc221257, |s| s.vanilla_fixes.mc221257);
        // Level.addParticle is local on the server. Keep the requests within
        // this tick, separately from bullet_feedback's broadcast particles.
        let mut local_particles = Vec::new();
        let players = self.players.mob_targets();
        let logins = self.players.shot_owners();
        let mut next = HashMap::<ChunkPos, Vec<Bullet>>::new();
        let mut departures = Vec::new();
        for (key, group) in &groups {
            let redirectable = {
                let shots = self.shots.lock().unwrap();
                grid(*key)
                    .filter(|pos| {
                        live.owns(*pos) && chunks.get(pos).is_some_and(|c| c.editable && !c.copied)
                    })
                    .filter_map(|pos| shots.get(&pos).map(|group| (pos, group)))
                    .flat_map(|(pos, group)| {
                        group
                            .iter()
                            .filter(|f| f.can_redirect())
                            .map(move |f| (f.shot.id, (pos, f.shot.body())))
                    })
                    .collect::<std::collections::BTreeMap<_, _>>()
            };
            if peaceful {
                continue;
            }
            for original in group {
                let mut bullet = original.clone();
                let mobs = self.mob_snapshot(*key);
                let local = |pos: &Point| {
                    let p = ChunkPos::new(pos[0].floor() as i32 >> 4, pos[2].floor() as i32 >> 4);
                    chunks.get(&p).is_some_and(|c| c.editable && !c.copied) && live.owns(p)
                };
                let residents = mobs
                    .iter()
                    .flat_map(|g| g.iter())
                    .filter(|mob| mob.health > 0. && local(&mob.pose.pos));
                let aim = bullet.target.and_then(|uuid| {
                    logins
                        .get(&uuid)
                        .and_then(|id| players.iter().find(|p| p.id == *id && local(&p.pos)))
                        .copied()
                        .or_else(|| mob_target(uuid, residents.clone()))
                });
                let target = aim.as_ref();
                let owner = residents.clone().find(|mob| mob.uuid == bullet.shooter);
                bullet.owner = owner.map_or(0, |mob| mob.id);
                let redirected_contact = bullet.redirected_contact;
                let bodies = players
                    .iter()
                    .filter(|p| local(&p.pos))
                    .map(|p| (p.id, p.body))
                    .chain(residents.clone().map(|m| (m.id, m.body(m.pose.pos))))
                    .chain(redirectable.iter().filter_map(|(&id, &(_, body))| {
                        (Some(id) != redirected_contact).then_some((id, body))
                    }));
                let read = |pos| block(&self.registry, chunks, pos);
                let in_water = water_bubbles && bullet.in_water(&self.registry, read);
                let Some(mut contact) = bullet.step(&self.registry, read, target, bodies) else {
                    // A missing cell must never force a load or consume a turn.
                    next.entry(*key).or_default().push(original.clone());
                    continue;
                };
                if !local(&bullet.pose.pos) {
                    next.entry(*key).or_default().push(original.clone());
                    continue;
                }
                if self.outside_world(bullet.pose.pos[1]) {
                    continue;
                }
                contact::bubble_requests(
                    water_bubbles,
                    in_water,
                    bullet.pose,
                    &mut local_particles,
                );
                // ShulkerBullet.tick processes a portal before even a
                // terminal preHitTargetOrDeflectSelf on this step.
                if let Some(request) = self.object_portal(&mut bullet, original.pose.pos, chunks) {
                    departures.push(request);
                    next.entry(bullet.pose.chunk()).or_default().push(bullet);
                    continue;
                }
                if let motion::Contact::Entity(id) = contact
                    && let Some(&(pos, _)) = redirectable.get(&id)
                {
                    if let Some(owner) = self.projectile_redirect(live, bullet.shooter) {
                        let mut shots = self.shots.lock().unwrap();
                        if let Some(group) = shots.get_mut(&pos)
                            && let Some(target) =
                                Arc::make_mut(group).iter_mut().find(|f| f.shot.id == id)
                        {
                            target.redirect(owner);
                        }
                    }
                    bullet.redirected_contact = Some(id);
                    contact = motion::Contact::Miss;
                }
                if let motion::Contact::Entity(id) = &contact
                    && let Some(breeze) = residents
                        .clone()
                        .find(|m| m.id == *id && m.kind == Kind::Breeze)
                {
                    self.deflect_breeze(
                        breeze,
                        &mut bullet.pose,
                        &mut bullet.last_deflector,
                        &mut bullet.impulse_revision,
                        &mut bullet.random,
                    );
                    contact = motion::Contact::Miss;
                }
                bullet.rotate_and_track(&self.registry, chunks, target);
                match contact {
                    motion::Contact::Miss => {
                        next.entry(bullet.pose.chunk()).or_default().push(bullet)
                    }
                    motion::Contact::Block => self.bullet_feedback(bullet.pose.pos, false),
                    motion::Contact::Entity(id) => {
                        let hit = BulletHit {
                            id: bullet.id,
                            pose: bullet.pose,
                            owner: owner.map(|m| (m.id, m.uuid, m.pose, m.health)),
                        };
                        drop(mobs);
                        if players.iter().any(|p| p.id == id) {
                            self.players.bullet_hit(live, id, hit);
                        } else {
                            self.hit_bullet_mob(chunks, live, ground, id, hit)?;
                        }
                    }
                }
            }
        }
        let mut shots = self.bullets.lock().unwrap();
        for request in departures {
            if let Some(group) = next.get_mut(&request.origin()) {
                self.detach_object(request, group);
            }
        }
        for (key, _) in groups {
            shots.remove(&key);
        }
        for (key, group) in next {
            if !group.is_empty() {
                shots.entry(key).or_default().extend(group);
            }
        }
        Ok(())
    }
}

impl World {
    pub(in crate::play) fn bullet_snapshot<'a>(
        &self,
        area: impl Into<TrackingView<'a>>,
    ) -> Vec<Bullet> {
        let view = area.into();
        let Some(sim) = self.mobs.get() else {
            return Vec::new();
        };
        let shots = sim.bullets.lock().unwrap();
        if shots.is_empty() {
            return Vec::new();
        }
        view.grid()
            .filter_map(|key| shots.get(&key))
            .flatten()
            .cloned()
            .collect()
    }
}
