//! DragonStrafePlayerPhase launches from the head before steering. A
//! projectile splash and a perched flame use distinct clouds and lifetimes.
use super::*;
use crate::auxiliary::{EntityPose, EntityRecord};
use crate::chunk_wire::ChunkIds;
use crate::mobs::Target;
use crate::nbt::{Compound, Tag};
use crate::play::world::Dragon;
use crate::thrown::Hit;
use std::sync::LazyLock;

type Point = [f64; 3];

const HOVERING: i32 = 10;

impl EntityPose {
    /// The position on entering hover is the anchor. Skip steering while
    /// this returns true, but continue updating multipart hitboxes.
    pub fn hold_dragon_hover(&mut self, phase: i32) -> bool {
        if phase != HOVERING {
            return false;
        }
        self.motion = [0.; 3];
        self.grounded = false;
        let [yaw, pitch] = self.rotation;
        self.rotation = [
            if yaw.is_finite() { yaw % 360. } else { 0. },
            if pitch.is_finite() {
                pitch.clamp(-90., 90.)
            } else {
                0.
            },
        ];
        true
    }
}

impl EntityRecord {
    /// Decode the phase together with the pose so saved momentum cannot
    /// displace a hovering dragon on the first tick after loading.
    pub fn read_dragon(fields: &Compound) -> io::Result<(Self, i32)> {
        let Some(&Tag::Int(phase @ 0..=HOVERING)) = fields.get("DragonPhase") else {
            return Err(invalid("invalid dragon phase"));
        };
        let mut record = Self::read(fields)?;
        if record.id != "minecraft:ender_dragon" {
            return Err(invalid("expected dragon"));
        }
        record.pose.hold_dragon_hover(phase);
        Ok((record, phase))
    }
}

pub(super) fn damage(breath: Breath) -> &'static [Effect] {
    static DAMAGE: LazyLock<[Effect; 2]> = LazyLock::new(|| {
        std::array::from_fn(|i| Effect {
            effect: "minecraft:instant_damage".to_owned(),
            duration: i as i32,
            amplifier: i as u8,
            ambient: false,
            visible: true,
            icon: true,
            instant: true,
        })
    });
    let i = usize::from(breath == Breath::Fireball);
    &DAMAGE[i..=i]
}

fn normalized(delta: Point) -> Point {
    let [x, y, z] = delta;
    let length = (x * x + y * y + z * z).sqrt();
    if length < 1e-4 {
        [0.; 3]
    } else {
        delta.map(|v| v / length)
    }
}

fn cell([x, _, z]: Point) -> ChunkPos {
    ChunkPos::new(x.floor() as i32 >> 4, z.floor() as i32 >> 4)
}

fn available(chunks: &Chunks, live: &TickWorld, p: Point) -> bool {
    let key = cell(p);
    chunks.get(&key).is_some_and(|c| c.editable && !c.copied) && live.owns(key)
}

impl World {
    /// None leaves BottleItem's ordinary water path available. A veto or
    /// stale owner consumes the interaction without consuming the item.
    pub(in crate::play) fn bottle_breath(
        &self,
        view: &View,
        actor: &roster::Slot,
        player: crate::registry::CollisionBox,
        click: Option<(BlockClick, Option<u32>)>,
    ) -> io::Result<Option<bool>> {
        let Some(dragon) = self.dragon() else {
            return Ok(None);
        };
        let residents = self.mobs.clone();
        let center = view.center;
        let owner = self.live.clone();
        let interact = self.block_interact_events.clone();
        let (uuid, entity_id) = (actor.profile_id, actor.id);
        let area = crate::registry::CollisionBox {
            min: player.min.map(|v| v - 2.),
            max: player.max.map(|v| v + 2.),
        };
        self.call(center, move |chunks| {
            let sim = residents.get()?;
            let eligible = |cloud: &Resident| {
                cloud.shooter == Some(dragon.uuid)
                    && cloud.state.breath.is_some()
                    && area.intersects_entity(&cloud.body())
            };
            let (key, id) = {
                let clouds = sim.clouds.lock().unwrap();
                grid(center).find_map(|key| {
                    let group = clouds.get(&key)?;
                    group.iter().find(|c| eligible(c)).map(|c| (key, c.id))
                })?
            };
            if !owner.owns(key) || !chunks.get(&key).is_some_and(|c| c.editable && !c.copied) {
                return Some(false);
            }
            if let Some(handler) = interact {
                let Some((click, expected)) = click else {
                    return Some(false);
                };
                let [x, y, z] = click.pos;
                let at = ChunkPos::new(x >> 4, z >> 4);
                let Some(cell) = chunks.get(&at).filter(|_| owner.owns(at)) else {
                    return Some(false);
                };
                let chunk = cell.chunk.read().unwrap().clone();
                if expected.is_some()
                    && chunk.block(x, y, z).and_then(|s| sim.registry.block_id(s)) != expected
                {
                    return Some(false);
                }
                let response = handler(BlockInteractEvent {
                    uuid,
                    entity_id,
                    click,
                    chunk,
                    owner: owner.clone(),
                });
                if response.deny_item {
                    return Some(false);
                }
            }
            let _checkpoint = sim.rewards.read().unwrap();
            if !owner.owns(key)
                || !sim
                    .dragon
                    .upgrade()
                    .and_then(|d| d.active_dragon())
                    .is_some_and(|body| body.uuid == dragon.uuid)
            {
                return Some(false);
            }
            let mut clouds = sim.clouds.lock().unwrap();
            let Some(cloud) = clouds.get_mut(&key).and_then(|group| {
                Arc::make_mut(group)
                    .iter_mut()
                    .find(|c| c.id == id && eligible(c))
            }) else {
                return Some(false);
            };
            // setRadius clamps to zero. Even a cloud in its initial wait
            // can be collected and remains live until its own server tick.
            cloud.state.radius = (cloud.state.radius - 0.5).max(0.);
            Some(true)
        })
    }
}

