//! Protocol 777 clientbound packet bodies.
use super::GroundItem;
use crate::auxiliary::EntityPose;
use crate::menu::write_stack_filtered;
use crate::protocol::{invalid, put_varint};
use crate::registry::RegistrySnapshot;
use std::io;

/// Transient simulation signals, kept out of saved entity data. Sequence
/// numbers let a slower observer see that a sync occurred between samples.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct MotionHints {
    pub syncs: u32,
    pub bounces: u32,
    pub horizontal: bool,
    pub vertical: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct GroundPose {
    pub pose: EntityPose,
    pub ticks: i32,
    pub hints: MotionHints,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ItemFlags {
    fire: bool,
    no_gravity: bool,
}

pub const ADD_ENTITY: u32 = 1;
pub const ENTITY_POSITION_SYNC: u32 = 35;
pub const REMOVE_ENTITIES: u32 = 78;
pub const SET_ENTITY_DATA: u32 = 101;
pub const SET_ENTITY_MOTION: u32 = 103;
pub const TAKE_ITEM_ENTITY: u32 = 127;

/// LpVec3 splits its 48-bit field into two low bytes followed by a
/// big-endian int. A large scale continues in an unsigned VarInt.
fn lp_vec(out: &mut Vec<u8>, motion: [f64; 3]) {
    let values = motion.map(|v| v.clamp(-17179869183., 17179869183.));
    let length = values.into_iter().map(f64::abs).fold(0., f64::max);
    if length < 3.051944088384301e-5 {
        out.push(0);
        return;
    }
    let scale = length.ceil() as u64;
    let markers = if scale > 3 { (scale & 3) | 4 } else { scale };
    let [x, y, z] = values.map(|v| ((v / scale as f64 * 0.5 + 0.5) * 32766.).round() as u64);
    let bits = markers | (x << 3) | (y << 18) | (z << 33);
    out.extend([bits as u8, (bits >> 8) as u8]);
    out.extend(((bits >> 16) as u32).to_be_bytes());
    if scale > 3 {
        put_varint(out, (scale >> 2) as usize);
    }
}

pub(crate) fn header(id: i32) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(48);
    put_varint(&mut bytes, id as u32 as usize);
    bytes
}

pub(crate) fn spawn(id: i32, uuid: [u8; 16], pose: EntityPose, kind: u32) -> Vec<u8> {
    spawn_with_head(id, uuid, pose, kind, 0)
}

pub(crate) fn pack_degrees(angle: f32) -> u8 {
    (angle * 256. / 360.).floor() as i32 as u8
}

pub(crate) fn angles(pose: EntityPose) -> [u8; 2] {
    pose.rotation.map(pack_degrees)
}

pub(crate) fn spawn_with_head(
    id: i32,
    uuid: [u8; 16],
    pose: EntityPose,
    kind: u32,
    head_yaw: u8,
) -> Vec<u8> {
    spawn_with_data(id, uuid, pose, kind, head_yaw, 0)
}

pub(crate) fn spawn_with_data(
    id: i32,
    uuid: [u8; 16],
    pose: EntityPose,
    kind: u32,
    head_yaw: u8,
    data: i32,
) -> Vec<u8> {
    let mut bytes = header(id);
    bytes.extend(uuid);
    put_varint(&mut bytes, kind as usize);
    for n in pose.pos {
        bytes.extend(n.to_be_bytes());
    }
    lp_vec(&mut bytes, pose.motion);
    let [yaw, pitch] = angles(pose);
    bytes.extend([pitch, yaw, head_yaw]);
    put_varint(&mut bytes, data as u32 as usize);
    bytes
}

