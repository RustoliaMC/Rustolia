// SPDX-License-Identifier: GPL-3.0-only
use crate::{
    Uuid,
    pdc::NamespacedKey,
    text::Component,
    world::{Location, Vector3},
};
#[derive(Clone, Debug)]
pub struct Entity {
    pub id: i32,
    pub uuid: Uuid,
    pub kind: NamespacedKey,
    pub location: Location,
    pub velocity: [f64; 3],
    pub custom_name: Option<Component>,
}
impl Entity {
    pub fn teleport_async(
        &self,
        ctx: &crate::PluginContext,
        target: Location,
        on_complete: Option<crate::scheduler::Task>,
    ) -> crate::Result {
        ctx.teleport_entity_async(self.uuid, target, on_complete)
    }
}
/// Point-in-time view of an entity. `pdc` is an opaque container handle that
/// can be used with `PdcTarget::Container`.
#[derive(Clone, Debug)]
pub struct EntitySnapshot {
    pub id: i32,
    pub unique_id: Uuid,
    pub kind: NamespacedKey,
    pub position: Location,
    pub velocity: Vector3,
    pub custom_name: Option<Component>,
    pub pdc: u64,
}
