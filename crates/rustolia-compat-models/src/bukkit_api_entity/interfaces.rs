//! Handle-backed Bukkit entity and service traits.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;

use super::foreign;
use super::handle::{
    invoke,
    sealed::{Receiver, call},
};
use super::memory::MemoryValue;
use super::*;

pub type ApiFuture<T> = Pin<Box<dyn Future<Output = T>>>;
pub type Predicate<T> = Box<dyn Fn(&T) -> bool>;
pub type Consumer<T> = Box<dyn FnMut(T)>;
pub type UnaryOperator<T> = Box<dyn FnMut(T) -> T>;

macro_rules! entity_interface {
    (
        $name:ident ($owner:literal) [$($parent:ident)*] {
            $(
                fn $rust:ident $(<$generic:ident : $bound:tt>)?
                    ($($arg:ident : $ty:ty),*) -> $result:ty =
                    $java:literal ($($parameter:literal),*)
                    $(or |$receiver:ident| $default:expr)?;
            )*
        }
    ) => {
        #[allow(clippy::wrong_self_convention, reason = "Generated receiver methods retain their Bukkit names")]
        #[allow(clippy::too_many_arguments, reason = "Generated methods mirror Bukkit signatures and overloads")]
        pub trait $name: Receiver $(+ $parent)* {
            $(
                fn $rust $(<$generic>)? (&mut self $(, $arg: $ty)*) -> Result<$result>
                where
                    $(Self: Sized, $generic: $bound,)?
                {
                    let operation = Operation::new($owner, $java, &[$($parameter),*]);
                    let result = call(self, operation, &[$(&$arg),*]);
                    $(
                        let result = result.or_else(|error| {
                            if error == EntityError::UnsupportedOperation(operation) {
                                let $receiver = self;
                                $default
                            } else {
                                Err(error)
                            }
                        });
                    )?
                    result
                }
            )*
        }

        impl Interface for dyn $name {
            const CAPABILITY: Capability = Capability::$name;
            const OPERATIONS: &'static [Operation] = &[
                $(Operation::new($owner, $java, &[$($parameter),*])),*
            ];
        }

        impl<'a, C: Interface + IsA<dyn $name> + ?Sized> $name for Bound<'a, C>
        where
            $(Bound<'a, C>: $parent,)*
        {}
    };
}

macro_rules! relationships {
    ($child:ident: $($parent:ident),+ $(,)?) => {
        $(impl IsA<dyn $parent> for dyn $child {})+
    };
}

entity_interface! {
    AbstractArrow ("org.bukkit.entity.AbstractArrow") [Projectile] {
        fn get_knockback_strength() -> i32 = "getKnockbackStrength"();
        fn set_knockback_strength(knockback_strength: i32) -> () = "setKnockbackStrength"("int");
        fn get_damage() -> f64 = "getDamage"();
        fn set_damage(damage: f64) -> () = "setDamage"("double");
        fn get_pierce_level() -> i32 = "getPierceLevel"();
        fn set_pierce_level(pierce_level: i32) -> () = "setPierceLevel"("int");
        fn is_critical() -> bool = "isCritical"();
        fn set_critical(critical: bool) -> () = "setCritical"("boolean");
        fn is_in_block() -> bool = "isInBlock"();
        fn get_attached_block() -> Option<foreign::Block> = "getAttachedBlock"();
        fn get_attached_blocks() -> Vec<foreign::Block> = "getAttachedBlocks"();
        fn get_pickup_status() -> AbstractArrowPickupStatus = "getPickupStatus"();
        fn set_pickup_status(status: AbstractArrowPickupStatus) -> () = "setPickupStatus"("PickupStatus");
        fn is_shot_from_crossbow() -> bool = "isShotFromCrossbow"();
        fn set_shot_from_crossbow(shot_from_crossbow: bool) -> () = "setShotFromCrossbow"("boolean");
        fn get_item() -> foreign::ItemStack = "getItem"();
        fn set_item(item: foreign::ItemStack) -> () = "setItem"("ItemStack");
        fn get_weapon_abstract_arrow() -> Option<foreign::ItemStack> = "getWeapon"();
        fn set_weapon(item: foreign::ItemStack) -> () = "setWeapon"("ItemStack");
        fn get_pickup_rule() -> AbstractArrowPickupRule = "getPickupRule"();
        fn set_pickup_rule(rule: AbstractArrowPickupRule) -> () = "setPickupRule"("PickupRule");
        fn get_item_stack() -> foreign::ItemStack = "getItemStack"();
        fn set_item_stack(stack: foreign::ItemStack) -> () = "setItemStack"("ItemStack");
        fn set_lifetime_ticks(ticks: i32) -> () = "setLifetimeTicks"("int");
        fn get_lifetime_ticks() -> i32 = "getLifetimeTicks"();
        fn get_hit_sound() -> foreign::Sound = "getHitSound"();
        fn set_hit_sound(sound: foreign::Sound) -> () = "setHitSound"("org.bukkit.Sound");
        fn set_shooter_with_source_and_reset_pickup_status(source: Option<ObjectRef<dyn ProjectileSource>>, reset_pickup_status: bool) -> () = "setShooter"("org.bukkit.projectiles.ProjectileSource", "boolean");
    }
}

entity_interface! {
    AbstractCow ("org.bukkit.entity.AbstractCow") [Animals] {
    }
}

entity_interface! {
    AbstractCubeMob ("org.bukkit.entity.AbstractCubeMob") [Creature] {
        fn get_size() -> i32 = "getSize"();
        fn set_size(size: i32) -> () = "setSize"("int");
        fn can_wander() -> bool = "canWander"();
        fn set_wander(can_wander: bool) -> () = "setWander"("boolean");
    }
}

entity_interface! {
    AbstractHorse ("org.bukkit.entity.AbstractHorse") [Vehicle InventoryHolder Tameable] {
        fn get_variant() -> HorseVariant = "getVariant"();
        fn set_variant(variant: HorseVariant) -> () = "setVariant"("Horse.Variant");
        fn get_domestication() -> i32 = "getDomestication"();
        fn set_domestication(level: i32) -> () = "setDomestication"("int");
        fn get_max_domestication() -> i32 = "getMaxDomestication"();
        fn set_max_domestication(level: i32) -> () = "setMaxDomestication"("int");
        fn get_jump_strength() -> f64 = "getJumpStrength"();
        fn set_jump_strength(strength: f64) -> () = "setJumpStrength"("double");
        fn is_eating_haystack() -> bool = "isEatingHaystack"();
        fn set_eating_haystack(eating_haystack: bool) -> () = "setEatingHaystack"("boolean");
        fn get_inventory() -> foreign::AbstractHorseInventory = "getInventory"();
        fn is_eating_grass() -> bool = "isEatingGrass"();
        fn set_eating_grass(eating: bool) -> () = "setEatingGrass"("boolean");
        fn is_rearing() -> bool = "isRearing"();
        fn set_rearing(rearing: bool) -> () = "setRearing"("boolean");
        fn is_eating() -> bool = "isEating"();
        fn set_eating(eating: bool) -> () = "setEating"("boolean");
    }
}

entity_interface! {
    AbstractNautilus ("org.bukkit.entity.AbstractNautilus") [Tameable InventoryHolder Vehicle] {
        fn get_inventory() -> foreign::ArmoredSaddledMountInventory = "getInventory"();
    }
}

entity_interface! {
    AbstractSkeleton ("org.bukkit.entity.AbstractSkeleton") [Monster RangedEntity] {
        fn get_skeleton_type() -> SkeletonSkeletonType = "getSkeletonType"();
        fn set_skeleton_type(type_: SkeletonSkeletonType) -> () = "setSkeletonType"("Skeleton.SkeletonType");
        fn should_burn_in_day() -> bool = "shouldBurnInDay"();
        fn set_should_burn_in_day(should_burn_in_day: bool) -> () = "setShouldBurnInDay"("boolean");
    }
}

entity_interface! {
    AbstractVillager ("org.bukkit.entity.AbstractVillager") [Breedable Npc InventoryHolder Merchant] {
        fn get_inventory() -> foreign::Inventory = "getInventory"();
        fn reset_offers() -> () = "resetOffers"();
    }
}

entity_interface! {
    AbstractWindCharge ("org.bukkit.entity.AbstractWindCharge") [Fireball] {
        fn explode() -> () = "explode"();
    }
}

entity_interface! {
    Ageable ("org.bukkit.entity.Ageable") [Creature] {
        fn get_age() -> i32 = "getAge"();
        fn set_age(age: i32) -> () = "setAge"("int");
        fn set_age_lock(lock: bool) -> () = "setAgeLock"("boolean");
        fn get_age_lock() -> bool = "getAgeLock"();
        fn set_baby() -> () = "setBaby"();
        fn set_adult() -> () = "setAdult"();
        fn is_adult() -> bool = "isAdult"();
        fn can_breed() -> bool = "canBreed"();
        fn set_breed(breed: bool) -> () = "setBreed"("boolean");
    }
}

entity_interface! {
    Allay ("org.bukkit.entity.Allay") [Creature InventoryHolder] {
        fn can_duplicate() -> bool = "canDuplicate"();
        fn set_can_duplicate(can_duplicate: bool) -> () = "setCanDuplicate"("boolean");
        fn get_duplication_cooldown() -> i64 = "getDuplicationCooldown"();
        fn set_duplication_cooldown(cooldown: i64) -> () = "setDuplicationCooldown"("long");
        fn reset_duplication_cooldown() -> () = "resetDuplicationCooldown"();
        fn is_dancing() -> bool = "isDancing"();
        fn start_dancing_with_location(location: Location) -> () = "startDancing"("Location");
        fn start_dancing() -> () = "startDancing"();
        fn stop_dancing() -> () = "stopDancing"();
        fn duplicate_allay() -> Option<ObjectRef<dyn Allay>> = "duplicateAllay"();
        fn get_jukebox() -> Option<Location> = "getJukebox"();
    }
}

entity_interface! {
    Ambient ("org.bukkit.entity.Ambient") [Mob] {
    }
}

entity_interface! {
    AnimalTamer ("org.bukkit.entity.AnimalTamer") [] {
        fn get_name() -> Option<String> = "getName"();
        fn get_unique_id() -> Uuid = "getUniqueId"();
    }
}

entity_interface! {
    Animals ("org.bukkit.entity.Animals") [Breedable] {
        fn get_breed_cause() -> Option<Uuid> = "getBreedCause"();
        fn set_breed_cause(uuid: Option<Uuid>) -> () = "setBreedCause"("UUID");
        fn is_love_mode() -> bool = "isLoveMode"();
        fn get_love_mode_ticks() -> i32 = "getLoveModeTicks"();
        fn set_love_mode_ticks(ticks: i32) -> () = "setLoveModeTicks"("int");
        fn is_breed_item_with_item_stack(stack: foreign::ItemStack) -> bool = "isBreedItem"("ItemStack");
        fn is_breed_item_with_material(material: foreign::Material) -> bool = "isBreedItem"("Material");
    }
}

entity_interface! {
    AreaEffectCloud ("org.bukkit.entity.AreaEffectCloud") [Entity] {
        fn get_duration() -> i32 = "getDuration"();
        fn set_duration(duration: i32) -> () = "setDuration"("int");
        fn get_wait_time() -> i32 = "getWaitTime"();
        fn set_wait_time(wait_time: i32) -> () = "setWaitTime"("int");
        fn get_reapplication_delay() -> i32 = "getReapplicationDelay"();
        fn set_reapplication_delay(delay: i32) -> () = "setReapplicationDelay"("int");
        fn get_duration_on_use() -> i32 = "getDurationOnUse"();
        fn set_duration_on_use(duration: i32) -> () = "setDurationOnUse"("int");
        fn get_radius() -> f32 = "getRadius"();
        fn set_radius(radius: f32) -> () = "setRadius"("float");
        fn get_radius_on_use() -> f32 = "getRadiusOnUse"();
        fn set_radius_on_use(radius: f32) -> () = "setRadiusOnUse"("float");
        fn get_radius_per_tick() -> f32 = "getRadiusPerTick"();
        fn set_radius_per_tick(radius: f32) -> () = "setRadiusPerTick"("float");
        fn get_particle() -> foreign::Particle = "getParticle"();
        fn set_particle_with_particle(particle: foreign::Particle) -> () = "setParticle"("Particle");
        fn set_particle_with_particle_and_data<T: 'static>(particle: foreign::Particle, data: Option<T>) -> () = "setParticle"("Particle", "T");
        fn set_base_potion_data(data: Option<foreign::PotionData>) -> () = "setBasePotionData"("PotionData");
        fn get_base_potion_data() -> Option<foreign::PotionData> = "getBasePotionData"();
        fn set_base_potion_type(type_: Option<foreign::PotionType>) -> () = "setBasePotionType"("PotionType");
        fn get_base_potion_type() -> Option<foreign::PotionType> = "getBasePotionType"();
        fn has_custom_effects() -> bool = "hasCustomEffects"();
        fn get_custom_effects() -> Vec<foreign::PotionEffect> = "getCustomEffects"();
        fn add_custom_effect(effect: foreign::PotionEffect, overwrite: bool) -> bool = "addCustomEffect"("PotionEffect", "boolean");
        fn remove_custom_effect(type_: foreign::PotionEffectType) -> bool = "removeCustomEffect"("PotionEffectType");
        fn has_custom_effect(type_: foreign::PotionEffectType) -> bool = "hasCustomEffect"("PotionEffectType");
        fn clear_custom_effects() -> () = "clearCustomEffects"();
        fn get_color() -> foreign::Color = "getColor"();
        fn set_color(color: Option<foreign::Color>) -> () = "setColor"("Color");
        fn get_source() -> Option<ObjectRef<dyn ProjectileSource>> = "getSource"();
        fn set_source(source: Option<ObjectRef<dyn ProjectileSource>>) -> () = "setSource"("ProjectileSource");
        fn get_owner_unique_id() -> Option<Uuid> = "getOwnerUniqueId"();
        fn set_owner_unique_id(owner_uuid: Option<Uuid>) -> () = "setOwnerUniqueId"("java.util.UUID");
    }
}

entity_interface! {
    Armadillo ("org.bukkit.entity.Armadillo") [Animals] {
        fn get_state() -> ArmadilloState = "getState"();
        fn roll_up() -> () = "rollUp"();
        fn roll_out() -> () = "rollOut"();
    }
}

entity_interface! {
    ArmorStand ("org.bukkit.entity.ArmorStand") [LivingEntity] {
        fn get_item_in_hand() -> foreign::ItemStack = "getItemInHand"();
        fn set_item_in_hand(item: Option<foreign::ItemStack>) -> () = "setItemInHand"("ItemStack");
        fn get_boots() -> foreign::ItemStack = "getBoots"();
        fn set_boots(item: Option<foreign::ItemStack>) -> () = "setBoots"("ItemStack");
        fn get_leggings() -> foreign::ItemStack = "getLeggings"();
        fn set_leggings(item: Option<foreign::ItemStack>) -> () = "setLeggings"("ItemStack");
        fn get_chestplate() -> foreign::ItemStack = "getChestplate"();
        fn set_chestplate(item: Option<foreign::ItemStack>) -> () = "setChestplate"("ItemStack");
        fn get_helmet() -> foreign::ItemStack = "getHelmet"();
        fn set_helmet(item: Option<foreign::ItemStack>) -> () = "setHelmet"("ItemStack");
        fn get_body_pose() -> foreign::EulerAngle = "getBodyPose"();
        fn set_body_pose(pose: foreign::EulerAngle) -> () = "setBodyPose"("EulerAngle");
        fn get_left_arm_pose() -> foreign::EulerAngle = "getLeftArmPose"();
        fn set_left_arm_pose(pose: foreign::EulerAngle) -> () = "setLeftArmPose"("EulerAngle");
        fn get_right_arm_pose() -> foreign::EulerAngle = "getRightArmPose"();
        fn set_right_arm_pose(pose: foreign::EulerAngle) -> () = "setRightArmPose"("EulerAngle");
        fn get_left_leg_pose() -> foreign::EulerAngle = "getLeftLegPose"();
        fn set_left_leg_pose(pose: foreign::EulerAngle) -> () = "setLeftLegPose"("EulerAngle");
        fn get_right_leg_pose() -> foreign::EulerAngle = "getRightLegPose"();
        fn set_right_leg_pose(pose: foreign::EulerAngle) -> () = "setRightLegPose"("EulerAngle");
        fn get_head_pose() -> foreign::EulerAngle = "getHeadPose"();
        fn set_head_pose(pose: foreign::EulerAngle) -> () = "setHeadPose"("EulerAngle");
        fn has_base_plate() -> bool = "hasBasePlate"();
        fn set_base_plate(base_plate: bool) -> () = "setBasePlate"("boolean");
        fn is_visible() -> bool = "isVisible"();
        fn set_visible(visible: bool) -> () = "setVisible"("boolean");
        fn has_arms() -> bool = "hasArms"();
        fn set_arms(arms: bool) -> () = "setArms"("boolean");
        fn is_small() -> bool = "isSmall"();
        fn set_small(small: bool) -> () = "setSmall"("boolean");
        fn is_marker() -> bool = "isMarker"();
        fn set_marker(marker: bool) -> () = "setMarker"("boolean");
        fn add_equipment_lock(slot: foreign::EquipmentSlot, lock_type: ArmorStandLockType) -> () = "addEquipmentLock"("EquipmentSlot", "LockType");
        fn remove_equipment_lock(slot: foreign::EquipmentSlot, lock_type: ArmorStandLockType) -> () = "removeEquipmentLock"("EquipmentSlot", "LockType");
        fn has_equipment_lock(slot: foreign::EquipmentSlot, lock_type: ArmorStandLockType) -> bool = "hasEquipmentLock"("EquipmentSlot", "LockType");
        fn can_move() -> bool = "canMove"();
        fn set_can_move(move_: bool) -> () = "setCanMove"("boolean");
        fn get_equipment_armor_stand() -> foreign::EntityEquipment = "getEquipment"();
        fn can_tick() -> bool = "canTick"();
        fn set_can_tick(tick: bool) -> () = "setCanTick"("boolean");
        fn get_item(slot: foreign::EquipmentSlot) -> foreign::ItemStack = "getItem"("org.bukkit.inventory.EquipmentSlot");
        fn set_item(slot: foreign::EquipmentSlot, item: Option<foreign::ItemStack>) -> () = "setItem"("org.bukkit.inventory.EquipmentSlot", "ItemStack");
        fn get_disabled_slots() -> HashSet<foreign::EquipmentSlot> = "getDisabledSlots"();
        fn set_disabled_slots(slots: Vec<foreign::EquipmentSlot>) -> () = "setDisabledSlots"("org.bukkit.inventory.EquipmentSlot[]");
        fn add_disabled_slots(slots: Vec<foreign::EquipmentSlot>) -> () = "addDisabledSlots"("org.bukkit.inventory.EquipmentSlot[]");
        fn remove_disabled_slots(slots: Vec<foreign::EquipmentSlot>) -> () = "removeDisabledSlots"("org.bukkit.inventory.EquipmentSlot[]");
        fn is_slot_disabled(slot: foreign::EquipmentSlot) -> bool = "isSlotDisabled"("org.bukkit.inventory.EquipmentSlot");
        fn get_body_rotations() -> foreign::Rotations = "getBodyRotations"();
        fn set_body_rotations(rotations: foreign::Rotations) -> () = "setBodyRotations"("io.papermc.paper.math.Rotations");
        fn get_left_arm_rotations() -> foreign::Rotations = "getLeftArmRotations"();
        fn set_left_arm_rotations(rotations: foreign::Rotations) -> () = "setLeftArmRotations"("io.papermc.paper.math.Rotations");
        fn get_right_arm_rotations() -> foreign::Rotations = "getRightArmRotations"();
        fn set_right_arm_rotations(rotations: foreign::Rotations) -> () = "setRightArmRotations"("io.papermc.paper.math.Rotations");
        fn get_left_leg_rotations() -> foreign::Rotations = "getLeftLegRotations"();
        fn set_left_leg_rotations(rotations: foreign::Rotations) -> () = "setLeftLegRotations"("io.papermc.paper.math.Rotations");
        fn get_right_leg_rotations() -> foreign::Rotations = "getRightLegRotations"();
        fn set_right_leg_rotations(rotations: foreign::Rotations) -> () = "setRightLegRotations"("io.papermc.paper.math.Rotations");
        fn get_head_rotations() -> foreign::Rotations = "getHeadRotations"();
        fn set_head_rotations(rotations: foreign::Rotations) -> () = "setHeadRotations"("io.papermc.paper.math.Rotations");
    }
}

entity_interface! {
    Arrow ("org.bukkit.entity.Arrow") [AbstractArrow] {
        fn set_base_potion_data(data: Option<foreign::PotionData>) -> () = "setBasePotionData"("PotionData");
        fn get_base_potion_data() -> Option<foreign::PotionData> = "getBasePotionData"();
        fn set_base_potion_type(type_: Option<foreign::PotionType>) -> () = "setBasePotionType"("PotionType");
        fn get_base_potion_type() -> Option<foreign::PotionType> = "getBasePotionType"();
        fn get_color() -> Option<foreign::Color> = "getColor"();
        fn set_color(color: Option<foreign::Color>) -> () = "setColor"("Color");
        fn has_custom_effects() -> bool = "hasCustomEffects"();
        fn get_custom_effects() -> Vec<foreign::PotionEffect> = "getCustomEffects"();
        fn add_custom_effect(effect: foreign::PotionEffect, overwrite: bool) -> bool = "addCustomEffect"("PotionEffect", "boolean");
        fn remove_custom_effect(type_: foreign::PotionEffectType) -> bool = "removeCustomEffect"("PotionEffectType");
        fn has_custom_effect(type_: Option<foreign::PotionEffectType>) -> bool = "hasCustomEffect"("PotionEffectType");
        fn clear_custom_effects() -> () = "clearCustomEffects"();
    }
}

entity_interface! {
    Axolotl ("org.bukkit.entity.Axolotl") [Animals Bucketable] {
        fn is_playing_dead() -> bool = "isPlayingDead"();
        fn set_playing_dead(playing_dead: bool) -> () = "setPlayingDead"("boolean");
        fn get_variant() -> AxolotlVariant = "getVariant"();
        fn set_variant(variant: AxolotlVariant) -> () = "setVariant"("Variant");
    }
}

entity_interface! {
    Bat ("org.bukkit.entity.Bat") [Ambient] {
        fn is_awake() -> bool = "isAwake"();
        fn set_awake(state: bool) -> () = "setAwake"("boolean");
        fn get_target_location() -> Option<Location> = "getTargetLocation"();
        fn set_target_location(location: Option<Location>) -> () = "setTargetLocation"("org.bukkit.Location");
    }
}

entity_interface! {
    Bee ("org.bukkit.entity.Bee") [Animals] {
        fn get_hive() -> Option<Location> = "getHive"();
        fn set_hive(location: Option<Location>) -> () = "setHive"("Location");
        fn get_flower() -> Option<Location> = "getFlower"();
        fn set_flower(location: Option<Location>) -> () = "setFlower"("Location");
        fn has_nectar() -> bool = "hasNectar"();
        fn set_has_nectar(nectar: bool) -> () = "setHasNectar"("boolean");
        fn has_stung() -> bool = "hasStung"();
        fn set_has_stung(stung: bool) -> () = "setHasStung"("boolean");
        fn get_anger() -> i32 = "getAnger"();
        fn set_anger(anger: i32) -> () = "setAnger"("int");
        fn get_cannot_enter_hive_ticks() -> i32 = "getCannotEnterHiveTicks"();
        fn set_cannot_enter_hive_ticks(ticks: i32) -> () = "setCannotEnterHiveTicks"("int");
        fn set_rolling_override(rolling: foreign::TriState) -> () = "setRollingOverride"("net.kyori.adventure.util.TriState");
        fn get_rolling_override() -> foreign::TriState = "getRollingOverride"();
        fn is_rolling() -> bool = "isRolling"();
        fn set_crops_grown_since_pollination(crops: i32) -> () = "setCropsGrownSincePollination"("int");
        fn get_crops_grown_since_pollination() -> i32 = "getCropsGrownSincePollination"();
        fn set_ticks_since_pollination(ticks: i32) -> () = "setTicksSincePollination"("int");
        fn get_ticks_since_pollination() -> i32 = "getTicksSincePollination"();
        fn set_time_since_sting(time: i32) -> () = "setTimeSinceSting"("int");
        fn get_time_since_sting() -> i32 = "getTimeSinceSting"();
    }
}

entity_interface! {
    Blaze ("org.bukkit.entity.Blaze") [Monster] {
    }
}

entity_interface! {
    BlockDisplay ("org.bukkit.entity.BlockDisplay") [Display] {
        fn get_block() -> foreign::BlockData = "getBlock"();
        fn set_block(block: foreign::BlockData) -> () = "setBlock"("BlockData");
    }
}

entity_interface! {
    Boat ("org.bukkit.entity.Boat") [Vehicle Leashable] {
        fn get_wood_type() -> foreign::TreeSpecies = "getWoodType"();
        fn set_wood_type(species: foreign::TreeSpecies) -> () = "setWoodType"("TreeSpecies");
        fn get_boat_type() -> BoatType = "getBoatType"();
        fn set_boat_type(type_: BoatType) -> () = "setBoatType"("Type");
        fn get_max_speed() -> f64 = "getMaxSpeed"();
        fn set_max_speed(speed: f64) -> () = "setMaxSpeed"("double");
        fn get_occupied_deceleration() -> f64 = "getOccupiedDeceleration"();
        fn set_occupied_deceleration(rate: f64) -> () = "setOccupiedDeceleration"("double");
        fn get_unoccupied_deceleration() -> f64 = "getUnoccupiedDeceleration"();
        fn set_unoccupied_deceleration(rate: f64) -> () = "setUnoccupiedDeceleration"("double");
        fn get_work_on_land() -> bool = "getWorkOnLand"();
        fn set_work_on_land(work_on_land: bool) -> () = "setWorkOnLand"("boolean");
        fn get_status() -> BoatStatus = "getStatus"();
        fn get_boat_material() -> foreign::Material = "getBoatMaterial"();
    }
}

entity_interface! {
    Bogged ("org.bukkit.entity.Bogged") [AbstractSkeleton Shearable PaperShearable] {
        fn is_sheared_bogged() -> bool = "isSheared"();
        fn set_sheared_bogged_with_flag(flag: bool) -> () = "setSheared"("boolean");
    }
}

entity_interface! {
    Boss ("org.bukkit.entity.Boss") [Entity] {
        fn get_boss_bar() -> Option<foreign::BossBar> = "getBossBar"();
    }
}

entity_interface! {
    Breedable ("org.bukkit.entity.Breedable") [Ageable] {
        fn can_breed_breedable() -> bool = "canBreed"();
        fn set_breed_breedable_with_breed(breed: bool) -> () = "setBreed"("boolean");
    }
}

