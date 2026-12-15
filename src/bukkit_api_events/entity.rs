//! Bukkit entity event payloads.

use super::{
    Block, BlockFace, BlockState, Cancellable, DamageSource, DragonPhase, DyeColor, EntitySnapshot,
    Event, EventKind, EventPayload, Handle, ItemStack, Key, Location, PayloadError, PortalType,
    Pose, SoundCategory, Vector,
};
use std::collections::BTreeMap;
use std::sync::Arc;

java_enum!(TargetReason {
    TargetDied => "TARGET_DIED",
    ClosestPlayer => "CLOSEST_PLAYER",
    TargetAttackedEntity => "TARGET_ATTACKED_ENTITY",
    PigZombieTarget => "PIG_ZOMBIE_TARGET",
    ForgotTarget => "FORGOT_TARGET",
    TargetAttackedOwner => "TARGET_ATTACKED_OWNER",
    OwnerAttackedTarget => "OWNER_ATTACKED_TARGET",
    RandomTarget => "RANDOM_TARGET",
    DefendVillage => "DEFEND_VILLAGE",
    TargetAttackedNearbyEntity => "TARGET_ATTACKED_NEARBY_ENTITY",
    ReinforcementTarget => "REINFORCEMENT_TARGET",
    Collision => "COLLISION",
    Custom => "CUSTOM",
    ClosestEntity => "CLOSEST_ENTITY",
    FollowLeader => "FOLLOW_LEADER",
    Tempt => "TEMPT",
    TargetOtherLevel => "TARGET_OTHER_LEVEL",
    TargetInvalid => "TARGET_INVALID",
    Unknown => "UNKNOWN",
});

java_enum!(EntityRemoveCause {
    Death => "DEATH",
    Despawn => "DESPAWN",
    Drop => "DROP",
    EnterBlock => "ENTER_BLOCK",
    Explode => "EXPLODE",
    Hit => "HIT",
    Merge => "MERGE",
    OutOfWorld => "OUT_OF_WORLD",
    Pickup => "PICKUP",
    PlayerQuit => "PLAYER_QUIT",
    Plugin => "PLUGIN",
    Transformation => "TRANSFORMATION",
    Unload => "UNLOAD",
    Discard => "DISCARD",
});

java_enum!(RegainReason {
    Regen => "REGEN",
    Satiated => "SATIATED",
    Eating => "EATING",
    EnderCrystal => "ENDER_CRYSTAL",
    Magic => "MAGIC",
    MagicRegen => "MAGIC_REGEN",
    WitherSpawn => "WITHER_SPAWN",
    Wither => "WITHER",
    Custom => "CUSTOM",
});

java_enum!(KnockbackCause {
    Damage => "DAMAGE",
    EntityAttack => "ENTITY_ATTACK",
    Explosion => "EXPLOSION",
    ShieldBlock => "SHIELD_BLOCK",
    SweepAttack => "SWEEP_ATTACK",
    Unknown => "UNKNOWN",
});

java_enum!(DamageModifier {
    Base => "BASE",
    InvulnerabilityReduction => "INVULNERABILITY_REDUCTION",
    Freezing => "FREEZING",
    HardHat => "HARD_HAT",
    Blocking => "BLOCKING",
    Armor => "ARMOR",
    Resistance => "RESISTANCE",
    Magic => "MAGIC",
    Absorption => "ABSORPTION",
});

