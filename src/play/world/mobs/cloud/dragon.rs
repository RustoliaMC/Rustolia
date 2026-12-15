//! DragonStrafePlayerPhase launches from the head before steering. A
//! projectile splash and a perched flame use distinct clouds and lifetimes.
use super::*;
use crate::chunk_wire::ChunkIds;
use crate::mobs::Target;
use crate::play::world::Dragon;
use crate::thrown::Hit;
use std::sync::LazyLock;

type Point = [f64; 3];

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
    ) -> io::Result<()> {
        let view = crate::targeting::view_vector(dragon.pose.rotation);
        let [x, y, z] = dragon.parts[0];
        let pos = [x - view[0], y + 1., z - view[2]];
        if !available(chunks, live, pos) {
            return Ok(());
        }
        let direction = normalized(std::array::from_fn(|i| target[i] - pos[i]));
        let shot = Thrown::dragon_fireball(self.allocate()?, dragon.id, pos, direction)?;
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
        self.add_cloud(Resident {
            id: proposal.id,
            uuid: proposal.uuid,
            pos,
            shooter: Some(owner),
            // The registry potion is only a key for the existing dose and
            // plugin pathways. NBT uses the dragon's actual custom effect.
            potion: Some(kind.potion().to_owned()),
            state: Cloud::dragon(kind),
        })
    }

    pub(in crate::play::world) fn dragon_flame(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        dragon: &Dragon,
    ) -> io::Result<()> {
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
        self.breath([x, y.floor() + 1., z], dragon.uuid, Breath::Flame)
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