entity_interface! {
    Breeze ("org.bukkit.entity.Breeze") [Monster] {
    }
}

entity_interface! {
    BreezeWindCharge ("org.bukkit.entity.BreezeWindCharge") [AbstractWindCharge] {
    }
}

entity_interface! {
    Camel ("org.bukkit.entity.Camel") [AbstractHorse Sittable] {
        fn is_dashing() -> bool = "isDashing"();
        fn set_dashing(dashing: bool) -> () = "setDashing"("boolean");
    }
}

entity_interface! {
    CamelHusk ("org.bukkit.entity.CamelHusk") [Camel] {
    }
}

entity_interface! {
    Cat ("org.bukkit.entity.Cat") [Tameable Sittable CollarColorable] {
        fn get_cat_type() -> CatType = "getCatType"();
        fn set_cat_type(type_: CatType) -> () = "setCatType"("Type");
        fn get_sound_variant() -> CatSoundVariant = "getSoundVariant"();
        fn set_sound_variant(variant: CatSoundVariant) -> () = "setSoundVariant"("SoundVariant");
        fn get_collar_color() -> foreign::DyeColor = "getCollarColor"();
        fn set_collar_color(color: foreign::DyeColor) -> () = "setCollarColor"("DyeColor");
        fn set_lying_down(lying_down: bool) -> () = "setLyingDown"("boolean");
        fn is_lying_down() -> bool = "isLyingDown"();
        fn set_head_up(head_up: bool) -> () = "setHeadUp"("boolean");
        fn is_head_up() -> bool = "isHeadUp"();
    }
}

entity_interface! {
    CaveSpider ("org.bukkit.entity.CaveSpider") [Spider] {
    }
}

entity_interface! {
    ChestBoat ("org.bukkit.entity.ChestBoat") [Boat InventoryHolder LootableEntityInventory] {
    }
}

entity_interface! {
    ChestedHorse ("org.bukkit.entity.ChestedHorse") [AbstractHorse] {
        fn is_carrying_chest() -> bool = "isCarryingChest"();
        fn set_carrying_chest(chest: bool) -> () = "setCarryingChest"("boolean");
    }
}

entity_interface! {
    Chicken ("org.bukkit.entity.Chicken") [Animals] {
        fn get_variant() -> ChickenVariant = "getVariant"();
        fn set_variant(variant: ChickenVariant) -> () = "setVariant"("Variant");
        fn get_sound_variant() -> ChickenSoundVariant = "getSoundVariant"();
        fn set_sound_variant(variant: ChickenSoundVariant) -> () = "setSoundVariant"("SoundVariant");
        fn is_chicken_jockey() -> bool = "isChickenJockey"();
        fn set_is_chicken_jockey(is_chicken_jockey: bool) -> () = "setIsChickenJockey"("boolean");
        fn get_egg_lay_time() -> i32 = "getEggLayTime"();
        fn set_egg_lay_time(egg_lay_time: i32) -> () = "setEggLayTime"("int");
    }
}

entity_interface! {
    Cod ("org.bukkit.entity.Cod") [SchoolableFish] {
    }
}

entity_interface! {
    ComplexEntityPart ("org.bukkit.entity.ComplexEntityPart") [Entity] {
        fn get_parent() -> ObjectRef<dyn ComplexLivingEntity> = "getParent"();
    }
}

entity_interface! {
    ComplexLivingEntity ("org.bukkit.entity.ComplexLivingEntity") [LivingEntity] {
        fn get_parts() -> HashSet<ObjectRef<dyn ComplexEntityPart>> = "getParts"();
    }
}

entity_interface! {
    CopperGolem ("org.bukkit.entity.CopperGolem") [Golem PaperShearable] {
        fn get_weathering_state() -> WeatheringCopperState = "getWeatheringState"();
        fn set_weathering_state(state: WeatheringCopperState) -> () = "setWeatheringState"("WeatheringCopperState");
        fn get_golem_state() -> CopperGolemState = "getGolemState"();
        fn set_golem_state(state: CopperGolemState) -> () = "setGolemState"("CopperGolem.State");
        fn get_oxidizing() -> CopperGolemOxidizing = "getOxidizing"();
        fn set_oxidizing(oxidizing: CopperGolemOxidizing) -> () = "setOxidizing"("Oxidizing");
    }
}

entity_interface! {
    Cow ("org.bukkit.entity.Cow") [AbstractCow] {
        fn get_variant() -> CowVariant = "getVariant"();
        fn set_variant(variant: CowVariant) -> () = "setVariant"("Variant");
        fn get_sound_variant() -> CowSoundVariant = "getSoundVariant"();
        fn set_sound_variant(variant: CowSoundVariant) -> () = "setSoundVariant"("SoundVariant");
    }
}

entity_interface! {
    Creaking ("org.bukkit.entity.Creaking") [Monster] {
        fn get_home() -> Option<Location> = "getHome"();
        fn activate(player: ObjectRef<dyn Player>) -> () = "activate"("Player");
        fn deactivate() -> () = "deactivate"();
        fn is_active() -> bool = "isActive"();
    }
}

entity_interface! {
    Creature ("org.bukkit.entity.Creature") [Mob] {
    }
}

entity_interface! {
    Creeper ("org.bukkit.entity.Creeper") [Monster] {
        fn is_powered() -> bool = "isPowered"();
        fn set_powered(value: bool) -> () = "setPowered"("boolean");
        fn set_max_fuse_ticks(ticks: i32) -> () = "setMaxFuseTicks"("int");
        fn get_max_fuse_ticks() -> i32 = "getMaxFuseTicks"();
        fn set_fuse_ticks(ticks: i32) -> () = "setFuseTicks"("int");
        fn get_fuse_ticks() -> i32 = "getFuseTicks"();
        fn set_explosion_radius(radius: i32) -> () = "setExplosionRadius"("int");
        fn get_explosion_radius() -> i32 = "getExplosionRadius"();
        fn explode() -> () = "explode"();
        fn ignite_with_entity(entity: ObjectRef<dyn Entity>) -> () = "ignite"("Entity");
        fn ignite() -> () = "ignite"();
        fn get_igniter() -> Option<ObjectRef<dyn Entity>> = "getIgniter"();
        fn set_ignited(ignited: bool) -> () = "setIgnited"("boolean");
        fn is_ignited() -> bool = "isIgnited"();
    }
}

entity_interface! {
    Cushion ("org.bukkit.entity.Cushion") [Colorable Entity] {
    }
}

entity_interface! {
    Damageable ("org.bukkit.entity.Damageable") [Entity] {
        fn damage(amount: f64) -> () = "damage"("double");
        fn damage_with_amount_and_source(amount: f64, source: Option<ObjectRef<dyn Entity>>) -> () = "damage"("double", "Entity");
        fn damage_with_amount_and_damage_source(amount: f64, damage_source: foreign::DamageSource) -> () = "damage"("double", "DamageSource");
        fn kill() -> () = "kill"();
        fn kill_with_damage_source(damage_source: foreign::DamageSource) -> () = "kill"("DamageSource");
        fn get_health() -> f64 = "getHealth"();
        fn set_health(health: f64) -> () = "setHealth"("double");
        fn heal(amount: f64) -> () = "heal"("double");
        fn heal_with_amount_and_reason(amount: f64, reason: foreign::RegainReason) -> () = "heal"("double", "EntityRegainHealthEvent.RegainReason");
        fn get_absorption_amount() -> f64 = "getAbsorptionAmount"();
        fn set_absorption_amount(amount: f64) -> () = "setAbsorptionAmount"("double");
        fn get_max_health() -> f64 = "getMaxHealth"();
        fn set_max_health(health: f64) -> () = "setMaxHealth"("double");
        fn reset_max_health() -> () = "resetMaxHealth"();
    }
}

entity_interface! {
    Display ("org.bukkit.entity.Display") [Entity] {
        fn get_transformation() -> foreign::Transformation = "getTransformation"();
        fn set_transformation(transformation: foreign::Transformation) -> () = "setTransformation"("Transformation");
        fn set_transformation_matrix(transformation_matrix: foreign::Matrix4f) -> () = "setTransformationMatrix"("Matrix4f");
        fn get_interpolation_duration() -> i32 = "getInterpolationDuration"();
        fn set_interpolation_duration(duration: i32) -> () = "setInterpolationDuration"("int");
        fn get_teleport_duration() -> i32 = "getTeleportDuration"();
        fn set_teleport_duration(duration: i32) -> () = "setTeleportDuration"("int");
        fn get_view_range() -> f32 = "getViewRange"();
        fn set_view_range(range: f32) -> () = "setViewRange"("float");
        fn get_shadow_radius() -> f32 = "getShadowRadius"();
        fn set_shadow_radius(radius: f32) -> () = "setShadowRadius"("float");
        fn get_shadow_strength() -> f32 = "getShadowStrength"();
        fn set_shadow_strength(strength: f32) -> () = "setShadowStrength"("float");
        fn get_display_width() -> f32 = "getDisplayWidth"();
        fn set_display_width(width: f32) -> () = "setDisplayWidth"("float");
        fn get_display_height() -> f32 = "getDisplayHeight"();
        fn set_display_height(height: f32) -> () = "setDisplayHeight"("float");
        fn get_interpolation_delay() -> i32 = "getInterpolationDelay"();
        fn set_interpolation_delay(ticks: i32) -> () = "setInterpolationDelay"("int");
        fn get_billboard() -> DisplayBillboard = "getBillboard"();
        fn set_billboard(billboard: DisplayBillboard) -> () = "setBillboard"("Billboard");
        fn get_glow_color_override() -> Option<foreign::Color> = "getGlowColorOverride"();
        fn set_glow_color_override(color: Option<foreign::Color>) -> () = "setGlowColorOverride"("Color");
        fn get_brightness() -> Option<DisplayBrightness> = "getBrightness"();
        fn set_brightness(brightness: Option<DisplayBrightness>) -> () = "setBrightness"("Brightness");
    }
}

entity_interface! {
    Dolphin ("org.bukkit.entity.Dolphin") [Ageable WaterMob] {
        fn get_moistness() -> i32 = "getMoistness"();
        fn set_moistness(moistness: i32) -> () = "setMoistness"("int");
        fn set_has_fish(has_fish: bool) -> () = "setHasFish"("boolean");
        fn has_fish() -> bool = "hasFish"();
        fn get_treasure_location() -> Option<Location> = "getTreasureLocation"();
        fn set_treasure_location(location: Option<Location>) -> () = "setTreasureLocation"("Location");
    }
}

entity_interface! {
    Donkey ("org.bukkit.entity.Donkey") [ChestedHorse] {
    }
}

entity_interface! {
    DragonFireball ("org.bukkit.entity.DragonFireball") [Fireball] {
    }
}

entity_interface! {
    Drowned ("org.bukkit.entity.Drowned") [Zombie RangedEntity] {
    }
}

entity_interface! {
    Egg ("org.bukkit.entity.Egg") [ThrowableProjectile] {
    }
}

entity_interface! {
    ElderGuardian ("org.bukkit.entity.ElderGuardian") [Guardian] {
    }
}

entity_interface! {
    EnderCrystal ("org.bukkit.entity.EnderCrystal") [Entity] {
        fn is_showing_bottom() -> bool = "isShowingBottom"();
        fn set_showing_bottom(showing: bool) -> () = "setShowingBottom"("boolean");
        fn get_beam_target() -> Option<Location> = "getBeamTarget"();
        fn set_beam_target(location: Option<Location>) -> () = "setBeamTarget"("Location");
    }
}

entity_interface! {
    EnderDragon ("org.bukkit.entity.EnderDragon") [ComplexLivingEntity Boss Mob Enemy] {
        fn get_phase() -> EnderDragonPhase = "getPhase"();
        fn set_phase(phase: EnderDragonPhase) -> () = "setPhase"("Phase");
        fn get_dragon_battle() -> Option<foreign::DragonBattle> = "getDragonBattle"();
        fn get_death_animation_ticks() -> i32 = "getDeathAnimationTicks"();
        fn get_podium() -> Location = "getPodium"();
        fn set_podium(location: Option<Location>) -> () = "setPodium"("org.bukkit.Location");
    }
}

entity_interface! {
    EnderDragonPart ("org.bukkit.entity.EnderDragonPart") [ComplexEntityPart Damageable] {
        fn get_parent_ender_dragon_part() -> ObjectRef<dyn EnderDragon> = "getParent"();
    }
}

entity_interface! {
    EnderPearl ("org.bukkit.entity.EnderPearl") [ThrowableProjectile] {
    }
}

entity_interface! {
    EnderSignal ("org.bukkit.entity.EnderSignal") [Entity] {
        fn get_target_location() -> Option<Location> = "getTargetLocation"();
        fn set_target_location_with_location(location: Location) -> () = "setTargetLocation"("Location");
        fn set_target_location_with_location_and_update(location: Location, update: bool) -> () = "setTargetLocation"("Location", "boolean");
        fn get_drop_item() -> bool = "getDropItem"();
        fn set_drop_item(drop: bool) -> () = "setDropItem"("boolean");
        fn get_item() -> foreign::ItemStack = "getItem"();
        fn set_item(item: Option<foreign::ItemStack>) -> () = "setItem"("ItemStack");
        fn get_despawn_timer() -> i32 = "getDespawnTimer"();
        fn set_despawn_timer(timer: i32) -> () = "setDespawnTimer"("int");
    }
}

entity_interface! {
    Enderman ("org.bukkit.entity.Enderman") [Monster] {
        fn teleport_randomly() -> bool = "teleportRandomly"();
        fn get_carried_material() -> foreign::MaterialData = "getCarriedMaterial"();
        fn set_carried_material(material: foreign::MaterialData) -> () = "setCarriedMaterial"("MaterialData");
        fn get_carried_block() -> Option<foreign::BlockData> = "getCarriedBlock"();
        fn set_carried_block(block_data: Option<foreign::BlockData>) -> () = "setCarriedBlock"("BlockData");
        fn teleport() -> bool = "teleport"();
        fn teleport_towards(entity: ObjectRef<dyn Entity>) -> bool = "teleportTowards"("Entity");
        fn is_screaming() -> bool = "isScreaming"();
        fn set_screaming(screaming: bool) -> () = "setScreaming"("boolean");
        fn has_been_stared_at() -> bool = "hasBeenStaredAt"();
        fn set_has_been_stared_at(has_been_stared_at: bool) -> () = "setHasBeenStaredAt"("boolean");
    }
}

entity_interface! {
    Endermite ("org.bukkit.entity.Endermite") [Monster] {
        fn is_player_spawned() -> bool = "isPlayerSpawned"();
        fn set_player_spawned(player_spawned: bool) -> () = "setPlayerSpawned"("boolean");
        fn set_lifetime_ticks(ticks: i32) -> () = "setLifetimeTicks"("int");
        fn get_lifetime_ticks() -> i32 = "getLifetimeTicks"();
    }
}

entity_interface! {
    Enemy ("org.bukkit.entity.Enemy") [LivingEntity] {
    }
}

entity_interface! {
    Entity ("org.bukkit.entity.Entity") [Metadatable CommandSender Nameable PersistentDataHolder HoverEventSource SoundEmitter SoundSourceProvider DataComponentView] {
        fn get_location() -> Location = "getLocation"();
        fn get_location_with_loc(loc: Option<Location>) -> Option<Location> = "getLocation"("Location");
        fn set_velocity(velocity: Vector) -> () = "setVelocity"("Vector");
        fn get_velocity() -> Vector = "getVelocity"();
        fn get_height() -> f64 = "getHeight"();
        fn get_width() -> f64 = "getWidth"();
        fn get_bounding_box() -> foreign::BoundingBox = "getBoundingBox"();
        fn is_on_ground() -> bool = "isOnGround"();
        fn is_in_water() -> bool = "isInWater"();
        fn get_world() -> foreign::World = "getWorld"();
        fn set_rotation_with_yaw_and_pitch(yaw: f32, pitch: f32) -> () = "setRotation"("float", "float");
        fn set_rotation_with_yaw_and_pitch_angle_angle(yaw: foreign::Angle, pitch: foreign::Angle) -> () = "setRotation"("Angle", "Angle");
        fn teleport_with_location_and_teleport_flags(location: Location, teleport_flags: Vec<foreign::TeleportFlag>) -> bool = "teleport"("Location", "io.papermc.paper.entity.TeleportFlag []");
        fn teleport_with_location_and_cause_and_teleport_flags(location: Location, cause: foreign::TeleportCause, teleport_flags: Vec<foreign::TeleportFlag>) -> bool = "teleport"("Location", "TeleportCause", "io.papermc.paper.entity.TeleportFlag []");
        fn look_at_with_x_and_y_and_z_and_entity_anchor(x: f64, y: f64, z: f64, entity_anchor: foreign::LookAnchor) -> () = "lookAt"("double", "double", "double", "LookAnchor");
        fn look_at_with_position_and_entity_anchor(position: foreign::Position, entity_anchor: foreign::LookAnchor) -> () = "lookAt"("io.papermc.paper.math.Position", "LookAnchor");
        fn teleport_with_location(location: Location) -> bool = "teleport"("Location");
        fn teleport_with_location_and_cause(location: Location, cause: foreign::TeleportCause) -> bool = "teleport"("Location", "TeleportCause");
        fn teleport_with_entity(destination: ObjectRef<dyn Entity>) -> bool = "teleport"("Entity");
        fn teleport_with_destination_and_cause(destination: ObjectRef<dyn Entity>, cause: foreign::TeleportCause) -> bool = "teleport"("Entity", "TeleportCause");
        fn teleport_async_with_loc(loc: Location) -> ApiFuture<bool> = "teleportAsync"("Location");
        fn teleport_async_with_loc_and_cause(loc: Location, cause: foreign::TeleportCause) -> ApiFuture<bool> = "teleportAsync"("Location", "TeleportCause");
        fn teleport_async_with_loc_and_teleport_flags(loc: Location, teleport_flags: Vec<foreign::TeleportFlag>) -> ApiFuture<bool> = "teleportAsync"("Location", "io.papermc.paper.entity.TeleportFlag []");
        fn teleport_async_with_loc_and_cause_and_teleport_flags(loc: Location, cause: foreign::TeleportCause, teleport_flags: Vec<foreign::TeleportFlag>) -> ApiFuture<bool> = "teleportAsync"("Location", "TeleportCause", "io.papermc.paper.entity.TeleportFlag []");
        fn get_nearby_entities(x: f64, y: f64, z: f64) -> Vec<ObjectRef<dyn Entity>> = "getNearbyEntities"("double", "double", "double");
        fn get_entity_id() -> i32 = "getEntityId"();
        fn get_fire_ticks() -> i32 = "getFireTicks"();
        fn get_max_fire_ticks() -> i32 = "getMaxFireTicks"();
        fn set_fire_ticks(ticks: i32) -> () = "setFireTicks"("int");
        fn set_visual_fire_with_boolean(fire: bool) -> () = "setVisualFire"("boolean");
        fn set_visual_fire_with_tri_state(fire: foreign::TriState) -> () = "setVisualFire"("TriState");
        fn is_visual_fire() -> bool = "isVisualFire"();
        fn get_visual_fire() -> foreign::TriState = "getVisualFire"();
        fn get_freeze_ticks() -> i32 = "getFreezeTicks"();
        fn get_max_freeze_ticks() -> i32 = "getMaxFreezeTicks"();
        fn set_freeze_ticks(ticks: i32) -> () = "setFreezeTicks"("int");
        fn is_frozen() -> bool = "isFrozen"();
        fn set_invisible(invisible: bool) -> () = "setInvisible"("boolean");
        fn is_invisible() -> bool = "isInvisible"();
        fn set_no_physics(no_physics: bool) -> () = "setNoPhysics"("boolean");
        fn has_no_physics() -> bool = "hasNoPhysics"();
        fn is_freeze_ticking_locked() -> bool = "isFreezeTickingLocked"();
        fn lock_freeze_ticks(locked: bool) -> () = "lockFreezeTicks"("boolean");
        fn remove() -> () = "remove"();
        fn get_remove_event_cause() -> Option<foreign::EntityRemoveCause> = "getRemoveEventCause"();
        fn get_removal_reason() -> Option<foreign::RemovalReason> = "getRemovalReason"();
        fn is_dead() -> bool = "isDead"();
        fn is_valid() -> bool = "isValid"();
        fn get_server() -> foreign::Server = "getServer"();
        fn is_persistent() -> bool = "isPersistent"();
        fn set_persistent(persistent: bool) -> () = "setPersistent"("boolean");
        fn get_passenger() -> Option<ObjectRef<dyn Entity>> = "getPassenger"();
        fn set_passenger(passenger: ObjectRef<dyn Entity>) -> bool = "setPassenger"("Entity");
        fn get_passengers() -> Vec<ObjectRef<dyn Entity>> = "getPassengers"();
        fn add_passenger(passenger: ObjectRef<dyn Entity>) -> bool = "addPassenger"("Entity");
        fn remove_passenger(passenger: ObjectRef<dyn Entity>) -> bool = "removePassenger"("Entity");
        fn is_empty() -> bool = "isEmpty"();
        fn eject() -> bool = "eject"();
        fn get_pick_item_stack() -> foreign::ItemStack = "getPickItemStack"();
        fn get_fall_distance() -> f32 = "getFallDistance"();
        fn set_fall_distance(distance: f32) -> () = "setFallDistance"("float");
        fn set_last_damage_cause(event: Option<foreign::EntityDamageEvent>) -> () = "setLastDamageCause"("EntityDamageEvent");
        fn get_last_damage_cause() -> Option<foreign::EntityDamageEvent> = "getLastDamageCause"();
        fn get_weapon() -> Option<foreign::ItemStack> = "getWeapon"();
        fn get_unique_id() -> Uuid = "getUniqueId"();
        fn get_ticks_lived() -> i32 = "getTicksLived"();
        fn set_ticks_lived(value: i32) -> () = "setTicksLived"("int");
        fn play_effect(effect: foreign::EntityEffect) -> () = "playEffect"("EntityEffect");
        fn get_type() -> EntityType = "getType"();
        fn get_sound_category() -> foreign::SoundCategory = "getSoundCategory"();
        fn get_swim_sound() -> foreign::Sound = "getSwimSound"();
        fn get_swim_splash_sound() -> foreign::Sound = "getSwimSplashSound"();
        fn get_swim_high_speed_splash_sound() -> foreign::Sound = "getSwimHighSpeedSplashSound"();
        fn is_inside_vehicle() -> bool = "isInsideVehicle"();
        fn leave_vehicle() -> bool = "leaveVehicle"();
        fn get_vehicle() -> Option<ObjectRef<dyn Entity>> = "getVehicle"();
        fn set_custom_name_visible(flag: bool) -> () = "setCustomNameVisible"("boolean");
        fn is_custom_name_visible() -> bool = "isCustomNameVisible"();
        fn set_visible_by_default(visible: bool) -> () = "setVisibleByDefault"("boolean");
        fn is_visible_by_default() -> bool = "isVisibleByDefault"();
        fn get_tracked_by() -> HashSet<ObjectRef<dyn Player>> = "getTrackedBy"();
        fn is_tracked_by(player: ObjectRef<dyn Player>) -> bool = "isTrackedBy"("Player");
        fn set_glowing(flag: bool) -> () = "setGlowing"("boolean");
        fn is_glowing() -> bool = "isGlowing"();
        fn set_invulnerable(flag: bool) -> () = "setInvulnerable"("boolean");
        fn get_invulnerable_time() -> i32 = "getInvulnerableTime"();
        fn set_invulnerable_time(ticks: i32) -> () = "setInvulnerableTime"("int");
        fn is_marked_invulnerable() -> bool = "isMarkedInvulnerable"();
        fn is_invulnerable_to(source: foreign::DamageSource) -> bool = "isInvulnerableTo"("DamageSource");
        fn is_invulnerable() -> bool = "isInvulnerable"();
        fn is_silent() -> bool = "isSilent"();
        fn set_silent(flag: bool) -> () = "setSilent"("boolean");
        fn has_gravity() -> bool = "hasGravity"();
        fn set_gravity(gravity: bool) -> () = "setGravity"("boolean");
        fn get_default_gravity() -> f64 = "getDefaultGravity"();
        fn get_gravity() -> f64 = "getGravity"();
        fn get_air_drag() -> f32 = "getAirDrag"();
        fn get_portal_cooldown() -> i32 = "getPortalCooldown"();
        fn set_portal_cooldown(cooldown: i32) -> () = "setPortalCooldown"("int");
        fn get_scoreboard_tags() -> HashSet<String> = "getScoreboardTags"();
        fn add_scoreboard_tag(tag: String) -> bool = "addScoreboardTag"("String");
        fn remove_scoreboard_tag(tag: String) -> bool = "removeScoreboardTag"("String");
        fn get_piston_move_reaction() -> foreign::PistonMoveReaction = "getPistonMoveReaction"();
        fn get_facing() -> foreign::BlockFace = "getFacing"();
        fn get_pose() -> Pose = "getPose"();
        fn is_sneaking() -> bool = "isSneaking"();
        fn set_sneaking(sneak: bool) -> () = "setSneaking"("boolean");
        fn set_pose_with_pose(pose: Pose) -> () = "setPose"("Pose");
        fn set_pose_with_pose_and_fixed(pose: Pose, fixed: bool) -> () = "setPose"("Pose", "boolean");
        fn has_fixed_pose() -> bool = "hasFixedPose"();
        fn get_spawn_category() -> SpawnCategory = "getSpawnCategory"();
        fn is_in_world() -> bool = "isInWorld"();
        fn get_as_string() -> Option<String> = "getAsString"();
        fn create_snapshot() -> Option<ObjectRef<dyn EntitySnapshot>> = "createSnapshot"();
        fn copy() -> ObjectRef<dyn Entity> = "copy"();
        fn copy_with_to(to: Location) -> ObjectRef<dyn Entity> = "copy"("Location");
        fn spigot() -> ObjectRef<dyn EntitySpigot> = "spigot"();
        fn team_display_name() -> foreign::Component = "teamDisplayName"();
        fn as_hover_event(op: UnaryOperator<foreign::HoverShowEntity>) -> foreign::HoverEvent<foreign::HoverShowEntity> = "asHoverEvent"("java.util.function.UnaryOperator<net.kyori.adventure.text.event.HoverEvent.ShowEntity>");
        fn get_origin() -> Option<Location> = "getOrigin"();
        fn from_mob_spawner() -> bool = "fromMobSpawner"();
        fn get_chunk() -> foreign::Chunk = "getChunk"();
        fn get_entity_spawn_reason() -> Option<foreign::CreatureSpawnReason> = "getEntitySpawnReason"();
        fn is_under_water() -> bool = "isUnderWater"();
        fn is_in_rain() -> bool = "isInRain"();
        fn is_in_bubble_column() -> bool = "isInBubbleColumn"();
        fn is_in_water_or_rain() -> bool = "isInWaterOrRain"();
        fn is_in_water_or_bubble_column() -> bool = "isInWaterOrBubbleColumn"();
        fn is_in_water_or_rain_or_bubble_column() -> bool = "isInWaterOrRainOrBubbleColumn"();
        fn is_in_lava() -> bool = "isInLava"();
        fn is_ticking() -> bool = "isTicking"();
        fn get_tracked_players() -> HashSet<ObjectRef<dyn Player>> = "getTrackedPlayers"();
        fn spawn_at_with_location(location: Location) -> bool = "spawnAt"("Location");
        fn spawn_at_with_location_and_reason(location: Location, reason: foreign::CreatureSpawnReason) -> bool = "spawnAt"("Location", "CreatureSpawnEvent.SpawnReason");
        fn is_in_powdered_snow() -> bool = "isInPowderedSnow"();
        fn get_x() -> f64 = "getX"();
        fn get_y() -> f64 = "getY"();
        fn get_z() -> f64 = "getZ"();
        fn get_pitch() -> f32 = "getPitch"();
        fn get_yaw() -> f32 = "getYaw"();
        fn collides_at(location: Location) -> bool = "collidesAt"("Location");
        fn would_collide_using(bounding_box: foreign::BoundingBox) -> bool = "wouldCollideUsing"("BoundingBox");
        fn get_scheduler() -> foreign::EntityScheduler = "getScheduler"();
        fn get_scoreboard_entry_name() -> String = "getScoreboardEntryName"();
        fn broadcast_hurt_animation(players: Vec<ObjectRef<dyn Player>>) -> () = "broadcastHurtAnimation"("java.util.Collection<Player>");
        fn is_allied_to(other: ObjectRef<dyn Entity>) -> bool = "isAlliedTo"("Entity");
        fn get_additional_allied_rules() -> HashMap<foreign::AdventureKey, Predicate<ObjectRef<dyn Entity>>> = "getAdditionalAlliedRules"();
        fn add_additional_allied_rule(key: foreign::AdventureKey, predicate: Predicate<ObjectRef<dyn Entity>>) -> () = "addAdditionalAlliedRule"("Key", "Predicate<Entity>");
        fn remove_additional_allied_rule_with_key(key: foreign::AdventureKey) -> () = "removeAdditionalAlliedRule"("Key");
        fn remove_additional_allied_rule_with_namespaced(namespaced: foreign::Namespaced) -> () = "removeAdditionalAlliedRule"("Namespaced");
    }
}