java_enum!(DamageCause {
    Kill => "KILL",
    WorldBorder => "WORLD_BORDER",
    Contact => "CONTACT",
    EntityAttack => "ENTITY_ATTACK",
    EntitySweepAttack => "ENTITY_SWEEP_ATTACK",
    Projectile => "PROJECTILE",
    Suffocation => "SUFFOCATION",
    Fall => "FALL",
    Fire => "FIRE",
    FireTick => "FIRE_TICK",
    Melting => "MELTING",
    Lava => "LAVA",
    Drowning => "DROWNING",
    BlockExplosion => "BLOCK_EXPLOSION",
    EntityExplosion => "ENTITY_EXPLOSION",
    Void => "VOID",
    Lightning => "LIGHTNING",
    Suicide => "SUICIDE",
    Starvation => "STARVATION",
    Poison => "POISON",
    Magic => "MAGIC",
    Wither => "WITHER",
    FallingBlock => "FALLING_BLOCK",
    Thorns => "THORNS",
    DragonBreath => "DRAGON_BREATH",
    FlyIntoWall => "FLY_INTO_WALL",
    HotFloor => "HOT_FLOOR",
    Campfire => "CAMPFIRE",
    Cramming => "CRAMMING",
    Dryout => "DRYOUT",
    Freeze => "FREEZE",
    SonicBoom => "SONIC_BOOM",
    Custom => "CUSTOM",
});

java_enum!(SpawnReason {
    Natural => "NATURAL",
    Jockey => "JOCKEY",
    ChunkGen => "CHUNK_GEN",
    Spawner => "SPAWNER",
    TrialSpawner => "TRIAL_SPAWNER",
    Egg => "EGG",
    SpawnerEgg => "SPAWNER_EGG",
    Lightning => "LIGHTNING",
    BuildSnowman => "BUILD_SNOWMAN",
    BuildIrongolem => "BUILD_IRONGOLEM",
    BuildCoppergolem => "BUILD_COPPERGOLEM",
    BuildWither => "BUILD_WITHER",
    VillageDefense => "VILLAGE_DEFENSE",
    VillageInvasion => "VILLAGE_INVASION",
    Breeding => "BREEDING",
    SlimeSplit => "SLIME_SPLIT",
    Reinforcements => "REINFORCEMENTS",
    NetherPortal => "NETHER_PORTAL",
    DispenseEgg => "DISPENSE_EGG",
    Infection => "INFECTION",
    Cured => "CURED",
    OcelotBaby => "OCELOT_BABY",
    SilverfishBlock => "SILVERFISH_BLOCK",
    Mount => "MOUNT",
    Trap => "TRAP",
    EnderPearl => "ENDER_PEARL",
    ShoulderEntity => "SHOULDER_ENTITY",
    Drowned => "DROWNED",
    Sheared => "SHEARED",
    Explosion => "EXPLOSION",
    Raid => "RAID",
    Patrol => "PATROL",
    Beehive => "BEEHIVE",
    PiglinZombified => "PIGLIN_ZOMBIFIED",
    Spell => "SPELL",
    Frozen => "FROZEN",
    Metamorphosis => "METAMORPHOSIS",
    Duplication => "DUPLICATION",
    Command => "COMMAND",
    Enchantment => "ENCHANTMENT",
    OminousItemSpawner => "OMINOUS_ITEM_SPAWNER",
    Bucket => "BUCKET",
    PotionEffect => "POTION_EFFECT",
    Reanimate => "REANIMATE",
    Rehydration => "REHYDRATION",
    Custom => "CUSTOM",
    Default => "DEFAULT",
});

event!(CreatureSpawnEvent: EntitySpawnEvent, async = base, cancel = yes(base), {
    spawn_reason: SpawnReason,
});
impl CreatureSpawnEvent {
    pub fn new(spawnee: EntitySnapshot, spawn_reason: SpawnReason) -> Self {
        Self {
            base: EntitySpawnEvent::new(spawnee),
            spawn_reason,
        }
    }
    pub fn spawn_reason(&self) -> SpawnReason {
        self.spawn_reason
    }
}

event!(EnderDragonChangePhaseEvent: EntityEvent, async = base, cancel = yes(flag), {
    current_phase: Option<DragonPhase>,
    new_phase: DragonPhase,
    cancelled: bool,
});
impl EnderDragonChangePhaseEvent {
    pub fn new(
        ender_dragon: EntitySnapshot,
        current_phase: Option<DragonPhase>,
        new_phase: DragonPhase,
    ) -> Self {
        Self {
            base: EntityEvent::new(ender_dragon),
            current_phase,
            new_phase,
            cancelled: false,
        }
    }
    pub fn current_phase(&self) -> Option<DragonPhase> {
        self.current_phase
    }
    pub fn new_phase(&self) -> DragonPhase {
        self.new_phase
    }
    pub fn set_new_phase(&mut self, phase: DragonPhase) {
        self.new_phase = phase;
    }
}

