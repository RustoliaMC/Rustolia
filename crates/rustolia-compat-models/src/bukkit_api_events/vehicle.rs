//! Bukkit vehicle event payloads.

use super::{Block, Event, EventKind, EventPayload, Handle, Vector};

event!(VehicleBlockCollisionEvent: VehicleCollisionEvent, async = base, cancel = none, {
    block: Block,
    velocity: Vector,
});
impl VehicleBlockCollisionEvent {
    pub fn new(vehicle: Handle, block: Block, velocity: Vector) -> Self {
        Self {
            base: VehicleCollisionEvent::new(vehicle),
            block,
            velocity,
        }
    }
    pub fn block(&self) -> Block {
        self.block
    }
    pub fn velocity(&self) -> Vector {
        self.velocity
    }
}

event!(VehicleCollisionEvent: VehicleEvent, async = base, cancel = none, {
});
impl VehicleCollisionEvent {
    pub(crate) fn new(vehicle: Handle) -> Self {
        Self {
            base: VehicleEvent::new(vehicle),
        }
    }
}

event!(VehicleEvent, async = sync, cancel = none, {
    vehicle: Handle,
});
impl VehicleEvent {
    pub(crate) fn new(vehicle: Handle) -> Self {
        Self { vehicle }
    }
    pub fn vehicle(&self) -> Handle {
        self.vehicle
    }
}