entity_interface! {
    EntityFactory ("org.bukkit.entity.EntityFactory") [] {
        fn create_entity_snapshot(input: String) -> ObjectRef<dyn EntitySnapshot> = "createEntitySnapshot"("String");
    }
}

entity_interface! {
    EntitySnapshot ("org.bukkit.entity.EntitySnapshot") [] {
        fn create_entity_with_world(world: foreign::World) -> ObjectRef<dyn Entity> = "createEntity"("World");
        fn create_entity_with_location(to: Location) -> ObjectRef<dyn Entity> = "createEntity"("Location");
        fn get_entity_type() -> EntityType = "getEntityType"();
        fn get_as_string() -> String = "getAsString"();
    }
}

entity_interface! {
    EntitySpigot ("org.bukkit.entity.Entity.Spigot") [CommandSenderSpigot] {
    }
}

entity_interface! {
    Evoker ("org.bukkit.entity.Evoker") [Spellcaster] {
        fn get_current_spell() -> EvokerSpell = "getCurrentSpell"();
        fn set_current_spell(spell: Option<EvokerSpell>) -> () = "setCurrentSpell"("Spell");
        fn get_wololo_target() -> Option<ObjectRef<dyn Sheep>> = "getWololoTarget"();
        fn set_wololo_target(sheep: Option<ObjectRef<dyn Sheep>>) -> () = "setWololoTarget"("Sheep");
    }
}

entity_interface! {
    EvokerFangs ("org.bukkit.entity.EvokerFangs") [Entity] {
        fn get_owner() -> Option<ObjectRef<dyn LivingEntity>> = "getOwner"();
        fn set_owner(owner: Option<ObjectRef<dyn LivingEntity>>) -> () = "setOwner"("LivingEntity");
        fn get_attack_delay() -> i32 = "getAttackDelay"();
        fn set_attack_delay(delay: i32) -> () = "setAttackDelay"("int");
    }
}

entity_interface! {
    ExperienceOrb ("org.bukkit.entity.ExperienceOrb") [Entity] {
        fn get_experience() -> i32 = "getExperience"();
        fn set_experience(value: i32) -> () = "setExperience"("int");
        fn get_count() -> i32 = "getCount"();
        fn set_count(count: i32) -> () = "setCount"("int");
        fn is_from_bottle() -> bool = "isFromBottle"();
        fn get_trigger_entity_id() -> Option<Uuid> = "getTriggerEntityId"();
        fn get_source_entity_id() -> Option<Uuid> = "getSourceEntityId"();
        fn get_spawn_reason() -> ExperienceOrbSpawnReason = "getSpawnReason"();
    }
}

entity_interface! {
    Explosive ("org.bukkit.entity.Explosive") [Entity] {
        fn set_yield(yield_: f32) -> () = "setYield"("float");
        fn get_yield() -> f32 = "getYield"();
        fn set_is_incendiary(is_incendiary: bool) -> () = "setIsIncendiary"("boolean");
        fn is_incendiary() -> bool = "isIncendiary"();
    }
}

entity_interface! {
    FallingBlock ("org.bukkit.entity.FallingBlock") [Entity] {
        fn get_material() -> foreign::Material = "getMaterial"();
        fn get_block_data() -> foreign::BlockData = "getBlockData"();
        fn set_block_data(block_data: foreign::BlockData) -> () = "setBlockData"("BlockData");
        fn get_block_state() -> foreign::BlockState = "getBlockState"();
        fn set_block_state(block_state: foreign::BlockState) -> () = "setBlockState"("org.bukkit.block.BlockState");
        fn get_drop_item() -> bool = "getDropItem"();
        fn set_drop_item(drop: bool) -> () = "setDropItem"("boolean");
        fn get_cancel_drop() -> bool = "getCancelDrop"();
        fn set_cancel_drop(cancel_drop: bool) -> () = "setCancelDrop"("boolean");
        fn can_hurt_entities() -> bool = "canHurtEntities"();
        fn set_hurt_entities(hurt_entities: bool) -> () = "setHurtEntities"("boolean");
        fn get_damage_per_block() -> f32 = "getDamagePerBlock"();
        fn set_damage_per_block(damage: f32) -> () = "setDamagePerBlock"("float");
        fn get_max_damage() -> i32 = "getMaxDamage"();
        fn set_max_damage(damage: i32) -> () = "setMaxDamage"("int");
        fn get_source_loc() -> Option<Location> = "getSourceLoc"() or |entity| entity.get_origin();
        fn does_auto_expire() -> bool = "doesAutoExpire"();
        fn should_auto_expire(auto_expires: bool) -> () = "shouldAutoExpire"("boolean");
    }
}

entity_interface! {
    Fireball ("org.bukkit.entity.Fireball") [Projectile Explosive] {
        fn set_direction(direction: Vector) -> () = "setDirection"("Vector");
        fn get_direction() -> Vector = "getDirection"();
        fn set_acceleration(acceleration: Vector) -> () = "setAcceleration"("Vector");
        fn get_acceleration() -> Vector = "getAcceleration"();
        fn set_power(power: Vector) -> () = "setPower"("Vector");
        fn get_power() -> Vector = "getPower"();
    }
}

entity_interface! {
    Firework ("org.bukkit.entity.Firework") [Projectile] {
        fn get_firework_meta() -> foreign::FireworkMeta = "getFireworkMeta"();
        fn set_firework_meta(meta: foreign::FireworkMeta) -> () = "setFireworkMeta"("FireworkMeta");
        fn set_attached_to(entity: Option<ObjectRef<dyn LivingEntity>>) -> bool = "setAttachedTo"("LivingEntity");
        fn get_attached_to() -> Option<ObjectRef<dyn LivingEntity>> = "getAttachedTo"();
        fn set_life(ticks: i32) -> bool = "setLife"("int");
        fn get_life() -> i32 = "getLife"();
        fn set_max_life(ticks: i32) -> bool = "setMaxLife"("int");
        fn get_max_life() -> i32 = "getMaxLife"();
        fn detonate() -> () = "detonate"();
        fn is_detonated() -> bool = "isDetonated"();
        fn is_shot_at_angle() -> bool = "isShotAtAngle"();
        fn set_shot_at_angle(shot_at_angle: bool) -> () = "setShotAtAngle"("boolean");
        fn get_spawning_entity() -> Option<Uuid> = "getSpawningEntity"();
        fn get_boosted_entity() -> Option<ObjectRef<dyn LivingEntity>> = "getBoostedEntity"();
        fn get_item() -> foreign::ItemStack = "getItem"();
        fn set_item(item_stack: Option<foreign::ItemStack>) -> () = "setItem"("ItemStack");
        fn get_ticks_flown() -> i32 = "getTicksFlown"();
        fn set_ticks_flown(ticks: i32) -> () = "setTicksFlown"("int");
        fn get_ticks_to_detonate() -> i32 = "getTicksToDetonate"();
        fn set_ticks_to_detonate(ticks: i32) -> () = "setTicksToDetonate"("int");
    }
}

entity_interface! {
    Fish ("org.bukkit.entity.Fish") [WaterMob Bucketable] {
    }
}

entity_interface! {
    FishHook ("org.bukkit.entity.FishHook") [Projectile] {
        fn get_min_wait_time() -> i32 = "getMinWaitTime"();
        fn set_min_wait_time(min_wait_time: i32) -> () = "setMinWaitTime"("int");
        fn get_max_wait_time() -> i32 = "getMaxWaitTime"();
        fn set_max_wait_time(max_wait_time: i32) -> () = "setMaxWaitTime"("int");
        fn set_wait_time_with_min_and_max(min: i32, max: i32) -> () = "setWaitTime"("int", "int");
        fn get_min_lure_time() -> i32 = "getMinLureTime"();
        fn set_min_lure_time(min_lure_time: i32) -> () = "setMinLureTime"("int");
        fn get_max_lure_time() -> i32 = "getMaxLureTime"();
        fn set_max_lure_time(max_lure_time: i32) -> () = "setMaxLureTime"("int");
        fn set_lure_time(min: i32, max: i32) -> () = "setLureTime"("int", "int");
        fn get_min_lure_angle() -> f32 = "getMinLureAngle"();
        fn set_min_lure_angle(min_lure_angle: f32) -> () = "setMinLureAngle"("float");
        fn get_max_lure_angle() -> f32 = "getMaxLureAngle"();
        fn set_max_lure_angle(max_lure_angle: f32) -> () = "setMaxLureAngle"("float");
        fn set_lure_angle(min: f32, max: f32) -> () = "setLureAngle"("float", "float");
        fn set_max_fish_hook_distance(max_distance: f32) -> () = "setMaxFishHookDistance"("float");
        fn get_max_fish_hook_distance() -> f32 = "getMaxFishHookDistance"();
        fn get_apply_lure() -> bool = "getApplyLure"();
        fn set_apply_lure(apply_lure: bool) -> () = "setApplyLure"("boolean");
        fn get_bite_chance() -> f64 = "getBiteChance"();
        fn set_bite_chance(chance: f64) -> () = "setBiteChance"("double");
        fn is_in_open_water() -> bool = "isInOpenWater"();
        fn get_hooked_entity() -> Option<ObjectRef<dyn Entity>> = "getHookedEntity"();
        fn set_hooked_entity(entity: Option<ObjectRef<dyn Entity>>) -> () = "setHookedEntity"("Entity");
        fn pull_hooked_entity() -> bool = "pullHookedEntity"();
        fn is_sky_influenced() -> bool = "isSkyInfluenced"();
        fn set_sky_influenced(sky_influenced: bool) -> () = "setSkyInfluenced"("boolean");
        fn is_rain_influenced() -> bool = "isRainInfluenced"();
        fn set_rain_influenced(rain_influenced: bool) -> () = "setRainInfluenced"("boolean");
        fn get_state() -> FishHookHookState = "getState"();
        fn get_wait_time() -> i32 = "getWaitTime"();
        fn set_wait_time_with_ticks(ticks: i32) -> () = "setWaitTime"("int");
        fn get_time_until_bite() -> i32 = "getTimeUntilBite"();
        fn set_time_until_bite(ticks: i32) -> () = "setTimeUntilBite"("int");
        fn reset_fishing_state() -> () = "resetFishingState"();
        fn retrieve(slot: foreign::EquipmentSlot) -> i32 = "retrieve"("EquipmentSlot");
    }
}

entity_interface! {
    Flying ("org.bukkit.entity.Flying") [Mob] {
    }
}

entity_interface! {
    Fox ("org.bukkit.entity.Fox") [Animals Sittable] {
        fn get_fox_type() -> FoxType = "getFoxType"();
        fn set_fox_type(type_: FoxType) -> () = "setFoxType"("Type");
        fn is_crouching() -> bool = "isCrouching"();
        fn set_crouching(crouching: bool) -> () = "setCrouching"("boolean");
        fn set_sleeping(sleeping: bool) -> () = "setSleeping"("boolean");
        fn get_first_trusted_player() -> Option<ObjectRef<dyn AnimalTamer>> = "getFirstTrustedPlayer"();
        fn set_first_trusted_player(player: Option<ObjectRef<dyn AnimalTamer>>) -> () = "setFirstTrustedPlayer"("AnimalTamer");
        fn get_second_trusted_player() -> Option<ObjectRef<dyn AnimalTamer>> = "getSecondTrustedPlayer"();
        fn set_second_trusted_player(player: Option<ObjectRef<dyn AnimalTamer>>) -> () = "setSecondTrustedPlayer"("AnimalTamer");
        fn is_faceplanted() -> bool = "isFaceplanted"();
        fn set_interested(interested: bool) -> () = "setInterested"("boolean");
        fn is_interested() -> bool = "isInterested"();
        fn set_leaping(leaping: bool) -> () = "setLeaping"("boolean");
        fn is_leaping() -> bool = "isLeaping"();
        fn set_defending(defending: bool) -> () = "setDefending"("boolean");
        fn is_defending() -> bool = "isDefending"();
        fn set_faceplanted(faceplanted: bool) -> () = "setFaceplanted"("boolean");
    }
}

entity_interface! {
    Frog ("org.bukkit.entity.Frog") [Animals] {
        fn get_tongue_target() -> Option<ObjectRef<dyn Entity>> = "getTongueTarget"();
        fn set_tongue_target(target: Option<ObjectRef<dyn Entity>>) -> () = "setTongueTarget"("Entity");
        fn get_variant() -> FrogVariant = "getVariant"();
        fn set_variant(variant: FrogVariant) -> () = "setVariant"("Variant");
    }
}

entity_interface! {
    Ghast ("org.bukkit.entity.Ghast") [Flying Enemy] {
        fn is_charging() -> bool = "isCharging"();
        fn set_charging(flag: bool) -> () = "setCharging"("boolean");
        fn get_explosion_power() -> i32 = "getExplosionPower"();
        fn set_explosion_power(explosion_power: i32) -> () = "setExplosionPower"("int");
    }
}

entity_interface! {
    Giant ("org.bukkit.entity.Giant") [Monster] {
    }
}

entity_interface! {
    GlowItemFrame ("org.bukkit.entity.GlowItemFrame") [ItemFrame] {
    }
}

entity_interface! {
    GlowSquid ("org.bukkit.entity.GlowSquid") [Squid] {
        fn get_dark_ticks_remaining() -> i32 = "getDarkTicksRemaining"();
        fn set_dark_ticks_remaining(dark_ticks_remaining: i32) -> () = "setDarkTicksRemaining"("int");
    }
}

entity_interface! {
    Goat ("org.bukkit.entity.Goat") [Animals] {
        fn has_left_horn() -> bool = "hasLeftHorn"();
        fn set_left_horn(has_horn: bool) -> () = "setLeftHorn"("boolean");
        fn has_right_horn() -> bool = "hasRightHorn"();
        fn set_right_horn(has_horn: bool) -> () = "setRightHorn"("boolean");
        fn is_screaming() -> bool = "isScreaming"();
        fn set_screaming(screaming: bool) -> () = "setScreaming"("boolean");
        fn ram(entity: ObjectRef<dyn LivingEntity>) -> () = "ram"("LivingEntity");
    }
}

entity_interface! {
    Golem ("org.bukkit.entity.Golem") [Creature] {
    }
}

entity_interface! {
    Guardian ("org.bukkit.entity.Guardian") [Monster] {
        fn set_laser(activated: bool) -> bool = "setLaser"("boolean");
        fn has_laser() -> bool = "hasLaser"();
        fn get_laser_duration() -> i32 = "getLaserDuration"();
        fn set_laser_ticks(ticks: i32) -> () = "setLaserTicks"("int");
        fn get_laser_ticks() -> i32 = "getLaserTicks"();
        fn is_elder() -> bool = "isElder"();
        fn set_elder(should_be_elder: bool) -> () = "setElder"("boolean");
        fn is_moving() -> bool = "isMoving"();
    }
}

entity_interface! {
    Hanging ("org.bukkit.entity.Hanging") [Entity Attachable] {
        fn set_facing_direction(face: foreign::BlockFace, force: bool) -> bool = "setFacingDirection"("BlockFace", "boolean");
    }
}

entity_interface! {
    HappyGhast ("org.bukkit.entity.HappyGhast") [Vehicle Animals] {
    }
}

entity_interface! {
    Hoglin ("org.bukkit.entity.Hoglin") [Animals Enemy] {
        fn is_immune_to_zombification() -> bool = "isImmuneToZombification"();
        fn set_immune_to_zombification(flag: bool) -> () = "setImmuneToZombification"("boolean");
        fn is_able_to_be_hunted() -> bool = "isAbleToBeHunted"();
        fn set_is_able_to_be_hunted(flag: bool) -> () = "setIsAbleToBeHunted"("boolean");
        fn get_conversion_time() -> i32 = "getConversionTime"();
        fn set_conversion_time(time: i32) -> () = "setConversionTime"("int");
        fn is_converting() -> bool = "isConverting"();
    }
}

entity_interface! {
    Horse ("org.bukkit.entity.Horse") [AbstractHorse] {
        fn get_color() -> HorseColor = "getColor"();
        fn set_color(color: HorseColor) -> () = "setColor"("Color");
        fn get_style() -> HorseStyle = "getStyle"();
        fn set_style(style: HorseStyle) -> () = "setStyle"("Style");
        fn is_carrying_chest() -> bool = "isCarryingChest"();
        fn set_carrying_chest(chest: bool) -> () = "setCarryingChest"("boolean");
        fn get_inventory_horse() -> foreign::HorseInventory = "getInventory"();
    }
}

entity_interface! {
    HumanEntity ("org.bukkit.entity.HumanEntity") [LivingEntity AnimalTamer InventoryHolder] {
        fn get_equipment_human_entity() -> foreign::EntityEquipment = "getEquipment"();
        fn get_name_human_entity() -> String = "getName"();
        fn get_inventory() -> foreign::PlayerInventory = "getInventory"();
        fn get_ender_chest() -> foreign::Inventory = "getEnderChest"();
        fn get_main_hand() -> foreign::MainHand = "getMainHand"();
        fn set_window_property(prop: foreign::Property, value: i32) -> bool = "setWindowProperty"("InventoryView.Property", "int");
        fn get_enchantment_seed() -> i32 = "getEnchantmentSeed"();
        fn set_enchantment_seed(seed: i32) -> () = "setEnchantmentSeed"("int");
        fn get_open_inventory() -> foreign::InventoryView = "getOpenInventory"();
        fn open_inventory_with_inventory(inventory: foreign::Inventory) -> Option<foreign::InventoryView> = "openInventory"("Inventory");
        fn open_workbench(location: Option<Location>, force: bool) -> Option<foreign::InventoryView> = "openWorkbench"("Location", "boolean");
        fn open_enchanting(location: Option<Location>, force: bool) -> Option<foreign::InventoryView> = "openEnchanting"("Location", "boolean");
        fn open_inventory_with_inventory_view(inventory: foreign::InventoryView) -> () = "openInventory"("InventoryView");
        fn open_merchant_with_trader_and_force(trader: ObjectRef<dyn Villager>, force: bool) -> Option<foreign::InventoryView> = "openMerchant"("Villager", "boolean");
        fn open_merchant_with_merchant_and_force(merchant: ObjectRef<dyn Merchant>, force: bool) -> Option<foreign::InventoryView> = "openMerchant"("Merchant", "boolean");
        fn open_anvil(location: Option<Location>, force: bool) -> Option<foreign::InventoryView> = "openAnvil"("Location", "boolean");
        fn open_cartography_table(location: Option<Location>, force: bool) -> Option<foreign::InventoryView> = "openCartographyTable"("Location", "boolean");
        fn open_grindstone(location: Option<Location>, force: bool) -> Option<foreign::InventoryView> = "openGrindstone"("Location", "boolean");
        fn open_loom(location: Option<Location>, force: bool) -> Option<foreign::InventoryView> = "openLoom"("Location", "boolean");
        fn open_smithing_table(location: Option<Location>, force: bool) -> Option<foreign::InventoryView> = "openSmithingTable"("Location", "boolean");
        fn open_stonecutter(location: Option<Location>, force: bool) -> Option<foreign::InventoryView> = "openStonecutter"("Location", "boolean");
        fn close_inventory() -> () = "closeInventory"();
        fn close_inventory_with_reason(reason: foreign::InventoryCloseReason) -> () = "closeInventory"("org.bukkit.event.inventory.InventoryCloseEvent.Reason");
        fn get_item_in_hand() -> foreign::ItemStack = "getItemInHand"();
        fn set_item_in_hand(item: Option<foreign::ItemStack>) -> () = "setItemInHand"("ItemStack");
        fn get_item_on_cursor() -> foreign::ItemStack = "getItemOnCursor"();
        fn set_item_on_cursor(item: Option<foreign::ItemStack>) -> () = "setItemOnCursor"("ItemStack");
        fn has_cooldown_with_material(material: foreign::Material) -> bool = "hasCooldown"("Material");
        fn get_cooldown_with_material(material: foreign::Material) -> i32 = "getCooldown"("Material");
        fn set_cooldown_with_material_and_ticks(material: foreign::Material, ticks: i32) -> () = "setCooldown"("Material", "int");
        fn set_hurt_direction_human_entity_with_hurt_direction(hurt_direction: f32) -> () = "setHurtDirection"("float");
        fn is_deeply_sleeping() -> bool = "isDeeplySleeping"();
        fn has_cooldown_with_item_stack(item: foreign::ItemStack) -> bool = "hasCooldown"("ItemStack");
        fn get_cooldown_with_item_stack(item: foreign::ItemStack) -> i32 = "getCooldown"("ItemStack");
        fn set_cooldown_with_item_and_ticks(item: foreign::ItemStack, ticks: i32) -> () = "setCooldown"("ItemStack", "int");
        fn get_cooldown_with_key(cooldown_group: foreign::AdventureKey) -> i32 = "getCooldown"("Key");
        fn set_cooldown_with_cooldown_group_and_ticks(cooldown_group: foreign::AdventureKey, ticks: i32) -> () = "setCooldown"("Key", "int");
        fn get_sleep_ticks() -> i32 = "getSleepTicks"();
        fn get_potential_bed_location() -> Option<Location> = "getPotentialBedLocation"();
        fn get_potential_respawn_location() -> Option<Location> = "getPotentialRespawnLocation"();
        fn get_fish_hook() -> Option<ObjectRef<dyn FishHook>> = "getFishHook"();
        fn sleep(location: Location, force: bool) -> bool = "sleep"("Location", "boolean");
        fn wakeup(set_spawn_location: bool) -> () = "wakeup"("boolean");
        fn start_riptide_attack(duration: i32, attack_strength: f32, attack_item: Option<foreign::ItemStack>) -> () = "startRiptideAttack"("int", "float", "ItemStack");
        fn can_critical_attack(entity: ObjectRef<dyn Entity>) -> bool = "canCriticalAttack"("Entity");
        fn get_bed_location() -> Location = "getBedLocation"();
        fn get_game_mode() -> foreign::GameMode = "getGameMode"();
        fn set_game_mode(mode: foreign::GameMode) -> () = "setGameMode"("GameMode");
        fn is_blocking() -> bool = "isBlocking"();
        fn is_hand_raised_human_entity() -> bool = "isHandRaised"();
        fn get_exp_to_level() -> i32 = "getExpToLevel"();
        fn release_left_shoulder_entity() -> Option<ObjectRef<dyn Entity>> = "releaseLeftShoulderEntity"();
        fn release_right_shoulder_entity() -> Option<ObjectRef<dyn Entity>> = "releaseRightShoulderEntity"();
        fn get_attack_cooldown() -> f32 = "getAttackCooldown"();
        fn discover_recipe(recipe: NamespacedKey) -> bool = "discoverRecipe"("NamespacedKey");
        fn discover_recipes(recipes: Vec<NamespacedKey>) -> i32 = "discoverRecipes"("Collection<NamespacedKey>");
        fn undiscover_recipe(recipe: NamespacedKey) -> bool = "undiscoverRecipe"("NamespacedKey");
        fn undiscover_recipes(recipes: Vec<NamespacedKey>) -> i32 = "undiscoverRecipes"("Collection<NamespacedKey>");
        fn has_discovered_recipe(recipe: NamespacedKey) -> bool = "hasDiscoveredRecipe"("NamespacedKey");
        fn get_discovered_recipes() -> HashSet<NamespacedKey> = "getDiscoveredRecipes"();
        fn get_shoulder_entity_left() -> Option<ObjectRef<dyn Entity>> = "getShoulderEntityLeft"();
        fn set_shoulder_entity_left(entity: Option<ObjectRef<dyn Entity>>) -> () = "setShoulderEntityLeft"("Entity");
        fn get_shoulder_entity_right() -> Option<ObjectRef<dyn Entity>> = "getShoulderEntityRight"();
        fn set_shoulder_entity_right(entity: Option<ObjectRef<dyn Entity>>) -> () = "setShoulderEntityRight"("Entity");
        fn open_sign_with_sign(sign: foreign::Sign) -> () = "openSign"("org.bukkit.block.Sign");
        fn open_sign_with_sign_and_side(sign: foreign::Sign, side: foreign::Side) -> () = "openSign"("org.bukkit.block.Sign", "org.bukkit.block.sign.Side");
        fn drop_item_with_boolean(drop_all: bool) -> bool = "dropItem"("boolean");
        fn drop_item_with_int(slot: i32) -> Option<ObjectRef<dyn Item>> = "dropItem"("int");
        fn drop_item_with_slot_and_amount(slot: i32, amount: i32) -> Option<ObjectRef<dyn Item>> = "dropItem"("int", "int");
        fn drop_item_with_slot_and_amount_and_throw_randomly_and_entity_operation(slot: i32, amount: i32, throw_randomly: bool, entity_operation: Option<Consumer<ObjectRef<dyn Item>>>) -> Option<ObjectRef<dyn Item>> = "dropItem"("int", "int", "boolean", "Consumer<Item>");
        fn drop_item_with_equipment_slot(slot: foreign::EquipmentSlot) -> Option<ObjectRef<dyn Item>> = "dropItem"("EquipmentSlot");
        fn drop_item_with_slot_and_amount_equipment_slot_int(slot: foreign::EquipmentSlot, amount: i32) -> Option<ObjectRef<dyn Item>> = "dropItem"("EquipmentSlot", "int");
        fn drop_item_with_slot_and_amount_and_throw_randomly_and_entity_operation_equipment_slot_int_boolean_consumer(slot: foreign::EquipmentSlot, amount: i32, throw_randomly: bool, entity_operation: Option<Consumer<ObjectRef<dyn Item>>>) -> Option<ObjectRef<dyn Item>> = "dropItem"("EquipmentSlot", "int", "boolean", "Consumer<Item>");
        fn drop_item_with_item_stack(item_stack: foreign::ItemStack) -> Option<ObjectRef<dyn Item>> = "dropItem"("ItemStack");
        fn drop_item_with_item_stack_and_throw_randomly_and_entity_operation(item_stack: foreign::ItemStack, throw_randomly: bool, entity_operation: Option<Consumer<ObjectRef<dyn Item>>>) -> Option<ObjectRef<dyn Item>> = "dropItem"("ItemStack", "boolean", "Consumer<Item>");
        fn get_exhaustion() -> f32 = "getExhaustion"();
        fn set_exhaustion(value: f32) -> () = "setExhaustion"("float");
        fn get_saturation() -> f32 = "getSaturation"();
        fn set_saturation(value: f32) -> () = "setSaturation"("float");
        fn get_food_level() -> i32 = "getFoodLevel"();
        fn set_food_level(value: i32) -> () = "setFoodLevel"("int");
        fn get_saturated_regen_rate() -> i32 = "getSaturatedRegenRate"();
        fn set_saturated_regen_rate(ticks: i32) -> () = "setSaturatedRegenRate"("int");
        fn get_unsaturated_regen_rate() -> i32 = "getUnsaturatedRegenRate"();
        fn set_unsaturated_regen_rate(ticks: i32) -> () = "setUnsaturatedRegenRate"("int");
        fn get_starvation_rate() -> i32 = "getStarvationRate"();
        fn set_starvation_rate(ticks: i32) -> () = "setStarvationRate"("int");
        fn get_last_death_location() -> Option<Location> = "getLastDeathLocation"();
        fn set_last_death_location(location: Option<Location>) -> () = "setLastDeathLocation"("Location");
        fn firework_boost_with_booster_item(booster_item: foreign::ItemStack) -> Option<ObjectRef<dyn Firework>> = "fireworkBoost"("ItemStack");
        fn firework_boost() -> Option<ObjectRef<dyn Firework>> = "fireworkBoost"();
    }
}