event!(EntityAirChangeEvent: EntityEvent, async = base, cancel = yes(flag), {
    amount: i32,
    cancelled: bool,
});
impl EntityAirChangeEvent {
    pub fn new(entity: EntitySnapshot, amount: i32) -> Self {
        Self {
            base: EntityEvent::new(entity),
            amount,
            cancelled: false,
        }
    }
    pub fn amount(&self) -> i32 {
        self.amount
    }
    pub fn set_amount(&mut self, value: i32) {
        self.amount = value;
    }
}

event!(EntityCreatePortalEvent: EntityEvent, async = base, cancel = yes(flag), {
    blocks: Vec<BlockState>,
    kind: PortalType,
    cancelled: bool,
});
impl EntityCreatePortalEvent {
    pub fn new(living_entity: EntitySnapshot, blocks: Vec<BlockState>, kind: PortalType) -> Self {
        Self {
            base: EntityEvent::new(living_entity),
            blocks,
            kind,
            cancelled: false,
        }
    }
    pub fn blocks(&self) -> &[BlockState] {
        &self.blocks
    }
    pub fn blocks_mut(&mut self) -> &mut Vec<BlockState> {
        &mut self.blocks
    }
    pub fn portal_type(&self) -> PortalType {
        self.kind
    }
}

event!(EntityDamageByBlockEvent: EntityDamageEvent, async = base, cancel = yes(base), {
    damager: Option<Block>,
    damager_state: Option<BlockState>,
});
impl EntityDamageByBlockEvent {
    pub fn damager(&self) -> Option<Block> {
        self.damager
    }
    pub fn damager_block_state(&self) -> Option<&BlockState> {
        self.damager_state.as_ref()
    }
    pub fn new(
        base: EntityDamageEvent,
        damager: Option<Block>,
        damager_state: Option<BlockState>,
    ) -> Self {
        Self {
            base,
            damager,
            damager_state,
        }
    }
}

event!(EntityDamageEvent: EntityEvent, async = base, cancel = yes(flag), {
    modifiers: BTreeMap<DamageModifier, f64>,
    modifier_functions: BTreeMap<DamageModifier, DamageFunction>,
    originals: BTreeMap<DamageModifier, f64>,
    cause: DamageCause,
    damage_source: DamageSource,
    cancelled: bool,
});
impl EntityDamageEvent {
    pub fn cause(&self) -> DamageCause {
        self.cause
    }
    pub fn damage_source(&self) -> &DamageSource {
        &self.damage_source
    }
    pub fn new(
        entity: EntitySnapshot,
        cause: DamageCause,
        source: DamageSource,
        damage: f64,
    ) -> Self {
        let modifiers = BTreeMap::from([(DamageModifier::Base, damage)]);
        Self {
            base: EntityEvent::new(entity),
            cause,
            damage_source: source,
            originals: modifiers.clone(),
            modifiers,
            modifier_functions: BTreeMap::from([(
                DamageModifier::Base,
                DamageFunction::new(|_| -0.0),
            )]),
            cancelled: false,
        }
    }

    pub fn with_modifiers(
        entity: EntitySnapshot,
        cause: DamageCause,
        source: DamageSource,
        modifiers: BTreeMap<DamageModifier, f64>,
        modifier_functions: BTreeMap<DamageModifier, DamageFunction>,
    ) -> Result<Self, PayloadError> {
        if !modifiers.contains_key(&DamageModifier::Base)
            || modifiers.keys().ne(modifier_functions.keys())
        {
            return Err(PayloadError::InvalidDamageModifiers);
        }
        Ok(Self {
            base: EntityEvent::new(entity),
            cause,
            damage_source: source,
            originals: modifiers.clone(),
            modifiers,
            modifier_functions,
            cancelled: false,
        })
    }

