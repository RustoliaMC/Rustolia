// SPDX-License-Identifier: GPL-3.0-only
use crate::{
    HostBridge, PluginContext, Result, Uuid,
    pdc::NamespacedKey,
    scheduler::BoundEntityScheduler,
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
    pub fn scheduler<'a>(&self, ctx: &'a PluginContext) -> BoundEntityScheduler<'a> {
        BoundEntityScheduler(ctx.entity(), self.uuid)
    }

    pub fn state(&self, ctx: &PluginContext) -> Result<EntityState> {
        ctx.entity_state(self.uuid)
    }

    pub fn living<'a>(&self, ctx: &'a PluginContext) -> Result<Option<LivingEntity<'a>>> {
        Ok(self.state(ctx)?.living.map(|_| LivingEntity {
            id: self.uuid,
            host: ctx.0.as_ref(),
        }))
    }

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

/// Optional state queried separately so existing entity snapshot literals and
/// component guests keep the original snapshot format.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EntityState {
    pub flags: Option<u8>,
    pub living: Option<LivingEntityState>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LivingEntityState {
    pub health: Option<f32>,
    pub max_health: Option<f64>,
}

impl EntitySnapshot {
    pub fn state(&self, ctx: &PluginContext) -> Result<EntityState> {
        ctx.entity_state(self.unique_id)
    }
}

pub struct LivingEntity<'a> {
    pub id: Uuid,
    host: &'a dyn HostBridge,
}

impl LivingEntity<'_> {
    pub fn state(&self) -> Result<LivingEntityState> {
        self.host
            .entity_state(self.id)?
            .living
            .ok_or_else(|| "entity is no longer living".into())
    }

    pub fn set_health(&self, health: f32) -> Result {
        self.host.set_living_entity_health(self.id, health)
    }
}