entity_interface! {
    Husk ("org.bukkit.entity.Husk") [Zombie] {
        fn is_converting_husk() -> bool = "isConverting"();
        fn get_conversion_time_husk() -> i32 = "getConversionTime"();
        fn set_conversion_time_husk_with_time(time: i32) -> () = "setConversionTime"("int");
    }
}

entity_interface! {
    Illager ("org.bukkit.entity.Illager") [Raider] {
    }
}

entity_interface! {
    Illusioner ("org.bukkit.entity.Illusioner") [Spellcaster RangedEntity] {
    }
}

entity_interface! {
    Interaction ("org.bukkit.entity.Interaction") [Entity] {
        fn get_interaction_width() -> f32 = "getInteractionWidth"();
        fn set_interaction_width(width: f32) -> () = "setInteractionWidth"("float");
        fn get_interaction_height() -> f32 = "getInteractionHeight"();
        fn set_interaction_height(height: f32) -> () = "setInteractionHeight"("float");
        fn is_responsive() -> bool = "isResponsive"();
        fn set_responsive(response: bool) -> () = "setResponsive"("boolean");
        fn get_last_attack() -> Option<ObjectRef<dyn InteractionPreviousInteraction>> = "getLastAttack"();
        fn get_last_interaction() -> Option<ObjectRef<dyn InteractionPreviousInteraction>> = "getLastInteraction"();
    }
}

entity_interface! {
    InteractionPreviousInteraction ("org.bukkit.entity.Interaction.PreviousInteraction") [] {
        fn get_player() -> ObjectRef<dyn OfflinePlayer> = "getPlayer"();
        fn get_timestamp() -> i64 = "getTimestamp"();
    }
}

entity_interface! {
    IronGolem ("org.bukkit.entity.IronGolem") [Golem] {
        fn is_player_created() -> bool = "isPlayerCreated"();
        fn set_player_created(player_created: bool) -> () = "setPlayerCreated"("boolean");
    }
}

entity_interface! {
    Item ("org.bukkit.entity.Item") [Entity Frictional] {
        fn get_item_stack() -> foreign::ItemStack = "getItemStack"();
        fn set_item_stack(stack: foreign::ItemStack) -> () = "setItemStack"("ItemStack");
        fn get_pickup_delay() -> i32 = "getPickupDelay"();
        fn set_pickup_delay(delay: i32) -> () = "setPickupDelay"("int");
        fn set_unlimited_lifetime(unlimited: bool) -> () = "setUnlimitedLifetime"("boolean");
        fn is_unlimited_lifetime() -> bool = "isUnlimitedLifetime"();
        fn set_owner(owner: Option<Uuid>) -> () = "setOwner"("UUID");
        fn get_owner() -> Option<Uuid> = "getOwner"();
        fn set_thrower(uuid: Option<Uuid>) -> () = "setThrower"("UUID");
        fn get_thrower() -> Option<Uuid> = "getThrower"();
        fn can_mob_pickup() -> bool = "canMobPickup"();
        fn set_can_mob_pickup(can_mob_pickup: bool) -> () = "setCanMobPickup"("boolean");
        fn can_player_pickup() -> bool = "canPlayerPickup"();
        fn set_can_player_pickup(can_player_pickup: bool) -> () = "setCanPlayerPickup"("boolean");
        fn will_age() -> bool = "willAge"();
        fn set_will_age(will_age: bool) -> () = "setWillAge"("boolean");
        fn get_health() -> i32 = "getHealth"();
        fn set_health(health: i32) -> () = "setHealth"("int");
    }
}

entity_interface! {
    ItemDisplay ("org.bukkit.entity.ItemDisplay") [Display] {
        fn get_item_stack() -> foreign::ItemStack = "getItemStack"();
        fn set_item_stack(item: Option<foreign::ItemStack>) -> () = "setItemStack"("ItemStack");
        fn get_item_display_transform() -> ItemDisplayItemDisplayTransform = "getItemDisplayTransform"();
        fn set_item_display_transform(display: ItemDisplayItemDisplayTransform) -> () = "setItemDisplayTransform"("ItemDisplayTransform");
    }
}

entity_interface! {
    ItemFrame ("org.bukkit.entity.ItemFrame") [Hanging] {
        fn get_item() -> foreign::ItemStack = "getItem"();
        fn set_item_with_item(item: Option<foreign::ItemStack>) -> () = "setItem"("ItemStack");
        fn set_item_with_item_and_play_sound(item: Option<foreign::ItemStack>, play_sound: bool) -> () = "setItem"("ItemStack", "boolean");
        fn get_item_drop_chance() -> f32 = "getItemDropChance"();
        fn set_item_drop_chance(chance: f32) -> () = "setItemDropChance"("float");
        fn get_rotation() -> foreign::Rotation = "getRotation"();
        fn set_rotation_with_rotation(rotation: foreign::Rotation) -> () = "setRotation"("Rotation");
        fn is_visible() -> bool = "isVisible"();
        fn set_visible(visible: bool) -> () = "setVisible"("boolean");
        fn is_fixed() -> bool = "isFixed"();
        fn set_fixed(fixed: bool) -> () = "setFixed"("boolean");
    }
}

entity_interface! {
    LargeFireball ("org.bukkit.entity.LargeFireball") [SizedFireball] {
    }
}

entity_interface! {
    LeashHitch ("org.bukkit.entity.LeashHitch") [Hanging] {
    }
}

entity_interface! {
    LightningStrike ("org.bukkit.entity.LightningStrike") [Entity] {
        fn is_effect() -> bool = "isEffect"();
        fn get_flashes() -> i32 = "getFlashes"();
        fn set_flashes(flashes: i32) -> () = "setFlashes"("int");
        fn get_life_ticks() -> i32 = "getLifeTicks"();
        fn set_life_ticks(ticks: i32) -> () = "setLifeTicks"("int");
        fn get_causing_player() -> Option<ObjectRef<dyn Player>> = "getCausingPlayer"();
        fn set_causing_player(player: Option<ObjectRef<dyn Player>>) -> () = "setCausingPlayer"("Player");
        fn spigot_lightning_strike() -> ObjectRef<dyn LightningStrikeSpigot> = "spigot"();
        fn get_flash_count() -> i32 = "getFlashCount"();
        fn set_flash_count(flashes: i32) -> () = "setFlashCount"("int");
        fn get_causing_entity() -> Option<ObjectRef<dyn Entity>> = "getCausingEntity"();
    }
}

entity_interface! {
    LightningStrikeSpigot ("org.bukkit.entity.LightningStrike.Spigot") [EntitySpigot] {
        fn is_silent() -> bool = "isSilent"();
    }
}

entity_interface! {
    LingeringPotion ("org.bukkit.entity.LingeringPotion") [ThrownPotion] {
    }
}

entity_interface! {
    LivingEntity ("org.bukkit.entity.LivingEntity") [Attributable Damageable ProjectileSource Frictional] {
        fn get_eye_height() -> f64 = "getEyeHeight"();
        fn get_eye_height_with_ignore_pose(ignore_pose: bool) -> f64 = "getEyeHeight"("boolean");
        fn get_eye_location() -> Location = "getEyeLocation"();
        fn get_line_of_sight(transparent: Option<HashSet<foreign::Material>>, max_distance: i32) -> Vec<foreign::Block> = "getLineOfSight"("Set<Material>", "int");
        fn get_target_block_with_transparent_and_max_distance(transparent: Option<HashSet<foreign::Material>>, max_distance: i32) -> foreign::Block = "getTargetBlock"("Set<Material>", "int");
        fn get_target_block_with_max_distance(max_distance: i32) -> Option<foreign::Block> = "getTargetBlock"("int");
        fn get_target_block_with_max_distance_and_fluid_mode(max_distance: i32, fluid_mode: foreign::FluidMode) -> Option<foreign::Block> = "getTargetBlock"("int", "com.destroystokyo.paper.block.TargetBlockInfo.FluidMode");
        fn get_target_block_face_with_max_distance(max_distance: i32) -> Option<foreign::BlockFace> = "getTargetBlockFace"("int");
        fn get_target_block_face_with_max_distance_and_fluid_mode(max_distance: i32, fluid_mode: foreign::FluidMode) -> Option<foreign::BlockFace> = "getTargetBlockFace"("int", "com.destroystokyo.paper.block.TargetBlockInfo.FluidMode");
        fn get_target_block_face_with_max_distance_and_fluid_mode_int_fluid_collision_mode(max_distance: i32, fluid_mode: foreign::FluidCollisionMode) -> Option<foreign::BlockFace> = "getTargetBlockFace"("int", "FluidCollisionMode");
        fn get_target_block_info_with_max_distance(max_distance: i32) -> Option<foreign::TargetBlockInfo> = "getTargetBlockInfo"("int");
        fn get_target_block_info_with_max_distance_and_fluid_mode(max_distance: i32, fluid_mode: foreign::FluidMode) -> Option<foreign::TargetBlockInfo> = "getTargetBlockInfo"("int", "com.destroystokyo.paper.block.TargetBlockInfo.FluidMode");
        fn get_target_entity_with_max_distance(max_distance: i32) -> Option<ObjectRef<dyn Entity>> = "getTargetEntity"("int");
        fn get_target_entity_with_max_distance_and_ignore_blocks(max_distance: i32, ignore_blocks: bool) -> Option<ObjectRef<dyn Entity>> = "getTargetEntity"("int", "boolean");
        fn get_target_entity_info_with_max_distance(max_distance: i32) -> Option<foreign::TargetEntityInfo> = "getTargetEntityInfo"("int");
        fn ray_trace_entities_with_max_distance(max_distance: i32) -> Option<foreign::RayTraceResult> = "rayTraceEntities"("int");
        fn get_target_entity_info_with_max_distance_and_ignore_blocks(max_distance: i32, ignore_blocks: bool) -> Option<foreign::TargetEntityInfo> = "getTargetEntityInfo"("int", "boolean");
        fn ray_trace_entities_with_max_distance_and_ignore_blocks(max_distance: i32, ignore_blocks: bool) -> Option<foreign::RayTraceResult> = "rayTraceEntities"("int", "boolean");
        fn get_last_two_target_blocks(transparent: Option<HashSet<foreign::Material>>, max_distance: i32) -> Vec<foreign::Block> = "getLastTwoTargetBlocks"("Set<Material>", "int");
        fn get_target_block_exact_with_max_distance(max_distance: i32) -> Option<foreign::Block> = "getTargetBlockExact"("int");
        fn get_target_block_exact_with_max_distance_and_fluid_collision_mode(max_distance: i32, fluid_collision_mode: foreign::FluidCollisionMode) -> Option<foreign::Block> = "getTargetBlockExact"("int", "FluidCollisionMode");
        fn ray_trace_blocks_with_max_distance(max_distance: f64) -> Option<foreign::RayTraceResult> = "rayTraceBlocks"("double");
        fn ray_trace_blocks_with_max_distance_and_fluid_collision_mode(max_distance: f64, fluid_collision_mode: foreign::FluidCollisionMode) -> Option<foreign::RayTraceResult> = "rayTraceBlocks"("double", "FluidCollisionMode");
        fn get_remaining_air() -> i32 = "getRemainingAir"();
        fn set_remaining_air(ticks: i32) -> () = "setRemainingAir"("int");
        fn get_maximum_air() -> i32 = "getMaximumAir"();
        fn set_maximum_air(ticks: i32) -> () = "setMaximumAir"("int");
        fn get_item_in_use() -> Option<foreign::ItemStack> = "getItemInUse"();
        fn get_item_in_use_ticks() -> i32 = "getItemInUseTicks"();
        fn set_item_in_use_ticks(ticks: i32) -> () = "setItemInUseTicks"("int");
        fn get_arrow_cooldown() -> i32 = "getArrowCooldown"();
        fn set_arrow_cooldown(ticks: i32) -> () = "setArrowCooldown"("int");
        fn get_arrows_in_body() -> i32 = "getArrowsInBody"();
        fn set_arrows_in_body_with_count(count: i32) -> () = "setArrowsInBody"("int");
        fn set_arrows_in_body_with_count_and_fire_event(count: i32, fire_event: bool) -> () = "setArrowsInBody"("int", "boolean");
        fn set_next_arrow_removal(ticks: i32) -> () = "setNextArrowRemoval"("int");
        fn get_next_arrow_removal() -> i32 = "getNextArrowRemoval"();
        fn get_bee_stinger_cooldown() -> i32 = "getBeeStingerCooldown"();
        fn set_bee_stinger_cooldown(ticks: i32) -> () = "setBeeStingerCooldown"("int");
        fn get_bee_stingers_in_body() -> i32 = "getBeeStingersInBody"();
        fn set_bee_stingers_in_body(count: i32) -> () = "setBeeStingersInBody"("int");
        fn set_next_bee_stinger_removal(ticks: i32) -> () = "setNextBeeStingerRemoval"("int");
        fn get_next_bee_stinger_removal() -> i32 = "getNextBeeStingerRemoval"();
        fn get_maximum_no_damage_ticks() -> i32 = "getMaximumNoDamageTicks"();
        fn set_maximum_no_damage_ticks(ticks: i32) -> () = "setMaximumNoDamageTicks"("int");
        fn get_last_damage() -> f64 = "getLastDamage"();
        fn set_last_damage(damage: f64) -> () = "setLastDamage"("double");
        fn get_no_damage_ticks() -> i32 = "getNoDamageTicks"();
        fn set_no_damage_ticks(ticks: i32) -> () = "setNoDamageTicks"("int");
        fn get_no_action_ticks() -> i32 = "getNoActionTicks"();
        fn set_no_action_ticks(ticks: i32) -> () = "setNoActionTicks"("int");
        fn get_killer() -> Option<ObjectRef<dyn Player>> = "getKiller"();
        fn set_killer(killer: Option<ObjectRef<dyn Player>>) -> () = "setKiller"("Player");
        fn add_potion_effect_with_effect(effect: foreign::PotionEffect) -> bool = "addPotionEffect"("PotionEffect");
        fn add_potion_effect_with_effect_and_force(effect: foreign::PotionEffect, force: bool) -> bool = "addPotionEffect"("PotionEffect", "boolean");
        fn add_potion_effects(effects: Vec<foreign::PotionEffect>) -> bool = "addPotionEffects"("Collection<PotionEffect>");
        fn has_potion_effect(type_: foreign::PotionEffectType) -> bool = "hasPotionEffect"("PotionEffectType");
        fn get_potion_effect(type_: foreign::PotionEffectType) -> Option<foreign::PotionEffect> = "getPotionEffect"("PotionEffectType");
        fn remove_potion_effect(type_: foreign::PotionEffectType) -> () = "removePotionEffect"("PotionEffectType");
        fn get_active_potion_effects() -> Vec<foreign::PotionEffect> = "getActivePotionEffects"();
        fn clear_active_potion_effects() -> bool = "clearActivePotionEffects"();
        fn has_line_of_sight_with_entity(other: ObjectRef<dyn Entity>) -> bool = "hasLineOfSight"("Entity");
        fn has_line_of_sight_with_location(location: Location) -> bool = "hasLineOfSight"("Location");
        fn get_remove_when_far_away() -> bool = "getRemoveWhenFarAway"();
        fn set_remove_when_far_away(remove: bool) -> () = "setRemoveWhenFarAway"("boolean");
        fn get_equipment() -> Option<foreign::EntityEquipment> = "getEquipment"();
        fn set_can_pickup_items(pickup: bool) -> () = "setCanPickupItems"("boolean");
        fn get_can_pickup_items() -> bool = "getCanPickupItems"();
        fn is_leashed() -> bool = "isLeashed"();
        fn get_leash_holder() -> ObjectRef<dyn Entity> = "getLeashHolder"();
        fn set_leash_holder(holder: Option<ObjectRef<dyn Entity>>) -> bool = "setLeashHolder"("Entity");
        fn is_gliding() -> bool = "isGliding"();
        fn set_gliding(gliding: bool) -> () = "setGliding"("boolean");
        fn is_swimming() -> bool = "isSwimming"();
        fn set_swimming(swimming: bool) -> () = "setSwimming"("boolean");
        fn is_riptiding() -> bool = "isRiptiding"();
        fn set_riptiding(riptiding: bool) -> () = "setRiptiding"("boolean");
        fn is_sleeping() -> bool = "isSleeping"();
        fn is_climbing() -> bool = "isClimbing"();
        fn set_ai(ai: bool) -> () = "setAI"("boolean");
        fn has_ai() -> bool = "hasAI"();
        fn attack(target: ObjectRef<dyn Entity>) -> () = "attack"("Entity");
        fn swing_main_hand() -> () = "swingMainHand"();
        fn swing_off_hand() -> () = "swingOffHand"();
        fn play_hurt_animation(yaw: f32) -> () = "playHurtAnimation"("float");
        fn set_collidable(collidable: bool) -> () = "setCollidable"("boolean");
        fn is_collidable() -> bool = "isCollidable"();
        fn get_collidable_exemptions() -> HashSet<Uuid> = "getCollidableExemptions"();
        fn get_memory<T: MemoryValue>(memory_key: MemoryKey<T>) -> Option<T> = "getMemory"("MemoryKey<T>");
        fn set_memory<T: MemoryValue>(memory_key: MemoryKey<T>, memory_value: Option<T>) -> () = "setMemory"("MemoryKey<T>", "T");
        fn get_sound_volume() -> f32 = "getSoundVolume"();
        fn get_sound_pitch() -> f32 = "getSoundPitch"();
        fn get_hurt_sound() -> Option<foreign::Sound> = "getHurtSound"();
        fn get_hurt_sound_with_damage_source(damage_source: foreign::DamageSource) -> Option<foreign::Sound> = "getHurtSound"("DamageSource");
        fn get_death_sound() -> Option<foreign::Sound> = "getDeathSound"();
        fn get_fall_damage_sound(fall_height: i32) -> foreign::Sound = "getFallDamageSound"("int");
        fn get_fall_damage_sound_small() -> foreign::Sound = "getFallDamageSoundSmall"();
        fn get_fall_damage_sound_big() -> foreign::Sound = "getFallDamageSoundBig"();
        fn get_drinking_sound(item_stack: foreign::ItemStack) -> foreign::Sound = "getDrinkingSound"("ItemStack");
        fn get_eating_sound(item_stack: foreign::ItemStack) -> foreign::Sound = "getEatingSound"("ItemStack");
        fn can_breathe_underwater() -> bool = "canBreatheUnderwater"();
        fn get_category() -> EntityCategory = "getCategory"();
        fn get_arrows_stuck() -> i32 = "getArrowsStuck"();
        fn set_arrows_stuck(arrows: i32) -> () = "setArrowsStuck"("int");
        fn get_shield_blocking_delay() -> i32 = "getShieldBlockingDelay"();
        fn set_shield_blocking_delay(delay: i32) -> () = "setShieldBlockingDelay"("int");
        fn get_sideways_movement() -> f32 = "getSidewaysMovement"();
        fn get_upwards_movement() -> f32 = "getUpwardsMovement"();
        fn get_forwards_movement() -> f32 = "getForwardsMovement"();
        fn start_using_item(hand: foreign::EquipmentSlot) -> () = "startUsingItem"("org.bukkit.inventory.EquipmentSlot");
        fn complete_using_active_item() -> () = "completeUsingActiveItem"();
        fn get_active_item() -> foreign::ItemStack = "getActiveItem"();
        fn clear_active_item() -> () = "clearActiveItem"();
        fn get_active_item_remaining_time() -> i32 = "getActiveItemRemainingTime"();
        fn set_active_item_remaining_time(ticks: i32) -> () = "setActiveItemRemainingTime"("int");
        fn has_active_item() -> bool = "hasActiveItem"();
        fn get_active_item_used_time() -> i32 = "getActiveItemUsedTime"();
        fn get_active_item_hand() -> foreign::EquipmentSlot = "getActiveItemHand"();
        fn get_item_use_remaining_time() -> i32 = "getItemUseRemainingTime"();
        fn get_hand_raised_time() -> i32 = "getHandRaisedTime"();
        fn is_hand_raised() -> bool = "isHandRaised"();
        fn get_hand_raised() -> foreign::EquipmentSlot = "getHandRaised"();
        fn is_jumping() -> bool = "isJumping"();
        fn set_jumping(jumping: bool) -> () = "setJumping"("boolean");
        fn play_pickup_item_animation_with_item(item: ObjectRef<dyn Item>) -> () = "playPickupItemAnimation"("Item");
        fn play_pickup_item_animation_with_item_and_quantity(item: ObjectRef<dyn Item>, quantity: i32) -> () = "playPickupItemAnimation"("Item", "int");
        fn get_hurt_direction() -> f32 = "getHurtDirection"();
        fn set_hurt_direction(hurt_direction: f32) -> () = "setHurtDirection"("float");
        fn swing_hand_with_hand(hand: foreign::EquipmentSlot) -> () = "swingHand"("org.bukkit.inventory.EquipmentSlot");
        fn swing_hand_with_hand_and_swing_animation(hand: foreign::EquipmentSlot, swing_animation: foreign::SwingAnimation) -> () = "swingHand"("org.bukkit.inventory.EquipmentSlot", "io.papermc.paper.datacomponent.item.SwingAnimation");
        fn knockback(strength: f64, direction_x: f64, direction_z: f64) -> () = "knockback"("double", "double", "double");
        fn broadcast_slot_break_with_slot(slot: foreign::EquipmentSlot) -> () = "broadcastSlotBreak"("org.bukkit.inventory.EquipmentSlot");
        fn broadcast_slot_break_with_slot_and_players(slot: foreign::EquipmentSlot, players: Vec<ObjectRef<dyn Player>>) -> () = "broadcastSlotBreak"("org.bukkit.inventory.EquipmentSlot", "Collection<Player>");
        fn damage_item_stack_with_stack_and_amount(stack: foreign::ItemStack, amount: i32) -> foreign::ItemStack = "damageItemStack"("ItemStack", "int");
        fn damage_item_stack_with_slot_and_amount(slot: foreign::EquipmentSlot, amount: i32) -> () = "damageItemStack"("org.bukkit.inventory.EquipmentSlot", "int");
        fn get_body_yaw() -> f32 = "getBodyYaw"();
        fn set_body_yaw(body_yaw: f32) -> () = "setBodyYaw"("float");
        fn can_use_equipment_slot(slot: foreign::EquipmentSlot) -> bool = "canUseEquipmentSlot"("org.bukkit.inventory.EquipmentSlot");
        fn get_combat_tracker() -> foreign::CombatTracker = "getCombatTracker"();
        fn set_waypoint_style(key: Option<foreign::AdventureKey>) -> () = "setWaypointStyle"("Key");
        fn set_waypoint_color(color: Option<foreign::Color>) -> () = "setWaypointColor"("Color");
        fn get_waypoint_style() -> foreign::AdventureKey = "getWaypointStyle"();
        fn get_waypoint_color() -> Option<foreign::Color> = "getWaypointColor"();
    }
}

entity_interface! {
    Llama ("org.bukkit.entity.Llama") [ChestedHorse RangedEntity] {
        fn get_color() -> LlamaColor = "getColor"();
        fn set_color(color: LlamaColor) -> () = "setColor"("Color");
        fn get_strength() -> i32 = "getStrength"();
        fn set_strength(strength: i32) -> () = "setStrength"("int");
        fn get_inventory_llama() -> foreign::LlamaInventory = "getInventory"();
        fn in_caravan() -> bool = "inCaravan"();
        fn join_caravan(llama: ObjectRef<dyn Llama>) -> () = "joinCaravan"("Llama");
        fn leave_caravan() -> () = "leaveCaravan"();
        fn get_caravan_head() -> Option<ObjectRef<dyn Llama>> = "getCaravanHead"();
        fn has_caravan_tail() -> bool = "hasCaravanTail"();
        fn get_caravan_tail() -> Option<ObjectRef<dyn Llama>> = "getCaravanTail"();
    }
}