fn dragon_breath(proposal: CloudProposal, owner: [u8; 16], kind: Breath) -> Resident {
    Resident {
        id: proposal.id,
        uuid: proposal.uuid,
        pos: proposal.pos,
        shooter: Some(owner),
        // The registry potion keys the dose and plugin paths. NBT uses the
        // dragon's actual custom effect.
        potion: Some(kind.potion().to_owned()),
        settings: None,
        state: Cloud::dragon(kind),
    }
}

impl Simulation {
    /// LivingEntity.hasLineOfSight uses COLLIDER shapes and both eye
    /// positions. A missing cell or a pending writer delays charging.
    pub(in crate::play::world) fn dragon_sight(
        &self,
        chunks: &Chunks,
        [x, y, z]: Point,
        player: &Target,
    ) -> bool {
        let from = [x, y + f64::from(8.0f32 * 0.85), z];
        let to = [player.pos[0], player.eye, player.pos[2]];
        crate::targeting::clip_path(&self.registry, from, to, |[x, y, z]| {
            let loaded = chunks.get(&ChunkPos::new(x >> 4, z >> 4))?;
            let chunk = loaded.chunk.try_read().ok()?;
            if !(0..256).contains(&y) {
                return self.registry.default_block_state("minecraft:air");
            }
            self.registry.block_id(chunk.block(x, y, z)?)
        }) == Some(None)
    }

    pub(in crate::play::world) fn dragon_fireball(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        dragon: &Dragon,
        target: Point,
        events: Option<&crate::play::DragonFireballEvents>,
    ) -> io::Result<()> {
        if dragon.phase == HOVERING {
            return Ok(());
        }
        let view = crate::targeting::view_vector(dragon.pose.rotation);
        let [x, y, z] = dragon.parts[0];
        let pos = [x - view[0], y + 1., z - view[2]];
        if !available(chunks, live, pos) {
            return Ok(());
        }
        let direction = normalized(std::array::from_fn(|i| target[i] - pos[i]));
        let shot = Thrown::dragon_fireball(self.allocate()?, dragon.id, pos, direction)?;
        if let Some(events) = events
            && let Some(world) = self.gateway_world.get().and_then(std::sync::Weak::upgrade)
        {
            let snapshots = [dragon.pose.chunk(), shot.pose.chunk()]
                .into_iter()
                .filter(|&key| live.owns(key))
                .filter_map(|key| Some((key, chunks.get(&key)?.chunk.read().unwrap().clone())))
                .collect();
            if !events(crate::play::DragonFireballLaunch {
                dragon_id: dragon.id,
                dragon_uuid: dragon.uuid,
                dragon_pose: dragon.pose,
                dragon_health: dragon.health,
                fireball_id: shot.id,
                fireball_uuid: shot.uuid,
                fireball_pose: shot.pose,
                owner: world.live.clone(),
                chunks: snapshots,
            }) {
                return Ok(());
            }
        }
        if let Some(origin) = chunks.get(&dragon.pose.chunk()) {
            origin
                .effects
                .level_event_data(dragon.pose.pos.map(|v| v.floor() as i32), 1017, 0);
        }
        let mut flights = self.shots.lock().unwrap();
        Arc::make_mut(flights.entry(shot.pose.chunk()).or_default())
            .push(thrown::Flight::new(shot, dragon.uuid));
        Ok(())
    }

    fn breath(&self, pos: Point, owner: [u8; 16], kind: Breath) -> io::Result<()> {
        let proposal = self.cloud_proposal(pos)?;
        self.add_cloud(dragon_breath(proposal, owner, kind))
    }

