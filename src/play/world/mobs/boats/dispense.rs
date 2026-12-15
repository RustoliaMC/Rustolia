//! MinecartDispenseItemBehavior and BoatDispenseItemBehavior choose the
//! location before Bukkit gets a chance to edit the destination vector.
use super::*;
use crate::redstone::{DIRECTIONS, rail};

impl Boat {
    pub(in crate::play::world) fn dispense_kind(item: &Item) -> Option<&'static str> {
        Self::cart_item(&item.id).or_else(|| Self::for_item(&item.id))
    }

    pub(in crate::play::world) fn dispense_pose(
        registry: &RegistrySnapshot,
        kind: &str,
        source: [i32; 3],
        face: usize,
        front: &BlockState,
        below: Option<&BlockState>,
    ) -> io::Result<Option<EntityPose>> {
        let [x, y, z] = source.map(f64::from);
        let [dx, dy, dz] = DIRECTIONS[face].map(f64::from);
        let empty = registry.is_air(front);
        let mut pose = EntityPose::default();
        if Self::cart_item(kind).is_some() {
            let slope = |b: &BlockState| {
                registry
                    .block_id(b)
                    .and_then(|id| registry.block_state(id))
                    .filter(|s| rail::rail(&s.name))
                    .map(|s| cart::slope(rail::shape(s)))
            };
            let adjustment = if let Some(ascending) = slope(front) {
                if ascending { 0.6 } else { 0.1 }
            } else if empty && let Some(ascending) = below.and_then(slope) {
                if face != 0 && ascending { -0.4 } else { -0.9 }
            } else {
                return Ok(None);
            };
            pose.pos = [
                x + 0.5 + dx * 1.125,
                y + dy + adjustment,
                z + 0.5 + dz * 1.125,
            ];
        } else {
            let adjustment = if crate::fluids::containers::submerged(registry, Some(front))? {
                1.
            } else if empty && crate::fluids::containers::submerged(registry, below)? {
                0.
            } else {
                return Ok(None);
            };
            let outside = 0.5625 + WIDTH / 2.;
            pose.pos = [
                x + 0.5 + dx * outside,
                y + 0.5 + dy * 1.125 + adjustment,
                z + 0.5 + dz * outside,
            ];
            pose.rotation[0] = [270., 270., 180., 0., 90., 270.][face];
        }
        Ok(Some(pose))
    }
}

impl Simulation {
    pub(in crate::play::world) fn prepare_vehicle(
        &self,
        kind: &'static str,
        pose: EntityPose,
    ) -> io::Result<Boat> {
        let mut uuid = [0; 16];
        getrandom::fill(&mut uuid).map_err(io::Error::other)?;
        uuid[6] = uuid[6] & 15 | 64;
        uuid[8] = uuid[8] & 63 | 128;
        Ok(Boat::new(self.allocate()?, uuid, kind, pose))
    }

    pub(in crate::play::world) fn publish_vehicle(&self, vehicle: Boat) {
        self.boats
            .lock()
            .unwrap()
            .entry(vehicle.pose.chunk())
            .or_default()
            .push(vehicle);
    }
}