entity_interface! {
    LlamaSpit ("org.bukkit.entity.LlamaSpit") [Projectile] {
    }
}

entity_interface! {
    MagmaCube ("org.bukkit.entity.MagmaCube") [AbstractCubeMob Enemy] {
        fn set_size_magma_cube_with_size(size: i32) -> () = "setSize"("int");
    }
}

entity_interface! {
    Mannequin ("org.bukkit.entity.Mannequin") [LivingEntity] {
        fn get_profile() -> foreign::ResolvableProfile = "getProfile"();
        fn set_profile(profile: foreign::ResolvableProfile) -> () = "setProfile"("ResolvableProfile");
        fn get_skin_parts() -> foreign::MutableSkinParts = "getSkinParts"();
        fn set_skin_parts(parts: foreign::SkinParts) -> () = "setSkinParts"("SkinParts");
        fn is_immovable() -> bool = "isImmovable"();
        fn set_immovable(immovable: bool) -> () = "setImmovable"("boolean");
        fn get_description() -> Option<foreign::Component> = "getDescription"();
        fn set_description(description: Option<foreign::Component>) -> () = "setDescription"("Component");
        fn get_main_hand() -> foreign::MainHand = "getMainHand"();
        fn set_main_hand(hand: foreign::MainHand) -> () = "setMainHand"("MainHand");
        fn get_equipment_mannequin() -> foreign::EntityEquipment = "getEquipment"();
    }
}

entity_interface! {
    Marker ("org.bukkit.entity.Marker") [Entity] {
    }
}

entity_interface! {
    Minecart ("org.bukkit.entity.Minecart") [Vehicle Frictional] {
        fn set_damage(damage: f64) -> () = "setDamage"("double");
        fn get_damage() -> f64 = "getDamage"();
        fn get_max_speed() -> f64 = "getMaxSpeed"();
        fn set_max_speed(speed: f64) -> () = "setMaxSpeed"("double");
        fn is_slow_when_empty() -> bool = "isSlowWhenEmpty"();
        fn set_slow_when_empty(slow: bool) -> () = "setSlowWhenEmpty"("boolean");
        fn get_flying_velocity_mod() -> Vector = "getFlyingVelocityMod"();
        fn set_flying_velocity_mod(flying: Vector) -> () = "setFlyingVelocityMod"("Vector");
        fn get_derailed_velocity_mod() -> Vector = "getDerailedVelocityMod"();
        fn set_derailed_velocity_mod(derailed: Vector) -> () = "setDerailedVelocityMod"("Vector");
        fn set_display_block(material: Option<foreign::MaterialData>) -> () = "setDisplayBlock"("MaterialData");
        fn get_display_block() -> foreign::MaterialData = "getDisplayBlock"();
        fn set_display_block_data(block_data: Option<foreign::BlockData>) -> () = "setDisplayBlockData"("BlockData");
        fn get_display_block_data() -> foreign::BlockData = "getDisplayBlockData"();
        fn set_display_block_offset(offset: i32) -> () = "setDisplayBlockOffset"("int");
        fn get_display_block_offset() -> i32 = "getDisplayBlockOffset"();
        fn get_minecart_material() -> foreign::Material = "getMinecartMaterial"();
    }
}

entity_interface! {
    Mob ("org.bukkit.entity.Mob") [LivingEntity Lootable Leashable] {
        fn is_persistence_required() -> bool = "isPersistenceRequired"();
        fn set_persistence_required(persistence_required: bool) -> () = "setPersistenceRequired"("boolean");
        fn should_despawn_in_peaceful() -> bool = "shouldDespawnInPeaceful"();
        fn set_despawn_in_peaceful_override(state: foreign::TriState) -> () = "setDespawnInPeacefulOverride"("TriState");
        fn get_despawn_in_peaceful_override() -> foreign::TriState = "getDespawnInPeacefulOverride"();
        fn get_equipment_mob() -> foreign::EntityEquipment = "getEquipment"();
        fn get_pathfinder() -> foreign::Pathfinder = "getPathfinder"();
        fn is_in_daylight() -> bool = "isInDaylight"();
        fn look_at_with_location(location: Location) -> () = "lookAt"("Location");
        fn look_at_with_location_and_head_rotation_speed_and_max_head_pitch(location: Location, head_rotation_speed: f32, max_head_pitch: f32) -> () = "lookAt"("Location", "float", "float");
        fn look_at_with_entity(entity: ObjectRef<dyn Entity>) -> () = "lookAt"("Entity");
        fn look_at_with_entity_and_head_rotation_speed_and_max_head_pitch(entity: ObjectRef<dyn Entity>, head_rotation_speed: f32, max_head_pitch: f32) -> () = "lookAt"("Entity", "float", "float");
        fn look_at_with_x_and_y_and_z(x: f64, y: f64, z: f64) -> () = "lookAt"("double", "double", "double");
        fn look_at_with_x_and_y_and_z_and_head_rotation_speed_and_max_head_pitch(x: f64, y: f64, z: f64, head_rotation_speed: f32, max_head_pitch: f32) -> () = "lookAt"("double", "double", "double", "float", "float");
        fn get_head_rotation_speed() -> i32 = "getHeadRotationSpeed"();
        fn get_max_head_pitch() -> i32 = "getMaxHeadPitch"();
        fn set_target(target: Option<ObjectRef<dyn LivingEntity>>) -> () = "setTarget"("LivingEntity");
        fn get_target() -> Option<ObjectRef<dyn LivingEntity>> = "getTarget"();
        fn set_aware(aware: bool) -> () = "setAware"("boolean");
        fn is_aware() -> bool = "isAware"();
        fn get_ambient_sound() -> Option<foreign::Sound> = "getAmbientSound"();
        fn set_loot_table(table: Option<foreign::LootTable>, seed: i64) -> () = "setLootTable"("LootTable", "long");
        fn is_aggressive() -> bool = "isAggressive"();
        fn set_aggressive(aggressive: bool) -> () = "setAggressive"("boolean");
        fn is_left_handed() -> bool = "isLeftHanded"();
        fn set_left_handed(left_handed: bool) -> () = "setLeftHanded"("boolean");
        fn get_possible_experience_reward() -> i32 = "getPossibleExperienceReward"();
    }
}

entity_interface! {
    Monster ("org.bukkit.entity.Monster") [Creature Enemy] {
    }
}

entity_interface! {
    Mule ("org.bukkit.entity.Mule") [ChestedHorse] {
    }
}

entity_interface! {
    MushroomCow ("org.bukkit.entity.MushroomCow") [AbstractCow PaperShearable] {
        fn has_effects_for_next_stew() -> bool = "hasEffectsForNextStew"();
        fn get_effects_for_next_stew() -> Vec<foreign::PotionEffect> = "getEffectsForNextStew"();
        fn add_effect_to_next_stew_with_effect_and_overwrite(effect: foreign::PotionEffect, overwrite: bool) -> bool = "addEffectToNextStew"("PotionEffect", "boolean");
        fn add_effect_to_next_stew_with_suspicious_effect_entry_and_overwrite(suspicious_effect_entry: foreign::SuspiciousEffectEntry, overwrite: bool) -> bool = "addEffectToNextStew"("io.papermc.paper.potion.SuspiciousEffectEntry", "boolean");
        fn remove_effect_from_next_stew(type_: foreign::PotionEffectType) -> bool = "removeEffectFromNextStew"("PotionEffectType");
        fn has_effect_for_next_stew(type_: foreign::PotionEffectType) -> bool = "hasEffectForNextStew"("PotionEffectType");
        fn clear_effects_for_next_stew() -> () = "clearEffectsForNextStew"();
        fn get_variant() -> MushroomCowVariant = "getVariant"();
        fn set_variant(variant: MushroomCowVariant) -> () = "setVariant"("Variant");
        fn get_stew_effect_duration() -> i32 = "getStewEffectDuration"();
        fn set_stew_effect_duration(duration: i32) -> () = "setStewEffectDuration"("int");
        fn get_stew_effect_type() -> foreign::PotionEffectType = "getStewEffectType"();
        fn set_stew_effect(type_: Option<foreign::PotionEffectType>) -> () = "setStewEffect"("org.bukkit.potion.PotionEffectType");
        fn get_stew_effects() -> Vec<foreign::SuspiciousEffectEntry> = "getStewEffects"();
        fn set_stew_effects(effects: Vec<foreign::SuspiciousEffectEntry>) -> () = "setStewEffects"("java.util.List<io.papermc.paper.potion.SuspiciousEffectEntry>");
    }
}

entity_interface! {
    Nautilus ("org.bukkit.entity.Nautilus") [AbstractNautilus] {
    }
}

entity_interface! {
    Npc ("org.bukkit.entity.NPC") [Creature] {
    }
}

entity_interface! {
    Ocelot ("org.bukkit.entity.Ocelot") [Animals] {
        fn is_trusting() -> bool = "isTrusting"();
        fn set_trusting(trust: bool) -> () = "setTrusting"("boolean");
        fn get_cat_type() -> OcelotType = "getCatType"();
        fn set_cat_type(type_: OcelotType) -> () = "setCatType"("Type");
    }
}

entity_interface! {
    OminousItemSpawner ("org.bukkit.entity.OminousItemSpawner") [Entity] {
        fn get_item() -> foreign::ItemStack = "getItem"();
        fn set_item(item: Option<foreign::ItemStack>) -> () = "setItem"("ItemStack");
        fn get_spawn_item_after_ticks() -> i64 = "getSpawnItemAfterTicks"();
        fn set_spawn_item_after_ticks(ticks: i64) -> () = "setSpawnItemAfterTicks"("long");
    }
}

entity_interface! {
    Painting ("org.bukkit.entity.Painting") [Hanging] {
        fn get_art() -> foreign::Art = "getArt"();
        fn set_art_with_art(art: foreign::Art) -> bool = "setArt"("Art");
        fn set_art_with_art_and_force(art: foreign::Art, force: bool) -> bool = "setArt"("Art", "boolean");
    }
}

entity_interface! {
    Panda ("org.bukkit.entity.Panda") [Animals Sittable] {
        fn get_main_gene() -> PandaGene = "getMainGene"();
        fn set_main_gene(gene: PandaGene) -> () = "setMainGene"("Gene");
        fn get_hidden_gene() -> PandaGene = "getHiddenGene"();
        fn set_hidden_gene(gene: PandaGene) -> () = "setHiddenGene"("Gene");
        fn is_rolling() -> bool = "isRolling"();
        fn set_rolling(flag: bool) -> () = "setRolling"("boolean");
        fn is_sneezing() -> bool = "isSneezing"();
        fn set_sneezing(flag: bool) -> () = "setSneezing"("boolean");
        fn is_on_back() -> bool = "isOnBack"();
        fn set_on_back(flag: bool) -> () = "setOnBack"("boolean");
        fn is_eating() -> bool = "isEating"();
        fn set_eating(flag: bool) -> () = "setEating"("boolean");
        fn is_scared() -> bool = "isScared"();
        fn get_unhappy_ticks() -> i32 = "getUnhappyTicks"();
        fn set_sneeze_ticks(ticks: i32) -> () = "setSneezeTicks"("int");
        fn get_sneeze_ticks() -> i32 = "getSneezeTicks"();
        fn set_eating_ticks(ticks: i32) -> () = "setEatingTicks"("int");
        fn get_eating_ticks() -> i32 = "getEatingTicks"();
        fn set_unhappy_ticks(ticks: i32) -> () = "setUnhappyTicks"("int");
        fn set_is_on_back(on_back: bool) -> () = "setIsOnBack"("boolean");
        fn set_is_sitting(sitting: bool) -> () = "setIsSitting"("boolean");
        fn get_combined_gene() -> PandaGene = "getCombinedGene"();
    }
}

entity_interface! {
    Parched ("org.bukkit.entity.Parched") [AbstractSkeleton] {
    }
}

entity_interface! {
    Parrot ("org.bukkit.entity.Parrot") [Tameable Sittable] {
        fn get_variant() -> ParrotVariant = "getVariant"();
        fn set_variant(variant: ParrotVariant) -> () = "setVariant"("Variant");
        fn is_dancing() -> bool = "isDancing"();
    }
}

entity_interface! {
    Phantom ("org.bukkit.entity.Phantom") [Flying Enemy] {
        fn get_size() -> i32 = "getSize"();
        fn set_size(size: i32) -> () = "setSize"("int");
        fn get_spawning_entity() -> Option<Uuid> = "getSpawningEntity"();
        fn should_burn_in_day() -> bool = "shouldBurnInDay"();
        fn set_should_burn_in_day(should_burn_in_day: bool) -> () = "setShouldBurnInDay"("boolean");
        fn get_anchor_location() -> Option<Location> = "getAnchorLocation"();
        fn set_anchor_location(location: Option<Location>) -> () = "setAnchorLocation"("Location");
    }
}

entity_interface! {
    Pig ("org.bukkit.entity.Pig") [Steerable Vehicle] {
        fn get_variant() -> PigVariant = "getVariant"();
        fn set_variant(variant: PigVariant) -> () = "setVariant"("Variant");
        fn get_sound_variant() -> PigSoundVariant = "getSoundVariant"();
        fn set_sound_variant(variant: PigSoundVariant) -> () = "setSoundVariant"("SoundVariant");
    }
}

entity_interface! {
    PigZombie ("org.bukkit.entity.PigZombie") [Zombie] {
        fn get_anger() -> i32 = "getAnger"();
        fn set_anger(level: i32) -> () = "setAnger"("int");
        fn set_angry(angry: bool) -> () = "setAngry"("boolean");
        fn is_angry() -> bool = "isAngry"();
        fn is_converting_pig_zombie() -> bool = "isConverting"();
        fn get_conversion_time_pig_zombie() -> i32 = "getConversionTime"();
        fn set_conversion_time_pig_zombie_with_time(time: i32) -> () = "setConversionTime"("int");
    }
}

entity_interface! {
    Piglin ("org.bukkit.entity.Piglin") [PiglinAbstract InventoryHolder RangedEntity] {
        fn is_able_to_hunt() -> bool = "isAbleToHunt"();
        fn set_is_able_to_hunt(flag: bool) -> () = "setIsAbleToHunt"("boolean");
        fn add_barter_material(material: foreign::Material) -> bool = "addBarterMaterial"("Material");
        fn remove_barter_material(material: foreign::Material) -> bool = "removeBarterMaterial"("Material");
        fn add_material_of_interest(material: foreign::Material) -> bool = "addMaterialOfInterest"("Material");
        fn remove_material_of_interest(material: foreign::Material) -> bool = "removeMaterialOfInterest"("Material");
        fn get_interest_list() -> HashSet<foreign::Material> = "getInterestList"();
        fn get_barter_list() -> HashSet<foreign::Material> = "getBarterList"();
        fn set_charging_crossbow(charging_crossbow: bool) -> () = "setChargingCrossbow"("boolean");
        fn is_charging_crossbow() -> bool = "isChargingCrossbow"();
        fn set_dancing_with_boolean(dancing: bool) -> () = "setDancing"("boolean");
        fn set_dancing_with_long(duration: i64) -> () = "setDancing"("long");
        fn is_dancing() -> bool = "isDancing"();
    }
}

entity_interface! {
    PiglinAbstract ("org.bukkit.entity.PiglinAbstract") [Monster Ageable] {
        fn is_immune_to_zombification() -> bool = "isImmuneToZombification"();
        fn set_immune_to_zombification(flag: bool) -> () = "setImmuneToZombification"("boolean");
        fn get_conversion_time() -> i32 = "getConversionTime"();
        fn set_conversion_time(time: i32) -> () = "setConversionTime"("int");
        fn is_converting() -> bool = "isConverting"();
        fn is_baby() -> bool = "isBaby"();
        fn set_baby_with_baby(baby: bool) -> () = "setBaby"("boolean");
    }
}

entity_interface! {
    PiglinBrute ("org.bukkit.entity.PiglinBrute") [PiglinAbstract] {
    }
}

entity_interface! {
    Pillager ("org.bukkit.entity.Pillager") [Illager InventoryHolder RangedEntity] {
    }
}

