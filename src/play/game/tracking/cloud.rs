//! Stationary lingering potion clouds. AreaEffectCloud.clientTick renders
//! particles from the synced particle option, radius and waiting state.
use super::*;
use crate::auxiliary::EntityPose;
use crate::drops::wire;
use crate::play::world::CloudSnapshot;

pub(in crate::play::game) struct Tracker {
    known: BTreeMap<i32, Seen>,
    ready: bool,
    range: crate::config::TrackingRange,
}

struct Seen {
    uuid: [u8; 16],
    pos: [f64; 3],
    data: Data,
    particle: Option<Vec<u8>>,
    age: i32,
    delay: i32,
    present: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct Data {
    radius: f32,
    waiting: bool,
    color: u32,
}

impl Data {
    fn encode(
        self,
        registry: &RegistrySnapshot,
        id: i32,
        previous: Option<Self>,
        custom: Option<&[u8]>,
        particle_changed: bool,
    ) -> io::Result<Vec<u8>> {
        let mut packet = wire::header(id);
        if self.radius != previous.map_or(3., |old| old.radius) {
            packet.extend([8, 3]); // FLOAT
            packet.extend(self.radius.to_be_bytes());
        }
        if self.waiting != previous.is_some_and(|old| old.waiting) {
            packet.extend([9, 8, u8::from(self.waiting)]); // BOOLEAN
        }
        // Even a white potion creates a new ColorParticleOption, distinct
        // from the default particle in SynchedEntityData.
        if let Some(particle) = custom {
            if particle_changed {
                packet.extend([10, 16]);
                packet.extend(particle);
            }
        } else if particle_changed || previous.is_none_or(|old| self.color != old.color) {
            let (kind, payload) = if self.color == CloudSnapshot::DRAGON_BREATH {
                ("minecraft:dragon_breath", 1f32.to_bits())
            } else {
                ("minecraft:entity_effect", self.color | 0xff000000)
            };
            let particle = registry
                .id("minecraft:particle_type", kind)
                .ok_or_else(|| invalid("missing effect particle"))?;
            packet.extend([10, 16]); // PARTICLE
            put_varint(&mut packet, particle as usize);
            packet.extend(payload.to_be_bytes());
        }
        packet.push(0xff);
        Ok(packet)
    }
}

impl Seen {
    fn update(
        &mut self,
        registry: &RegistrySnapshot,
        cloud: &CloudSnapshot,
        pose: EntityPose,
        data: Data,
        particle: Option<Vec<u8>>,
        send: &mut impl FnMut(u32, &[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        self.present = true;
        let age = std::mem::replace(&mut self.age, cloud.age);
        let particle_changed = self.particle != particle;
        if self.data == data && !particle_changed && self.pos == cloud.pos {
            return Ok(());
        }
        // No periodic tracking interval. Dirty data still enters
        // ServerEntity.sendChanges, including its position refreshes.
        let wait = if data.color == CloudSnapshot::DRAGON_BREATH {
            20
        } else {
            10
        };
        self.delay += (cloud.age - age.max(wait - 1)).max(1);
        let id = cloud.id;
        if self.pos != cloud.pos || self.delay > 400 {
            send(wire::ENTITY_POSITION_SYNC, &wire::position(id, pose))?;
            self.pos = cloud.pos;
            self.delay = 0;
        } else if cloud.age / 60 > age / 60 {
            let (kind, body) = movement::relative(id, false, Some([0; 3]), None);
            send(kind, &body)?;
        }
        if self.data != data || particle_changed {
            send(
                wire::SET_ENTITY_DATA,
                &data.encode(registry, id, Some(self.data), particle.as_deref(), particle_changed)?,
            )?;
            self.data = data;
            self.particle = particle;
        }
        Ok(())
    }
}

impl Tracker {
    pub(in crate::play::game) fn new(range: crate::config::TrackingRange) -> Self {
        Self {
            known: BTreeMap::new(),
            ready: false,
            range,
        }
    }

    pub(in crate::play::game) fn sync(
        &mut self,
        session: &mut Session<'_>,
        player: &Player,
        clouds: &[CloudSnapshot],
    ) -> io::Result<()> {
        if player.confirmed.is_none() || !player.client_load.ready() {
            self.ready = false;
            return Ok(());
        }
        let hidden = session.slot.visibility.hidden_mobs();
        self.sample(
            session.registry,
            session.stream.tracking(
                session.view.anchor(),
                session.send_distance(),
                &session.revisions,
            ),
            player.pose.pos,
            clouds,
            |cloud| hidden.contains(&cloud.uuid),
            |cloud| session.world.cloud_particle(cloud),
            |kind, body| session.conn.send(kind, body),
        )
    }

    fn sample<'a>(
        &mut self,
        registry: &RegistrySnapshot,
        area: impl Into<world::TrackingView<'a>>,
        position: [f64; 3],
        clouds: &[CloudSnapshot],
        hidden: impl Fn(&CloudSnapshot) -> bool,
        particle: impl Fn(&CloudSnapshot) -> Option<Vec<u8>>,
        mut send: impl FnMut(u32, &[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        let view = area.into();
        if !self.ready {
            for id in self.known.keys() {
                send(wire::REMOVE_ENTITIES, &wire::remove(*id))?;
            }
            self.known.clear();
            self.ready = true;
        }
        for cloud in clouds {
            let pose = EntityPose {
                pos: cloud.pos,
                ..Default::default()
            };
            if hidden(cloud) || !self.range.contains(position, cloud.pos, view.radius as u8)
                || !view.visible(pose.chunk())
            {
                continue;
            }
            let id = cloud.id;
            let particle = particle(cloud);
            let data = Data {
                radius: cloud.radius,
                waiting: cloud.waiting,
                color: cloud.color,
            };
            if let Some(old) = self.known.get_mut(&id) {
                if old.uuid == cloud.uuid {
                    old.update(registry, cloud, pose, data, particle, &mut send)?;
                    continue;
                }
                send(wire::REMOVE_ENTITIES, &wire::remove(id))?;
            }
            let kind = registry
                .id("minecraft:entity_type", "minecraft:area_effect_cloud")
                .ok_or_else(|| invalid("missing area effect cloud type"))?;
            let metadata = data.encode(registry, id, None, particle.as_deref(), true)?;
            send(0, &[])?;
            send(wire::ADD_ENTITY, &wire::spawn(id, cloud.uuid, pose, kind))?;
            send(wire::SET_ENTITY_DATA, &metadata)?;
            send(0, &[])?;
            send(wire::ENTITY_POSITION_SYNC, &wire::position(id, pose))?;
            self.known.insert(
                id,
                Seen {
                    uuid: cloud.uuid,
                    pos: cloud.pos,
                    data,
                    particle,
                    age: cloud.age,
                    delay: 0,
                    present: true,
                },
            );
        }
        for (id, _) in self
            .known
            .extract_if(.., |_, old| !std::mem::take(&mut old.present))
        {
            send(wire::REMOVE_ENTITIES, &wire::remove(id))?;
        }
        Ok(())
    }
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn cloud_pairs_once_updates_wait_radius_and_particle_then_leaves_range() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let mut tracker = Tracker::new(crate::config::TrackingRange {
        horizontal: 100,
        vertical: None,
    });
    let mut cloud = CloudSnapshot {
        id: 42,
        uuid: [7; 16],
        pos: [12., 64., 0.],
        age: 0,
        radius: 3.,
        waiting: false,
        color: 0x123456,
    };
    let mut poll = |x: f64, clouds: &[CloudSnapshot]| -> io::Result<Vec<(u32, Vec<u8>)>> {
        let mut packets = Vec::new();
        let center = ChunkPos::new((x.floor() as i32) >> 4, 0);
        tracker.sample(
            &registry,
            center,
            [x, 64., 0.],
            clouds,
            |_| false,
            |_| None,
            |kind, body| {
                packets.push((kind, body.to_vec()));
                Ok(())
            },
        )?;
        Ok(packets)
    };
    let pair = poll(0., std::slice::from_ref(&cloud))?;
    assert_eq!(
        pair.iter().map(|p| p.0).collect::<Vec<_>>(),
        [0, 1, 101, 0, 35]
    );
    let mut particle = vec![10, 16];
    let effect = registry
        .id("minecraft:particle_type", "minecraft:entity_effect")
        .unwrap();
    put_varint(&mut particle, effect as usize);
    particle.extend([255, 0x12, 0x34, 0x56, 255]);
    let mut expected = vec![42];
    expected.extend(&particle);
    assert_eq!(pair[2].1, expected);
    cloud.age = 1;
    cloud.waiting = true;
    assert_eq!(
        poll(0., std::slice::from_ref(&cloud))?,
        [(101, vec![42, 9, 8, 1, 255])]
    );
    assert!(poll(0., std::slice::from_ref(&cloud))?.is_empty());
    cloud.age = 10;
    cloud.waiting = false;
    cloud.radius = 2.995;
    let mut active = vec![42, 8, 3];
    active.extend(2.995_f32.to_be_bytes());
    active.extend([9, 8, 0, 255]);
    assert_eq!(poll(0., std::slice::from_ref(&cloud))?, [(101, active)]);
    cloud.age = 60;
    cloud.radius = 2.745;
    let refresh = poll(44., std::slice::from_ref(&cloud))?;
    assert_eq!(refresh.iter().map(|p| p.0).collect::<Vec<_>>(), [54, 101]);
    let removed = [(78_u32, vec![1_u8, 42])];
    assert_eq!(poll(44.01, std::slice::from_ref(&cloud))?, removed);
    assert!(poll(44.01, std::slice::from_ref(&cloud))?.is_empty());
    let again = poll(0., std::slice::from_ref(&cloud))?;
    let mut later = vec![42, 8, 3];
    later.extend(2.745_f32.to_be_bytes());
    later.extend(particle);
    assert_eq!(again[2].1, later);
    cloud.color = 0xff334455;
    let mut recolored = vec![42, 10, 16];
    put_varint(&mut recolored, effect as usize);
    recolored.extend([255, 0x33, 0x44, 0x55, 255]);
    assert_eq!(poll(0., std::slice::from_ref(&cloud))?, [(101, recolored)]);
    assert_eq!(poll(0., &[])?, removed);
    assert!(poll(0., &[])?.is_empty());
    Ok(())
}

#[test]
fn cloud_visibility_despawns_and_repairs_with_a_fresh_baseline() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let mut tracker = Tracker::new(crate::config::TrackingRange {
        horizontal: 64,
        vertical: None,
    });
    let cloud = CloudSnapshot {
        id: 42,
        uuid: [5; 16],
        pos: [8., 64., 8.],
        radius: 3.,
        waiting: false,
        color: 0xff385dc6,
        age: 20,
    };
    let mut poll = |hidden| {
        let mut packets = Vec::new();
        tracker.sample(
            &registry,
            ChunkPos::new(0, 0),
            [8., 64., 8.],
            &[cloud],
            |candidate| hidden && candidate.uuid == cloud.uuid,
            |_| None,
            |kind, _| {
                packets.push(kind);
                Ok(())
            },
        )?;
        Ok::<_, io::Error>(packets)
    };
    assert!(poll(true)?.is_empty());
    assert_eq!(poll(false)?, [0, wire::ADD_ENTITY, wire::SET_ENTITY_DATA, 0, wire::ENTITY_POSITION_SYNC]);
    assert_eq!(poll(true)?, [wire::REMOVE_ENTITIES]);
    assert!(poll(true)?.is_empty());
    assert_eq!(poll(false)?, [0, wire::ADD_ENTITY, wire::SET_ENTITY_DATA, 0, wire::ENTITY_POSITION_SYNC]);
    Ok(())
}