    pub(in crate::play::world) fn dragon_flame(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        dragon: &Dragon,
    ) -> io::Result<()> {
        if dragon.phase == HOVERING {
            return Ok(());
        }
        let [hx, hy, hz] = dragon.parts[0];
        let [dx, _, dz] = normalized([hx - dragon.pose.pos[0], 0., hz - dragon.pose.pos[2]]);
        let x = hx + dx * 5. / 2.;
        let z = hz + dz * 5. / 2.;
        let initial = hy + 0.5;
        let key = cell([x, initial, z]);
        if !available(chunks, live, [x, initial, z]) {
            return Ok(());
        }
        let chunk = chunks[&key].chunk.read().unwrap().clone();
        let mut y = initial;
        while chunk
            .block(x.floor() as i32, y.floor() as i32, z.floor() as i32)
            .is_none_or(|s| {
                *s.name() == "minecraft:air"
                    || *s.name() == "minecraft:void_air"
                    || *s.name() == "minecraft:cave_air"
            })
        {
            y -= 1.;
            if y < 0. {
                y = initial;
                break;
            }
        }
        let proposal = self.cloud_proposal([x, y.floor() + 1., z])?;
        if let Some(world) = self.gateway_world.get().and_then(std::sync::Weak::upgrade)
            && let Some(event) = &world.paper_events.dragon_flame
            && !event(crate::play::DragonFlame {
                dragon_id: dragon.id,
                dragon_uuid: dragon.uuid,
                dragon_pose: dragon.pose,
                dragon_health: dragon.health,
                cloud_id: proposal.id,
                cloud_uuid: proposal.uuid,
                cloud_pos: proposal.pos,
                owner: world.live.clone(),
                chunk,
            })
        {
            return Ok(());
        }
        self.add_cloud(dragon_breath(proposal, dragon.uuid, Breath::Flame))
    }

    pub(in crate::play::world) fn dragon_splash(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        shot: &Thrown,
        shooter: [u8; 16],
    ) -> io::Result<()> {
        let point = shot.pose.pos;
        if shot.hit == Some(Hit::Entity(shot.owner)) || !available(chunks, live, point) {
            return Ok(());
        }
        let [x, y, z] = point;
        let area = crate::registry::CollisionBox {
            min: [x - 4.5, y - 2., z - 4.5],
            max: [x + 4.5, y + 3., z + 4.5],
        };
        let eligible = |p: Point, body| {
            (x - p[0]).powi(2) + (y - p[1]).powi(2) + (z - p[2]).powi(2) < 16.
                && area.intersects_entity(&body)
                && available(chunks, live, p)
        };
        // Use the first eligible entity, not the nearest. Independent
        // snapshots have stable player order followed by local residents.
        let mut found = self
            .players
            .mob_targets()
            .into_iter()
            .find(|p| eligible(p.pos, p.body))
            .map(|p| p.pos);
        if found.is_none() {
            self.area_targets(chunks, live, shot.pose.chunk(), |_, _, mob| {
                let p = mob.pose.pos;
                if found.is_none() && eligible(p, mob.body(p)) {
                    found = Some(p);
                }
            });
        }
        chunks[&cell(point)]
            .effects
            .level_event_data(point.map(|v| v.floor() as i32), 2006, 1);
        self.breath(found.unwrap_or(point), shooter, Breath::Fireball)
    }
}

#[cfg(test)]
mod hover_tests {
    use super::*;

    #[test]
    fn hover_holds_anchor_until_phase_changes() {
        let mut pose = EntityPose {
            pos: [0.5, 88., 0.5],
            motion: [1., -2., 3.],
            rotation: [405., 15.],
            grounded: true,
        };
        let anchor = pose.pos;
        for _ in 0..200 {
            assert!(pose.hold_dragon_hover(10));
            assert_eq!(pose.pos, anchor);
            assert_eq!(pose.motion, [0.; 3]);
            assert_eq!(pose.rotation, [45., 15.]);
            assert!(!pose.grounded);
        }
        pose.motion = [1., 0., 0.];
        assert!(!pose.hold_dragon_hover(0));
        assert_eq!(pose.motion, [1., 0., 0.]);
        pose.rotation = [f32::NAN, 125.];
        assert!(pose.hold_dragon_hover(10));
        assert_eq!(pose.rotation, [0., 90.]);
    }

    #[test]
    fn hovering_dragon_record_round_trip() {
        let pose = EntityPose {
            pos: [0.5, 88., 0.5],
            motion: [2., 3., 4.],
            rotation: [-40., 10.],
            ..Default::default()
        };
        let mut fields = EntityRecord::create("minecraft:ender_dragon", [1; 16], pose).unwrap();
        fields.insert("DragonPhase", Tag::Int(10));
        for _ in 0..2 {
            let bytes = crate::nbt::write_file(&fields).unwrap();
            let saved = crate::nbt::read_file(&bytes, crate::nbt::Limits::default()).unwrap();
            let (record, phase) = EntityRecord::read_dragon(&saved).unwrap();
            assert_eq!(phase, 10);
            assert_eq!(record.pose.pos, pose.pos);
            assert_eq!(record.pose.rotation, pose.rotation);
            assert_eq!(record.pose.motion, [0.; 3]);
            fields = EntityRecord::create(&record.id, record.uuid, record.pose).unwrap();
            fields.insert("DragonPhase", Tag::Int(phase));
        }
        for invalid in [Tag::Int(-1), Tag::Int(11), Tag::Byte(10)] {
            fields.insert("DragonPhase", invalid);
            assert!(EntityRecord::read_dragon(&fields).is_err());
        }
    }
}