entity_interface! {
    Player ("org.bukkit.entity.Player") [HumanEntity Conversable OfflinePlayer PluginMessageRecipient Identified BossBarViewer NetworkClient ObjectContentsLike] {
        fn identity() -> foreign::Identity = "identity"();
        fn active_boss_bars() -> Vec<foreign::AdventureBossBar> = "activeBossBars"();
        fn display_name() -> foreign::Component = "displayName"();
        fn display_name_with_display_name(display_name: Option<foreign::Component>) -> () = "displayName"("net.kyori.adventure.text.Component");
        fn get_name_player() -> String = "getName"();
        fn get_display_name() -> String = "getDisplayName"();
        fn set_display_name(name: Option<String>) -> () = "setDisplayName"("String");
        fn player_list_name_with_name(name: Option<foreign::Component>) -> () = "playerListName"("net.kyori.adventure.text.Component");
        fn player_list_name() -> foreign::Component = "playerListName"();
        fn player_list_header() -> Option<foreign::Component> = "playerListHeader"();
        fn player_list_footer() -> Option<foreign::Component> = "playerListFooter"();
        fn get_player_list_name() -> String = "getPlayerListName"();
        fn set_player_list_name(name: Option<String>) -> () = "setPlayerListName"("String");
        fn get_player_list_order() -> i32 = "getPlayerListOrder"();
        fn set_player_list_order(order: i32) -> () = "setPlayerListOrder"("int");
        fn get_player_list_header() -> Option<String> = "getPlayerListHeader"();
        fn get_player_list_footer() -> Option<String> = "getPlayerListFooter"();
        fn set_player_list_header(header: Option<String>) -> () = "setPlayerListHeader"("String");
        fn set_player_list_footer(footer: Option<String>) -> () = "setPlayerListFooter"("String");
        fn set_player_list_header_footer_with_header_and_footer(header: Option<String>, footer: Option<String>) -> () = "setPlayerListHeaderFooter"("String", "String");
        fn set_compass_target(loc: Location) -> () = "setCompassTarget"("Location");
        fn get_compass_target() -> Location = "getCompassTarget"();
        fn get_socket_address() -> Option<foreign::SocketAddress> = "getSocketAddress"();
        fn get_address() -> Option<foreign::InetSocketAddress> = "getAddress"();
        fn get_ha_proxy_address() -> Option<foreign::InetSocketAddress> = "getHAProxyAddress"();
        fn is_transferred() -> bool = "isTransferred"();
        fn retrieve_cookie(key: NamespacedKey) -> ApiFuture<Option<Vec<i8>>> = "retrieveCookie"("NamespacedKey");
        fn store_cookie(key: NamespacedKey, value: Vec<i8>) -> () = "storeCookie"("NamespacedKey", "byte[]");
        fn transfer(host: String, port: i32) -> () = "transfer"("String", "int");
        fn send_raw_message(message: String) -> () = "sendRawMessage"("String");
        fn kick_player(message: Option<String>) -> () = "kickPlayer"("String");
        fn kick() -> () = "kick"();
        fn kick_with_message(message: Option<foreign::Component>) -> () = "kick"("net.kyori.adventure.text.Component");
        fn kick_with_message_and_cause(message: Option<foreign::Component>, cause: foreign::PlayerKickCause) -> () = "kick"("net.kyori.adventure.text.Component", "org.bukkit.event.player.PlayerKickEvent.Cause");
        fn ban_with_reason_and_expires_and_source_and_kick_player(reason: Option<String>, expires: Option<foreign::Date>, source: Option<String>, kick_player: bool) -> Option<foreign::BanEntry<foreign::PaperPlayerProfile>> = "ban"("String", "Date", "String", "boolean");
        fn ban_with_reason_and_expires_and_source_and_kick_player_string_instant_string_boolean(reason: Option<String>, expires: Option<foreign::Instant>, source: Option<String>, kick_player: bool) -> Option<foreign::BanEntry<foreign::PaperPlayerProfile>> = "ban"("String", "Instant", "String", "boolean");
        fn ban_with_reason_and_duration_and_source_and_kick_player(reason: Option<String>, duration: Option<foreign::Duration>, source: Option<String>, kick_player: bool) -> Option<foreign::BanEntry<foreign::PaperPlayerProfile>> = "ban"("String", "Duration", "String", "boolean");
        fn ban_ip_with_reason_and_expires_and_source_and_kick_player(reason: Option<String>, expires: Option<foreign::Date>, source: Option<String>, kick_player: bool) -> Option<foreign::BanEntry<foreign::InetAddress>> = "banIp"("String", "Date", "String", "boolean");
        fn ban_ip_with_reason_and_expires_and_source_and_kick_player_string_instant_string_boolean(reason: Option<String>, expires: Option<foreign::Instant>, source: Option<String>, kick_player: bool) -> Option<foreign::BanEntry<foreign::InetAddress>> = "banIp"("String", "Instant", "String", "boolean");
        fn ban_ip_with_reason_and_duration_and_source_and_kick_player(reason: Option<String>, duration: Option<foreign::Duration>, source: Option<String>, kick_player: bool) -> Option<foreign::BanEntry<foreign::InetAddress>> = "banIp"("String", "Duration", "String", "boolean");
        fn chat(msg: String) -> () = "chat"("String");
        fn perform_command(command: String) -> bool = "performCommand"("String");
        fn is_on_ground_player() -> bool = "isOnGround"();
        fn is_sneaking_player() -> bool = "isSneaking"();
        fn set_sneaking_player_with_sneak(sneak: bool) -> () = "setSneaking"("boolean");
        fn is_sprinting() -> bool = "isSprinting"();
        fn set_sprinting(sprinting: bool) -> () = "setSprinting"("boolean");
        fn save_data() -> () = "saveData"();
        fn load_data() -> () = "loadData"();
        fn set_sleeping_ignored(is_sleeping: bool) -> () = "setSleepingIgnored"("boolean");
        fn is_sleeping_ignored() -> bool = "isSleepingIgnored"();
        fn get_respawn_location() -> Option<Location> = "getRespawnLocation"();
        fn set_bed_spawn_location_with_location(location: Option<Location>) -> () = "setBedSpawnLocation"("Location");
        fn set_respawn_location_with_location(location: Option<Location>) -> () = "setRespawnLocation"("Location");
        fn set_bed_spawn_location_with_location_and_force(location: Option<Location>, force: bool) -> () = "setBedSpawnLocation"("Location", "boolean");
        fn set_respawn_location_with_location_and_force(location: Option<Location>, force: bool) -> () = "setRespawnLocation"("Location", "boolean");
        fn get_ender_pearls() -> Vec<ObjectRef<dyn EnderPearl>> = "getEnderPearls"();
        fn get_current_input() -> foreign::Input = "getCurrentInput"();
        fn play_note_with_loc_and_instrument_and_note(loc: Location, instrument: i8, note: i8) -> () = "playNote"("Location", "byte", "byte");
        fn play_note_with_loc_and_instrument_and_note_location_instrument_note(loc: Location, instrument: foreign::Instrument, note: foreign::Note) -> () = "playNote"("Location", "Instrument", "Note");
        fn play_sound_with_location_and_sound_and_volume_and_pitch(location: Location, sound: foreign::Sound, volume: f32, pitch: f32) -> () = "playSound"("Location", "Sound", "float", "float");
        fn play_sound_with_location_and_sound_and_volume_and_pitch_location_string_float_float(location: Location, sound: String, volume: f32, pitch: f32) -> () = "playSound"("Location", "String", "float", "float");
        fn play_sound_with_location_and_sound_and_category_and_volume_and_pitch(location: Location, sound: foreign::Sound, category: foreign::SoundCategory, volume: f32, pitch: f32) -> () = "playSound"("Location", "Sound", "SoundCategory", "float", "float");
        fn play_sound_with_location_and_sound_and_category_and_volume_and_pitch_location_string_sound_category_float_float(location: Location, sound: String, category: foreign::SoundCategory, volume: f32, pitch: f32) -> () = "playSound"("Location", "String", "SoundCategory", "float", "float");
        fn play_sound_with_location_and_sound_and_category_and_volume_and_pitch_and_seed(location: Location, sound: foreign::Sound, category: foreign::SoundCategory, volume: f32, pitch: f32, seed: i64) -> () = "playSound"("Location", "Sound", "SoundCategory", "float", "float", "long");
        fn play_sound_with_location_and_sound_and_category_and_volume_and_pitch_and_seed_location_string_sound_category_float_float_long(location: Location, sound: String, category: foreign::SoundCategory, volume: f32, pitch: f32, seed: i64) -> () = "playSound"("Location", "String", "SoundCategory", "float", "float", "long");
        fn play_sound_with_entity_and_sound_and_volume_and_pitch(entity: ObjectRef<dyn Entity>, sound: foreign::Sound, volume: f32, pitch: f32) -> () = "playSound"("Entity", "Sound", "float", "float");
        fn play_sound_with_entity_and_sound_and_volume_and_pitch_entity_string_float_float(entity: ObjectRef<dyn Entity>, sound: String, volume: f32, pitch: f32) -> () = "playSound"("Entity", "String", "float", "float");
        fn play_sound_with_entity_and_sound_and_category_and_volume_and_pitch(entity: ObjectRef<dyn Entity>, sound: foreign::Sound, category: foreign::SoundCategory, volume: f32, pitch: f32) -> () = "playSound"("Entity", "Sound", "SoundCategory", "float", "float");
        fn play_sound_with_entity_and_sound_and_category_and_volume_and_pitch_entity_string_sound_category_float_float(entity: ObjectRef<dyn Entity>, sound: String, category: foreign::SoundCategory, volume: f32, pitch: f32) -> () = "playSound"("Entity", "String", "SoundCategory", "float", "float");
        fn play_sound_with_entity_and_sound_and_category_and_volume_and_pitch_and_seed(entity: ObjectRef<dyn Entity>, sound: foreign::Sound, category: foreign::SoundCategory, volume: f32, pitch: f32, seed: i64) -> () = "playSound"("Entity", "Sound", "SoundCategory", "float", "float", "long");
        fn play_sound_with_entity_and_sound_and_category_and_volume_and_pitch_and_seed_entity_string_sound_category_float_float_long(entity: ObjectRef<dyn Entity>, sound: String, category: foreign::SoundCategory, volume: f32, pitch: f32, seed: i64) -> () = "playSound"("Entity", "String", "SoundCategory", "float", "float", "long");
        fn play_sound_with_sound_and_pos(sound: foreign::AdventureSound, pos: foreign::Position) -> () = "playSound"("net.kyori.adventure.sound.Sound", "Position");
        fn stop_sound_with_sound(sound: foreign::Sound) -> () = "stopSound"("Sound");
        fn stop_sound_with_string(sound: String) -> () = "stopSound"("String");
        fn stop_sound_with_sound_and_category(sound: foreign::Sound, category: Option<foreign::SoundCategory>) -> () = "stopSound"("Sound", "SoundCategory");
        fn stop_sound_with_sound_and_category_string_sound_category(sound: String, category: Option<foreign::SoundCategory>) -> () = "stopSound"("String", "SoundCategory");
        fn stop_sound_with_sound_category(category: foreign::SoundCategory) -> () = "stopSound"("SoundCategory");
        fn stop_all_sounds() -> () = "stopAllSounds"();
        fn play_effect_with_loc_and_effect_and_data(loc: Location, effect: foreign::Effect, data: i32) -> () = "playEffect"("Location", "Effect", "int");
        fn play_effect_with_loc_and_effect_and_data_location_effect_t<T: 'static>(loc: Location, effect: foreign::Effect, data: Option<T>) -> () = "playEffect"("Location", "Effect", "T");
        fn break_block(block: foreign::Block) -> bool = "breakBlock"("Block");
        fn send_block_change_with_loc_and_material_and_data(loc: Location, material: foreign::Material, data: i8) -> () = "sendBlockChange"("Location", "Material", "byte");
        fn send_block_change_with_loc_and_block(loc: Location, block: foreign::BlockData) -> () = "sendBlockChange"("Location", "BlockData");
        fn send_block_changes_with_blocks(blocks: Vec<foreign::BlockState>) -> () = "sendBlockChanges"("Collection<BlockState>");
        fn send_block_changes_with_blocks_and_suppress_light_updates(blocks: Vec<foreign::BlockState>, suppress_light_updates: bool) -> () = "sendBlockChanges"("Collection<BlockState>", "boolean");
        fn send_block_damage_with_loc_and_progress(loc: Location, progress: f32) -> () = "sendBlockDamage"("Location", "float");
        fn send_multi_block_change_with_block_changes(block_changes: HashMap<foreign::Position, foreign::BlockData>) -> () = "sendMultiBlockChange"("Map<? extends io.papermc.paper.math.Position, BlockData>");
        fn send_multi_block_change_with_block_changes_and_suppress_light_updates(block_changes: HashMap<foreign::Position, foreign::BlockData>, suppress_light_updates: bool) -> () = "sendMultiBlockChange"("Map<? extends io.papermc.paper.math.Position, BlockData>", "boolean");
        fn send_block_damage_with_loc_and_progress_and_source(loc: Location, progress: f32, source: ObjectRef<dyn Entity>) -> () = "sendBlockDamage"("Location", "float", "Entity");
        fn send_block_damage_with_loc_and_progress_and_source_id(loc: Location, progress: f32, source_id: i32) -> () = "sendBlockDamage"("Location", "float", "int");
        fn send_equipment_change_with_entity_and_slot_and_item(entity: ObjectRef<dyn LivingEntity>, slot: foreign::EquipmentSlot, item: Option<foreign::ItemStack>) -> () = "sendEquipmentChange"("LivingEntity", "EquipmentSlot", "ItemStack");
        fn send_equipment_change_with_entity_and_items(entity: ObjectRef<dyn LivingEntity>, items: HashMap<foreign::EquipmentSlot, Option<foreign::ItemStack>>) -> () = "sendEquipmentChange"("LivingEntity", "Map<EquipmentSlot, ItemStack>");
        fn send_sign_change_with_loc_and_lines(loc: Location, lines: Option<Vec<foreign::Component>>) -> () = "sendSignChange"("Location", "java.util.List<? extends net.kyori.adventure.text.Component>");
        fn send_sign_change_with_loc_and_lines_and_color(loc: Location, lines: Option<Vec<foreign::Component>>, color: foreign::DyeColor) -> () = "sendSignChange"("Location", "java.util.List<? extends net.kyori.adventure.text.Component>", "DyeColor");
        fn send_sign_change_with_loc_and_lines_and_has_glowing_text(loc: Location, lines: Option<Vec<foreign::Component>>, has_glowing_text: bool) -> () = "sendSignChange"("Location", "java.util.List<? extends net.kyori.adventure.text.Component>", "boolean");
        fn send_sign_change_with_loc_and_lines_and_color_and_has_glowing_text(loc: Location, lines: Option<Vec<foreign::Component>>, color: foreign::DyeColor, has_glowing_text: bool) -> () = "sendSignChange"("Location", "java.util.List<? extends net.kyori.adventure.text.Component>", "DyeColor", "boolean");
        fn send_sign_change_with_loc_and_lines_location_string_array(loc: Location, lines: Option<Vec<String>>) -> () = "sendSignChange"("Location", "String []");
        fn send_sign_change_with_loc_and_lines_and_color_location_string_array_dye_color(loc: Location, lines: Option<Vec<String>>, color: foreign::DyeColor) -> () = "sendSignChange"("Location", "String []", "DyeColor");
        fn send_sign_change_with_loc_and_lines_and_color_and_has_glowing_text_location_string_array_dye_color_boolean(loc: Location, lines: Option<Vec<String>>, color: foreign::DyeColor, has_glowing_text: bool) -> () = "sendSignChange"("Location", "String []", "DyeColor", "boolean");
        fn send_block_update(loc: Location, tile_state: foreign::TileState) -> () = "sendBlockUpdate"("Location", "TileState");
        fn send_potion_effect_change(entity: ObjectRef<dyn LivingEntity>, effect: foreign::PotionEffect) -> () = "sendPotionEffectChange"("LivingEntity", "PotionEffect");
        fn send_potion_effect_change_remove(entity: ObjectRef<dyn LivingEntity>, type_: foreign::PotionEffectType) -> () = "sendPotionEffectChangeRemove"("LivingEntity", "PotionEffectType");
        fn send_map(map: foreign::MapView) -> () = "sendMap"("MapView");
        fn show_win_screen() -> () = "showWinScreen"();
        fn has_seen_win_screen() -> bool = "hasSeenWinScreen"();
        fn set_has_seen_win_screen(has_seen_win_screen: bool) -> () = "setHasSeenWinScreen"("boolean");
        fn ban_player_full_with_reason(reason: Option<String>) -> Option<foreign::BanEntry> = "banPlayerFull"("String");
        fn ban_player_full_with_reason_and_source(reason: Option<String>, source: Option<String>) -> Option<foreign::BanEntry> = "banPlayerFull"("String", "String");
        fn ban_player_full_with_reason_and_expires(reason: Option<String>, expires: Option<foreign::Date>) -> Option<foreign::BanEntry> = "banPlayerFull"("String", "java.util.Date");
        fn ban_player_full_with_reason_and_expires_and_source(reason: Option<String>, expires: Option<foreign::Date>, source: Option<String>) -> Option<foreign::BanEntry> = "banPlayerFull"("String", "java.util.Date", "String");
        fn ban_player_ip_with_reason_and_kick_player(reason: Option<String>, kick_player: bool) -> Option<foreign::BanEntry> = "banPlayerIP"("String", "boolean");
        fn ban_player_ip_with_reason_and_source_and_kick_player(reason: Option<String>, source: Option<String>, kick_player: bool) -> Option<foreign::BanEntry> = "banPlayerIP"("String", "String", "boolean");
        fn ban_player_ip_with_reason_and_expires_and_kick_player(reason: Option<String>, expires: Option<foreign::Date>, kick_player: bool) -> Option<foreign::BanEntry> = "banPlayerIP"("String", "java.util.Date", "boolean");
        fn ban_player_ip_with_reason(reason: Option<String>) -> Option<foreign::BanEntry> = "banPlayerIP"("String");
        fn ban_player_ip_with_reason_and_source(reason: Option<String>, source: Option<String>) -> Option<foreign::BanEntry> = "banPlayerIP"("String", "String");
        fn ban_player_ip_with_reason_and_expires(reason: Option<String>, expires: Option<foreign::Date>) -> Option<foreign::BanEntry> = "banPlayerIP"("String", "java.util.Date");
        fn ban_player_ip_with_reason_and_expires_and_source(reason: Option<String>, expires: Option<foreign::Date>, source: Option<String>) -> Option<foreign::BanEntry> = "banPlayerIP"("String", "java.util.Date", "String");
        fn ban_player_ip_with_reason_and_expires_and_source_and_kick_player(reason: Option<String>, expires: Option<foreign::Date>, source: Option<String>, kick_player: bool) -> Option<foreign::BanEntry> = "banPlayerIP"("String", "java.util.Date", "String", "boolean");
        fn send_action_bar_with_string(message: String) -> () = "sendActionBar"("String");
        fn send_action_bar_with_alternate_char_and_message(alternate_char: char, message: String) -> () = "sendActionBar"("char", "String");
        fn send_action_bar_with_base_component_array(message: Vec<foreign::BaseComponent>) -> () = "sendActionBar"("net.md_5.bungee.api.chat.BaseComponent[]");
        fn send_message_with_base_component(component: foreign::BaseComponent) -> () = "sendMessage"("net.md_5.bungee.api.chat.BaseComponent");
        fn send_message_with_base_component_array(components: Vec<foreign::BaseComponent>) -> () = "sendMessage"("net.md_5.bungee.api.chat.BaseComponent[]");
        fn send_message_with_position_and_components(position: foreign::ChatMessageType, components: Vec<foreign::BaseComponent>) -> () = "sendMessage"("net.md_5.bungee.api.ChatMessageType", "net.md_5.bungee.api.chat.BaseComponent[]");
        fn set_player_list_header_footer_with_header_and_footer_base_component_array_base_component_array(header: Option<Vec<foreign::BaseComponent>>, footer: Option<Vec<foreign::BaseComponent>>) -> () = "setPlayerListHeaderFooter"("net.md_5.bungee.api.chat.BaseComponent []", "net.md_5.bungee.api.chat.BaseComponent []");
        fn set_player_list_header_footer_with_header_and_footer_base_component_base_component(header: Option<foreign::BaseComponent>, footer: Option<foreign::BaseComponent>) -> () = "setPlayerListHeaderFooter"("net.md_5.bungee.api.chat.BaseComponent", "net.md_5.bungee.api.chat.BaseComponent");
        fn set_title_times(fade_in_ticks: i32, stay_ticks: i32, fade_out_ticks: i32) -> () = "setTitleTimes"("int", "int", "int");
        fn set_subtitle_with_base_component_array(subtitle: Vec<foreign::BaseComponent>) -> () = "setSubtitle"("net.md_5.bungee.api.chat.BaseComponent[]");
        fn set_subtitle_with_base_component(subtitle: foreign::BaseComponent) -> () = "setSubtitle"("net.md_5.bungee.api.chat.BaseComponent");
        fn show_title_with_base_component_array(title: Vec<Option<foreign::BaseComponent>>) -> () = "showTitle"("net.md_5.bungee.api.chat.BaseComponent[]");
        fn show_title_with_base_component(title: Option<foreign::BaseComponent>) -> () = "showTitle"("net.md_5.bungee.api.chat.BaseComponent");
        fn show_title_with_title_and_subtitle_and_fade_in_ticks_and_stay_ticks_and_fade_out_ticks(title: Vec<Option<foreign::BaseComponent>>, subtitle: Vec<Option<foreign::BaseComponent>>, fade_in_ticks: i32, stay_ticks: i32, fade_out_ticks: i32) -> () = "showTitle"("net.md_5.bungee.api.chat.BaseComponent[]", "net.md_5.bungee.api.chat.BaseComponent[]", "int", "int", "int");
        fn show_title_with_title_and_subtitle_and_fade_in_ticks_and_stay_ticks_and_fade_out_ticks_base_component_base_component_int_int_int(title: Option<foreign::BaseComponent>, subtitle: Option<foreign::BaseComponent>, fade_in_ticks: i32, stay_ticks: i32, fade_out_ticks: i32) -> () = "showTitle"("net.md_5.bungee.api.chat.BaseComponent", "net.md_5.bungee.api.chat.BaseComponent", "int", "int", "int");
        fn send_title_with_title(title: foreign::Title) -> () = "sendTitle"("com.destroystokyo.paper.Title");
        fn update_title(title: foreign::Title) -> () = "updateTitle"("com.destroystokyo.paper.Title");
        fn hide_title() -> () = "hideTitle"();
        fn send_hurt_animation(yaw: f32) -> () = "sendHurtAnimation"("float");
        fn send_links(links: foreign::ServerLinks) -> () = "sendLinks"("ServerLinks");
        fn add_custom_chat_completions(completions: Vec<String>) -> () = "addCustomChatCompletions"("Collection<String>");
        fn remove_custom_chat_completions(completions: Vec<String>) -> () = "removeCustomChatCompletions"("Collection<String>");
        fn set_custom_chat_completions(completions: Vec<String>) -> () = "setCustomChatCompletions"("Collection<String>");
        fn update_inventory() -> () = "updateInventory"();
        fn get_previous_game_mode() -> Option<foreign::GameMode> = "getPreviousGameMode"();
        fn set_player_time(time: i64, tick_time: bool) -> () = "setPlayerTime"("long", "boolean");
        fn get_player_time() -> i64 = "getPlayerTime"();
        fn get_player_time_offset() -> i64 = "getPlayerTimeOffset"();
        fn is_player_time_relative() -> bool = "isPlayerTimeRelative"();
        fn reset_player_time() -> () = "resetPlayerTime"();
        fn set_player_weather(type_: foreign::WeatherType) -> () = "setPlayerWeather"("WeatherType");
        fn get_player_weather() -> Option<foreign::WeatherType> = "getPlayerWeather"();
        fn reset_player_weather() -> () = "resetPlayerWeather"();
        fn give_exp_with_amount(amount: i32) -> () = "giveExp"("int");
        fn get_exp_cooldown() -> i32 = "getExpCooldown"();
        fn set_exp_cooldown(ticks: i32) -> () = "setExpCooldown"("int");
        fn give_exp_with_amount_and_apply_mending(amount: i32, apply_mending: bool) -> () = "giveExp"("int", "boolean");
        fn apply_mending(amount: i32) -> i32 = "applyMending"("int");
        fn give_exp_levels(amount: i32) -> () = "giveExpLevels"("int");
        fn get_exp() -> f32 = "getExp"();
        fn set_exp(exp: f32) -> () = "setExp"("float");
        fn get_level() -> i32 = "getLevel"();
        fn set_level(level: i32) -> () = "setLevel"("int");
        fn get_total_experience() -> i32 = "getTotalExperience"();
        fn set_total_experience(exp: i32) -> () = "setTotalExperience"("int");
        fn calculate_total_experience_points() -> i32 = "calculateTotalExperiencePoints"();
        fn set_experience_level_and_progress(total_experience: i32) -> () = "setExperienceLevelAndProgress"("int");
        fn get_experience_points_needed_for_next_level() -> i32 = "getExperiencePointsNeededForNextLevel"();
        fn send_experience_change_with_progress(progress: f32) -> () = "sendExperienceChange"("float");
        fn send_experience_change_with_progress_and_level(progress: f32, level: i32) -> () = "sendExperienceChange"("float", "int");
        fn get_allow_flight() -> bool = "getAllowFlight"();
        fn set_allow_flight(flight: bool) -> () = "setAllowFlight"("boolean");
        fn set_flying_fall_damage(flying_fall_damage: foreign::TriState) -> () = "setFlyingFallDamage"("net.kyori.adventure.util.TriState");
        fn has_flying_fall_damage() -> foreign::TriState = "hasFlyingFallDamage"();
        fn reset_flying_ticks() -> () = "resetFlyingTicks"();
        fn hide_player_with_player(player: ObjectRef<dyn Player>) -> () = "hidePlayer"("Player");
        fn hide_player_with_plugin_and_player(plugin: foreign::Plugin, player: ObjectRef<dyn Player>) -> () = "hidePlayer"("Plugin", "Player");
        fn show_player_with_player(player: ObjectRef<dyn Player>) -> () = "showPlayer"("Player");
        fn show_player_with_plugin_and_player(plugin: foreign::Plugin, player: ObjectRef<dyn Player>) -> () = "showPlayer"("Plugin", "Player");
        fn can_see_with_player(player: ObjectRef<dyn Player>) -> bool = "canSee"("Player");
        fn hide_entity(plugin: foreign::Plugin, entity: ObjectRef<dyn Entity>) -> () = "hideEntity"("Plugin", "Entity");
        fn show_entity(plugin: foreign::Plugin, entity: ObjectRef<dyn Entity>) -> () = "showEntity"("Plugin", "Entity");
        fn can_see_with_entity(entity: ObjectRef<dyn Entity>) -> bool = "canSee"("Entity");
        fn is_listed(other: ObjectRef<dyn Player>) -> bool = "isListed"("Player");
        fn unlist_player(other: ObjectRef<dyn Player>) -> bool = "unlistPlayer"("Player");
        fn list_player(other: ObjectRef<dyn Player>) -> bool = "listPlayer"("Player");
        fn is_flying() -> bool = "isFlying"();
        fn set_flying(value: bool) -> () = "setFlying"("boolean");
        fn set_fly_speed(value: f32) -> () = "setFlySpeed"("float");
        fn set_walk_speed(value: f32) -> () = "setWalkSpeed"("float");
        fn get_fly_speed() -> f32 = "getFlySpeed"();
        fn get_walk_speed() -> f32 = "getWalkSpeed"();
        fn set_texture_pack(url: String) -> () = "setTexturePack"("String");
        fn set_resource_pack_with_url(url: String) -> () = "setResourcePack"("String");
        fn set_resource_pack_with_url_and_hash(url: String, hash: Option<Vec<i8>>) -> () = "setResourcePack"("String", "byte []");
        fn set_resource_pack_with_url_and_hash_and_prompt(url: String, hash: Option<Vec<i8>>, prompt: Option<String>) -> () = "setResourcePack"("String", "byte []", "String");
        fn set_resource_pack_with_url_and_hash_and_prompt_string_byte_array_component(url: String, hash: Option<Vec<i8>>, prompt: Option<foreign::Component>) -> () = "setResourcePack"("String", "byte []", "net.kyori.adventure.text.Component");
        fn set_resource_pack_with_url_and_hash_and_force(url: String, hash: Option<Vec<i8>>, force: bool) -> () = "setResourcePack"("String", "byte []", "boolean");
        fn set_resource_pack_with_url_and_hash_and_prompt_and_force(url: String, hash: Option<Vec<i8>>, prompt: Option<String>, force: bool) -> () = "setResourcePack"("String", "byte []", "String", "boolean");
        fn set_resource_pack_with_url_and_hash_and_prompt_and_force_string_byte_array_component_boolean(url: String, hash: Option<Vec<i8>>, prompt: Option<foreign::Component>, force: bool) -> () = "setResourcePack"("String", "byte []", "net.kyori.adventure.text.Component", "boolean");
        fn set_resource_pack_with_id_and_url_and_hash_and_prompt_and_force(id: Uuid, url: String, hash: Option<Vec<i8>>, prompt: Option<String>, force: bool) -> () = "setResourcePack"("UUID", "String", "byte []", "String", "boolean");
        fn set_resource_pack_with_uuid_and_url_and_hash_and_prompt_and_force(uuid: Uuid, url: String, hash: Option<Vec<i8>>, prompt: Option<foreign::Component>, force: bool) -> () = "setResourcePack"("UUID", "String", "byte []", "net.kyori.adventure.text.Component", "boolean");
        fn set_resource_pack_with_url_and_hash_string_string(url: String, hash: String) -> () = "setResourcePack"("String", "String");
        fn set_resource_pack_with_url_and_hash_and_required(url: String, hash: String, required: bool) -> () = "setResourcePack"("String", "String", "boolean");
        fn set_resource_pack_with_url_and_hash_and_required_and_resource_pack_prompt(url: String, hash: String, required: bool, resource_pack_prompt: Option<foreign::Component>) -> () = "setResourcePack"("String", "String", "boolean", "net.kyori.adventure.text.Component");
        fn set_resource_pack_with_uuid_and_url_and_hash_and_resource_pack_prompt_and_required(uuid: Uuid, url: String, hash: String, resource_pack_prompt: Option<foreign::Component>, required: bool) -> () = "setResourcePack"("UUID", "String", "String", "net.kyori.adventure.text.Component", "boolean");
        fn get_resource_pack_status() -> Option<foreign::ResourcePackStatus> = "getResourcePackStatus"();
        fn get_resource_pack_hash() -> Option<String> = "getResourcePackHash"();
        fn has_resource_pack() -> bool = "hasResourcePack"();
        fn add_resource_pack(id: Uuid, url: String, hash: Option<Vec<i8>>, prompt: Option<String>, force: bool) -> () = "addResourcePack"("UUID", "String", "byte []", "String", "boolean");
        fn remove_resource_pack(id: Uuid) -> () = "removeResourcePack"("UUID");
        fn remove_resource_packs() -> () = "removeResourcePacks"();
        fn get_scoreboard() -> foreign::Scoreboard = "getScoreboard"();
        fn set_scoreboard(scoreboard: foreign::Scoreboard) -> () = "setScoreboard"("Scoreboard");
        fn get_world_border() -> Option<foreign::WorldBorder> = "getWorldBorder"();
        fn set_world_border(border: Option<foreign::WorldBorder>) -> () = "setWorldBorder"("WorldBorder");
        fn send_health_update_with_health_and_food_level_and_saturation(health: f64, food_level: i32, saturation: f32) -> () = "sendHealthUpdate"("double", "int", "float");
        fn send_health_update() -> () = "sendHealthUpdate"();
        fn is_health_scaled() -> bool = "isHealthScaled"();
        fn set_health_scaled(scale: bool) -> () = "setHealthScaled"("boolean");
        fn set_health_scale(scale: f64) -> () = "setHealthScale"("double");
        fn get_health_scale() -> f64 = "getHealthScale"();
        fn get_spectator_target() -> Option<ObjectRef<dyn Entity>> = "getSpectatorTarget"();
        fn set_spectator_target(entity: Option<ObjectRef<dyn Entity>>) -> () = "setSpectatorTarget"("Entity");
        fn send_title_with_title_and_subtitle(title: Option<String>, subtitle: Option<String>) -> () = "sendTitle"("String", "String");
        fn send_title_with_title_and_subtitle_and_fade_in_and_stay_and_fade_out(title: Option<String>, subtitle: Option<String>, fade_in: i32, stay: i32, fade_out: i32) -> () = "sendTitle"("String", "String", "int", "int", "int");
        fn reset_title() -> () = "resetTitle"();
        fn spawn_particle_with_particle_and_location_and_count(particle: foreign::Particle, location: Location, count: i32) -> () = "spawnParticle"("Particle", "Location", "int");
        fn spawn_particle_with_particle_and_x_and_y_and_z_and_count(particle: foreign::Particle, x: f64, y: f64, z: f64, count: i32) -> () = "spawnParticle"("Particle", "double", "double", "double", "int");
        fn spawn_particle_with_particle_and_location_and_count_and_data<T: 'static>(particle: foreign::Particle, location: Location, count: i32, data: Option<T>) -> () = "spawnParticle"("Particle", "Location", "int", "T");
        fn spawn_particle_with_particle_and_x_and_y_and_z_and_count_and_data<T: 'static>(particle: foreign::Particle, x: f64, y: f64, z: f64, count: i32, data: Option<T>) -> () = "spawnParticle"("Particle", "double", "double", "double", "int", "T");
        fn spawn_particle_with_particle_and_location_and_count_and_offset_x_and_offset_y_and_offset_z(particle: foreign::Particle, location: Location, count: i32, offset_x: f64, offset_y: f64, offset_z: f64) -> () = "spawnParticle"("Particle", "Location", "int", "double", "double", "double");
        fn spawn_particle_with_particle_and_x_and_y_and_z_and_count_and_offset_x_and_offset_y_and_offset_z(particle: foreign::Particle, x: f64, y: f64, z: f64, count: i32, offset_x: f64, offset_y: f64, offset_z: f64) -> () = "spawnParticle"("Particle", "double", "double", "double", "int", "double", "double", "double");
        fn spawn_particle_with_particle_and_location_and_count_and_offset_x_and_offset_y_and_offset_z_and_data<T: 'static>(particle: foreign::Particle, location: Location, count: i32, offset_x: f64, offset_y: f64, offset_z: f64, data: Option<T>) -> () = "spawnParticle"("Particle", "Location", "int", "double", "double", "double", "T");
        fn spawn_particle_with_particle_and_x_and_y_and_z_and_count_and_offset_x_and_offset_y_and_offset_z_and_data<T: 'static>(particle: foreign::Particle, x: f64, y: f64, z: f64, count: i32, offset_x: f64, offset_y: f64, offset_z: f64, data: Option<T>) -> () = "spawnParticle"("Particle", "double", "double", "double", "int", "double", "double", "double", "T");
        fn spawn_particle_with_particle_and_location_and_count_and_offset_x_and_offset_y_and_offset_z_and_speed(particle: foreign::Particle, location: Location, count: i32, offset_x: f64, offset_y: f64, offset_z: f64, speed: f64) -> () = "spawnParticle"("Particle", "Location", "int", "double", "double", "double", "double");
        fn spawn_particle_with_particle_and_x_and_y_and_z_and_count_and_offset_x_and_offset_y_and_offset_z_and_speed(particle: foreign::Particle, x: f64, y: f64, z: f64, count: i32, offset_x: f64, offset_y: f64, offset_z: f64, speed: f64) -> () = "spawnParticle"("Particle", "double", "double", "double", "int", "double", "double", "double", "double");
        fn spawn_particle_with_particle_and_location_and_count_and_offset_x_and_offset_y_and_offset_z_and_speed_and_data<T: 'static>(particle: foreign::Particle, location: Location, count: i32, offset_x: f64, offset_y: f64, offset_z: f64, speed: f64, data: Option<T>) -> () = "spawnParticle"("Particle", "Location", "int", "double", "double", "double", "double", "T");
        fn spawn_particle_with_particle_and_x_and_y_and_z_and_count_and_offset_x_and_offset_y_and_offset_z_and_speed_and_data<T: 'static>(particle: foreign::Particle, x: f64, y: f64, z: f64, count: i32, offset_x: f64, offset_y: f64, offset_z: f64, speed: f64, data: Option<T>) -> () = "spawnParticle"("Particle", "double", "double", "double", "int", "double", "double", "double", "double", "T");
        fn spawn_particle_with_particle_and_location_and_count_and_offset_x_and_offset_y_and_offset_z_and_speed_and_data_and_force<T: 'static>(particle: foreign::Particle, location: Location, count: i32, offset_x: f64, offset_y: f64, offset_z: f64, speed: f64, data: Option<T>, force: bool) -> () = "spawnParticle"("Particle", "Location", "int", "double", "double", "double", "double", "T", "boolean");
        fn spawn_particle_with_particle_and_x_and_y_and_z_and_count_and_offset_x_and_offset_y_and_offset_z_and_speed_and_data_and_force<T: 'static>(particle: foreign::Particle, x: f64, y: f64, z: f64, count: i32, offset_x: f64, offset_y: f64, offset_z: f64, speed: f64, data: Option<T>, force: bool) -> () = "spawnParticle"("Particle", "double", "double", "double", "int", "double", "double", "double", "double", "T", "boolean");
        fn spawn_particle_with_particle_and_x_and_y_and_z_and_count_and_offset_x_and_offset_y_and_offset_z_and_speed_x_and_speed_y_and_speed_z_and_data_and_force_and_randomization_type<T: 'static>(particle: foreign::Particle, x: f64, y: f64, z: f64, count: i32, offset_x: f64, offset_y: f64, offset_z: f64, speed_x: f64, speed_y: f64, speed_z: f64, data: Option<T>, force: bool, randomization_type: foreign::RandomizationType) -> () = "spawnParticle"("Particle", "double", "double", "double", "int", "double", "double", "double", "double", "double", "double", "T", "boolean", "Particle.RandomizationType");
        fn get_advancement_progress(advancement: foreign::Advancement) -> foreign::AdvancementProgress = "getAdvancementProgress"("Advancement");
        fn get_client_view_distance() -> i32 = "getClientViewDistance"();
        fn locale() -> foreign::Locale = "locale"();
        fn get_ping() -> i32 = "getPing"();
        fn get_locale() -> String = "getLocale"();
        fn get_affects_spawning() -> bool = "getAffectsSpawning"();
        fn set_affects_spawning(affects: bool) -> () = "setAffectsSpawning"("boolean");
        fn get_view_distance() -> i32 = "getViewDistance"();
        fn set_view_distance(view_distance: i32) -> () = "setViewDistance"("int");
        fn get_simulation_distance() -> i32 = "getSimulationDistance"();
        fn set_simulation_distance(simulation_distance: i32) -> () = "setSimulationDistance"("int");
        fn get_no_tick_view_distance() -> i32 = "getNoTickViewDistance"();
        fn set_no_tick_view_distance(view_distance: i32) -> () = "setNoTickViewDistance"("int");
        fn get_send_view_distance() -> i32 = "getSendViewDistance"();
        fn set_send_view_distance(view_distance: i32) -> () = "setSendViewDistance"("int");
        fn update_commands() -> () = "updateCommands"();
        fn open_book(book: foreign::ItemStack) -> () = "openBook"("ItemStack");
        fn open_sign_with_sign(sign: foreign::Sign) -> () = "openSign"("Sign");
        fn open_sign_with_sign_and_side(sign: foreign::Sign, side: foreign::Side) -> () = "openSign"("Sign", "Side");
        fn open_virtual_sign(block: foreign::Position, side: foreign::Side) -> () = "openVirtualSign"("Position", "Side");
        fn show_demo_screen() -> () = "showDemoScreen"();
        fn is_allowing_server_listings() -> bool = "isAllowingServerListings"();
        fn as_hover_event_player_with_op(op: UnaryOperator<foreign::HoverShowEntity>) -> foreign::HoverEvent<foreign::HoverShowEntity> = "asHoverEvent"("java.util.function.UnaryOperator<net.kyori.adventure.text.event.HoverEvent.ShowEntity>");
        fn apply_skin_to_player_head_contents(builder: foreign::Builder) -> () = "applySkinToPlayerHeadContents"("PlayerHeadObjectContents.Builder");
        fn get_player_profile() -> foreign::PaperPlayerProfile = "getPlayerProfile"();
        fn set_player_profile(profile: foreign::PaperPlayerProfile) -> () = "setPlayerProfile"("com.destroystokyo.paper.profile.PlayerProfile");
        fn get_cooldown_period() -> f32 = "getCooldownPeriod"();
        fn get_cooled_attack_strength(adjust_ticks: f32) -> f32 = "getCooledAttackStrength"("float");
        fn reset_cooldown() -> () = "resetCooldown"();
        fn get_client_option<T: 'static>(option: foreign::ClientOption<T>) -> T = "getClientOption"("ClientOption<T>");
        fn boost_elytra(booster_item: foreign::ItemStack) -> Option<ObjectRef<dyn Firework>> = "boostElytra"("ItemStack");
        fn send_op_level(level: i8) -> () = "sendOpLevel"("byte");
        fn add_additional_chat_completions(completions: Vec<String>) -> () = "addAdditionalChatCompletions"("java.util.Collection<String>");
        fn remove_additional_chat_completions(completions: Vec<String>) -> () = "removeAdditionalChatCompletions"("java.util.Collection<String>");
        fn get_client_brand_name() -> Option<String> = "getClientBrandName"();
        fn set_rotation_player_with_yaw_and_pitch(yaw: f32, pitch: f32) -> () = "setRotation"("float", "float");
        fn set_rotation_player_with_yaw_and_pitch_angle_angle(yaw: foreign::Angle, pitch: foreign::Angle) -> () = "setRotation"("Angle", "Angle");
        fn look_at_with_entity_and_player_anchor_and_entity_anchor(entity: ObjectRef<dyn Entity>, player_anchor: foreign::LookAnchor, entity_anchor: foreign::LookAnchor) -> () = "lookAt"("org.bukkit.entity.Entity", "LookAnchor", "LookAnchor");
        fn show_elder_guardian() -> () = "showElderGuardian"();
        fn show_elder_guardian_with_silent(silent: bool) -> () = "showElderGuardian"("boolean");
        fn get_warden_warning_cooldown() -> i32 = "getWardenWarningCooldown"();
        fn set_warden_warning_cooldown(cooldown: i32) -> () = "setWardenWarningCooldown"("int");
        fn get_warden_time_since_last_warning() -> i32 = "getWardenTimeSinceLastWarning"();
        fn set_warden_time_since_last_warning(time: i32) -> () = "setWardenTimeSinceLastWarning"("int");
        fn get_warden_warning_level() -> i32 = "getWardenWarningLevel"();
        fn set_warden_warning_level(warning_level: i32) -> () = "setWardenWarningLevel"("int");
        fn increase_warden_warning_level() -> () = "increaseWardenWarningLevel"();
        fn get_idle_duration() -> foreign::Duration = "getIdleDuration"();
        fn reset_idle_duration() -> () = "resetIdleDuration"();
        fn get_sent_chunk_keys() -> HashSet<i64> = "getSentChunkKeys"();
        fn get_sent_chunks() -> HashSet<foreign::Chunk> = "getSentChunks"();
        fn is_chunk_sent_with_chunk(chunk: foreign::Chunk) -> bool = "isChunkSent"("org.bukkit.Chunk");
        fn is_chunk_sent_with_long(chunk_key: i64) -> bool = "isChunkSent"("long");
        fn spigot_player() -> ObjectRef<dyn PlayerSpigot> = "spigot"();
        fn send_entity_effect(effect: foreign::EntityEffect, target: ObjectRef<dyn Entity>) -> () = "sendEntityEffect"("org.bukkit.EntityEffect", "Entity");
        fn give_with_item_stack_array(items: Vec<foreign::ItemStack>) -> foreign::PlayerGiveResult = "give"("ItemStack[]");
        fn give_with_collection(items: Vec<foreign::ItemStack>) -> foreign::PlayerGiveResult = "give"("Collection<ItemStack>");
        fn give_with_items_and_drop_if_full(items: Vec<foreign::ItemStack>, drop_if_full: bool) -> foreign::PlayerGiveResult = "give"("Collection<ItemStack>", "boolean");
        fn get_death_screen_score() -> i32 = "getDeathScreenScore"();
        fn set_death_screen_score(score: i32) -> () = "setDeathScreenScore"("int");
        fn get_connection() -> foreign::PlayerGameConnection = "getConnection"();
        fn as_object_contents() -> foreign::ObjectContents = "asObjectContents"();
        fn unset_fixed_pose() -> () = "unsetFixedPose"();
        fn post_effects() -> foreign::PlayerPostEffects = "postEffects"();
    }
}