pub(crate) fn position(id: i32, pose: EntityPose) -> Vec<u8> {
    let mut bytes = header(id);
    bytes.push(0); // PositionPath.Linear
    for n in pose.pos {
        bytes.extend(n.to_be_bytes());
    }
    for n in pose.rotation {
        bytes.extend(n.to_be_bytes());
    }
    bytes.push(pose.grounded as u8);
    bytes
}
pub(crate) fn motion(id: i32, velocity: [f64; 3]) -> Vec<u8> {
    let mut bytes = header(id);
    lp_vec(&mut bytes, velocity);
    bytes
}
pub(crate) fn collect(id: i32, player_id: i32, count: u8) -> Vec<u8> {
    let mut bytes = header(id);
    put_varint(&mut bytes, player_id as u32 as usize);
    put_varint(&mut bytes, usize::from(count));
    bytes
}
pub(crate) fn remove(id: i32) -> Vec<u8> {
    let mut bytes = vec![1];
    put_varint(&mut bytes, id as u32 as usize);
    bytes
}

impl GroundItem {
    pub fn spawn_packet(&self, registry: &RegistrySnapshot) -> io::Result<Vec<u8>> {
        if self.is_removed() {
            return Err(invalid("cannot spawn a removed item"));
        }
        let kind = registry
            .id("minecraft:entity_type", "minecraft:item")
            .ok_or_else(|| invalid("missing item entity type"))?;
        Ok(spawn(self.id, self.uuid, self.pose, kind))
    }

    pub fn metadata_packet(&self, registry: &RegistrySnapshot) -> io::Result<Vec<u8>> {
        self.metadata_packet_filtered(registry, false)
    }

    /// Only EntityDataSerializers.ITEM_STACK respects Canvas's lore setting.
    /// The tracked stack, equipment and pickup inventory keep every component.
    pub fn metadata_packet_filtered(
        &self,
        registry: &RegistrySnapshot,
        strip_lore: bool,
    ) -> io::Result<Vec<u8>> {
        self.metadata_changes(registry, strip_lore, ItemFlags::default(), true)
    }

    pub(crate) fn item_flags(&self) -> ItemFlags {
        ItemFlags {
            fire: self.on_fire,
            no_gravity: self.no_gravity,
        }
    }

    pub(crate) fn metadata_changes(
        &self,
        registry: &RegistrySnapshot,
        strip_lore: bool,
        old: ItemFlags,
        stack_changed: bool,
    ) -> io::Result<Vec<u8>> {
        let mut bytes = header(self.id);
        if self.on_fire != old.fire {
            bytes.extend([0, 0, u8::from(self.on_fire)]);
        }
        if self.no_gravity != old.no_gravity {
            bytes.extend([5, 8, u8::from(self.no_gravity)]);
        }
        if stack_changed {
            bytes.extend([8, 7]); // DATA_ITEM, ITEM_STACK
            write_stack_filtered(&mut bytes, registry, self.item(), strip_lore)?;
        }
        bytes.push(0xff);
        Ok(bytes)
    }

    pub fn position_packet(&self) -> Vec<u8> {
        position(self.id, self.pose)
    }
    pub fn motion_packet(&self) -> Vec<u8> {
        motion(self.id, self.motion())
    }
    /// CraftBukkit uses the pre-pickup count even on a partial pickup.
    pub fn collect_packet(&self, player_id: i32, count: u8) -> Vec<u8> {
        collect(self.id, player_id, count)
    }
    pub fn remove_packet(&self) -> Vec<u8> {
        remove(self.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lp_velocity_zero_scale_boundary_and_continuation() {
        for (value, expected) in [
            ([0., -0.00003, 0.], vec![0]),
            ([1.; 3], vec![0xf1, 0xff, 0xff, 0xfd, 0xff, 0xfb]),
            ([-3.; 3], vec![3, 0, 0, 0, 0, 0]),
            ([-4.; 3], vec![4, 0, 0, 0, 0, 0, 1]),
            ([-1e30; 3], vec![7, 0, 0, 0, 0, 0, 255, 255, 255, 255, 15]),
        ] {
            let mut bytes = Vec::new();
            lp_vec(&mut bytes, value);
            assert_eq!(bytes, expected);
        }
    }
}