    pub fn original_damage(&self, modifier: DamageModifier) -> f64 {
        self.originals.get(&modifier).copied().unwrap_or(0.0)
    }
    pub fn modifier_damage(&self, modifier: DamageModifier) -> f64 {
        self.modifiers.get(&modifier).copied().unwrap_or(0.0)
    }
    pub fn is_applicable(&self, modifier: DamageModifier) -> bool {
        self.modifiers.contains_key(&modifier)
    }
    pub fn damage(&self) -> f64 {
        self.modifier_damage(DamageModifier::Base)
    }
    pub fn final_damage(&self) -> f64 {
        self.modifiers
            .values()
            .fold(0.0, |sum, damage| sum + damage)
    }

    pub fn set_modifier_damage(
        &mut self,
        modifier: DamageModifier,
        damage: f64,
    ) -> Result<(), PayloadError> {
        let value = self
            .modifiers
            .get_mut(&modifier)
            .ok_or(PayloadError::InapplicableDamageModifier)?;
        *value = damage;
        Ok(())
    }

    pub fn set_damage(&mut self, damage: f64) {
        let mut remaining = damage;
        let mut old_remaining = self.damage();
        let mut adjusted = self.modifiers.clone();
        for (modifier, value) in &mut adjusted {
            let formula = &self.modifier_functions[modifier].0;
            let new_vanilla = formula(remaining);
            let old_vanilla = formula(old_remaining);
            let old = *value;
            let updated = old - (old_vanilla - new_vanilla);
            // Java Math.min/max propagates NaN and preserves signed zero.
            *value = if updated.is_nan() {
                updated
            } else if old > 0.0 {
                if updated > 0.0 { updated } else { 0.0 }
            } else if updated.is_sign_negative() {
                updated
            } else {
                0.0
            };
            remaining += new_vanilla;
            old_remaining += old_vanilla;
        }
        adjusted.insert(DamageModifier::Base, damage);
        self.modifiers = adjusted;
    }
}

event!(EntityDeathEvent: EntityEvent, async = base, cancel = yes(flag), {
    damage_source: DamageSource,
    drops: Vec<ItemStack>,
    drop_exp: i32,
    revive_health: f64,
    should_play_death_sound: bool,
    death_sound: Option<Key>,
    death_sound_category: Option<SoundCategory>,
    death_sound_volume: f32,
    death_sound_pitch: f32,
    cancelled: bool,
    max_health: f64,
});
impl EntityDeathEvent {
    pub fn damage_source(&self) -> &DamageSource {
        &self.damage_source
    }
    pub fn dropped_exp(&self) -> i32 {
        self.drop_exp
    }
    pub fn set_dropped_exp(&mut self, value: i32) {
        self.drop_exp = value;
    }
    pub fn drops(&self) -> &[ItemStack] {
        &self.drops
    }
    pub fn drops_mut(&mut self) -> &mut Vec<ItemStack> {
        &mut self.drops
    }
    pub fn revive_health(&self) -> f64 {
        self.revive_health
    }
    pub fn should_play_death_sound(&self) -> bool {
        self.should_play_death_sound
    }
    pub fn set_should_play_death_sound(&mut self, value: bool) {
        self.should_play_death_sound = value;
    }
    pub fn death_sound(&self) -> Option<&str> {
        self.death_sound.as_deref()
    }
    pub fn set_death_sound(&mut self, value: Option<Key>) {
        self.death_sound = value;
    }
    pub fn death_sound_category(&self) -> Option<SoundCategory> {
        self.death_sound_category
    }
    pub fn set_death_sound_category(&mut self, value: Option<SoundCategory>) {
        self.death_sound_category = value;
    }
    pub fn death_sound_volume(&self) -> f32 {
        self.death_sound_volume
    }
    pub fn set_death_sound_volume(&mut self, value: f32) {
        self.death_sound_volume = value;
    }
    pub fn death_sound_pitch(&self) -> f32 {
        self.death_sound_pitch
    }
    pub fn set_death_sound_pitch(&mut self, value: f32) {
        self.death_sound_pitch = value;
    }
    /// Capture the entity's current maximum health for revive-health validation.
    pub fn new(
        entity: EntitySnapshot,
        damage_source: DamageSource,
        drops: Vec<ItemStack>,
        max_health: f64,
    ) -> Self {
        Self::with_experience(entity, damage_source, drops, max_health, 0)
    }