entity_interface! {
    PlayerSpigot ("org.bukkit.entity.Player.Spigot") [EntitySpigot] {
        fn get_raw_address() -> foreign::InetSocketAddress = "getRawAddress"();
        fn respawn() -> () = "respawn"();
        fn get_hidden_players() -> HashSet<ObjectRef<dyn Player>> = "getHiddenPlayers"();
        fn send_message_with_base_component(component: foreign::BaseComponent) -> () = "sendMessage"("net.md_5.bungee.api.chat.BaseComponent");
        fn send_message_with_base_component_array(components: Vec<foreign::BaseComponent>) -> () = "sendMessage"("net.md_5.bungee.api.chat.BaseComponent[]");
        fn send_message_with_position_and_component(position: foreign::ChatMessageType, component: foreign::BaseComponent) -> () = "sendMessage"("net.md_5.bungee.api.ChatMessageType", "net.md_5.bungee.api.chat.BaseComponent");
        fn send_message_with_position_and_components(position: foreign::ChatMessageType, components: Vec<foreign::BaseComponent>) -> () = "sendMessage"("net.md_5.bungee.api.ChatMessageType", "net.md_5.bungee.api.chat.BaseComponent[]");
        fn send_message_with_position_and_sender_and_component(position: foreign::ChatMessageType, sender: Option<Uuid>, component: foreign::BaseComponent) -> () = "sendMessage"("net.md_5.bungee.api.ChatMessageType", "java.util.UUID", "net.md_5.bungee.api.chat.BaseComponent");
        fn send_message_with_position_and_sender_and_components(position: foreign::ChatMessageType, sender: Option<Uuid>, components: Vec<foreign::BaseComponent>) -> () = "sendMessage"("net.md_5.bungee.api.ChatMessageType", "java.util.UUID", "net.md_5.bungee.api.chat.BaseComponent[]");
        fn get_ping() -> i32 = "getPing"();
    }
}

entity_interface! {
    PolarBear ("org.bukkit.entity.PolarBear") [Animals] {
        fn is_standing() -> bool = "isStanding"();
        fn set_standing(standing: bool) -> () = "setStanding"("boolean");
    }
}

entity_interface! {
    Projectile ("org.bukkit.entity.Projectile") [Entity] {
        fn get_shooter() -> Option<ObjectRef<dyn ProjectileSource>> = "getShooter"();
        fn set_shooter(source: Option<ObjectRef<dyn ProjectileSource>>) -> () = "setShooter"("ProjectileSource");
        fn does_bounce() -> bool = "doesBounce"();
        fn set_bounce(does_bounce: bool) -> () = "setBounce"("boolean");
        fn has_left_shooter() -> bool = "hasLeftShooter"();
        fn set_has_left_shooter(left_shooter: bool) -> () = "setHasLeftShooter"("boolean");
        fn has_been_shot() -> bool = "hasBeenShot"();
        fn set_has_been_shot(been_shot: bool) -> () = "setHasBeenShot"("boolean");
        fn can_hit_entity(entity: ObjectRef<dyn Entity>) -> bool = "canHitEntity"("Entity");
        fn hit_entity_with_entity(entity: ObjectRef<dyn Entity>) -> () = "hitEntity"("Entity");
        fn hit_entity_with_entity_and_vector(entity: ObjectRef<dyn Entity>, vector: Vector) -> () = "hitEntity"("Entity", "org.bukkit.util.Vector");
        fn get_owner_unique_id() -> Option<Uuid> = "getOwnerUniqueId"();
    }
}

entity_interface! {
    PufferFish ("org.bukkit.entity.PufferFish") [Fish] {
        fn get_puff_state() -> i32 = "getPuffState"();
        fn set_puff_state(state: i32) -> () = "setPuffState"("int");
    }
}

entity_interface! {
    Rabbit ("org.bukkit.entity.Rabbit") [Animals] {
        fn get_rabbit_type() -> RabbitType = "getRabbitType"();
        fn set_rabbit_type(type_: RabbitType) -> () = "setRabbitType"("Type");
        fn set_more_carrot_ticks(ticks: i32) -> () = "setMoreCarrotTicks"("int");
        fn get_more_carrot_ticks() -> i32 = "getMoreCarrotTicks"();
    }
}

entity_interface! {
    Raider ("org.bukkit.entity.Raider") [Monster] {
        fn set_raid(raid: Option<foreign::Raid>) -> () = "setRaid"("Raid");
        fn get_raid() -> Option<foreign::Raid> = "getRaid"();
        fn get_wave() -> i32 = "getWave"();
        fn set_wave(wave: i32) -> () = "setWave"("int");
        fn get_patrol_target() -> Option<foreign::Block> = "getPatrolTarget"();
        fn set_patrol_target(block: Option<foreign::Block>) -> () = "setPatrolTarget"("Block");
        fn is_patrol_leader() -> bool = "isPatrolLeader"();
        fn set_patrol_leader(leader: bool) -> () = "setPatrolLeader"("boolean");
        fn is_can_join_raid() -> bool = "isCanJoinRaid"();
        fn set_can_join_raid(join: bool) -> () = "setCanJoinRaid"("boolean");
        fn get_ticks_outside_raid() -> i32 = "getTicksOutsideRaid"();
        fn set_ticks_outside_raid(ticks: i32) -> () = "setTicksOutsideRaid"("int");
        fn is_celebrating() -> bool = "isCelebrating"();
        fn set_celebrating(celebrating: bool) -> () = "setCelebrating"("boolean");
        fn get_celebration_sound() -> foreign::Sound = "getCelebrationSound"();
    }
}

entity_interface! {
    Ravager ("org.bukkit.entity.Ravager") [Raider] {
        fn get_attack_ticks() -> i32 = "getAttackTicks"();
        fn set_attack_ticks(ticks: i32) -> () = "setAttackTicks"("int");
        fn get_stunned_ticks() -> i32 = "getStunnedTicks"();
        fn set_stunned_ticks(ticks: i32) -> () = "setStunnedTicks"("int");
        fn get_roar_ticks() -> i32 = "getRoarTicks"();
        fn set_roar_ticks(ticks: i32) -> () = "setRoarTicks"("int");
    }
}

entity_interface! {
    Salmon ("org.bukkit.entity.Salmon") [SchoolableFish] {
        fn get_variant() -> SalmonVariant = "getVariant"();
        fn set_variant(variant: SalmonVariant) -> () = "setVariant"("Variant");
    }
}

entity_interface! {
    Shearable ("org.bukkit.entity.Shearable") [] {
        fn is_sheared() -> bool = "isSheared"();
        fn set_sheared(flag: bool) -> () = "setSheared"("boolean");
    }
}

entity_interface! {
    Sheep ("org.bukkit.entity.Sheep") [Animals Colorable Shearable PaperShearable] {
        fn is_sheared_sheep() -> bool = "isSheared"();
        fn set_sheared_sheep_with_flag(flag: bool) -> () = "setSheared"("boolean");
    }
}

entity_interface! {
    Shulker ("org.bukkit.entity.Shulker") [Golem Colorable Enemy] {
        fn get_peek() -> f32 = "getPeek"();
        fn set_peek(value: f32) -> () = "setPeek"("float");
        fn get_attached_face() -> foreign::BlockFace = "getAttachedFace"();
        fn set_attached_face(face: foreign::BlockFace) -> () = "setAttachedFace"("BlockFace");
    }
}

entity_interface! {
    ShulkerBullet ("org.bukkit.entity.ShulkerBullet") [Projectile] {
        fn get_target() -> Option<ObjectRef<dyn Entity>> = "getTarget"();
        fn set_target(target: Option<ObjectRef<dyn Entity>>) -> () = "setTarget"("Entity");
        fn get_target_delta() -> Vector = "getTargetDelta"();
        fn set_target_delta(vector: Vector) -> () = "setTargetDelta"("org.bukkit.util.Vector");
        fn get_current_movement_direction() -> Option<foreign::BlockFace> = "getCurrentMovementDirection"();
        fn set_current_movement_direction(movement_direction: Option<foreign::BlockFace>) -> () = "setCurrentMovementDirection"("org.bukkit.block.BlockFace");
        fn get_flight_steps() -> i32 = "getFlightSteps"();
        fn set_flight_steps(steps: i32) -> () = "setFlightSteps"("int");
    }
}

entity_interface! {
    Silverfish ("org.bukkit.entity.Silverfish") [Monster] {
    }
}

entity_interface! {
    Sittable ("org.bukkit.entity.Sittable") [Entity] {
        fn is_sitting() -> bool = "isSitting"();
        fn set_sitting(sitting: bool) -> () = "setSitting"("boolean");
    }
}

entity_interface! {
    SizedFireball ("org.bukkit.entity.SizedFireball") [Fireball] {
        fn get_display_item() -> foreign::ItemStack = "getDisplayItem"();
        fn set_display_item(item: foreign::ItemStack) -> () = "setDisplayItem"("ItemStack");
    }
}

entity_interface! {
    Skeleton ("org.bukkit.entity.Skeleton") [AbstractSkeleton] {
        fn is_converting() -> bool = "isConverting"();
        fn get_conversion_time() -> i32 = "getConversionTime"();
        fn set_conversion_time(time: i32) -> () = "setConversionTime"("int");
        fn in_powdered_snow_time() -> i32 = "inPowderedSnowTime"();
    }
}

entity_interface! {
    SkeletonHorse ("org.bukkit.entity.SkeletonHorse") [AbstractHorse] {
        fn is_trapped() -> bool = "isTrapped"();
        fn set_trapped(trapped: bool) -> () = "setTrapped"("boolean");
        fn get_trap_time() -> i32 = "getTrapTime"();
        fn set_trap_time(trap_time: i32) -> () = "setTrapTime"("int");
        fn is_trap() -> bool = "isTrap"();
        fn set_trap(trap: bool) -> () = "setTrap"("boolean");
    }
}

entity_interface! {
    Slime ("org.bukkit.entity.Slime") [AbstractCubeMob Enemy] {
        fn set_size_slime_with_size(size: i32) -> () = "setSize"("int");
    }
}

entity_interface! {
    SmallFireball ("org.bukkit.entity.SmallFireball") [SizedFireball] {
    }
}

entity_interface! {
    Sniffer ("org.bukkit.entity.Sniffer") [Animals] {
        fn get_explored_locations() -> Vec<Location> = "getExploredLocations"();
        fn remove_explored_location(location: Location) -> () = "removeExploredLocation"("Location");
        fn add_explored_location(location: Location) -> () = "addExploredLocation"("Location");
        fn get_state() -> SnifferState = "getState"();
        fn set_state(state: SnifferState) -> () = "setState"("Sniffer.State");
        fn find_possible_dig_location() -> Option<Location> = "findPossibleDigLocation"();
        fn can_dig() -> bool = "canDig"();
    }
}

entity_interface! {
    Snowball ("org.bukkit.entity.Snowball") [ThrowableProjectile] {
    }
}

entity_interface! {
    Snowman ("org.bukkit.entity.Snowman") [Golem RangedEntity PaperShearable] {
        fn is_derp() -> bool = "isDerp"();
        fn set_derp(derp_mode: bool) -> () = "setDerp"("boolean");
    }
}

entity_interface! {
    SpectralArrow ("org.bukkit.entity.SpectralArrow") [AbstractArrow] {
        fn get_glowing_ticks() -> i32 = "getGlowingTicks"();
        fn set_glowing_ticks(duration: i32) -> () = "setGlowingTicks"("int");
    }
}

entity_interface! {
    Spellcaster ("org.bukkit.entity.Spellcaster") [Illager] {
        fn get_spell() -> SpellcasterSpell = "getSpell"();
        fn set_spell(spell: SpellcasterSpell) -> () = "setSpell"("Spell");
    }
}

entity_interface! {
    Spider ("org.bukkit.entity.Spider") [Monster] {
    }
}

entity_interface! {
    SplashPotion ("org.bukkit.entity.SplashPotion") [ThrownPotion] {
    }
}

entity_interface! {
    Squid ("org.bukkit.entity.Squid") [Ageable WaterMob] {
    }
}

entity_interface! {
    Steerable ("org.bukkit.entity.Steerable") [Animals] {
        fn has_saddle() -> bool = "hasSaddle"();
        fn set_saddle(saddled: bool) -> () = "setSaddle"("boolean");
        fn get_boost_ticks() -> i32 = "getBoostTicks"();
        fn set_boost_ticks(ticks: i32) -> () = "setBoostTicks"("int");
        fn get_current_boost_ticks() -> i32 = "getCurrentBoostTicks"();
        fn set_current_boost_ticks(ticks: i32) -> () = "setCurrentBoostTicks"("int");
        fn get_steer_material() -> foreign::Material = "getSteerMaterial"();
    }
}

entity_interface! {
    Stray ("org.bukkit.entity.Stray") [AbstractSkeleton] {
    }
}

entity_interface! {
    Strider ("org.bukkit.entity.Strider") [Steerable Vehicle] {
        fn is_shivering() -> bool = "isShivering"();
        fn set_shivering(shivering: bool) -> () = "setShivering"("boolean");
    }
}

entity_interface! {
    SulfurCube ("org.bukkit.entity.SulfurCube") [AbstractCubeMob PaperShearable Bucketable Ageable] {
        fn get_fuse_ticks() -> i32 = "getFuseTicks"();
        fn set_fuse_ticks(ticks: i32) -> () = "setFuseTicks"("int");
        fn can_explode() -> bool = "canExplode"();
        fn ignite_with_imminent(imminent: bool) -> bool = "ignite"("boolean");
        fn ignite() -> bool = "ignite"() or |entity| entity.ignite_with_imminent(false);
        fn swallow(item_stack: foreign::ItemStack) -> bool = "swallow"("ItemStack");
        fn set_equipped(item_stack: foreign::ItemStack) -> () = "setEquipped"("ItemStack");
        fn get_equipped() -> foreign::ItemStack = "getEquipped"();
    }
}

entity_interface! {
    TNTPrimed ("org.bukkit.entity.TNTPrimed") [Explosive] {
        fn set_fuse_ticks(fuse_ticks: i32) -> () = "setFuseTicks"("int");
        fn get_fuse_ticks() -> i32 = "getFuseTicks"();
        fn get_source() -> Option<ObjectRef<dyn Entity>> = "getSource"();
        fn set_source(source: Option<ObjectRef<dyn Entity>>) -> () = "setSource"("Entity");
        fn get_source_loc() -> Option<Location> = "getSourceLoc"() or |entity| entity.get_origin();
        fn set_block_data(data: foreign::BlockData) -> () = "setBlockData"("org.bukkit.block.data.BlockData");
        fn get_block_data() -> foreign::BlockData = "getBlockData"();
    }
}

entity_interface! {
    Tadpole ("org.bukkit.entity.Tadpole") [Fish] {
        fn get_age() -> i32 = "getAge"();
        fn set_age(age: i32) -> () = "setAge"("int");
        fn set_age_lock(lock: bool) -> () = "setAgeLock"("boolean");
        fn get_age_lock() -> bool = "getAgeLock"();
    }
}

entity_interface! {
    Tameable ("org.bukkit.entity.Tameable") [Animals] {
        fn is_tamed() -> bool = "isTamed"();
        fn set_tamed(tame: bool) -> () = "setTamed"("boolean");
        fn get_owner_unique_id() -> Option<Uuid> = "getOwnerUniqueId"();
        fn get_owner() -> Option<ObjectRef<dyn AnimalTamer>> = "getOwner"();
        fn set_owner(tamer: Option<ObjectRef<dyn AnimalTamer>>) -> () = "setOwner"("AnimalTamer");
    }
}

entity_interface! {
    TextDisplay ("org.bukkit.entity.TextDisplay") [Display] {
        fn get_text() -> Option<String> = "getText"();
        fn set_text(text: Option<String>) -> () = "setText"("String");
        fn text() -> foreign::Component = "text"();
        fn text_with_text(text: Option<foreign::Component>) -> () = "text"("net.kyori.adventure.text.Component");
        fn get_line_width() -> i32 = "getLineWidth"();
        fn set_line_width(width: i32) -> () = "setLineWidth"("int");
        fn get_background_color() -> Option<foreign::Color> = "getBackgroundColor"();
        fn set_background_color(color: Option<foreign::Color>) -> () = "setBackgroundColor"("Color");
        fn get_text_opacity() -> i8 = "getTextOpacity"();
        fn set_text_opacity(opacity: i8) -> () = "setTextOpacity"("byte");
        fn is_shadowed() -> bool = "isShadowed"();
        fn set_shadowed(shadow: bool) -> () = "setShadowed"("boolean");
        fn is_see_through() -> bool = "isSeeThrough"();
        fn set_see_through(see_through: bool) -> () = "setSeeThrough"("boolean");
        fn is_default_background() -> bool = "isDefaultBackground"();
        fn set_default_background(default_background: bool) -> () = "setDefaultBackground"("boolean");
        fn get_alignment() -> TextDisplayTextAlignment = "getAlignment"();
        fn set_alignment(alignment: TextDisplayTextAlignment) -> () = "setAlignment"("TextAlignment");
    }
}

entity_interface! {
    ThrowableProjectile ("org.bukkit.entity.ThrowableProjectile") [Projectile] {
        fn get_item() -> foreign::ItemStack = "getItem"();
        fn set_item(item: foreign::ItemStack) -> () = "setItem"("ItemStack");
    }
}

entity_interface! {
    ThrownExpBottle ("org.bukkit.entity.ThrownExpBottle") [ThrowableProjectile] {
    }
}

entity_interface! {
    ThrownPotion ("org.bukkit.entity.ThrownPotion") [ThrowableProjectile] {
        fn get_effects() -> Vec<foreign::PotionEffect> = "getEffects"();
        fn get_item_thrown_potion() -> foreign::ItemStack = "getItem"();
        fn set_item_thrown_potion_with_item(item: foreign::ItemStack) -> () = "setItem"("ItemStack");
        fn get_potion_meta() -> foreign::PotionMeta = "getPotionMeta"();
        fn set_potion_meta(meta: foreign::PotionMeta) -> () = "setPotionMeta"("PotionMeta");
        fn splash() -> () = "splash"();
    }
}

entity_interface! {
    TippedArrow ("org.bukkit.entity.TippedArrow") [Arrow] {
    }
}

entity_interface! {
    TraderLlama ("org.bukkit.entity.TraderLlama") [Llama] {
    }
}

entity_interface! {
    Trident ("org.bukkit.entity.Trident") [AbstractArrow ThrowableProjectile] {
        fn has_glint() -> bool = "hasGlint"();
        fn set_glint(glint: bool) -> () = "setGlint"("boolean");
        fn get_loyalty_level() -> i32 = "getLoyaltyLevel"();
        fn set_loyalty_level(loyalty_level: i32) -> () = "setLoyaltyLevel"("int");
        fn has_dealt_damage() -> bool = "hasDealtDamage"();
        fn set_has_dealt_damage(has_dealt_damage: bool) -> () = "setHasDealtDamage"("boolean");
        fn set_damage_trident_with_damage(damage: f64) -> () = "setDamage"("double");
        fn get_damage_trident() -> f64 = "getDamage"();
    }
}

