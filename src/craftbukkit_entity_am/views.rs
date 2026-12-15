//! Typed method surface and the handle-addressed adapter protocol for each view.
use super::protocol::Wire;
use super::*;

macro_rules! views {
    ($($class:ident => $kind:ident { $($methods:tt)* }),* $(,)?) => {
        pub mod class {
            use super::*;
            $(
                #[derive(Debug, PartialEq, Eq, Hash)]
                pub struct $class;
                impl ViewClass for $class {
                    const KIND: ViewKind = ViewKind::$kind;
                }
            )*
        }

        impl ViewKind {
            pub(crate) fn declares_method(self, method: &str) -> bool {
                match self {
                    $(Self::$kind => views!(@declares method, $($methods)*),)*
                    _ => false,
                }
            }
        }

        $(
            pub type $class = EntityView<class::$class>;
            views!(@methods $class, $($methods)*);
        )*
    };
    (@declares $name:ident, $($(#[$doc:meta])* $method:ident($($param:ident: $ty:ty),*) -> $ret:ty;)*) => {
        matches!($name, $(stringify!($method)|)* "")
    };
    (@methods $class:ident, $($(#[$doc:meta])* $method:ident($($param:ident: $ty:ty),*) -> $ret:ty;)*) => {
        impl $class {
            $(
                $(#[$doc])*
                pub fn $method(self, host: &mut impl EntityHost, $($param: $ty),*) -> EntityResult<$ret> {
                    self.call(host, stringify!($method), &mut [$($param.encode()),*])
                }
            )*
        }
    };
}

views! {
    AbstractProjectile => AbstractProjectile {
        does_bounce() -> bool;
        set_bounce(does_bounce: bool) -> ();
        has_left_shooter() -> bool;
        set_has_left_shooter(left_shooter: bool) -> ();
        has_been_shot() -> bool;
        set_has_been_shot(been_shot: bool) -> ();
        can_hit_entity(entity: EntityHandle) -> bool;
        hit_entity(entity: EntityHandle) -> ();
        hit_entity_at(entity: EntityHandle, vector: Vec3) -> ();
        /// Implements the Bukkit method `org.bukkit.projectiles.ProjectileSource getShooter()`.
        get_shooter() -> Option<Value>;
        /// Implements the Bukkit method `void setShooter(org.bukkit.projectiles.ProjectileSource shooter)`.
        set_shooter(shooter: Value) -> ();
        get_owner_unique_id() -> Option<EntityUuid>;
    },
    CraftEntity => CraftEntity {
        get_location() -> Location;
        get_type() -> EntityType;
        get_velocity() -> Vec3;
        set_velocity(velocity: Vec3) -> ();
        is_on_ground() -> bool;
        is_in_water() -> bool;
        get_world() -> WorldId;
        get_fire_ticks() -> i32;
        get_max_fire_ticks() -> i32;
        set_fire_ticks(ticks: i32) -> ();
        get_freeze_ticks() -> i32;
        get_max_freeze_ticks() -> i32;
        set_freeze_ticks(ticks: i32) -> ();
        is_frozen() -> bool;
        remove() -> ();
        is_dead() -> bool;
        is_valid() -> bool;
        get_passengers() -> Vec<EntityHandle>;
        add_passenger(passenger: EntityHandle) -> bool;
        remove_passenger(passenger: EntityHandle) -> bool;
        eject() -> bool;
        get_fall_distance() -> f32;
        set_fall_distance(distance: f32) -> ();
        /// Implements the Bukkit method `void setLastDamageCause(EntityDamageEvent event)`.
        set_last_damage_cause(event: Value) -> ();
        /// Implements the Bukkit method `EntityDamageEvent getLastDamageCause()`.
        get_last_damage_cause() -> Option<Value>;
        get_unique_id() -> EntityUuid;
        get_ticks_lived() -> i32;
        set_ticks_lived(value: i32) -> ();
        is_inside_vehicle() -> bool;
        leave_vehicle() -> bool;
        get_vehicle() -> Option<EntityHandle>;
        set_custom_name(name: Option<String>) -> ();
        get_custom_name() -> Option<String>;
        get_name() -> String;
        set_invulnerable(flag: bool) -> ();
        is_silent() -> bool;
        set_silent(flag: bool) -> ();
        has_gravity() -> bool;
        set_gravity(gravity: bool) -> ();
        get_pose() -> Pose;
    },
    CraftAbstractCow => CraftAbstractCow {},
    CraftAnimals => CraftAnimals {
        get_breed_cause() -> Option<EntityUuid>;
        set_breed_cause(uuid: Option<EntityUuid>) -> ();
        is_love_mode() -> bool;
        set_love_mode_ticks(ticks: i32) -> ();
        get_love_mode_ticks() -> i32;
        /// Implements the Bukkit method `boolean isBreedItem(ItemStack itemStack)`.
        is_breed_item_by_item_stack(item_stack: Value) -> bool;
        /// Implements the Bukkit method `boolean isBreedItem(Material material)`.
        is_breed_material(material: Value) -> bool;
    },
    CraftAgeable => CraftAgeable {
        get_age() -> i32;
        set_age(age: i32) -> ();
        set_age_lock(lock: bool) -> ();
        get_age_lock() -> bool;
        set_baby() -> ();
        set_adult() -> ();
        is_adult() -> bool;
        can_breed() -> bool;
        set_breed(breed: bool) -> ();
    },
    CraftCreature => CraftCreature {},
    CraftMob => CraftMob {
        should_despawn_in_peaceful() -> bool;
        set_despawn_in_peaceful_override(state: TriState) -> ();
        get_despawn_in_peaceful_override() -> TriState;
        /// Implements the Bukkit method `com.destroystokyo.paper.entity.Pathfinder getPathfinder()`.
        get_pathfinder() -> Value;
        set_target(target: Option<EntityHandle>) -> ();
        get_target() -> Option<EntityHandle>;
        set_aware(aware: bool) -> ();
        is_aware() -> bool;
        /// Implements the Bukkit method `Sound getAmbientSound()`.
        get_ambient_sound() -> Value;
        /// Implements the Bukkit method `void setLootTable(LootTable table)`.
        set_loot_table(table: Value) -> ();
        /// Implements the Bukkit method `LootTable getLootTable()`.
        get_loot_table() -> Value;
        set_seed(seed: i64) -> ();
        get_seed() -> i64;
        is_in_daylight() -> bool;
        look_at_by_location(location: Location) -> ();
        look_at_by_location_and_float_and_float(location: Location, head_rotation_speed: f32, max_head_pitch: f32) -> ();
        look_at_by_entity(entity: EntityHandle) -> ();
        look_at_by_entity_and_float_and_float(entity: EntityHandle, head_rotation_speed: f32, max_head_pitch: f32) -> ();
        look_at_by_double_and_double_and_double(x: f64, y: f64, z: f64) -> ();
        look_at_with_x_and_y_and_z_and_head_rotation_speed_and_max_head_pitch(x: f64, y: f64, z: f64, head_rotation_speed: f32, max_head_pitch: f32) -> ();
        get_head_rotation_speed() -> i32;
        get_max_head_pitch() -> i32;
        is_left_handed() -> bool;
        set_left_handed(left_handed: bool) -> ();
        is_aggressive() -> bool;
        set_aggressive(aggressive: bool) -> ();
        get_possible_experience_reward() -> i32;
        is_leashed() -> bool;
        set_leash_holder(holder: Option<EntityHandle>) -> bool;
        is_persistence_required() -> bool;
        set_persistence_required(persistent: bool) -> ();
    },
    CraftLivingEntity => CraftLivingEntity {
        /// The optional host callback runs before the host inserts the projectile.
        launch_projectile(projectile: EntityType, velocity: Option<Vec3>, callback: Option<u64>) -> EntityHandle;
        get_health() -> f64;
        set_health(health: f64) -> ();
        /// Implements the Bukkit method `void heal(double amount, EntityRegainHealthEvent.RegainReason reason)`.
        heal(amount: f64, reason: Value) -> ();
        get_absorption_amount() -> f64;
        set_absorption_amount(amount: f64) -> ();
        get_max_health() -> f64;
        set_max_health(amount: f64) -> ();
        reset_max_health() -> ();
        get_eye_height() -> f64;
        get_eye_height_with_ignore_pose(ignore_pose: bool) -> f64;
        /// Implements the Bukkit method `List<Block> getLineOfSight(Set<Material> transparent, int maxDistance)`.
        get_line_of_sight(transparent: Vec<Value>, max_distance: i32) -> Vec<Value>;
        /// Implements the Bukkit method `Block getTargetBlock(Set<Material> transparent, int maxDistance)`.
        get_target_block_by_set_material_and_int(transparent: Vec<Value>, max_distance: i32) -> Option<Value>;
        /// Implements the Bukkit method `Block getTargetBlock(int maxDistance, com.destroystokyo.paper.block.TargetBlockInfo.FluidMode fluidMode)`.
        get_target_block_by_int_and_fluid_mode(max_distance: i32, fluid_mode: Value) -> Option<Value>;
        /// Implements the Bukkit method `org.bukkit.block.BlockFace getTargetBlockFace(int maxDistance, com.destroystokyo.paper.block.TargetBlockInfo.FluidMode fluidMode)`.
        get_target_block_face_by_int_and_fluid_mode(max_distance: i32, fluid_mode: Value) -> Option<BlockFace>;
        /// Implements the Bukkit method `org.bukkit.block.BlockFace getTargetBlockFace(int maxDistance, org.bukkit.FluidCollisionMode fluidMode)`.
        get_target_block_face_by_int_and_fluid_collision_mode(max_distance: i32, fluid_mode: Value) -> Option<BlockFace>;
        /// Implements the Bukkit method `com.destroystokyo.paper.block.TargetBlockInfo getTargetBlockInfo(int maxDistance, com.destroystokyo.paper.block.TargetBlockInfo.FluidMode fluidMode)`.
        get_target_block_info(max_distance: i32, fluid_mode: Value) -> Option<Value>;
        get_target_entity(max_distance: i32, ignore_blocks: bool) -> EntityHandle;
        /// Implements the Bukkit method `com.destroystokyo.paper.entity.TargetEntityInfo getTargetEntityInfo(int maxDistance, boolean ignoreBlocks)`.
        get_target_entity_info(max_distance: i32, ignore_blocks: bool) -> Value;
        /// Implements the Bukkit method `RayTraceResult rayTraceEntities(int maxDistance, boolean ignoreBlocks)`.
        ray_trace_entities(max_distance: i32, ignore_blocks: bool) -> Value;
        /// Implements the Bukkit method `net.minecraft.world.phys.EntityHitResult rayTraceEntity(int maxDistance, boolean ignoreBlocks)`.
        ray_trace_entity(max_distance: i32, ignore_blocks: bool) -> Option<Value>;
        /// Implements the Bukkit method `List<Block> getLastTwoTargetBlocks(Set<Material> transparent, int maxDistance)`.
        get_last_two_target_blocks(transparent: Vec<Value>, max_distance: i32) -> Vec<Value>;
        /// Implements the Bukkit method `Block getTargetBlockExact(int maxDistance, FluidCollisionMode fluidCollisionMode)`.
        get_target_block_exact(max_distance: i32, fluid_collision_mode: Value) -> Option<Value>;
        /// Implements the Bukkit method `RayTraceResult rayTraceBlocks(double maxDistance, FluidCollisionMode fluidCollisionMode)`.
        ray_trace_blocks(max_distance: f64, fluid_collision_mode: Value) -> Value;
        get_remaining_air() -> i32;
        set_remaining_air(ticks: i32) -> ();
        get_maximum_air() -> i32;
        set_maximum_air(ticks: i32) -> ();
        /// Implements the Bukkit method `ItemStack getItemInUse()`.
        get_item_in_use() -> Option<Value>;
        get_item_in_use_ticks() -> i32;
        set_item_in_use_ticks(ticks: i32) -> ();
        get_arrow_cooldown() -> i32;
        set_arrow_cooldown(ticks: i32) -> ();
        get_arrows_in_body() -> i32;
        set_arrows_in_body(count: i32, fire_event: bool) -> ();
        /// Implements the Bukkit method `boolean isInvulnerableTo(org.bukkit.damage.DamageSource source)`.
        is_invulnerable_to(source: Value) -> bool;
        get_bee_stinger_cooldown() -> i32;
        set_bee_stinger_cooldown(ticks: i32) -> ();
        get_bee_stingers_in_body() -> i32;
        set_bee_stingers_in_body(count: i32) -> ();
        /// Implements the Bukkit method `void kill(org.bukkit.damage.DamageSource damageSource)`.
        kill(damage_source: Value) -> ();
        damage(amount: f64) -> ();
        damage_from_entity(amount: f64, source: Option<EntityHandle>) -> ();
        /// Implements the Bukkit method `void damage(double amount, org.bukkit.damage.DamageSource damageSource)`.
        damage_with_source(amount: f64, damage_source: Value) -> ();
        get_eye_location() -> Location;
        get_maximum_no_damage_ticks() -> i32;
        set_maximum_no_damage_ticks(ticks: i32) -> ();
        get_last_damage() -> f64;
        set_last_damage(damage: f64) -> ();
        get_no_damage_ticks() -> i32;
        set_no_damage_ticks(ticks: i32) -> ();
        get_no_action_ticks() -> i32;
        set_no_action_ticks(ticks: i32) -> ();
        get_killer() -> Option<EntityHandle>;
        set_killer(killer: Option<EntityHandle>) -> ();
        /// Implements the Bukkit method `boolean addPotionEffect(PotionEffect effect)`.
        add_potion_effect(effect: Value) -> bool;
        /// Implements the Bukkit method `boolean addPotionEffects(Collection<PotionEffect> effects)`.
        add_potion_effects(effects: Vec<Value>) -> bool;
        /// Implements the Bukkit method `boolean hasPotionEffect(PotionEffectType type)`.
        has_potion_effect(type_: Value) -> bool;
        /// Implements the Bukkit method `PotionEffect getPotionEffect(PotionEffectType type)`.
        get_potion_effect(type_: Value) -> Value;
        /// Implements the Bukkit method `void removePotionEffect(PotionEffectType type)`.
        remove_potion_effect(type_: Value) -> ();
        /// Implements the Bukkit method `Collection<PotionEffect> getActivePotionEffects()`.
        get_active_potion_effects() -> Vec<Value>;
        clear_active_potion_effects() -> bool;
        has_line_of_sight_by_entity(other: EntityHandle) -> bool;
        has_line_of_sight_by_location(loc: Location) -> bool;
        /// Implements the Bukkit method `EntityEquipment getEquipment()`.
        get_equipment() -> Value;
        set_can_pickup_items(pickup: bool) -> ();
        get_can_pickup_items() -> bool;
        is_leashed() -> bool;
        set_leash_holder(holder: Option<EntityHandle>) -> bool;
        is_gliding() -> bool;
        set_gliding(gliding: bool) -> ();
        is_swimming() -> bool;
        set_swimming(swimming: bool) -> ();
        is_riptiding() -> bool;
        set_riptiding(riptiding: bool) -> ();
        is_sleeping() -> bool;
        is_climbing() -> bool;
        /// Implements the Bukkit method `AttributeInstance getAttribute(Attribute attribute)`.
        get_attribute(attribute: Value) -> Value;
        /// Implements the Bukkit method `void registerAttribute(Attribute attribute)`.
        register_attribute(attribute: Value) -> ();
        set_ai(ai: bool) -> ();
        has_ai() -> bool;
        attack(target: EntityHandle) -> ();
        swing_main_hand() -> ();
        swing_off_hand() -> ();
        /// Implements the Bukkit method `void swingHand(org.bukkit.inventory.EquipmentSlot hand, io.papermc.paper.datacomponent.item.SwingAnimation swingAnimation)`.
        swing_hand(hand: EquipmentSlot, swing_animation: Value) -> ();
        play_hurt_animation(yaw: f32) -> ();
        set_collidable(collidable: bool) -> ();
        is_collidable() -> bool;
        get_collidable_exemptions() -> Vec<EntityUuid>;
        /// Implements the Bukkit method `T getMemory(MemoryKey<T> memoryKey)`.
        get_memory(memory_key: Value) -> Option<Value>;
        /// Implements the Bukkit method `void setMemory(MemoryKey<T> memoryKey, T t)`.
        set_memory(memory_key: Value, t: Value) -> ();
        get_sound_volume() -> f32;
        get_sound_pitch() -> f32;
        /// Implements the Bukkit method `Sound getHurtSound()`.
        get_hurt_sound() -> Value;
        /// Implements the Bukkit method `Sound getHurtSound(org.bukkit.damage.DamageSource damageSource)`.
        get_hurt_sound_with_damage_source(damage_source: Value) -> Value;
        /// Implements the Bukkit method `Sound getDeathSound()`.
        get_death_sound() -> Value;
        /// Implements the Bukkit method `Sound getFallDamageSound(int fallHeight)`.
        get_fall_damage_sound(fall_height: i32) -> Value;
        /// Implements the Bukkit method `Sound getFallDamageSoundSmall()`.
        get_fall_damage_sound_small() -> Value;
        /// Implements the Bukkit method `Sound getFallDamageSoundBig()`.
        get_fall_damage_sound_big() -> Value;
        /// Implements the Bukkit method `Sound getDrinkingSound(ItemStack itemStack)`.
        get_drinking_sound(item_stack: Value) -> Value;
        /// Implements the Bukkit method `Sound getEatingSound(ItemStack itemStack)`.
        get_eating_sound(item_stack: Value) -> Value;
        can_breathe_underwater() -> bool;
        /// Implements the Bukkit method `EntityCategory getCategory()`.
        get_category() -> Value;
        get_sideways_movement() -> f32;
        get_forwards_movement() -> f32;
        get_upwards_movement() -> f32;
        start_using_item(hand: EquipmentSlot) -> ();
        complete_using_active_item() -> ();
        /// Implements the Bukkit method `ItemStack getActiveItem()`.
        get_active_item() -> Option<Value>;
        clear_active_item() -> ();
        get_active_item_remaining_time() -> i32;
        set_active_item_remaining_time(ticks: i32) -> ();
        get_active_item_used_time() -> i32;
        has_active_item() -> bool;
        get_active_item_hand() -> EquipmentSlot;
        is_jumping() -> bool;
        set_jumping(jumping: bool) -> ();
        play_pickup_item_animation(item: EntityHandle, quantity: i32) -> ();
        get_hurt_direction() -> f32;
        set_hurt_direction(hurt_direction: f32) -> ();
        knockback(strength: f64, direction_x: f64, direction_z: f64) -> ();
        broadcast_slot_break_with_slot(slot: EquipmentSlot) -> ();
        broadcast_slot_break_with_slot_and_players(slot: EquipmentSlot, players: Vec<EntityHandle>) -> ();
        /// Implements the Bukkit method `ItemStack damageItemStack(ItemStack stack, int amount)`.
        damage_item_stack_by_item_stack_and_int(stack: Value, amount: i32) -> Value;
        damage_item_stack_by_equipment_slot_and_int(slot: EquipmentSlot, amount: i32) -> ();
        get_friction_state() -> TriState;
        set_friction_state(state: TriState) -> ();
        get_body_yaw() -> f32;
        set_body_yaw(body_yaw: f32) -> ();
        can_use_equipment_slot(slot: EquipmentSlot) -> bool;
        /// Implements the Bukkit method `CombatTracker getCombatTracker()`.
        get_combat_tracker() -> Value;
        /// Implements the Bukkit method `Color getWaypointColor()`.
        get_waypoint_color() -> Option<Value>;
        /// Implements the Bukkit method `Key getWaypointStyle()`.
        get_waypoint_style() -> Option<Value>;
        /// Implements the Bukkit method `void setWaypointColor(Color color)`.
        set_waypoint_color(color: Value) -> ();
        /// Implements the Bukkit method `void setWaypointStyle(Key key)`.
        set_waypoint_style(key: Value) -> ();
    },
    CraftAbstractCubeMob => CraftAbstractCubeMob {
        get_size() -> i32;
        set_size(size: i32) -> ();
        can_wander() -> bool;
        set_wander(can_wander: bool) -> ();
    },
    CraftAbstractHorse => CraftAbstractHorse {
        /// Implements the Bukkit method `void setVariant(Horse.Variant variant)`.
        set_variant(variant: HorseVariant) -> ();
        get_domestication() -> i32;
        set_domestication(value: i32) -> ();
        get_max_domestication() -> i32;
        set_max_domestication(value: i32) -> ();
        get_jump_strength() -> f64;
        set_jump_strength(strength: f64) -> ();
        is_tamed() -> bool;
        set_tamed(tamed: bool) -> ();
        /// Implements the Bukkit method `AnimalTamer getOwner()`.
        get_owner() -> Option<Value>;
        /// Implements the Bukkit method `void setOwner(AnimalTamer owner)`.
        set_owner(owner: Value) -> ();
        get_owner_unique_id() -> Option<EntityUuid>;
        get_owner_uuid() -> Option<EntityUuid>;
        set_owner_uuid(uuid: Option<EntityUuid>) -> ();
        is_eating_haystack() -> bool;
        set_eating_haystack(eating_haystack: bool) -> ();
        /// Implements the Bukkit method `AbstractHorseInventory getInventory()`.
        get_inventory() -> Value;
        is_eating_grass() -> bool;
        set_eating_grass(eating: bool) -> ();
        is_rearing() -> bool;
        set_rearing(rearing: bool) -> ();
        is_eating() -> bool;
        set_eating(eating: bool) -> ();
    },
    CraftAbstractNautilus => CraftAbstractNautilus {
        /// Implements the Bukkit method `ArmoredSaddledMountInventory getInventory()`.
        get_inventory() -> Value;
    },
    CraftTameableAnimal => CraftTameableAnimal {
        get_owner_unique_id() -> Option<EntityUuid>;
        get_owner_uuid() -> Option<EntityUuid>;
        set_owner_uuid(uuid: Option<EntityUuid>) -> ();
        /// Implements the Bukkit method `AnimalTamer getOwner()`.
        get_owner() -> Option<Value>;
        is_tamed() -> bool;
        /// Implements the Bukkit method `void setOwner(AnimalTamer tamer)`.
        set_owner(tamer: Value) -> ();
        set_tamed(tame: bool) -> ();
        is_sitting() -> bool;
        set_sitting(sitting: bool) -> ();
    },
    CraftAbstractSkeleton => CraftAbstractSkeleton {
        ranged_attack(target: EntityHandle, charge: f32) -> ();
        set_charging_attack(raise_hands: bool) -> ();
        /// Implements the Bukkit method `void setSkeletonType(Skeleton.SkeletonType type)`.
        set_skeleton_type(type_: Value) -> ();
        should_burn_in_day() -> bool;
        set_should_burn_in_day(should_burn_in_day: bool) -> ();
    },
    CraftMonster => CraftMonster {},
    CraftAbstractVillager => CraftAbstractVillager {
        get_recipes() -> Vec<Value>;
        set_recipes(recipes: Vec<Value>) -> ();
        get_recipe(index: i32) -> Value;
        set_recipe(index: i32, recipe: Value) -> ();
        get_recipe_count() -> i32;
        is_trading() -> bool;
        get_trader() -> Option<EntityHandle>;
        /// Implements the Bukkit method `Merchant getMerchant()`.
        get_merchant() -> Value;
        /// Implements the Bukkit method `Inventory getInventory()`.
        get_inventory() -> Value;
        reset_offers() -> ();
    },
    CraftAbstractWindCharge => CraftAbstractWindCharge {
        explode() -> ();
    },
    CraftFireball => CraftFireball {
        get_yield() -> f32;
        is_incendiary() -> bool;
        set_is_incendiary(is_incendiary: bool) -> ();
        set_yield(blast_yield: f32) -> ();
        get_direction() -> Vec3;
        set_direction(direction: Vec3) -> ();
        set_acceleration(acceleration: Vec3) -> ();
        get_acceleration() -> Vec3;
        set_power(power: Vec3) -> ();
        get_power() -> Vec3;
    },
    CraftAllay => CraftAllay {
        /// Implements the Bukkit method `Inventory getInventory()`.
        get_inventory() -> Value;
        can_duplicate() -> bool;
        set_can_duplicate(can_duplicate: bool) -> ();
        get_duplication_cooldown() -> i64;
        set_duplication_cooldown(l: i64) -> ();
        reset_duplication_cooldown() -> ();
        is_dancing() -> bool;
        start_dancing_at(location: Location) -> ();
        start_dancing() -> ();
        stop_dancing() -> ();
        duplicate_allay() -> Option<EntityHandle>;
        get_jukebox() -> Option<Location>;
    },
    CraftAmbient => CraftAmbient {},
    CraftAreaEffectCloud => CraftAreaEffectCloud {
        get_duration() -> i32;
        set_duration(duration: i32) -> ();
        get_wait_time() -> i32;
        set_wait_time(wait_time: i32) -> ();
        get_reapplication_delay() -> i32;
        set_reapplication_delay(delay: i32) -> ();
        get_duration_on_use() -> i32;
        set_duration_on_use(duration: i32) -> ();
        get_radius() -> f32;
        set_radius(radius: f32) -> ();
        get_radius_on_use() -> f32;
        set_radius_on_use(radius: f32) -> ();
        get_radius_per_tick() -> f32;
        set_radius_per_tick(radius: f32) -> ();
        /// Implements the Bukkit method `Particle getParticle()`.
        get_particle() -> Value;
        /// Implements the Bukkit method `void setParticle(Particle particle)`.
        set_particle_with_particle(particle: Value) -> ();
        /// Implements the Bukkit method `void setParticle(Particle particle, T data)`.
        set_particle_data(particle: Value, data: Value) -> ();
        /// Implements the Bukkit method `Color getColor()`.
        get_color() -> Value;
        /// Implements the Bukkit method `void setColor(Color color)`.
        set_color(color: Value) -> ();
        /// Implements the Bukkit method `boolean addCustomEffect(PotionEffect effect, boolean override)`.
        add_custom_effect(effect: Value, replace_existing: bool) -> bool;
        clear_custom_effects() -> ();
        /// Implements the Bukkit method `List<PotionEffect> getCustomEffects()`.
        get_custom_effects() -> Vec<Value>;
        /// Implements the Bukkit method `boolean hasCustomEffect(PotionEffectType type)`.
        has_custom_effect(type_: Value) -> bool;
        has_custom_effects() -> bool;
        /// Implements the Bukkit method `boolean removeCustomEffect(PotionEffectType effect)`.
        remove_custom_effect(effect: Value) -> bool;
        /// Implements the Bukkit method `void setBasePotionData(PotionData data)`.
        set_base_potion_data(data: Value) -> ();
        /// Implements the Bukkit method `PotionData getBasePotionData()`.
        get_base_potion_data() -> Value;
        /// Implements the Bukkit method `void setBasePotionType(PotionType potionType)`.
        set_base_potion_type(potion_type: Value) -> ();
        /// Implements the Bukkit method `PotionType getBasePotionType()`.
        get_base_potion_type() -> Option<Value>;
        /// Implements the Bukkit method `ProjectileSource getSource()`.
        get_source() -> Option<Value>;
        /// Implements the Bukkit method `void setSource(ProjectileSource shooter)`.
        set_source(shooter: Value) -> ();
        get_owner_unique_id() -> Option<EntityUuid>;
        set_owner_unique_id(owner_uuid: Option<EntityUuid>) -> ();
    },
    CraftArmadillo => CraftArmadillo {
        /// Implements the Bukkit method `State getState()`.
        get_state() -> ArmadilloState;
        roll_up() -> ();
        roll_out() -> ();
    },
    CraftAxolotl => CraftAxolotl {
        is_from_bucket() -> bool;
        set_from_bucket(from_bucket: bool) -> ();
        get_base_bucket_item() -> Value;
        get_pickup_sound() -> Value;
        is_playing_dead() -> bool;
        set_playing_dead(playing_dead: bool) -> ();
        /// Implements the Bukkit method `Variant getVariant()`.
        get_variant() -> AxolotlVariant;
        /// Implements the Bukkit method `void setVariant(Variant variant)`.
        set_variant(variant: AxolotlVariant) -> ();
    },
    CraftBat => CraftBat {
        is_awake() -> bool;
        set_awake(state: bool) -> ();
        get_target_location() -> Option<Location>;
        set_target_location(location: Option<Location>) -> ();
    },
    CraftBlockAttachedEntity => CraftBlockAttachedEntity {},
    CraftBlockDisplay => CraftBlockDisplay {
        /// Implements the Bukkit method `BlockData getBlock()`.
        get_block() -> Value;
        /// Implements the Bukkit method `void setBlock(BlockData block)`.
        set_block(block: Value) -> ();
    },
    CraftDisplay => CraftDisplay {
        get_transformation() -> Transformation;
        set_transformation(transformation: Transformation) -> ();
        set_transformation_matrix(transformation_matrix: Matrix4) -> ();
        get_interpolation_duration() -> i32;
        set_interpolation_duration(duration: i32) -> ();
        get_teleport_duration() -> i32;
        set_teleport_duration(duration: i32) -> ();
        get_view_range() -> f32;
        set_view_range(range: f32) -> ();
        get_shadow_radius() -> f32;
        set_shadow_radius(radius: f32) -> ();
        get_shadow_strength() -> f32;
        set_shadow_strength(strength: f32) -> ();
        get_display_width() -> f32;
        set_display_width(width: f32) -> ();
        get_display_height() -> f32;
        set_display_height(height: f32) -> ();
        get_interpolation_delay() -> i32;
        set_interpolation_delay(ticks: i32) -> ();
        get_billboard() -> Billboard;
        set_billboard(billboard: Billboard) -> ();
        /// Implements the Bukkit method `Color getGlowColorOverride()`.
        get_glow_color_override() -> Option<Value>;
        /// Implements the Bukkit method `void setGlowColorOverride(Color color)`.
        set_glow_color_override(color: Value) -> ();
        get_brightness() -> Option<Brightness>;
        set_brightness(brightness: Option<Brightness>) -> ();
    },
    CraftCamel => CraftCamel {
        /// Implements the Bukkit method `Horse.Variant getVariant()`.
        get_variant() -> HorseVariant;
        is_dashing() -> bool;
        set_dashing(dashing: bool) -> ();
        is_sitting() -> bool;
        set_sitting(sitting: bool) -> ();
    },
    CraftCamelHusk => CraftCamelHusk {},
    CraftCat => CraftCat {
        /// Implements the Bukkit method `Type getCatType()`.
        get_cat_type() -> Value;
        /// Implements the Bukkit method `void setCatType(Type type)`.
        set_cat_type(type_: Value) -> ();
        /// Implements the Bukkit method `SoundVariant getSoundVariant()`.
        get_sound_variant() -> Value;
        /// Implements the Bukkit method `void setSoundVariant(SoundVariant variant)`.
        set_sound_variant(variant: Value) -> ();
        /// Implements the Bukkit method `DyeColor getCollarColor()`.
        get_collar_color() -> Value;
        /// Implements the Bukkit method `void setCollarColor(DyeColor color)`.
        set_collar_color(color: Value) -> ();
        set_lying_down(lying_down: bool) -> ();
        is_lying_down() -> bool;
        set_head_up(head_up: bool) -> ();
        is_head_up() -> bool;
    },
    CraftCaveSpider => CraftCaveSpider {},
    CraftSpider => CraftSpider {},
    CraftChestBoat => CraftChestBoat {
        /// Implements the Bukkit method `Inventory getInventory()`.
        get_inventory() -> Value;
    },
    CraftBoat => CraftBoat {
        /// Implements the Bukkit method `TreeSpecies getWoodType()`.
        get_wood_type() -> Value;
        /// Implements the Bukkit method `void setWoodType(TreeSpecies species)`.
        set_wood_type(species: Value) -> ();
        /// Implements the Bukkit method `Type getBoatType()`.
        get_boat_type() -> Value;
        /// Implements the Bukkit method `void setBoatType(Type type)`.
        set_boat_type(type_: Value) -> ();
        get_max_speed() -> f64;
        set_max_speed(speed: f64) -> ();
        get_occupied_deceleration() -> f64;
        set_occupied_deceleration(speed: f64) -> ();
        get_unoccupied_deceleration() -> f64;
        set_unoccupied_deceleration(speed: f64) -> ();
        get_work_on_land() -> bool;
        set_work_on_land(work_on_land: bool) -> ();
        /// Implements the Bukkit method `org.bukkit.Material getBoatMaterial()`.
        get_boat_material() -> Value;
        /// Implements the Bukkit method `Status getStatus()`.
        get_status() -> Value;
    },
    CraftVehicle => CraftVehicle {},
    CraftChestedHorse => CraftChestedHorse {
        is_carrying_chest() -> bool;
        set_carrying_chest(chest: bool) -> ();
    },
    CraftChicken => CraftChicken {
        /// Implements the Bukkit method `Variant getVariant()`.
        get_variant() -> Value;
        /// Implements the Bukkit method `void setVariant(Variant variant)`.
        set_variant(variant: Value) -> ();
        /// Implements the Bukkit method `SoundVariant getSoundVariant()`.
        get_sound_variant() -> Value;
        /// Implements the Bukkit method `void setSoundVariant(SoundVariant variant)`.
        set_sound_variant(variant: Value) -> ();
        is_chicken_jockey() -> bool;
        set_is_chicken_jockey(is_chicken_jockey: bool) -> ();
        get_egg_lay_time() -> i32;
        set_egg_lay_time(egg_lay_time: i32) -> ();
    },
    CraftCod => CraftCod {},
    PaperSchoolableFish => PaperSchoolableFish {
        /// Implements the Bukkit method `void startFollowing(SchoolableFish fish)`.
        start_following(fish: EntityHandle) -> ();
        stop_following() -> ();
        get_school_size() -> i32;
        get_max_school_size() -> i32;
        /// Implements the Bukkit method `SchoolableFish getSchoolLeader()`.
        get_school_leader() -> Option<EntityHandle>;
    },
    CraftFish => CraftFish {
        is_from_bucket() -> bool;
        set_from_bucket(from_bucket: bool) -> ();
        get_base_bucket_item() -> Value;
        get_pickup_sound() -> Value;
    },
    CraftWaterMob => CraftWaterMob {},
    CraftComplexPart => CraftComplexPart {
        get_parent() -> EntityHandle;
        /// Implements the Bukkit method `void setLastDamageCause(EntityDamageEvent cause)`.
        set_last_damage_cause(cause: Value) -> ();
        /// Implements the Bukkit method `EntityDamageEvent getLastDamageCause()`.
        get_last_damage_cause() -> Option<Value>;
        is_valid() -> bool;
    },
    CraftCopperGolem => CraftCopperGolem {
        ready_to_be_sheared() -> bool;
        shear(source: Value) -> ();
        /// Implements the Bukkit method `WeatheringCopperState getWeatheringState()`.
        get_weathering_state() -> CopperWeathering;
        /// Implements the Bukkit method `void setWeatheringState(WeatheringCopperState state)`.
        set_weathering_state(state: CopperWeathering) -> ();
        /// Implements the Bukkit method `CopperGolem.State getGolemState()`.
        get_golem_state() -> CopperGolemState;
        /// Implements the Bukkit method `void setGolemState(CopperGolem.State state)`.
        set_golem_state(state: CopperGolemState) -> ();
        /// Implements the Bukkit method `Oxidizing getOxidizing()`.
        get_oxidizing() -> Oxidizing;
        /// Implements the Bukkit method `void setOxidizing(Oxidizing oxidizing)`.
        set_oxidizing(oxidizing: Oxidizing) -> ();
    },
    CraftGolem => CraftGolem {},
    CraftCow => CraftCow {
        /// Implements the Bukkit method `Variant getVariant()`.
        get_variant() -> Value;
        /// Implements the Bukkit method `void setVariant(Variant variant)`.
        set_variant(variant: Value) -> ();
        /// Implements the Bukkit method `SoundVariant getSoundVariant()`.
        get_sound_variant() -> Value;
        /// Implements the Bukkit method `void setSoundVariant(SoundVariant variant)`.
        set_sound_variant(variant: Value) -> ();
    },
    CraftCreaking => CraftCreaking {
        get_home() -> Option<Location>;
        activate(player: EntityHandle) -> ();
        deactivate() -> ();
        is_active() -> bool;
    },
    CraftCushion => CraftCushion {
        /// Implements the Bukkit method `DyeColor getColor()`.
        get_color() -> Value;
        /// Implements the Bukkit method `void setColor(DyeColor color)`.
        set_color(color: Value) -> ();
    },
    CraftDolphin => CraftDolphin {
        get_moistness() -> i32;
        set_moistness(moistness: i32) -> ();
        set_has_fish(has_fish: bool) -> ();
        has_fish() -> bool;
        get_treasure_location() -> Option<Location>;
        set_treasure_location(location: Option<Location>) -> ();
    },
    CraftDonkey => CraftDonkey {
        /// Implements the Bukkit method `Variant getVariant()`.
        get_variant() -> HorseVariant;
    },
    CraftDragonFireball => CraftDragonFireball {},
    CraftEgg => CraftEgg {},
    CraftThrowableProjectile => CraftThrowableProjectile {
        /// Implements the Bukkit method `ItemStack getItem()`.
        get_item() -> Value;
        /// Implements the Bukkit method `void setItem(ItemStack item)`.
        set_item(item: Value) -> ();
    },
    CraftProjectile => CraftProjectile {},
    CraftEnderDragon => CraftEnderDragon {
        get_parts() -> Vec<EntityHandle>;
        get_phase() -> DragonPhase;
        set_phase(phase: DragonPhase) -> ();
        /// Implements the Bukkit method `BossBar getBossBar()`.
        get_boss_bar() -> Option<Value>;
        /// Implements the Bukkit method `DragonBattle getDragonBattle()`.
        get_dragon_battle() -> Option<Value>;
        get_death_animation_ticks() -> i32;
        get_podium() -> Location;
        set_podium(location: Option<Location>) -> ();
    },
    CraftEnderDragonPart => CraftEnderDragonPart {
        get_parent() -> EntityHandle;
        /// Implements the Bukkit method `void damage(double amount, DamageSource damageSource)`.
        damage_with_source(amount: f64, damage_source: Value) -> ();
        damage(amount: f64) -> ();
        damage_from_entity(amount: f64, source: Option<EntityHandle>) -> ();
        /// Implements the Bukkit method `void kill(DamageSource damageSource)`.
        kill(damage_source: Value) -> ();
        get_health() -> f64;
        set_health(health: f64) -> ();
        /// Implements the Bukkit method `void heal(double amount, org.bukkit.event.entity.EntityRegainHealthEvent.RegainReason reason)`.
        heal(amount: f64, reason: Value) -> ();
        get_absorption_amount() -> f64;
        set_absorption_amount(amount: f64) -> ();
        get_max_health() -> f64;
        set_max_health(health: f64) -> ();
        reset_max_health() -> ();
    },
    CraftEnderSignal => CraftEnderSignal {
        get_target_location() -> Option<Location>;
        set_target_location(location: Location) -> ();
        set_target_location_with_update(location: Location, update: bool) -> ();
        get_drop_item() -> bool;
        set_drop_item(should_drop_item: bool) -> ();
        /// Implements the Bukkit method `ItemStack getItem()`.
        get_item() -> Value;
        /// Implements the Bukkit method `void setItem(ItemStack item)`.
        set_item(item: Value) -> ();
        get_despawn_timer() -> i32;
        set_despawn_timer(time: i32) -> ();
    },
    CraftEnderman => CraftEnderman {
        teleport_randomly() -> bool;
        /// Implements the Bukkit method `MaterialData getCarriedMaterial()`.
        get_carried_material() -> Value;
        /// Implements the Bukkit method `BlockData getCarriedBlock()`.
        get_carried_block() -> Option<Value>;
        /// Implements the Bukkit method `void setCarriedMaterial(MaterialData data)`.
        set_carried_material(data: Value) -> ();
        /// Implements the Bukkit method `void setCarriedBlock(BlockData blockData)`.
        set_carried_block(block_data: Value) -> ();
        is_screaming() -> bool;
        set_screaming(screaming: bool) -> ();
        has_been_stared_at() -> bool;
        set_has_been_stared_at(has_been_stared_at: bool) -> ();
        teleport() -> bool;
        teleport_towards(entity: EntityHandle) -> bool;
    },
    CraftEndermite => CraftEndermite {
        is_player_spawned() -> bool;
        set_player_spawned(player_spawned: bool) -> ();
        set_lifetime_ticks(ticks: i32) -> ();
        get_lifetime_ticks() -> i32;
    },
    CraftEnemy => CraftEnemy {},
    CraftFishHook => CraftFishHook {
        get_min_wait_time() -> i32;
        set_min_wait_time(min_wait_time: i32) -> ();
        get_max_wait_time() -> i32;
        set_max_wait_time(max_wait_time: i32) -> ();
        set_wait_time_range(min: i32, max: i32) -> ();
        get_min_lure_time() -> i32;
        set_min_lure_time(min_lure_time: i32) -> ();
        get_max_lure_time() -> i32;
        set_max_lure_time(max_lure_time: i32) -> ();
        set_lure_time(min: i32, max: i32) -> ();
        get_min_lure_angle() -> f32;
        set_min_lure_angle(min_lure_angle: f32) -> ();
        get_max_lure_angle() -> f32;
        set_max_lure_angle(max_lure_angle: f32) -> ();
        set_lure_angle(min: f32, max: f32) -> ();
        set_max_fish_hook_distance(max_distance: f32) -> ();
        get_max_fish_hook_distance() -> f32;
        is_sky_influenced() -> bool;
        set_sky_influenced(sky_influenced: bool) -> ();
        is_rain_influenced() -> bool;
        set_rain_influenced(rain_influenced: bool) -> ();
        get_apply_lure() -> bool;
        set_apply_lure(apply_lure: bool) -> ();
        get_bite_chance() -> f64;
        set_bite_chance(chance: f64) -> ();
        is_in_open_water() -> bool;
        get_hooked_entity() -> Option<EntityHandle>;
        set_hooked_entity(entity: Option<EntityHandle>) -> ();
        pull_hooked_entity() -> bool;
        /// Implements the Bukkit method `HookState getState()`.
        get_state() -> FishingState;
        get_wait_time() -> i32;
        set_wait_time(ticks: i32) -> ();
        get_time_until_bite() -> i32;
        set_time_until_bite(ticks: i32) -> ();
        reset_fishing_state() -> ();
        retrieve(slot: EquipmentSlot) -> i32;
    },
    CraftFox => CraftFox {
        /// Implements the Bukkit method `Type getFoxType()`.
        get_fox_type() -> FoxType;
        /// Implements the Bukkit method `void setFoxType(Type type)`.
        set_fox_type(type_: FoxType) -> ();
        is_crouching() -> bool;
        set_crouching(crouching: bool) -> ();
        is_sitting() -> bool;
        set_sitting(sitting: bool) -> ();
        set_sleeping(sleeping: bool) -> ();
        /// Implements the Bukkit method `AnimalTamer getFirstTrustedPlayer()`.
        get_first_trusted_player() -> Option<Value>;
        /// Implements the Bukkit method `void setFirstTrustedPlayer(AnimalTamer player)`.
        set_first_trusted_player(player: Value) -> ();
        /// Implements the Bukkit method `AnimalTamer getSecondTrustedPlayer()`.
        get_second_trusted_player() -> Option<Value>;
        /// Implements the Bukkit method `void setSecondTrustedPlayer(AnimalTamer player)`.
        set_second_trusted_player(player: Value) -> ();
        is_faceplanted() -> bool;
        set_interested(interested: bool) -> ();
        is_interested() -> bool;
        set_leaping(leaping: bool) -> ();
        is_leaping() -> bool;
        set_defending(defending: bool) -> ();
        is_defending() -> bool;
        set_faceplanted(faceplanted: bool) -> ();
    },
    CraftFrog => CraftFrog {
        get_tongue_target() -> Option<EntityHandle>;
        set_tongue_target(target: Option<EntityHandle>) -> ();
        /// Implements the Bukkit method `Variant getVariant()`.
        get_variant() -> Value;
        /// Implements the Bukkit method `void setVariant(Variant variant)`.
        set_variant(variant: Value) -> ();
    },
    CraftGiant => CraftGiant {},
    CraftGlowSquid => CraftGlowSquid {
        get_dark_ticks_remaining() -> i32;
        set_dark_ticks_remaining(dark_ticks_remaining: i32) -> ();
    },
    CraftSquid => CraftSquid {},
    CraftHanging => CraftHanging {
        get_attached_face() -> BlockFace;
        set_facing_direction(face: BlockFace) -> ();
        try_set_facing_direction(face: BlockFace, force: bool) -> bool;
        get_facing() -> BlockFace;
    },
    CraftHappyGhast => CraftHappyGhast {},
    CraftHoglin => CraftHoglin {
        is_immune_to_zombification() -> bool;
        set_immune_to_zombification(flag: bool) -> ();
        is_able_to_be_hunted() -> bool;
        set_is_able_to_be_hunted(flag: bool) -> ();
        get_conversion_time() -> i32;
        set_conversion_time(time: i32) -> ();
        is_converting() -> bool;
    },
    CraftHorse => CraftHorse {
        /// Implements the Bukkit method `Variant getVariant()`.
        get_variant() -> HorseVariant;
        /// Implements the Bukkit method `Color getColor()`.
        get_color() -> Value;
        /// Implements the Bukkit method `void setColor(Color color)`.
        set_color(color: Value) -> ();
        /// Implements the Bukkit method `Style getStyle()`.
        get_style() -> Value;
        /// Implements the Bukkit method `void setStyle(Style style)`.
        set_style(style: Value) -> ();
        is_carrying_chest() -> bool;
        set_carrying_chest(chest: bool) -> ();
        /// Implements the Bukkit method `HorseInventory getInventory()`.
        get_inventory() -> Value;
    },
    CraftHumanEntity => CraftHumanEntity {
        /// Implements the Bukkit method `PlayerInventory getInventory()`.
        get_inventory() -> Value;
        /// Implements the Bukkit method `EntityEquipment getEquipment()`.
        get_equipment() -> Value;
        /// Implements the Bukkit method `Inventory getEnderChest()`.
        get_ender_chest() -> Value;
        get_main_hand() -> MainHand;
        /// Implements the Bukkit method `ItemStack getItemInHand()`.
        get_item_in_hand() -> Value;
        /// Implements the Bukkit method `void setItemInHand(ItemStack item)`.
        set_item_in_hand(item: Value) -> ();
        /// Implements the Bukkit method `ItemStack getItemOnCursor()`.
        get_item_on_cursor() -> Value;
        /// Implements the Bukkit method `void setItemOnCursor(ItemStack item)`.
        set_item_on_cursor(item: Value) -> ();
        set_hurt_direction(hurt_direction: f32) -> ();
        is_deeply_sleeping() -> bool;
        get_sleep_ticks() -> i32;
        get_potential_respawn_location() -> Option<Location>;
        get_fish_hook() -> Option<EntityHandle>;
        sleep(location: Location, force: bool) -> bool;
        wakeup(set_spawn_location: bool) -> ();
        /// Implements the Bukkit method `void startRiptideAttack(int duration, float damage, ItemStack attackItem)`.
        start_riptide_attack(duration: i32, damage: f32, attack_item: Value) -> ();
        can_critical_attack(entity: EntityHandle) -> bool;
        get_bed_location() -> Location;
        get_name() -> String;
        is_op() -> bool;
        is_permission_set_by_string(name: String) -> bool;
        /// Implements the Bukkit method `boolean isPermissionSet(Permission perm)`.
        is_permission_set_by_permission(perm: Value) -> bool;
        has_permission_by_string(name: String) -> bool;
        /// Implements the Bukkit method `boolean hasPermission(Permission perm)`.
        has_permission_by_permission(perm: Value) -> bool;
        /// Implements the Bukkit method `PermissionAttachment addAttachment(Plugin plugin, String name, boolean value)`.
        add_attachment_with_plugin_and_name_and_value(plugin: Value, name: String, value: bool) -> Value;
        /// Implements the Bukkit method `PermissionAttachment addAttachment(Plugin plugin)`.
        add_attachment_with_plugin(plugin: Value) -> Value;
        /// Implements the Bukkit method `PermissionAttachment addAttachment(Plugin plugin, String name, boolean value, int ticks)`.
        add_attachment_with_plugin_and_name_and_value_and_ticks(plugin: Value, name: String, value: bool, ticks: i32) -> Option<Value>;
        /// Implements the Bukkit method `PermissionAttachment addAttachment(Plugin plugin, int ticks)`.
        add_attachment_with_plugin_and_ticks(plugin: Value, ticks: i32) -> Option<Value>;
        /// Implements the Bukkit method `void removeAttachment(PermissionAttachment attachment)`.
        remove_attachment(attachment: Value) -> ();
        recalculate_permissions() -> ();
        set_op(value: bool) -> ();
        /// Implements the Bukkit method `Set<PermissionAttachmentInfo> getEffectivePermissions()`.
        get_effective_permissions() -> Vec<Value>;
        get_game_mode() -> GameMode;
        set_game_mode(mode: GameMode) -> ();
        /// Implements the Bukkit method `InventoryView getOpenInventory()`.
        get_open_inventory() -> Value;
        /// Implements the Bukkit method `InventoryView openInventory(Inventory inventory)`.
        open_inventory(inventory: Value) -> Option<Value>;
        /// Implements the Bukkit method `InventoryView openWorkbench(Location location, boolean force)`.
        open_workbench(location: Option<Location>, force: bool) -> Option<Value>;
        /// Implements the Bukkit method `InventoryView openEnchanting(Location location, boolean force)`.
        open_enchanting(location: Option<Location>, force: bool) -> Option<Value>;
        /// Implements the Bukkit method `void openInventory(InventoryView inventory)`.
        open_inventory_view(inventory: Value) -> ();
        /// Implements the Bukkit method `InventoryView openMerchant(Merchant merchant, boolean force)`.
        open_merchant(merchant: Value, force: bool) -> Option<Value>;
        /// Implements the Bukkit method `InventoryView openAnvil(Location location, boolean force)`.
        open_anvil(location: Option<Location>, force: bool) -> Option<Value>;
        /// Implements the Bukkit method `InventoryView openCartographyTable(Location location, boolean force)`.
        open_cartography_table(location: Option<Location>, force: bool) -> Option<Value>;
        /// Implements the Bukkit method `InventoryView openGrindstone(Location location, boolean force)`.
        open_grindstone(location: Option<Location>, force: bool) -> Option<Value>;
        /// Implements the Bukkit method `InventoryView openLoom(Location location, boolean force)`.
        open_loom(location: Option<Location>, force: bool) -> Option<Value>;
        /// Implements the Bukkit method `InventoryView openSmithingTable(Location location, boolean force)`.
        open_smithing_table(location: Option<Location>, force: bool) -> Option<Value>;
        /// Implements the Bukkit method `InventoryView openStonecutter(Location location, boolean force)`.
        open_stonecutter(location: Option<Location>, force: bool) -> Option<Value>;
        /// Implements the Bukkit method `void closeInventory(org.bukkit.event.inventory.InventoryCloseEvent.Reason reason)`.
        close_inventory(reason: Value) -> ();
        is_blocking() -> bool;
        is_hand_raised() -> bool;
        /// Implements the Bukkit method `boolean setWindowProperty(InventoryView.Property prop, int value)`.
        set_window_property(prop: Value, value: i32) -> bool;
        get_enchantment_seed() -> i32;
        set_enchantment_seed(seed: i32) -> ();
        get_exp_to_level() -> i32;
        get_attack_cooldown() -> f32;
        /// Implements the Bukkit method `boolean hasCooldown(Material material)`.
        has_cooldown_by_material(material: Value) -> bool;
        /// Implements the Bukkit method `int getCooldown(Material material)`.
        get_cooldown_by_material(material: Value) -> i32;
        /// Implements the Bukkit method `boolean hasCooldown(ItemStack item)`.
        has_cooldown_by_item_stack(item: Value) -> bool;
        /// Implements the Bukkit method `int getCooldown(ItemStack item)`.
        get_cooldown_by_item_stack(item: Value) -> i32;
        /// Implements the Bukkit method `void setCooldown(ItemStack item, int ticks)`.
        set_cooldown_by_item_stack_and_int(item: Value, ticks: i32) -> ();
        /// Implements the Bukkit method `int getCooldown(Key cooldownGroup)`.
        get_cooldown_by_key(cooldown_group: Value) -> i32;
        /// Implements the Bukkit method `void setCooldown(Key cooldownGroup, int ticks)`.
        set_cooldown_by_key_and_int(cooldown_group: Value, ticks: i32) -> ();
        release_left_shoulder_entity() -> Option<EntityHandle>;
        release_right_shoulder_entity() -> Option<EntityHandle>;
        /// Implements the Bukkit method `int discoverRecipes(Collection<NamespacedKey> recipes)`.
        discover_recipes(recipes: Vec<Value>) -> i32;
        /// Implements the Bukkit method `int undiscoverRecipes(Collection<NamespacedKey> recipes)`.
        undiscover_recipes(recipes: Vec<Value>) -> i32;
        /// Implements the Bukkit method `boolean hasDiscoveredRecipe(NamespacedKey recipe)`.
        has_discovered_recipe(recipe: Value) -> bool;
        /// Implements the Bukkit method `Set<NamespacedKey> getDiscoveredRecipes()`.
        get_discovered_recipes() -> Vec<Value>;
        get_shoulder_entity_left() -> Option<EntityHandle>;
        set_shoulder_entity_left(entity: Option<EntityHandle>) -> ();
        get_shoulder_entity_right() -> Option<EntityHandle>;
        set_shoulder_entity_right(entity: Option<EntityHandle>) -> ();
        /// Implements the Bukkit method `void openSign(org.bukkit.block.Sign sign, org.bukkit.block.sign.Side side)`.
        open_sign(sign: Value, side: Value) -> ();
        drop_selected_item(drop_all: bool) -> bool;
        /// Implements the Bukkit method `Item dropItem(int slot, int amount, boolean throwRandomly, Consumer<Item> entityOperation)`.
        drop_item_from_index(slot: i32, amount: i32, throw_randomly: bool, entity_operation: Value) -> Option<EntityHandle>;
        /// Implements the Bukkit method `Item dropItem(EquipmentSlot slot, int amount, boolean throwRandomly, Consumer<Item> entityOperation)`.
        drop_item_from_slot(slot: EquipmentSlot, amount: i32, throw_randomly: bool, entity_operation: Value) -> Option<EntityHandle>;
        /// Implements the Bukkit method `Item dropItem(ItemStack itemStack, boolean throwRandomly, Consumer<Item> entityOperation)`.
        drop_item_stack(item_stack: Value, throw_randomly: bool, entity_operation: Value) -> Option<EntityHandle>;
        get_exhaustion() -> f32;
        set_exhaustion(value: f32) -> ();
        get_saturation() -> f32;
        set_saturation(value: f32) -> ();
        get_food_level() -> i32;
        set_food_level(value: i32) -> ();
        get_saturated_regen_rate() -> i32;
        set_saturated_regen_rate(i: i32) -> ();
        get_unsaturated_regen_rate() -> i32;
        set_unsaturated_regen_rate(i: i32) -> ();
        get_starvation_rate() -> i32;
        set_starvation_rate(i: i32) -> ();
        get_last_death_location() -> Option<Location>;
        set_last_death_location(location: Option<Location>) -> ();
        /// Implements the Bukkit method `Firework fireworkBoost(ItemStack boosterItem)`.
        firework_boost(booster_item: Value) -> EntityHandle;
        can_use_equipment_slot(slot: EquipmentSlot) -> bool;
        copy() -> EntityHandle;
        copy_at(location: Location) -> EntityHandle;
    },
    CraftHusk => CraftHusk {},
    CraftZombie => CraftZombie {},
    CraftIllager => CraftIllager {},
    CraftRaider => CraftRaider {
        /// Implements the Bukkit method `void setRaid(Raid raid)`.
        set_raid(raid: Value) -> ();
        /// Implements the Bukkit method `Raid getRaid()`.
        get_raid() -> Value;
        set_wave(wave: i32) -> ();
        get_wave() -> i32;
        /// Implements the Bukkit method `Block getPatrolTarget()`.
        get_patrol_target() -> Value;
        /// Implements the Bukkit method `void setPatrolTarget(Block block)`.
        set_patrol_target(block: Value) -> ();
        is_patrol_leader() -> bool;
        set_patrol_leader(leader: bool) -> ();
        is_can_join_raid() -> bool;
        set_can_join_raid(join: bool) -> ();
        is_celebrating() -> bool;
        set_celebrating(celebrating: bool) -> ();
        get_ticks_outside_raid() -> i32;
        set_ticks_outside_raid(ticks: i32) -> ();
        /// Implements the Bukkit method `Sound getCelebrationSound()`.
        get_celebration_sound() -> Value;
    },
    CraftIllusioner => CraftIllusioner {
        ranged_attack(target: EntityHandle, charge: f32) -> ();
        set_charging_attack(raise_hands: bool) -> ();
    },
    CraftSpellcaster => CraftSpellcaster {
        /// Implements the Bukkit method `Spell getSpell()`.
        get_spell() -> Value;
        /// Implements the Bukkit method `void setSpell(Spell spell)`.
        set_spell(spell: Value) -> ();
    },
    CraftInteraction => CraftInteraction {
        get_interaction_width() -> f32;
        set_interaction_width(width: f32) -> ();
        get_interaction_height() -> f32;
        set_interaction_height(height: f32) -> ();
        is_responsive() -> bool;
        set_responsive(response: bool) -> ();
        /// Implements the Bukkit method `PreviousInteraction getLastAttack()`.
        get_last_attack() -> Option<PreviousInteraction>;
        /// Implements the Bukkit method `PreviousInteraction getLastInteraction()`.
        get_last_interaction() -> Option<PreviousInteraction>;
    },
    CraftIronGolem => CraftIronGolem {
        is_player_created() -> bool;
        set_player_created(player_created: bool) -> ();
    },
    CraftItemDisplay => CraftItemDisplay {
        /// Implements the Bukkit method `ItemStack getItemStack()`.
        get_item_stack() -> Value;
        /// Implements the Bukkit method `void setItemStack(ItemStack item)`.
        set_item_stack(item: Value) -> ();
        /// Implements the Bukkit method `ItemDisplayTransform getItemDisplayTransform()`.
        get_item_display_transform() -> ItemDisplayTransform;
        /// Implements the Bukkit method `void setItemDisplayTransform(ItemDisplayTransform display)`.
        set_item_display_transform(display: ItemDisplayTransform) -> ();
    },
    CraftLeash => CraftLeash {
        try_set_facing_direction(face: BlockFace, force: bool) -> bool;
        get_facing() -> BlockFace;
        get_attached_face() -> BlockFace;
        set_facing_direction(face: BlockFace) -> ();
    },
    CraftMagmaCube => CraftMagmaCube {},
    CraftMannequin => CraftMannequin {
        set_pose(pose: Pose, fixed: bool) -> ();
        /// Implements the Bukkit method `io.papermc.paper.datacomponent.item.ResolvableProfile getProfile()`.
        get_profile() -> Value;
        /// Implements the Bukkit method `void setProfile(ResolvableProfile profile)`.
        set_profile(profile: Value) -> ();
        /// Implements the Bukkit method `SkinParts.Mutable getSkinParts()`.
        get_skin_parts() -> Value;
        /// Implements the Bukkit method `void setSkinParts(SkinParts parts)`.
        set_skin_parts(parts: Value) -> ();
        is_immovable() -> bool;
        set_immovable(immovable: bool) -> ();
        /// Implements the Bukkit method `Component getDescription()`.
        get_description() -> Option<Value>;
        /// Implements the Bukkit method `void setDescription(Component description)`.
        set_description(description: Value) -> ();
        get_main_hand() -> MainHand;
        set_main_hand(hand: MainHand) -> ();
    },
    CraftMarker => CraftMarker {},
    CraftMinecartChest => CraftMinecartChest {
        /// Implements the Bukkit method `Inventory getInventory()`.
        get_inventory() -> Value;
    },
    CraftMinecartContainer => CraftMinecartContainer {},
    CraftMinecart => CraftMinecart {
        set_damage(damage: f64) -> ();
        get_damage() -> f64;
        get_max_speed() -> f64;
        set_max_speed(speed: f64) -> ();
        is_slow_when_empty() -> bool;
        set_slow_when_empty(slow: bool) -> ();
        get_flying_velocity_mod() -> Vec3;
        set_flying_velocity_mod(flying: Vec3) -> ();
        get_derailed_velocity_mod() -> Vec3;
        set_derailed_velocity_mod(derailed: Vec3) -> ();
        /// Implements the Bukkit method `Material getMinecartMaterial()`.
        get_minecart_material() -> Value;
        /// Implements the Bukkit method `void setDisplayBlock(MaterialData material)`.
        set_display_block(material: Value) -> ();
        /// Implements the Bukkit method `void setDisplayBlockData(BlockData blockData)`.
        set_display_block_data(block_data: Value) -> ();
        /// Implements the Bukkit method `MaterialData getDisplayBlock()`.
        get_display_block() -> Value;
        /// Implements the Bukkit method `BlockData getDisplayBlockData()`.
        get_display_block_data() -> Value;
        set_display_block_offset(offset: i32) -> ();
        get_display_block_offset() -> i32;
        get_friction_state() -> TriState;
        set_friction_state(state: TriState) -> ();
    },
    CraftMinecartCommand => CraftMinecartCommand {
        get_command() -> String;
        set_command(command: Option<String>) -> ();
        set_name(name: Option<String>) -> ();
        send_message(message: String) -> ();
        send_messages(messages: Vec<String>) -> ();
        get_name() -> String;
        /// Implements the Bukkit method `net.kyori.adventure.text.Component name()`.
        name() -> Value;
        /// Implements the Bukkit method `void lastOutput(net.kyori.adventure.text.Component lastOutput)`.
        last_output(last_output: Value) -> ();
        is_op() -> bool;
        set_op(value: bool) -> ();
        is_permission_set_by_string(name: String) -> bool;
        /// Implements the Bukkit method `boolean isPermissionSet(Permission perm)`.
        is_permission_set_by_permission(perm: Value) -> bool;
        has_permission_by_string(name: String) -> bool;
        /// Implements the Bukkit method `boolean hasPermission(Permission perm)`.
        has_permission_by_permission(perm: Value) -> bool;
        /// Implements the Bukkit method `PermissionAttachment addAttachment(Plugin plugin, String name, boolean value)`.
        add_attachment_with_plugin_and_name_and_value(plugin: Value, name: String, value: bool) -> Value;
        /// Implements the Bukkit method `PermissionAttachment addAttachment(Plugin plugin)`.
        add_attachment_with_plugin(plugin: Value) -> Value;
        /// Implements the Bukkit method `PermissionAttachment addAttachment(Plugin plugin, String name, boolean value, int ticks)`.
        add_attachment_with_plugin_and_name_and_value_and_ticks(plugin: Value, name: String, value: bool, ticks: i32) -> Option<Value>;
        /// Implements the Bukkit method `PermissionAttachment addAttachment(Plugin plugin, int ticks)`.
        add_attachment_with_plugin_and_ticks(plugin: Value, ticks: i32) -> Option<Value>;
        /// Implements the Bukkit method `void removeAttachment(PermissionAttachment attachment)`.
        remove_attachment(attachment: Value) -> ();
        recalculate_permissions() -> ();
        /// Implements the Bukkit method `Set<PermissionAttachmentInfo> getEffectivePermissions()`.
        get_effective_permissions() -> Vec<Value>;
    },
    CraftMinecartFurnace => CraftMinecartFurnace {
        get_fuel() -> i32;
        set_fuel(fuel: i32) -> ();
        get_push_x() -> f64;
        get_push_z() -> f64;
        set_push_x(x_push: f64) -> ();
        set_push_z(z_push: f64) -> ();
    },
    CraftMinecartHopper => CraftMinecartHopper {
        /// Implements the Bukkit method `Inventory getInventory()`.
        get_inventory() -> Value;
        is_enabled() -> bool;
        set_enabled(enabled: bool) -> ();
        get_pickup_cooldown() -> i32;
        set_pickup_cooldown(cooldown: i32) -> ();
    },
    CraftMinecartMobSpawner => CraftMinecartMobSpawner {
        get_spawned_type() -> Option<EntityType>;
        set_spawned_type(entity_type: Option<EntityType>) -> ();
        /// Implements the Bukkit method `EntitySnapshot getSpawnedEntity()`.
        get_spawned_entity() -> Option<Value>;
        /// Implements the Bukkit method `void setSpawnedEntity(EntitySnapshot snapshot)`.
        set_spawned_entity_by_entity_snapshot(snapshot: Value) -> ();
        /// Implements the Bukkit method `void setSpawnedEntity(SpawnerEntry spawnerEntry)`.
        set_spawned_entry(spawner_entry: Value) -> ();
        /// Implements the Bukkit method `void addPotentialSpawn(EntitySnapshot snapshot, int weight, SpawnRule spawnRule)`.
        add_potential_spawn_with_snapshot_and_weight_and_spawn_rule(snapshot: Value, weight: i32, spawn_rule: Value) -> ();
        /// Implements the Bukkit method `void addPotentialSpawn(SpawnerEntry spawnerEntry)`.
        add_potential_entry(spawner_entry: Value) -> ();
        /// Implements the Bukkit method `void setPotentialSpawns(Collection<SpawnerEntry> entries)`.
        set_potential_spawns(entries: Vec<Value>) -> ();
        /// Implements the Bukkit method `List<SpawnerEntry> getPotentialSpawns()`.
        get_potential_spawns() -> Vec<Value>;
        get_delay() -> i32;
        set_delay(delay: i32) -> ();
        get_min_spawn_delay() -> i32;
        set_min_spawn_delay(spawn_delay: i32) -> ();
        get_max_spawn_delay() -> i32;
        set_max_spawn_delay(spawn_delay: i32) -> ();
        get_max_nearby_entities() -> i32;
        set_max_nearby_entities(max_nearby_entities: i32) -> ();
        get_spawn_count() -> i32;
        set_spawn_count(count: i32) -> ();
        get_required_player_range() -> i32;
        set_required_player_range(required_player_range: i32) -> ();
        get_spawn_range() -> i32;
        set_spawn_range(spawn_range: i32) -> ();
    },
    CraftMinecartRideable => CraftMinecartRideable {},
    CraftArmorStand => CraftArmorStand {
        /// Implements the Bukkit method `ItemStack getItemInHand()`.
        get_item_in_hand() -> Value;
        /// Implements the Bukkit method `void setItemInHand(ItemStack item)`.
        set_item_in_hand(item: Value) -> ();
        /// Implements the Bukkit method `ItemStack getBoots()`.
        get_boots() -> Value;
        /// Implements the Bukkit method `void setBoots(ItemStack item)`.
        set_boots(item: Value) -> ();
        /// Implements the Bukkit method `ItemStack getLeggings()`.
        get_leggings() -> Value;
        /// Implements the Bukkit method `void setLeggings(ItemStack item)`.
        set_leggings(item: Value) -> ();
        /// Implements the Bukkit method `ItemStack getChestplate()`.
        get_chestplate() -> Value;
        /// Implements the Bukkit method `void setChestplate(ItemStack item)`.
        set_chestplate(item: Value) -> ();
        /// Implements the Bukkit method `ItemStack getHelmet()`.
        get_helmet() -> Value;
        /// Implements the Bukkit method `void setHelmet(ItemStack item)`.
        set_helmet(item: Value) -> ();
        get_body_pose() -> Vec3;
        set_body_pose(pose: Vec3) -> ();
        get_left_arm_pose() -> Vec3;
        set_left_arm_pose(pose: Vec3) -> ();
        get_right_arm_pose() -> Vec3;
        set_right_arm_pose(pose: Vec3) -> ();
        get_left_leg_pose() -> Vec3;
        set_left_leg_pose(pose: Vec3) -> ();
        get_right_leg_pose() -> Vec3;
        set_right_leg_pose(pose: Vec3) -> ();
        get_head_pose() -> Vec3;
        set_head_pose(pose: Vec3) -> ();
        has_base_plate() -> bool;
        set_base_plate(base_plate: bool) -> ();
        set_gravity(gravity: bool) -> ();
        set_invisible(invisible: bool) -> ();
        is_visible() -> bool;
        set_visible(visible: bool) -> ();
        has_arms() -> bool;
        set_arms(arms: bool) -> ();
        is_small() -> bool;
        set_small(small: bool) -> ();
        is_marker() -> bool;
        set_marker(marker: bool) -> ();
        add_equipment_lock(equipment_slot: EquipmentSlot, lock_type: EquipmentLock) -> ();
        remove_equipment_lock(equipment_slot: EquipmentSlot, lock_type: EquipmentLock) -> ();
        has_equipment_lock(equipment_slot: EquipmentSlot, lock_type: EquipmentLock) -> bool;
        can_move() -> bool;
        set_can_move(move_: bool) -> ();
        /// Implements the Bukkit method `ItemStack getItem(org.bukkit.inventory.EquipmentSlot slot)`.
        get_item(slot: EquipmentSlot) -> Value;
        /// Implements the Bukkit method `void setItem(org.bukkit.inventory.EquipmentSlot slot, ItemStack item)`.
        set_item(slot: EquipmentSlot, item: Value) -> ();
        /// Implements the Bukkit method `java.util.Set<org.bukkit.inventory.EquipmentSlot> getDisabledSlots()`.
        get_disabled_slots() -> Vec<EquipmentSlot>;
        set_disabled_slots(slots: Vec<EquipmentSlot>) -> ();
        add_disabled_slots(slots: Vec<EquipmentSlot>) -> ();
        remove_disabled_slots(slots: Vec<EquipmentSlot>) -> ();
        is_slot_disabled(slot: EquipmentSlot) -> bool;
        /// Implements the Bukkit method `io.papermc.paper.math.Rotations getBodyRotations()`.
        get_body_rotations() -> Vec3;
        /// Implements the Bukkit method `void setBodyRotations(io.papermc.paper.math.Rotations rotations)`.
        set_body_rotations(rotations: Vec3) -> ();
        /// Implements the Bukkit method `io.papermc.paper.math.Rotations getLeftArmRotations()`.
        get_left_arm_rotations() -> Vec3;
        /// Implements the Bukkit method `void setLeftArmRotations(io.papermc.paper.math.Rotations rotations)`.
        set_left_arm_rotations(rotations: Vec3) -> ();
        /// Implements the Bukkit method `io.papermc.paper.math.Rotations getRightArmRotations()`.
        get_right_arm_rotations() -> Vec3;
        /// Implements the Bukkit method `void setRightArmRotations(io.papermc.paper.math.Rotations rotations)`.
        set_right_arm_rotations(rotations: Vec3) -> ();
        /// Implements the Bukkit method `io.papermc.paper.math.Rotations getLeftLegRotations()`.
        get_left_leg_rotations() -> Vec3;
        /// Implements the Bukkit method `void setLeftLegRotations(io.papermc.paper.math.Rotations rotations)`.
        set_left_leg_rotations(rotations: Vec3) -> ();
        /// Implements the Bukkit method `io.papermc.paper.math.Rotations getRightLegRotations()`.
        get_right_leg_rotations() -> Vec3;
        /// Implements the Bukkit method `void setRightLegRotations(io.papermc.paper.math.Rotations rotations)`.
        set_right_leg_rotations(rotations: Vec3) -> ();
        /// Implements the Bukkit method `io.papermc.paper.math.Rotations getHeadRotations()`.
        get_head_rotations() -> Vec3;
        /// Implements the Bukkit method `void setHeadRotations(io.papermc.paper.math.Rotations rotations)`.
        set_head_rotations(rotations: Vec3) -> ();
        can_tick() -> bool;
        set_can_tick(tick: bool) -> ();
    },
    CraftBreeze => CraftBreeze {},
    CraftCreeper => CraftCreeper {
        is_powered() -> bool;
        set_powered(powered: bool) -> ();
        set_max_fuse_ticks(ticks: i32) -> ();
        get_max_fuse_ticks() -> i32;
        set_fuse_ticks(ticks: i32) -> ();
        get_fuse_ticks() -> i32;
        set_explosion_radius(radius: i32) -> ();
        get_explosion_radius() -> i32;
        explode() -> ();
        ignite_with_entity(entity: EntityHandle) -> ();
        ignite() -> ();
        get_igniter() -> EntityHandle;
        set_ignited(ignited: bool) -> ();
        is_ignited() -> bool;
    },
    CraftFallingBlock => CraftFallingBlock {
        /// Implements the Bukkit method `Material getMaterial()`.
        get_material() -> Value;
        /// Implements the Bukkit method `BlockData getBlockData()`.
        get_block_data() -> Value;
        /// Implements the Bukkit method `void setBlockData(BlockData blockData)`.
        set_block_data(block_data: Value) -> ();
        /// Implements the Bukkit method `org.bukkit.block.BlockState getBlockState()`.
        get_block_state() -> Value;
        /// Implements the Bukkit method `void setBlockState(org.bukkit.block.BlockState blockState)`.
        set_block_state(block_state: Value) -> ();
        get_drop_item() -> bool;
        set_drop_item(drop: bool) -> ();
        get_cancel_drop() -> bool;
        set_cancel_drop(cancel_drop: bool) -> ();
        can_hurt_entities() -> bool;
        set_hurt_entities(hurt_entities: bool) -> ();
        set_ticks_lived(value: i32) -> ();
        get_damage_per_block() -> f32;
        set_damage_per_block(damage: f32) -> ();
        get_max_damage() -> i32;
        set_max_damage(damage: i32) -> ();
        does_auto_expire() -> bool;
        should_auto_expire(auto_expires: bool) -> ();
    },
    CraftGhast => CraftGhast {
        is_charging() -> bool;
        set_charging(flag: bool) -> ();
        get_explosion_power() -> i32;
        set_explosion_power(explosion_power: i32) -> ();
    },
    CraftGoat => CraftGoat {
        has_left_horn() -> bool;
        set_left_horn(has_horn: bool) -> ();
        has_right_horn() -> bool;
        set_right_horn(has_horn: bool) -> ();
        is_screaming() -> bool;
        set_screaming(screaming: bool) -> ();
        ram(entity: EntityHandle) -> ();
    },
    CraftGuardian => CraftGuardian {
        set_target(target: Option<EntityHandle>) -> ();
        set_laser(activated: bool) -> bool;
        has_laser() -> bool;
        get_laser_duration() -> i32;
        set_laser_ticks(ticks: i32) -> ();
        get_laser_ticks() -> i32;
        is_elder() -> bool;
        set_elder(should_be_elder: bool) -> ();
        is_moving() -> bool;
    },
    CraftItem => CraftItem {
        /// Implements the Bukkit method `ItemStack getItemStack()`.
        get_item_stack() -> Value;
        /// Implements the Bukkit method `void setItemStack(ItemStack stack)`.
        set_item_stack(stack: Value) -> ();
        get_pickup_delay() -> i32;
        set_pickup_delay(delay: i32) -> ();
        set_unlimited_lifetime(unlimited: bool) -> ();
        is_unlimited_lifetime() -> bool;
        set_ticks_lived(value: i32) -> ();
        can_mob_pickup() -> bool;
        set_can_mob_pickup(can_mob_pickup: bool) -> ();
        get_health() -> i32;
        set_health(health: i32) -> ();
        set_owner(uuid: Option<EntityUuid>) -> ();
        get_owner() -> Option<EntityUuid>;
        set_thrower(uuid: Option<EntityUuid>) -> ();
        get_thrower() -> Option<EntityUuid>;
    },
    CraftItemFrame => CraftItemFrame {
        try_set_facing_direction(face: BlockFace, force: bool) -> bool;
        /// Implements the Bukkit method `void setItem(org.bukkit.inventory.ItemStack item)`.
        set_item(item: Value) -> ();
        /// Implements the Bukkit method `void setItem(org.bukkit.inventory.ItemStack item, boolean playSound)`.
        set_item_with_play_sound(item: Value, play_sound: bool) -> ();
        /// Implements the Bukkit method `org.bukkit.inventory.ItemStack getItem()`.
        get_item() -> Value;
        get_item_drop_chance() -> f32;
        set_item_drop_chance(chance: f32) -> ();
        /// Implements the Bukkit method `Rotation getRotation()`.
        get_rotation() -> Value;
        /// Implements the Bukkit method `void setRotation(Rotation rotation)`.
        set_rotation(rotation: Value) -> ();
        is_visible() -> bool;
        set_visible(visible: bool) -> ();
        is_fixed() -> bool;
        set_fixed(fixed: bool) -> ();
    },
    CraftLlama => CraftLlama {
        /// Implements the Bukkit method `Color getColor()`.
        get_color() -> Value;
        /// Implements the Bukkit method `void setColor(Color color)`.
        set_color(color: Value) -> ();
        /// Implements the Bukkit method `LlamaInventory getInventory()`.
        get_inventory() -> Value;
        get_strength() -> i32;
        set_strength(strength: i32) -> ();
        /// Implements the Bukkit method `Horse.Variant getVariant()`.
        get_variant() -> HorseVariant;
        in_caravan() -> bool;
        join_caravan(llama: EntityHandle) -> ();
        leave_caravan() -> ();
        has_caravan_tail() -> bool;
        get_caravan_head() -> Option<EntityHandle>;
        get_caravan_tail() -> Option<EntityHandle>;
    },
    CraftMinecartTNT => CraftMinecartTNT {
        get_yield() -> f32;
        is_incendiary() -> bool;
        set_is_incendiary(is_incendiary: bool) -> ();
        set_yield(blast_yield: f32) -> ();
        get_explosion_speed_factor() -> f32;
        set_explosion_speed_factor(factor: f32) -> ();
        set_fuse_ticks(ticks: i32) -> ();
        get_fuse_ticks() -> i32;
        ignite() -> ();
        is_ignited() -> bool;
        explode() -> ();
        explode_with_power(power: f64) -> ();
    },
    CraftAbstractArrow => CraftAbstractArrow {
        set_knockback_strength(knockback_strength: i32) -> ();
        get_knockback_strength() -> i32;
        /// Implements the Bukkit method `ItemStack getItem()`.
        get_item() -> Value;
        /// Implements the Bukkit method `void setItem(ItemStack item)`.
        set_item(item: Value) -> ();
        get_damage() -> f64;
        set_damage(damage: f64) -> ();
        get_pierce_level() -> i32;
        set_pierce_level(pierce_level: i32) -> ();
        is_critical() -> bool;
        set_critical(critical: bool) -> ();
        is_on_ground() -> bool;
        is_in_block() -> bool;
        /// Implements the Bukkit method `Block getAttachedBlock()`.
        get_attached_block() -> Value;
        /// Implements the Bukkit method `List<Block> getAttachedBlocks()`.
        get_attached_blocks() -> Vec<Value>;
        /// Implements the Bukkit method `PickupStatus getPickupStatus()`.
        get_pickup_status() -> Value;
        /// Implements the Bukkit method `void setPickupStatus(PickupStatus status)`.
        set_pickup_status(status: Value) -> ();
        set_ticks_lived(value: i32) -> ();
        is_shot_from_crossbow() -> bool;
        set_shot_from_crossbow(shot_from_crossbow: bool) -> ();
        /// Implements the Bukkit method `void setWeapon(ItemStack item)`.
        set_weapon(item: Value) -> ();
        /// Implements the Bukkit method `ItemStack getItemStack()`.
        get_item_stack() -> Value;
        /// Implements the Bukkit method `void setItemStack(ItemStack stack)`.
        set_item_stack(stack: Value) -> ();
        set_lifetime_ticks(ticks: i32) -> ();
        get_lifetime_ticks() -> i32;
        /// Implements the Bukkit method `org.bukkit.Sound getHitSound()`.
        get_hit_sound() -> Value;
        /// Implements the Bukkit method `void setHitSound(org.bukkit.Sound sound)`.
        set_hit_sound(sound: Value) -> ();
        set_no_physics(no_physics: bool) -> ();
        /// Implements the Bukkit method `void setShooter(org.bukkit.projectiles.ProjectileSource shooter, boolean resetPickupStatus)`.
        set_shooter_with_pickup_status(shooter: Value, reset_pickup_status: bool) -> ();
    },
    CraftTextDisplay => CraftTextDisplay {
        get_text() -> String;
        set_text(text: String) -> ();
        /// Implements the Bukkit method `net.kyori.adventure.text.Component text()`.
        text() -> Value;
        /// Implements the Bukkit method `void text(net.kyori.adventure.text.Component text)`.
        text_with_text(text: Value) -> ();
        get_line_width() -> i32;
        set_line_width(width: i32) -> ();
        /// Implements the Bukkit method `Color getBackgroundColor()`.
        get_background_color() -> Value;
        /// Implements the Bukkit method `void setBackgroundColor(Color color)`.
        set_background_color(color: Value) -> ();
        /// Implements the Bukkit method `byte getTextOpacity()`.
        get_text_opacity() -> Value;
        /// Implements the Bukkit method `void setTextOpacity(byte opacity)`.
        set_text_opacity(opacity: Value) -> ();
        is_shadowed() -> bool;
        set_shadowed(shadow: bool) -> ();
        is_see_through() -> bool;
        set_see_through(see_through: bool) -> ();
        is_default_background() -> bool;
        set_default_background(default_background: bool) -> ();
        /// Implements the Bukkit method `TextAlignment getAlignment()`.
        get_alignment() -> Value;
        /// Implements the Bukkit method `void setAlignment(TextAlignment alignment)`.
        set_alignment(alignment: Value) -> ();
    },
    CraftWanderingTrader => CraftWanderingTrader {
        get_despawn_delay() -> i32;
        set_despawn_delay(despawn_delay: i32) -> ();
        set_can_drink_potion(bool: bool) -> ();
        can_drink_potion() -> bool;
        set_can_drink_milk(bool: bool) -> ();
        can_drink_milk() -> bool;
        get_wandering_towards() -> Option<Location>;
        set_wandering_towards(location: Location) -> ();
    },
    CraftNautilus => CraftNautilus {},
    CraftZombieNautilus => CraftZombieNautilus {
        /// Implements the Bukkit method `org.bukkit.entity.ZombieNautilus.Variant getVariant()`.
        get_variant() -> Value;
        /// Implements the Bukkit method `void setVariant(org.bukkit.entity.ZombieNautilus.Variant variant)`.
        set_variant(variant: Value) -> ();
    },
    CraftTrident => CraftTrident {
        has_glint() -> bool;
        set_glint(glint: bool) -> ();
        get_loyalty_level() -> i32;
        set_loyalty_level(loyalty_level: i32) -> ();
        has_dealt_damage() -> bool;
        set_has_dealt_damage(has_dealt_damage: bool) -> ();
    },
    CraftElderGuardian => CraftElderGuardian {},
    CraftWitherSkeleton => CraftWitherSkeleton {},
    CraftStray => CraftStray {},
    CraftBogged => CraftBogged {},
    CraftVillagerZombie => CraftVillagerZombie {},
    CraftSkeletonHorse => CraftSkeletonHorse {},
    CraftZombieHorse => CraftZombieHorse {},
    CraftMule => CraftMule {},
    CraftEvoker => CraftEvoker {},
    CraftVex => CraftVex {},
    CraftVindicator => CraftVindicator {},
    CraftSkeleton => CraftSkeleton {},
    CraftSlime => CraftSlime {},
    CraftPigZombie => CraftPigZombie {},
    CraftSilverfish => CraftSilverfish {},
    CraftBlaze => CraftBlaze {},
    CraftWither => CraftWither {},
    CraftWitch => CraftWitch {},
    CraftShulker => CraftShulker {},
    CraftPig => CraftPig {},
    CraftSheep => CraftSheep {},
    CraftWolf => CraftWolf {},
    CraftMushroomCow => CraftMushroomCow {},
    CraftSnowman => CraftSnowman {},
    CraftOcelot => CraftOcelot {},
    CraftRabbit => CraftRabbit {},
    CraftPolarBear => CraftPolarBear {},
    CraftParrot => CraftParrot {},
    CraftVillager => CraftVillager {},
    CraftTurtle => CraftTurtle {},
    CraftPhantom => CraftPhantom {},
    CraftSalmon => CraftSalmon {},
    CraftPufferFish => CraftPufferFish {},
    CraftTropicalFish => CraftTropicalFish {},
    CraftDrowned => CraftDrowned {},
    CraftPanda => CraftPanda {},
    CraftPillager => CraftPillager {},
    CraftRavager => CraftRavager {},
    CraftTraderLlama => CraftTraderLlama {},
    CraftBee => CraftBee {},
    CraftPiglin => CraftPiglin {},
    CraftPiglinAbstract => CraftPiglinAbstract {},
    CraftStrider => CraftStrider {},
    CraftZoglin => CraftZoglin {},
    CraftPiglinBrute => CraftPiglinBrute {},
    CraftTadpole => CraftTadpole {},
    CraftWarden => CraftWarden {},
    CraftSniffer => CraftSniffer {},
    CraftParched => CraftParched {},
    CraftSulfurCube => CraftSulfurCube {},
    CraftLargeFireball => CraftLargeFireball {},
    CraftSizedFireball => CraftSizedFireball {},
    CraftSmallFireball => CraftSmallFireball {},
    CraftWitherSkull => CraftWitherSkull {},
    CraftWindCharge => CraftWindCharge {},
    CraftBreezeWindCharge => CraftBreezeWindCharge {},
    CraftPainting => CraftPainting {},
    CraftGlowItemFrame => CraftGlowItemFrame {},
    CraftArrow => CraftArrow {},
    CraftEnderPearl => CraftEnderPearl {},
    CraftThrownExpBottle => CraftThrownExpBottle {},
    CraftSpectralArrow => CraftSpectralArrow {},
    CraftEnderCrystal => CraftEnderCrystal {},
    CraftLightningStrike => CraftLightningStrike {},
    CraftShulkerBullet => CraftShulkerBullet {},
    CraftLlamaSpit => CraftLlamaSpit {},
    CraftOminousItemSpawner => CraftOminousItemSpawner {},
    CraftAcaciaBoat => CraftAcaciaBoat {},
    CraftAcaciaChestBoat => CraftAcaciaChestBoat {},
    CraftBambooRaft => CraftBambooRaft {},
    CraftBambooChestRaft => CraftBambooChestRaft {},
    CraftBirchBoat => CraftBirchBoat {},
    CraftBirchChestBoat => CraftBirchChestBoat {},
    CraftCherryBoat => CraftCherryBoat {},
    CraftCherryChestBoat => CraftCherryChestBoat {},
    CraftDarkOakBoat => CraftDarkOakBoat {},
    CraftDarkOakChestBoat => CraftDarkOakChestBoat {},
    CraftJungleBoat => CraftJungleBoat {},
    CraftJungleChestBoat => CraftJungleChestBoat {},
    CraftMangroveBoat => CraftMangroveBoat {},
    CraftMangroveChestBoat => CraftMangroveChestBoat {},
    CraftOakBoat => CraftOakBoat {},
    CraftOakChestBoat => CraftOakChestBoat {},
    CraftPaleOakBoat => CraftPaleOakBoat {},
    CraftPaleOakChestBoat => CraftPaleOakChestBoat {},
    CraftSpruceBoat => CraftSpruceBoat {},
    CraftSpruceChestBoat => CraftSpruceChestBoat {},
    CraftPoplarBoat => CraftPoplarBoat {},
    CraftPoplarChestBoat => CraftPoplarChestBoat {},
    CraftExperienceOrb => CraftExperienceOrb {},
    CraftSnowball => CraftSnowball {},
    CraftThrownSplashPotion => CraftThrownSplashPotion {},
    CraftThrownPotion => CraftThrownPotion {},
    CraftThrownLingeringPotion => CraftThrownLingeringPotion {},
    CraftTNTPrimed => CraftTNTPrimed {},
    CraftFirework => CraftFirework {},
    CraftEvokerFangs => CraftEvokerFangs {},
    CraftPlayer => CraftPlayer {},
}
