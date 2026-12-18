//! Entity, movement and spawn events.
use std::collections::BTreeMap;

use super::*;

payload! { EnderDragonFireballHitEvent {
    entity: Handle, targets: Vec<Handle> => set_targets, area_effect_cloud: Handle,
} }
payload! { EnderDragonFlameEvent { entity: Handle, area_effect_cloud: Handle } }
payload! { EnderDragonShootFireballEvent { entity: Handle, fireball: Handle } }
payload! { EntityAddToWorldEvent { entity: Handle, world: Handle } }
payload! { EntityJumpEvent { entity: Handle } }
payload! { EntityPathfindEvent { entity: Handle, location: Location, target_entity: Option<Handle> } }
payload! { EntityRemoveFromWorldEvent { entity: Handle, world: Handle } }
payload! { EntityTeleportEvent {
    entity: Handle, from: Location => set_from, to: Option<Location> => set_to,
} }
payload! { EntityTeleportEndGatewayEvent: (base: EntityTeleportEvent) { gateway: BlockSnapshot } }
payload! { EntityZapEvent { entity: Handle, bolt: Handle, replacement_entity: Handle } }
impl EntityZapEvent {
    pub fn transformed_entities(&self) -> &[Handle] {
        std::slice::from_ref(&self.replacement_entity)
    }

    pub fn transform_reason(&self) -> &'static str {
        "LIGHTNING"
    }
}

payload! { ExperienceOrbMergeEvent { merge_target: Handle, merge_source: Handle } }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpawnRadius(i8);

impl SpawnRadius {
    pub fn get(self) -> i8 {
        self.0
    }
}

impl TryFrom<i8> for SpawnRadius {
    type Error = InvalidField;

    fn try_from(radius: i8) -> Result<Self, Self::Error> {
        if radius < 0 {
            return Err(InvalidField {
                field: "spawn radius",
                requirement: "non-negative",
            });
        }
        Ok(Self(radius))
    }
}

payload! { PlayerNaturallySpawnCreaturesEvent {
    player: Handle, spawn_radius: SpawnRadius => set_spawn_radius,
} }

payload! { PreCreatureSpawnEvent {
    spawn_location: Location, entity_type: Key, reason: String,
} defaults { abort_spawn: bool => set_abort_spawn = false } }

payload! { PreSpawnerSpawnEvent using from_base: (base: PreCreatureSpawnEvent) { spawner_location: Location } }

impl PreSpawnerSpawnEvent {
    pub fn new(location: Location, entity_type: Key, spawner_location: Location) -> Self {
        Self::from_base(
            PreCreatureSpawnEvent::new(location, entity_type, "SPAWNER".into()),
            spawner_location,
        )
    }
}

payload! { PhantomPreSpawnEvent using from_base: (base: PreCreatureSpawnEvent) { spawning_entity: Handle } }

impl PhantomPreSpawnEvent {
    pub fn new(location: Location, spawning_entity: Handle, reason: String) -> Self {
        Self::from_base(
            PreCreatureSpawnEvent::new(location, "minecraft:phantom".into(), reason),
            spawning_entity,
        )
    }
}

payload! { SlimePathfindEvent { entity: Handle } }
payload! { SlimeChangeDirectionEvent: (base: SlimePathfindEvent) { new_yaw: f32 => set_new_yaw } }
payload! { SlimeWanderEvent: (base: SlimePathfindEvent) {} }
payload! { SlimeSwimEvent: (base: SlimeWanderEvent) {} }
payload! { SlimeTargetLivingEntityEvent: (base: SlimePathfindEvent) { target: Handle } }

payload! { EntityAttemptSmashAttackEvent {
    entity: Handle, target: Handle, weapon: ItemStack, original_result: bool,
} defaults { result: EventResult => set_result = EventResult::Default } }
payload! { EntityDamageItemEvent { entity: Handle, item: ItemStack, damage: Quantity => set_damage } }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EquipmentChange {
    pub old_item: ItemStack,
    pub new_item: ItemStack,
}

payload! { EntityEquipmentChangedEvent {
    entity: Handle, equipment_changes: BTreeMap<EquipmentSlot, EquipmentChange>,
} }
payload! { EntityInsideBlockEvent { entity: Handle, block: BlockSnapshot } }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KnockbackCause {
    Damage,
    EntityAttack,
    Explosion,
    ShieldBlock,
    SweepAttack,
    Push,
    Unknown,
}

payload! { EntityKnockbackEvent {
    entity: Handle, cause: KnockbackCause, knockback: Vector => set_knockback,
} }
payload! { EntityPushedByEntityAttackEvent: (base: EntityKnockbackEvent) { pushed_by: Handle } }
payload! { EntityKnockbackByEntityEvent: (base: EntityPushedByEntityAttackEvent) { knockback_strength: f32 } }
impl EntityPushedByEntityAttackEvent {
    pub fn acceleration(&self) -> Vector {
        self.base().knockback()
    }

    pub fn set_acceleration(&self, acceleration: Vector) {
        self.base().set_knockback(acceleration);
    }
}

impl EntityKnockbackByEntityEvent {
    pub fn hit_by(&self) -> Handle {
        *self.base().pushed_by()
    }
}

payload! { EntityLandEvent { entity: Handle, block: BlockSnapshot, fall_distance: FallDistance => set_fall_distance } }
payload! { EntityLoadCrossbowEvent {
    entity: Handle, crossbow: ItemStack, hand: EquipmentSlot,
} defaults { consume_item: bool => set_consume_item = true } }
payload! { EntityLungeEvent { entity: Handle, lunge_power: i32 => set_lunge_power } }
payload! { EntityMoveEvent { entity: Handle, from: Location => set_from, to: Location => set_to } }

impl EntityMoveEvent {
    pub fn has_changed_position(&self) -> bool {
        self.has_explicitly_changed_position() || self.from().world != self.to().world
    }

    pub fn has_explicitly_changed_position(&self) -> bool {
        self.from().position != self.to().position
    }

    pub fn has_changed_block(&self) -> bool {
        self.has_explicitly_changed_block() || self.from().world != self.to().world
    }

    pub fn has_explicitly_changed_block(&self) -> bool {
        self.from().block_position() != self.to().block_position()
    }

    pub fn has_changed_orientation(&self) -> bool {
        self.from().pitch != self.to().pitch || self.from().yaw != self.to().yaw
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortalType {
    Nether,
    Ender,
    EndGateway,
    Custom,
}

payload! { EntityPortalReadyEvent {
    entity: Handle, target_world: Option<Handle> => set_target_world, portal_type: PortalType,
} }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HookState {
    Unhooked,
    HookedEntity,
    Bobbing,
}

payload! { FishHookStateChangeEvent { entity: Handle, new_hook_state: HookState } }
payload! { SulfurCubeSwallowItemEvent {
    entity: Handle, player: Handle, old_item: ItemStack, new_item: ItemStack => set_new_item,
} }
payload! { TameableDeathMessageEvent { entity: Handle, death_message: Component => set_death_message } }