entity_interface! {
    TropicalFish ("org.bukkit.entity.TropicalFish") [SchoolableFish] {
        fn get_pattern_color() -> foreign::DyeColor = "getPatternColor"();
        fn set_pattern_color(color: foreign::DyeColor) -> () = "setPatternColor"("DyeColor");
        fn get_body_color() -> foreign::DyeColor = "getBodyColor"();
        fn set_body_color(color: foreign::DyeColor) -> () = "setBodyColor"("DyeColor");
        fn get_pattern() -> TropicalFishPattern = "getPattern"();
        fn set_pattern(pattern: TropicalFishPattern) -> () = "setPattern"("Pattern");
    }
}

entity_interface! {
    Turtle ("org.bukkit.entity.Turtle") [Animals] {
        fn has_egg() -> bool = "hasEgg"();
        fn is_laying_egg() -> bool = "isLayingEgg"();
        fn get_home() -> Location = "getHome"();
        fn set_home(location: Location) -> () = "setHome"("Location");
        fn is_going_home() -> bool = "isGoingHome"();
        fn is_digging() -> bool = "isDigging"();
        fn set_has_egg(has_egg: bool) -> () = "setHasEgg"("boolean");
    }
}

entity_interface! {
    Vehicle ("org.bukkit.entity.Vehicle") [Entity] {
        fn get_velocity_vehicle() -> Vector = "getVelocity"();
        fn set_velocity_vehicle_with_vel(vel: Vector) -> () = "setVelocity"("Vector");
    }
}

entity_interface! {
    Vex ("org.bukkit.entity.Vex") [Monster] {
        fn is_charging() -> bool = "isCharging"();
        fn set_charging(charging: bool) -> () = "setCharging"("boolean");
        fn get_bound() -> Option<Location> = "getBound"();
        fn set_bound(location: Option<Location>) -> () = "setBound"("Location");
        fn get_life_ticks() -> i32 = "getLifeTicks"() or |entity| entity.get_limited_lifetime_ticks();
        fn set_life_ticks(life_ticks: i32) -> () = "setLifeTicks"("int");
        fn has_limited_life() -> bool = "hasLimitedLife"() or |entity| entity.has_limited_lifetime();
        fn get_summoner() -> Option<ObjectRef<dyn Mob>> = "getSummoner"();
        fn set_summoner(summoner: Option<ObjectRef<dyn Mob>>) -> () = "setSummoner"("Mob") or |entity| entity.set_owner(summoner.map(ObjectRef::upcast));
        fn get_owner() -> Option<ObjectRef<dyn LivingEntity>> = "getOwner"();
        fn set_owner(owner: Option<ObjectRef<dyn LivingEntity>>) -> () = "setOwner"("LivingEntity");
        fn has_limited_lifetime() -> bool = "hasLimitedLifetime"();
        fn set_limited_lifetime(has_limited_lifetime: bool) -> () = "setLimitedLifetime"("boolean");
        fn get_limited_lifetime_ticks() -> i32 = "getLimitedLifetimeTicks"();
        fn set_limited_lifetime_ticks(ticks: i32) -> () = "setLimitedLifetimeTicks"("int");
    }
}

entity_interface! {
    Villager ("org.bukkit.entity.Villager") [AbstractVillager] {
        fn get_profession() -> VillagerProfession = "getProfession"();
        fn set_profession(profession: VillagerProfession) -> () = "setProfession"("Profession");
        fn get_villager_type() -> VillagerType = "getVillagerType"();
        fn set_villager_type(type_: VillagerType) -> () = "setVillagerType"("Type");
        fn get_villager_level() -> i32 = "getVillagerLevel"();
        fn set_villager_level(level: i32) -> () = "setVillagerLevel"("int");
        fn get_villager_experience() -> i32 = "getVillagerExperience"();
        fn set_villager_experience(experience: i32) -> () = "setVillagerExperience"("int");
        fn increase_level(amount: i32) -> bool = "increaseLevel"("int");
        fn add_trades(amount: i32) -> bool = "addTrades"("int");
        fn get_restocks_today() -> i32 = "getRestocksToday"();
        fn set_restocks_today(restocks_today: i32) -> () = "setRestocksToday"("int");
        fn sleep(location: Location) -> bool = "sleep"("Location");
        fn wakeup() -> () = "wakeup"();
        fn shake_head() -> () = "shakeHead"();
        fn zombify() -> Option<ObjectRef<dyn ZombieVillager>> = "zombify"();
        fn get_reputation(unique_id: Uuid) -> foreign::Reputation = "getReputation"("UUID");
        fn get_reputations() -> HashMap<Uuid, foreign::Reputation> = "getReputations"();
        fn set_reputation(unique_id: Uuid, reputation: foreign::Reputation) -> () = "setReputation"("UUID", "com.destroystokyo.paper.entity.villager.Reputation");
        fn set_reputations(reputations: HashMap<Uuid, foreign::Reputation>) -> () = "setReputations"("Map<UUID, com.destroystokyo.paper.entity.villager.Reputation>");
        fn clear_reputations() -> () = "clearReputations"();
        fn update_demand() -> () = "updateDemand"();
        fn restock() -> () = "restock"();
    }
}

entity_interface! {
    Vindicator ("org.bukkit.entity.Vindicator") [Illager] {
        fn is_johnny() -> bool = "isJohnny"();
        fn set_johnny(johnny: bool) -> () = "setJohnny"("boolean");
    }
}

entity_interface! {
    WanderingTrader ("org.bukkit.entity.WanderingTrader") [AbstractVillager] {
        fn get_despawn_delay() -> i32 = "getDespawnDelay"();
        fn set_despawn_delay(despawn_delay: i32) -> () = "setDespawnDelay"("int");
        fn set_can_drink_potion(bool: bool) -> () = "setCanDrinkPotion"("boolean");
        fn can_drink_potion() -> bool = "canDrinkPotion"();
        fn set_can_drink_milk(bool: bool) -> () = "setCanDrinkMilk"("boolean");
        fn can_drink_milk() -> bool = "canDrinkMilk"();
        fn get_wandering_towards() -> Option<Location> = "getWanderingTowards"();
        fn set_wandering_towards(location: Option<Location>) -> () = "setWanderingTowards"("org.bukkit.Location");
    }
}

entity_interface! {
    Warden ("org.bukkit.entity.Warden") [Monster] {
        fn get_anger() -> i32 = "getAnger"();
        fn get_anger_with_entity(entity: ObjectRef<dyn Entity>) -> i32 = "getAnger"("Entity");
        fn get_highest_anger() -> i32 = "getHighestAnger"();
        fn increase_anger(entity: ObjectRef<dyn Entity>, increase: i32) -> () = "increaseAnger"("Entity", "int");
        fn set_anger(entity: ObjectRef<dyn Entity>, anger: i32) -> () = "setAnger"("Entity", "int");
        fn clear_anger(entity: ObjectRef<dyn Entity>) -> () = "clearAnger"("Entity");
        fn get_entity_angry_at() -> Option<ObjectRef<dyn LivingEntity>> = "getEntityAngryAt"();
        fn set_disturbance_location(location: Location) -> () = "setDisturbanceLocation"("Location");
        fn get_anger_level() -> WardenAngerLevel = "getAngerLevel"();
    }
}

entity_interface! {
    WaterMob ("org.bukkit.entity.WaterMob") [Creature] {
    }
}

entity_interface! {
    WindCharge ("org.bukkit.entity.WindCharge") [AbstractWindCharge] {
    }
}

entity_interface! {
    Witch ("org.bukkit.entity.Witch") [Raider RangedEntity] {
        fn is_drinking_potion() -> bool = "isDrinkingPotion"();
        fn get_potion_use_time_left() -> i32 = "getPotionUseTimeLeft"();
        fn set_potion_use_time_left(ticks: i32) -> () = "setPotionUseTimeLeft"("int");
        fn get_drinking_potion() -> foreign::ItemStack = "getDrinkingPotion"();
        fn set_drinking_potion(potion: Option<foreign::ItemStack>) -> () = "setDrinkingPotion"("ItemStack");
    }
}

entity_interface! {
    Wither ("org.bukkit.entity.Wither") [Monster Boss RangedEntity] {
        fn set_target_wither_with_target(target: Option<ObjectRef<dyn LivingEntity>>) -> () = "setTarget"("LivingEntity");
        fn set_target_with_head_and_target(head: WitherHead, target: Option<ObjectRef<dyn LivingEntity>>) -> () = "setTarget"("Head", "LivingEntity");
        fn get_target_with_head(head: WitherHead) -> Option<ObjectRef<dyn LivingEntity>> = "getTarget"("Head");
        fn get_invulnerability_ticks() -> i32 = "getInvulnerabilityTicks"();
        fn set_invulnerability_ticks(ticks: i32) -> () = "setInvulnerabilityTicks"("int");
        fn is_charged() -> bool = "isCharged"();
        fn get_invulnerable_ticks() -> i32 = "getInvulnerableTicks"();
        fn set_invulnerable_ticks(ticks: i32) -> () = "setInvulnerableTicks"("int");
        fn can_travel_through_portals() -> bool = "canTravelThroughPortals"();
        fn set_can_travel_through_portals(value: bool) -> () = "setCanTravelThroughPortals"("boolean");
        fn enter_invulnerability_phase() -> () = "enterInvulnerabilityPhase"();
    }
}

entity_interface! {
    WitherSkeleton ("org.bukkit.entity.WitherSkeleton") [AbstractSkeleton] {
    }
}

entity_interface! {
    WitherSkull ("org.bukkit.entity.WitherSkull") [Fireball] {
        fn set_charged(charged: bool) -> () = "setCharged"("boolean");
        fn is_charged() -> bool = "isCharged"();
    }
}

entity_interface! {
    Wolf ("org.bukkit.entity.Wolf") [Tameable Sittable CollarColorable] {
        fn is_angry() -> bool = "isAngry"();
        fn set_angry(angry: bool) -> () = "setAngry"("boolean");
        fn get_collar_color() -> foreign::DyeColor = "getCollarColor"();
        fn set_collar_color(color: foreign::DyeColor) -> () = "setCollarColor"("DyeColor");
        fn is_wet() -> bool = "isWet"();
        fn get_tail_angle() -> f32 = "getTailAngle"();
        fn is_interested() -> bool = "isInterested"();
        fn set_interested(interested: bool) -> () = "setInterested"("boolean");
        fn get_variant() -> WolfVariant = "getVariant"();
        fn set_variant(variant: WolfVariant) -> () = "setVariant"("Variant");
        fn get_sound_variant() -> WolfSoundVariant = "getSoundVariant"();
        fn set_sound_variant(sound_variant: WolfSoundVariant) -> () = "setSoundVariant"("SoundVariant");
    }
}

entity_interface! {
    Zoglin ("org.bukkit.entity.Zoglin") [Monster Ageable] {
        fn is_baby() -> bool = "isBaby"();
        fn set_baby_with_baby(baby: bool) -> () = "setBaby"("boolean");
    }
}

entity_interface! {
    Zombie ("org.bukkit.entity.Zombie") [Monster Ageable] {
        fn is_baby() -> bool = "isBaby"();
        fn set_baby_with_baby(baby: bool) -> () = "setBaby"("boolean");
        fn is_villager() -> bool = "isVillager"();
        fn set_villager(flag: bool) -> () = "setVillager"("boolean");
        fn set_villager_profession(profession: VillagerProfession) -> () = "setVillagerProfession"("Villager.Profession");
        fn get_villager_profession() -> Option<VillagerProfession> = "getVillagerProfession"();
        fn is_converting() -> bool = "isConverting"();
        fn get_conversion_time() -> i32 = "getConversionTime"();
        fn set_conversion_time(time: i32) -> () = "setConversionTime"("int");
        fn can_break_doors() -> bool = "canBreakDoors"();
        fn set_can_break_doors(flag: bool) -> () = "setCanBreakDoors"("boolean");
        fn is_drowning() -> bool = "isDrowning"();
        fn start_drowning(time: i32) -> () = "startDrowning"("int");
        fn stop_drowning() -> () = "stopDrowning"();
        fn set_arms_raised(raised: bool) -> () = "setArmsRaised"("boolean");
        fn is_arms_raised() -> bool = "isArmsRaised"();
        fn should_burn_in_day() -> bool = "shouldBurnInDay"();
        fn set_should_burn_in_day(should_burn_in_day: bool) -> () = "setShouldBurnInDay"("boolean");
        fn supports_breaking_doors() -> bool = "supportsBreakingDoors"() or |_entity| Ok(true);
    }
}

entity_interface! {
    ZombieHorse ("org.bukkit.entity.ZombieHorse") [AbstractHorse] {
    }
}

entity_interface! {
    ZombieNautilus ("org.bukkit.entity.ZombieNautilus") [AbstractNautilus] {
        fn get_variant() -> ZombieNautilusVariant = "getVariant"();
        fn set_variant(variant: ZombieNautilusVariant) -> () = "setVariant"("Variant");
    }
}

entity_interface! {
    ZombieVillager ("org.bukkit.entity.ZombieVillager") [Zombie] {
        fn set_villager_profession_zombie_villager_with_profession(profession: VillagerProfession) -> () = "setVillagerProfession"("Villager.Profession");
        fn get_villager_profession_zombie_villager() -> VillagerProfession = "getVillagerProfession"();
        fn get_villager_type() -> VillagerType = "getVillagerType"();
        fn set_villager_type(type_: VillagerType) -> () = "setVillagerType"("Villager.Type");
        fn is_converting_zombie_villager() -> bool = "isConverting"();
        fn get_conversion_time_zombie_villager() -> i32 = "getConversionTime"();
        fn set_conversion_time_zombie_villager_with_time(time: i32) -> () = "setConversionTime"("int");
        fn get_conversion_player() -> Option<ObjectRef<dyn OfflinePlayer>> = "getConversionPlayer"();
        fn set_conversion_player(conversion_player: Option<ObjectRef<dyn OfflinePlayer>>) -> () = "setConversionPlayer"("OfflinePlayer");
        fn set_conversion_time_with_time_and_broadcast_entity_event(time: i32, broadcast_entity_event: bool) -> () = "setConversionTime"("int", "boolean");
    }
}

/// Boat and raft interfaces in `org.bukkit.entity.boat`.
pub mod boat {
    use super::*;
    entity_interface! {
        AcaciaBoat ("org.bukkit.entity.boat.AcaciaBoat") [Boat] {
        }
    }

    entity_interface! {
        AcaciaChestBoat ("org.bukkit.entity.boat.AcaciaChestBoat") [ChestBoat] {
        }
    }

    entity_interface! {
        BambooChestRaft ("org.bukkit.entity.boat.BambooChestRaft") [ChestBoat] {
        }
    }

    entity_interface! {
        BambooRaft ("org.bukkit.entity.boat.BambooRaft") [Boat] {
        }
    }

    entity_interface! {
        BirchBoat ("org.bukkit.entity.boat.BirchBoat") [Boat] {
        }
    }

    entity_interface! {
        BirchChestBoat ("org.bukkit.entity.boat.BirchChestBoat") [ChestBoat] {
        }
    }

    entity_interface! {
        CherryBoat ("org.bukkit.entity.boat.CherryBoat") [Boat] {
        }
    }

    entity_interface! {
        CherryChestBoat ("org.bukkit.entity.boat.CherryChestBoat") [ChestBoat] {
        }
    }

    entity_interface! {
        DarkOakBoat ("org.bukkit.entity.boat.DarkOakBoat") [Boat] {
        }
    }

    entity_interface! {
        DarkOakChestBoat ("org.bukkit.entity.boat.DarkOakChestBoat") [ChestBoat] {
        }
    }

    entity_interface! {
        JungleBoat ("org.bukkit.entity.boat.JungleBoat") [Boat] {
        }
    }

    entity_interface! {
        JungleChestBoat ("org.bukkit.entity.boat.JungleChestBoat") [ChestBoat] {
        }
    }

    entity_interface! {
        MangroveBoat ("org.bukkit.entity.boat.MangroveBoat") [Boat] {
        }
    }

    entity_interface! {
        MangroveChestBoat ("org.bukkit.entity.boat.MangroveChestBoat") [ChestBoat] {
        }
    }

    entity_interface! {
        OakBoat ("org.bukkit.entity.boat.OakBoat") [Boat] {
        }
    }

    entity_interface! {
        OakChestBoat ("org.bukkit.entity.boat.OakChestBoat") [ChestBoat] {
        }
    }

    entity_interface! {
        PaleOakBoat ("org.bukkit.entity.boat.PaleOakBoat") [Boat] {
        }
    }

    entity_interface! {
        PaleOakChestBoat ("org.bukkit.entity.boat.PaleOakChestBoat") [ChestBoat] {
        }
    }

    entity_interface! {
        PoplarBoat ("org.bukkit.entity.boat.PoplarBoat") [Boat] {
        }
    }

    entity_interface! {
        PoplarChestBoat ("org.bukkit.entity.boat.PoplarChestBoat") [ChestBoat] {
        }
    }

    entity_interface! {
        SpruceBoat ("org.bukkit.entity.boat.SpruceBoat") [Boat] {
        }
    }

    entity_interface! {
        SpruceChestBoat ("org.bukkit.entity.boat.SpruceChestBoat") [ChestBoat] {
        }
    }
}
pub use boat::*;

/// Minecart interfaces in `org.bukkit.entity.minecart`.
pub mod minecart {
    use super::*;
    entity_interface! {
        CommandMinecart ("org.bukkit.entity.minecart.CommandMinecart") [Minecart CommandBlockHolder] {
            fn get_command() -> String = "getCommand"();
            fn set_command(command: Option<String>) -> () = "setCommand"("String");
            fn set_name(name: Option<String>) -> () = "setName"("String");
        }
    }

    entity_interface! {
        ExplosiveMinecart ("org.bukkit.entity.minecart.ExplosiveMinecart") [Minecart Explosive] {
            fn set_fuse_ticks(ticks: i32) -> () = "setFuseTicks"("int");
            fn get_fuse_ticks() -> i32 = "getFuseTicks"();
            fn get_explosion_speed_factor() -> f32 = "getExplosionSpeedFactor"();
            fn set_explosion_speed_factor(factor: f32) -> () = "setExplosionSpeedFactor"("float");
            fn ignite() -> () = "ignite"();
            fn is_ignited() -> bool = "isIgnited"();
            fn explode() -> () = "explode"();
            fn explode_with_power(power: f64) -> () = "explode"("double");
        }
    }

    entity_interface! {
        HopperMinecart ("org.bukkit.entity.minecart.HopperMinecart") [Minecart InventoryHolder LootableEntityInventory] {
            fn is_enabled() -> bool = "isEnabled"();
            fn set_enabled(enabled: bool) -> () = "setEnabled"("boolean");
            fn get_pickup_cooldown() -> i32 = "getPickupCooldown"();
            fn set_pickup_cooldown(cooldown: i32) -> () = "setPickupCooldown"("int");
        }
    }

    entity_interface! {
        PoweredMinecart ("org.bukkit.entity.minecart.PoweredMinecart") [Minecart] {
            fn get_fuel() -> i32 = "getFuel"();
            fn set_fuel(fuel: i32) -> () = "setFuel"("int");
            fn get_push_x() -> f64 = "getPushX"();
            fn get_push_z() -> f64 = "getPushZ"();
            fn set_push_x(x_push: f64) -> () = "setPushX"("double");
            fn set_push_z(z_push: f64) -> () = "setPushZ"("double");
        }
    }

    entity_interface! {
        RideableMinecart ("org.bukkit.entity.minecart.RideableMinecart") [Minecart] {
        }
    }

    entity_interface! {
        SpawnerMinecart ("org.bukkit.entity.minecart.SpawnerMinecart") [Minecart Spawner] {
        }
    }

    entity_interface! {
        StorageMinecart ("org.bukkit.entity.minecart.StorageMinecart") [Minecart InventoryHolder LootableEntityInventory] {
        }
    }
}
pub use minecart::*;

/// Superinterfaces declared outside the Bukkit entity package.
pub mod superinterfaces {
    use super::*;
    entity_interface! {
        Attachable ("org.bukkit.material.Attachable") [] {
        }
    }

    entity_interface! {
        Attributable ("org.bukkit.attribute.Attributable") [] {
        }
    }

    entity_interface! {
        BossBarViewer ("net.kyori.adventure.bossbar.BossBarViewer") [] {
        }
    }

    entity_interface! {
        Bucketable ("io.papermc.paper.entity.Bucketable") [Entity] {
            fn is_from_bucket() -> bool = "isFromBucket"();
            fn set_from_bucket(from_bucket: bool) -> () = "setFromBucket"("boolean");
            fn get_base_bucket_item() -> foreign::ItemStack = "getBaseBucketItem"();
            fn get_pickup_sound() -> foreign::Sound = "getPickupSound"();
        }
    }

    entity_interface! {
        CollarColorable ("io.papermc.paper.entity.CollarColorable") [LivingEntity] {
            fn get_collar_color() -> foreign::DyeColor = "getCollarColor"();
            fn set_collar_color(color: foreign::DyeColor) -> () = "setCollarColor"("DyeColor");
        }
    }

    entity_interface! {
        Colorable ("org.bukkit.material.Colorable") [] {
        }
    }

    entity_interface! {
        CommandBlockHolder ("io.papermc.paper.command.CommandBlockHolder") [] {
            fn get_command() -> String = "getCommand"();
            fn set_command(command: Option<String>) -> () = "setCommand"("String");
            fn last_output() -> foreign::Component = "lastOutput"();
            fn set_last_output(last_output: Option<foreign::Component>) -> () = "lastOutput"("Component");
            fn get_success_count() -> i32 = "getSuccessCount"();
            fn set_success_count(success_count: i32) -> () = "setSuccessCount"("int");
        }
    }

    entity_interface! {
        CommandSender ("org.bukkit.command.CommandSender") [] {
        }
    }

    entity_interface! {
        CommandSenderSpigot ("org.bukkit.command.CommandSender.Spigot") [] {
        }
    }

    entity_interface! {
        Conversable ("org.bukkit.conversations.Conversable") [] {
        }
    }

    entity_interface! {
        DataComponentView ("io.papermc.paper.datacomponent.DataComponentView") [] {
        }
    }

    entity_interface! {
        Frictional ("io.papermc.paper.entity.Frictional") [] {
            fn get_friction_state() -> foreign::TriState = "getFrictionState"();
            fn set_friction_state(state: foreign::TriState) -> () = "setFrictionState"("TriState");
        }
    }

    entity_interface! {
        HoverEventSource ("net.kyori.adventure.text.event.HoverEventSource") [] {
        }
    }

    entity_interface! {
        Identified ("net.kyori.adventure.identity.Identified") [] {
        }
    }

    entity_interface! {
        InventoryHolder ("org.bukkit.inventory.InventoryHolder") [] {
        }
    }

    entity_interface! {
        Leashable ("io.papermc.paper.entity.Leashable") [Entity] {
            fn is_leashed() -> bool = "isLeashed"();
            fn get_leash_holder() -> ObjectRef<dyn Entity> = "getLeashHolder"();
            fn set_leash_holder(holder: Option<ObjectRef<dyn Entity>>) -> bool = "setLeashHolder"("Entity");
        }
    }

    entity_interface! {
        Lootable ("org.bukkit.loot.Lootable") [] {
        }
    }

    entity_interface! {
        LootableEntityInventory ("com.destroystokyo.paper.loottable.LootableEntityInventory") [] {
        }
    }

    entity_interface! {
        Merchant ("org.bukkit.inventory.Merchant") [] {
        }
    }

    entity_interface! {
        Metadatable ("org.bukkit.metadata.Metadatable") [] {
        }
    }

    entity_interface! {
        Nameable ("org.bukkit.Nameable") [] {
        }
    }

    entity_interface! {
        NetworkClient ("com.destroystokyo.paper.network.NetworkClient") [] {
        }
    }

    entity_interface! {
        ObjectContentsLike ("net.kyori.adventure.text.object.ObjectContentsLike") [] {
        }
    }

    entity_interface! {
        OfflinePlayer ("org.bukkit.OfflinePlayer") [AnimalTamer] {
        }
    }

    entity_interface! {
        PaperShearable ("io.papermc.paper.entity.Shearable") [Entity] {
            fn shear() -> () = "shear"();
            fn shear_with_source(source: foreign::AdventureSoundSource) -> () = "shear"("Sound.Source");
            fn ready_to_be_sheared() -> bool = "readyToBeSheared"();
        }
    }

    entity_interface! {
        PersistentDataHolder ("org.bukkit.persistence.PersistentDataHolder") [] {
        }
    }

    entity_interface! {
        PluginMessageRecipient ("org.bukkit.plugin.messaging.PluginMessageRecipient") [] {
        }
    }

    entity_interface! {
        ProjectileSource ("org.bukkit.projectiles.ProjectileSource") [] {
        }
    }

    entity_interface! {
        RangedEntity ("com.destroystokyo.paper.entity.RangedEntity") [Mob] {
            fn ranged_attack(target: ObjectRef<dyn LivingEntity>, charge: f32) -> () = "rangedAttack"("LivingEntity", "float");
            fn set_charging_attack(raise_hands: bool) -> () = "setChargingAttack"("boolean");
            fn is_charging_attack() -> bool = "isChargingAttack"();
        }
    }

    entity_interface! {
        SchoolableFish ("io.papermc.paper.entity.SchoolableFish") [Fish] {
            fn start_following(leader: ObjectRef<dyn SchoolableFish>) -> () = "startFollowing"("SchoolableFish");
            fn stop_following() -> () = "stopFollowing"();
            fn get_school_size() -> i32 = "getSchoolSize"();
            fn get_max_school_size() -> i32 = "getMaxSchoolSize"();
            fn get_school_leader() -> Option<ObjectRef<dyn SchoolableFish>> = "getSchoolLeader"();
        }
    }

    entity_interface! {
        SoundEmitter ("net.kyori.adventure.sound.Sound.Emitter") [] {
        }
    }

    entity_interface! {
        SoundSourceProvider ("net.kyori.adventure.sound.Sound.Source.Provider") [] {
        }
    }

    entity_interface! {
        Spawner ("org.bukkit.spawner.Spawner") [] {
        }
    }
}
pub use superinterfaces::*;

include!("relationships.rs");

/// Static mannequin operations use the same server-side API bridge as the object methods.
pub mod mannequin {
    use super::*;

    pub fn valid_poses(backend: &mut dyn EntityBackend) -> Result<HashSet<Pose>> {
        invoke(
            backend,
            None,
            Operation::new("org.bukkit.entity.Mannequin", "validPoses", &[]),
            &[],
        )
    }

    pub fn default_profile(backend: &mut dyn EntityBackend) -> Result<foreign::ResolvableProfile> {
        invoke(
            backend,
            None,
            Operation::new("org.bukkit.entity.Mannequin", "defaultProfile", &[]),
            &[],
        )
    }

    pub fn default_description(backend: &mut dyn EntityBackend) -> Result<foreign::Component> {
        invoke(
            backend,
            None,
            Operation::new("org.bukkit.entity.Mannequin", "defaultDescription", &[]),
            &[],
        )
    }
}