    pub fn with_experience(
        entity: EntitySnapshot,
        damage_source: DamageSource,
        drops: Vec<ItemStack>,
        max_health: f64,
        drop_exp: i32,
    ) -> Self {
        Self {
            base: EntityEvent::new(entity),
            damage_source,
            drops,
            drop_exp,
            max_health,
            revive_health: 0.0,
            should_play_death_sound: false,
            death_sound: None,
            death_sound_category: None,
            death_sound_volume: 0.0,
            death_sound_pitch: 0.0,
            cancelled: false,
        }
    }

    pub fn set_revive_health(&mut self, health: f64) -> Result<(), PayloadError> {
        if (self.max_health != 0.0 && health <= 0.0) || health > self.max_health {
            return Err(PayloadError::InvalidReviveHealth);
        }
        self.revive_health = health;
        Ok(())
    }
}

event!(EntityDyeEvent: EntityEvent, async = base, cancel = yes(flag), {
    player: Option<Handle>,
    dye_color: DyeColor,
    cancelled: bool,
});
impl EntityDyeEvent {
    pub fn new(entity: EntitySnapshot, dye_color: DyeColor, player: Option<Handle>) -> Self {
        Self {
            base: EntityEvent::new(entity),
            player,
            dye_color,
            cancelled: false,
        }
    }
    pub fn color(&self) -> DyeColor {
        self.dye_color
    }
    pub fn set_color(&mut self, value: DyeColor) {
        self.dye_color = value;
    }
    pub fn player(&self) -> Option<Handle> {
        self.player
    }
}

event!(EntityEvent, async = sync, cancel = none, {
    entity: EntitySnapshot,
});
impl EntityEvent {
    pub(crate) fn new(entity: EntitySnapshot) -> Self {
        Self { entity }
    }
    pub fn entity(&self) -> Handle {
        self.entity.handle
    }
    pub fn entity_type(&self) -> &str {
        &self.entity.entity_type
    }
    pub fn entity_snapshot(&self) -> &EntitySnapshot {
        &self.entity
    }
}

event!(EntityKnockbackByEntityEvent: EntityKnockbackEvent, async = base, cancel = yes(base), {
    source: Handle,
});
impl EntityKnockbackByEntityEvent {
    pub fn new(
        entity: EntitySnapshot,
        source: Handle,
        cause: KnockbackCause,
        force: f64,
        raw_knockback: Vector,
        knockback: Vector,
    ) -> Self {
        Self {
            base: EntityKnockbackEvent::new(entity, cause, force, raw_knockback, knockback),
            source,
        }
    }
    pub fn source_entity(&self) -> Handle {
        self.source
    }
}

event!(EntityKnockbackEvent: EntityEvent, async = base, cancel = yes(flag), {
    cause: KnockbackCause,
    force: f64,
    raw_knockback: Vector,
    final_knockback: Vector,
    cancelled: bool,
});
impl EntityKnockbackEvent {
    pub fn new(
        entity: EntitySnapshot,
        cause: KnockbackCause,
        force: f64,
        raw_knockback: Vector,
        knockback: Vector,
    ) -> Self {
        Self {
            base: EntityEvent::new(entity),
            cause,
            force,
            raw_knockback,
            final_knockback: knockback,
            cancelled: false,
        }
    }
    pub fn cause(&self) -> KnockbackCause {
        self.cause
    }
    pub fn force(&self) -> f64 {
        self.force
    }
    pub fn knockback(&self) -> Vector {
        self.raw_knockback
    }
    pub fn final_knockback(&self) -> Vector {
        self.final_knockback
    }
    pub fn set_final_knockback(&mut self, knockback: Vector) {
        self.final_knockback = knockback;
    }
}

event!(EntityPortalEvent: EntityTeleportEvent, async = base, cancel = yes(base), {
    kind: PortalType,
    search_radius: i32,
    can_create_portal: bool,
    creation_radius: i32,
});
impl EntityPortalEvent {
    pub fn with_portal_settings(
        entity: EntitySnapshot,
        from: Location,
        to: Option<Location>,
        search_radius: i32,
        can_create_portal: bool,
        creation_radius: i32,
        portal_type: PortalType,
    ) -> Self {
        Self {
            base: EntityTeleportEvent::new(entity, from, to),
            kind: portal_type,
            search_radius,
            can_create_portal,
            creation_radius,
        }
    }
    pub fn portal_type(&self) -> PortalType {
        self.kind
    }
    pub fn set_search_radius(&mut self, value: i32) {
        self.search_radius = value;
    }
    pub fn search_radius(&self) -> i32 {
        self.search_radius
    }
    pub fn can_create_portal(&self) -> bool {
        self.can_create_portal
    }
    pub fn set_can_create_portal(&mut self, value: bool) {
        self.can_create_portal = value;
    }
    pub fn set_creation_radius(&mut self, value: i32) {
        self.creation_radius = value;
    }
    pub fn creation_radius(&self) -> i32 {
        self.creation_radius
    }
    pub fn new(entity: EntitySnapshot, from: Location, to: Option<Location>) -> Self {
        Self::with_search_radius(entity, from, to, 128)
    }
    pub fn with_search_radius(
        entity: EntitySnapshot,
        from: Location,
        to: Option<Location>,
        radius: i32,
    ) -> Self {
        Self::with_portal_settings(entity, from, to, radius, true, 16, PortalType::Custom)
    }
}

event!(EntityPortalExitEvent: EntityTeleportEvent, async = base, cancel = yes(base), {
    before: Vector,
    after: Vector,
});
impl EntityPortalExitEvent {
    pub fn new(
        entity: EntitySnapshot,
        from: Location,
        to: Option<Location>,
        before: Vector,
        after: Vector,
    ) -> Self {
        Self {
            base: EntityTeleportEvent::new(entity, from, to),
            before,
            after,
        }
    }
    pub fn before(&self) -> Vector {
        self.before
    }
    pub fn after(&self) -> Vector {
        self.after
    }
    pub fn set_after(&mut self, value: Vector) {
        self.after = value;
    }
}

event!(EntityPoseChangeEvent: EntityEvent, async = base, cancel = none, {
    pose: Pose,
});
impl EntityPoseChangeEvent {
    pub fn new(entity: EntitySnapshot, pose: Pose) -> Self {
        Self {
            base: EntityEvent::new(entity),
            pose,
        }
    }
    pub fn pose(&self) -> Pose {
        self.pose
    }
}

event!(EntityRegainHealthEvent: EntityEvent, async = base, cancel = yes(flag), {
    amount: f64,
    regain_reason: RegainReason,
    is_fast_regen: bool,
    cancelled: bool,
});
impl EntityRegainHealthEvent {
    pub fn with_fast_regen(
        entity: EntitySnapshot,
        amount: f64,
        regain_reason: RegainReason,
        is_fast_regen: bool,
    ) -> Self {
        Self {
            base: EntityEvent::new(entity),
            amount,
            regain_reason,
            is_fast_regen,
            cancelled: false,
        }
    }
    pub fn amount(&self) -> f64 {
        self.amount
    }
    pub fn set_amount(&mut self, value: f64) {
        self.amount = value;
    }
    pub fn regain_reason(&self) -> RegainReason {
        self.regain_reason
    }
    pub fn is_fast_regen(&self) -> bool {
        self.is_fast_regen
    }
    pub fn new(entity: EntitySnapshot, amount: f64, reason: RegainReason) -> Self {
        Self::with_fast_regen(entity, amount, reason, false)
    }
}

event!(EntityRemoveEvent: EntityEvent, async = base, cancel = none, {
    cause: EntityRemoveCause,
});
impl EntityRemoveEvent {
    pub fn new(entity: EntitySnapshot, cause: EntityRemoveCause) -> Self {
        Self {
            base: EntityEvent::new(entity),
            cause,
        }
    }
    pub fn cause(&self) -> EntityRemoveCause {
        self.cause
    }
}

event!(EntitySpawnEvent: EntityEvent, async = base, cancel = yes(flag), {
    cancelled: bool,
});
impl EntitySpawnEvent {
    pub fn new(spawnee: EntitySnapshot) -> Self {
        Self {
            base: EntityEvent::new(spawnee),
            cancelled: false,
        }
    }
    pub fn location(&self) -> Location {
        self.entity_snapshot().location
    }
}

event!(EntityTargetEvent: EntityEvent, async = base, cancel = yes(flag), {
    target: Option<Handle>,
    reason: TargetReason,
    cancelled: bool,
});
impl EntityTargetEvent {
    pub fn new(entity: EntitySnapshot, target: Option<Handle>, reason: TargetReason) -> Self {
        Self {
            base: EntityEvent::new(entity),
            target,
            reason,
            cancelled: false,
        }
    }
    pub fn reason(&self) -> TargetReason {
        self.reason
    }
    pub fn target(&self) -> Option<Handle> {
        self.target
    }
    pub fn set_target(&mut self, value: Option<Handle>) {
        self.target = value;
    }
}

event!(EntityTeleportEvent: EntityEvent, async = base, cancel = yes(flag), {
    from: Location,
    to: Option<Location>,
    cancelled: bool,
});
impl EntityTeleportEvent {
    pub fn new(entity: EntitySnapshot, from: Location, to: Option<Location>) -> Self {
        Self {
            base: EntityEvent::new(entity),
            from,
            to,
            cancelled: false,
        }
    }
    pub fn from(&self) -> Location {
        self.from
    }
    pub fn set_from(&mut self, value: Location) {
        self.from = value;
    }
    pub fn to(&self) -> Option<Location> {
        self.to
    }
    pub fn set_to(&mut self, to: Option<Location>) {
        self.to = to;
    }
}

event!(EntityToggleSwimEvent: EntityEvent, async = base, cancel = yes(flag), {
    is_swimming: bool,
    cancelled: bool,
});
impl EntityToggleSwimEvent {
    pub fn new(living_entity: EntitySnapshot, is_swimming: bool) -> Self {
        Self {
            base: EntityEvent::new(living_entity),
            is_swimming,
            cancelled: false,
        }
    }
    pub fn is_swimming(&self) -> bool {
        self.is_swimming
    }
}

event!(FoodLevelChangeEvent: EntityEvent, async = base, cancel = yes(flag), {
    level: i32,
    item: Option<ItemStack>,
    cancelled: bool,
});
impl FoodLevelChangeEvent {
    pub fn with_item(human: EntitySnapshot, level: i32, item: Option<ItemStack>) -> Self {
        Self {
            base: EntityEvent::new(human),
            level,
            item,
            cancelled: false,
        }
    }
    pub fn food_level(&self) -> i32 {
        self.level
    }
    pub fn new(entity: EntitySnapshot, level: i32) -> Self {
        Self::with_item(entity, level, None)
    }
    pub fn item(&self) -> Option<&ItemStack> {
        self.item.as_ref()
    }
    pub fn set_food_level(&mut self, level: i32) {
        self.level = level.max(0);
    }
}

event!(ItemDespawnEvent: EntityEvent, async = base, cancel = yes(flag), {
    location: Location,
    cancelled: bool,
});
impl ItemDespawnEvent {
    pub fn new(despawnee: EntitySnapshot, location: Location) -> Self {
        Self {
            base: EntityEvent::new(despawnee),
            location,
            cancelled: false,
        }
    }
    pub fn location(&self) -> Location {
        self.location
    }
}

event!(ItemMergeEvent: EntityEvent, async = base, cancel = yes(flag), {
    target: Handle,
    cancelled: bool,
});
impl ItemMergeEvent {
    pub fn new(item: EntitySnapshot, target: Handle) -> Self {
        Self {
            base: EntityEvent::new(item),
            target,
            cancelled: false,
        }
    }
    pub fn target(&self) -> Handle {
        self.target
    }
}

event!(ItemSpawnEvent: EntitySpawnEvent, async = base, cancel = yes(base), {
});
impl ItemSpawnEvent {
    pub fn new(spawnee: EntitySnapshot) -> Self {
        Self {
            base: EntitySpawnEvent::new(spawnee),
        }
    }
}

event!(ProjectileHitEvent: EntityEvent, async = base, cancel = yes(flag), {
    hit_entity: Option<Handle>,
    hit_block: Option<Block>,
    hit_face: Option<BlockFace>,
    cancelled: bool,
});
impl ProjectileHitEvent {
    pub fn new(
        projectile: EntitySnapshot,
        hit_entity: Option<Handle>,
        hit_block: Option<Block>,
        hit_face: Option<BlockFace>,
    ) -> Self {
        Self {
            base: EntityEvent::new(projectile),
            hit_entity,
            hit_block,
            hit_face,
            cancelled: false,
        }
    }
    pub fn hit_entity(&self) -> Option<Handle> {
        self.hit_entity
    }
    pub fn hit_block(&self) -> Option<Block> {
        self.hit_block
    }
    pub fn hit_block_face(&self) -> Option<BlockFace> {
        self.hit_face
    }
}

event!(SheepDyeWoolEvent: EntityDyeEvent, async = base, cancel = yes(base), {
});
impl SheepDyeWoolEvent {
    pub fn with_player(sheep: EntitySnapshot, color: DyeColor, player: Option<Handle>) -> Self {
        Self {
            base: EntityDyeEvent::new(sheep, color, player),
        }
    }
    pub fn new(sheep: EntitySnapshot, color: DyeColor) -> Self {
        Self::with_player(sheep, color, None)
    }
}

event!(SheepRegrowWoolEvent: EntityEvent, async = base, cancel = yes(flag), {
    cancelled: bool,
});
impl SheepRegrowWoolEvent {
    pub fn new(sheep: EntitySnapshot) -> Self {
        Self {
            base: EntityEvent::new(sheep),
            cancelled: false,
        }
    }
}

event!(SpawnerSpawnEvent: EntitySpawnEvent, async = base, cancel = yes(base), {
    spawner: Option<Handle>,
});
impl SpawnerSpawnEvent {
    pub fn new(spawnee: EntitySnapshot, spawner: Option<Handle>) -> Self {
        Self {
            base: EntitySpawnEvent::new(spawnee),
            spawner,
        }
    }
    pub fn spawner(&self) -> Option<Handle> {
        self.spawner
    }
}

event!(StriderTemperatureChangeEvent: EntityEvent, async = base, cancel = yes(flag), {
    shivering: bool,
    cancelled: bool,
});
impl StriderTemperatureChangeEvent {
    pub fn new(strider: EntitySnapshot, shivering: bool) -> Self {
        Self {
            base: EntityEvent::new(strider),
            shivering,
            cancelled: false,
        }
    }
    pub fn is_shivering(&self) -> bool {
        self.shivering
    }
}

/// A captured damage formula supplied by the server adapter. Bukkit applies it
/// to both old and new running damage when the base damage changes.
#[derive(Clone)]
pub struct DamageFunction(Arc<dyn Fn(f64) -> f64 + Send + Sync>);

impl DamageFunction {
    pub fn new(formula: impl Fn(f64) -> f64 + Send + Sync + 'static) -> Self {
        Self(Arc::new(formula))
    }
}

impl std::fmt::Debug for DamageFunction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DamageFunction")
    }
}
