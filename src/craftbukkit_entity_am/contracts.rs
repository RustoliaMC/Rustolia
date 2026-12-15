use super::protocol::Wire;
use super::{
    BlockFace, EntityAccess, EntityError, EntityResult, EntityType, EquipmentSlot, Operation,
    Value, Vec3, ViewKind, require_view,
};

use ViewKind::*;

fn argument(condition: bool, message: &'static str) -> EntityResult<()> {
    if condition {
        Ok(())
    } else {
        Err(EntityError::IllegalArgument(message))
    }
}

fn state(condition: bool, message: &'static str) -> EntityResult<()> {
    if condition {
        Ok(())
    } else {
        Err(EntityError::IllegalState(message))
    }
}

fn read<T: Wire>(
    entity: &mut dyn EntityAccess,
    owner: ViewKind,
    method: &'static str,
) -> EntityResult<T> {
    let op = Operation::new(owner, method);
    T::decode(entity.invoke(op, &[])?, op)
}

fn invoke(
    entity: &mut dyn EntityAccess,
    owner: ViewKind,
    method: &'static str,
    args: &[Value],
) -> EntityResult<Value> {
    entity.invoke(Operation::new(owner, method), args)
}

fn virtual_operation(mut actual: ViewKind, method: Operation) -> Operation {
    while actual != method.owner {
        if actual.declares_method(method.method) {
            return Operation::new(actual, method.method);
        }
        let Some(parent) = actual.parent() else { break };
        actual = parent;
    }
    method
}

pub(crate) fn dispatch(
    entity: &mut dyn EntityAccess,
    operation: Operation,
    arguments: &mut [Value],
) -> EntityResult<Value> {
    let identity = entity.identity();
    let op = virtual_operation(identity.view, operation);
    let class = op.owner;
    let method = op.method;

    if class == CraftArmorStand
        && let Some(result) = armor_stand_rotation(entity, method, arguments)
    {
        return result;
    }

    match (class, method) {
        (CraftComplexPart, "get_last_damage_cause" | "set_last_damage_cause" | "is_valid") => {
            return dispatch_to_parent(entity, CraftEntity, method, arguments);
        }
        (
            CraftEnderDragonPart,
            "damage"
            | "damage_from_entity"
            | "damage_with_source"
            | "kill"
            | "get_health"
            | "set_health"
            | "heal"
            | "get_absorption_amount"
            | "set_absorption_amount"
            | "get_max_health"
            | "set_max_health"
            | "reset_max_health",
        ) => {
            return dispatch_to_parent(entity, CraftLivingEntity, method, arguments);
        }
        (AbstractProjectile, "does_bounce")
        | (CraftEndermite, "is_player_spawned")
        | (CraftHorse, "is_carrying_chest")
        | (CraftHumanEntity, "set_window_property" | "has_discovered_recipe")
        | (CraftGuardian, "is_elder") => return Ok(Value::Bool(false)),
        (CraftMinecartCommand, "is_op") => return Ok(Value::Bool(true)),
        (AbstractProjectile, "set_bounce")
        | (CraftEndermite, "set_player_spawned")
        | (CraftLeash, "set_facing_direction")
        | (CraftMinecartCommand, "send_message" | "send_messages") => return Ok(Value::Unit),
        (CraftLeash, "get_facing" | "get_attached_face") => {
            return Ok(Value::Face(BlockFace::SelfFace));
        }
        (CraftHorse, "get_variant") => return Ok(Value::Text("horse".into())),
        (CraftCamel, "get_variant") => return Ok(Value::Text("camel".into())),
        (CraftDonkey, "get_variant") => return Ok(Value::Text("donkey".into())),
        (CraftLlama, "get_variant") => return Ok(Value::Text("llama".into())),
        (CraftAbstractHorse, "set_variant")
        | (CraftAbstractSkeleton, "set_skeleton_type")
        | (CraftHorse, "set_carrying_chest")
        | (CraftGuardian, "set_elder") => {
            return Err(EntityError::Unsupported("Cannot change the entity subtype"));
        }
        (CraftBoat, "get_wood_type" | "get_boat_type") => {
            let key = identity
                .entity_type
                .key()
                .and_then(|key| key.strip_prefix("minecraft:"))
                .ok_or(EntityError::IllegalState("Boat has no registry key"))?;
            let material = ["_chest_boat", "_chest_raft", "_boat", "_raft"]
                .into_iter()
                .find_map(|suffix| key.strip_suffix(suffix))
                .ok_or(EntityError::IllegalState(
                    "Entity type is not a boat or raft",
                ))?;
            let value = if method == "get_wood_type" {
                match material {
                    "spruce" => "redwood",
                    "birch" | "jungle" | "acacia" | "dark_oak" => material,
                    _ => "generic",
                }
            } else {
                match material {
                    "oak" | "spruce" | "birch" | "jungle" | "acacia" | "cherry" | "dark_oak"
                    | "mangrove" | "bamboo" => material,
                    _ => {
                        return Err(EntityError::IllegalState(
                            "Boat has no legacy Bukkit boat type",
                        ));
                    }
                }
            };
            return Ok(Value::Text(value.into()));
        }
        (CraftBoat, "set_wood_type" | "set_boat_type") => {
            return Err(EntityError::Unsupported(
                "Changing boat type requires spawning a new entity",
            ));
        }
        (CraftMinecartHopper, "get_pickup_cooldown" | "set_pickup_cooldown") => {
            return Err(EntityError::Unsupported(
                "Hopper minecarts don't have cooldowns",
            ));
        }
        (CraftMinecartCommand, "set_op") => {
            return Err(EntityError::Unsupported(
                "Cannot change operator status of a minecart",
            ));
        }
        (CraftHumanEntity, "copy" | "copy_at") => {
            return Err(EntityError::Unsupported("Cannot copy human entities"));
        }
        (
            CraftHumanEntity,
            "release_left_shoulder_entity"
            | "release_right_shoulder_entity"
            | "get_shoulder_entity_left"
            | "get_shoulder_entity_right",
        ) => return Ok(Value::Null),
        (CraftHumanEntity, "get_discovered_recipes") => return Ok(Value::List(Vec::new())),
        (CraftEntity, "get_world") => return Ok(Value::World(identity.world)),
        (CraftEntity, "get_type") => return Ok(Value::EntityType(identity.entity_type)),
        (CraftAbstractSkeleton | CraftIllusioner, "set_charging_attack") => {
            return invoke(entity, CraftMob, "set_aggressive", arguments);
        }
        (CraftAbstractVillager, "is_trading") => {
            return Ok(Value::Bool(
                read::<Option<super::EntityHandle>>(entity, class, "get_trader")?.is_some(),
            ));
        }
        (CraftAbstractVillager, "get_recipe" | "set_recipe") => {
            if let Some(Value::Int(index)) = arguments.first() {
                argument(
                    *index >= 0 && *index < read::<i32>(entity, class, "get_recipe_count")?,
                    "Recipe index is out of bounds",
                )?;
            }
        }
        (CraftAgeable, "can_breed") => {
            return Ok(Value::Bool(read::<i32>(entity, class, "get_age")? == 0));
        }
        (CraftAgeable, "set_breed") => {
            if let [Value::Bool(breed)] = arguments {
                if *breed || read::<bool>(entity, class, "is_adult")? {
                    return invoke(
                        entity,
                        class,
                        "set_age",
                        &[Value::Int(if *breed { 0 } else { 6000 })],
                    );
                }
                return Ok(Value::Unit);
            }
        }
        (CraftAgeable, "set_baby" | "set_adult") => {
            let adult = method == "set_adult";
            if read::<bool>(entity, class, "is_adult")? == adult {
                return Ok(Value::Unit);
            }
        }
        (CraftAbstractHorse, "is_eating_haystack") => {
            return invoke(entity, class, "is_eating_grass", arguments);
        }
        (CraftAbstractHorse, "set_eating_haystack") => {
            return invoke(entity, class, "set_eating_grass", arguments);
        }
        (CraftAbstractHorse, "get_owner_unique_id") => {
            return invoke(entity, class, "get_owner_uuid", arguments);
        }
        (CraftEnderman, "teleport_randomly") => {
            return invoke(entity, class, "teleport", arguments);
        }
        (CraftEnderSignal, "set_target_location") => {
            if let [Value::Location(location)] = arguments {
                return dispatch(
                    entity,
                    Operation::new(class, "set_target_location_with_update"),
                    &mut [Value::Location(*location), Value::Bool(true)],
                );
            }
        }
        (CraftHanging, "get_attached_face") => {
            let facing: BlockFace = read(entity, class, "get_facing")?;
            return Ok(Value::Face(match facing {
                BlockFace::North => BlockFace::South,
                BlockFace::South => BlockFace::North,
                BlockFace::East => BlockFace::West,
                BlockFace::West => BlockFace::East,
                BlockFace::Up => BlockFace::Down,
                BlockFace::Down => BlockFace::Up,
                face => face,
            }));
        }
        (CraftHanging, "set_facing_direction") => {
            if let [Value::Face(face)] = arguments {
                dispatch(
                    entity,
                    Operation::new(class, "try_set_facing_direction"),
                    &mut [Value::Face(*face), Value::Bool(false)],
                )?;
                return Ok(Value::Unit);
            }
        }
        (CraftHanging | CraftItemFrame, "try_set_facing_direction") => {
            if let [Value::Face(face), Value::Bool(_)] = arguments {
                let horizontal = matches!(
                    face,
                    BlockFace::North | BlockFace::South | BlockFace::East | BlockFace::West
                );
                argument(
                    horizontal
                        || class == CraftItemFrame
                            && matches!(face, BlockFace::Up | BlockFace::Down),
                    "Invalid facing direction",
                )?;
            }
        }
        (CraftLeash, "try_set_facing_direction") => {
            if let [Value::Face(face), Value::Bool(force)] = arguments {
                argument(*face == BlockFace::SelfFace, "Invalid facing direction")?;
                if *force || identity.generation {
                    return Ok(Value::Bool(true));
                }
            }
        }
        (CraftBoat | CraftMinecart, "set_max_speed") | (CraftBoat, "set_occupied_deceleration") => {
            if let [Value::Double(speed)] = arguments
                && (*speed < 0.0 || speed.is_nan())
            {
                return Ok(Value::Unit);
            }
        }
        (CraftItemFrame, "set_item") => {
            if let [item] = arguments {
                return invoke(
                    entity,
                    class,
                    "set_item_with_play_sound",
                    &[item.clone(), Value::Bool(true)],
                );
            }
        }
        (CraftFireball, "get_direction" | "get_power") => {
            return invoke(entity, class, "get_acceleration", arguments);
        }
        (CraftFireball, "set_power") => {
            return invoke(entity, class, "set_acceleration", arguments);
        }
        (CraftFireball, "set_direction") if let [Value::Vector(vector)] = arguments => {
            return set_fireball_direction(entity, *vector);
        }
        (CraftMinecartCommand, "set_command") => {
            if let [value @ Value::Null] = arguments {
                *value = Value::Text(String::new());
            }
        }
        (CraftLivingEntity, "set_health") => {
            if let [Value::Double(health)] = arguments {
                // Bukkit narrows to float before validating, including subnormal values.
                let narrowed = f64::from(*health as f32);
                argument(
                    narrowed >= 0.0 && narrowed <= read::<f64>(entity, class, "get_max_health")?,
                    "Health must be between zero and maximum health",
                )?;
                *health = narrowed;
            }
        }
        (CraftLivingEntity, "get_health") => {
            let health = read::<f64>(entity, class, method)?;
            let maximum = read::<f64>(entity, class, "get_max_health")?;
            // Java min/max propagate NaN. No clamp bounds are constructed from live data.
            return Ok(Value::Double(if health.is_nan() || maximum.is_nan() {
                f64::NAN
            } else {
                health.max(0.0).min(maximum)
            }));
        }
        (CraftLivingEntity, "set_absorption_amount") => {
            if let [Value::Double(amount)] = arguments {
                argument(
                    *amount >= 0.0 && amount.is_finite(),
                    "Absorption must be finite and nonnegative",
                )?;
            }
        }
        (CraftLivingEntity, "set_max_health") => {
            if let [Value::Double(amount)] = arguments {
                argument(*amount > 0.0, "Maximum health must be positive")?;
            }
        }
        (CraftLivingEntity, "kill" | "damage_with_source") => {
            if identity.generation {
                return Err(EntityError::IllegalState(
                    "Cannot kill or damage during world generation",
                ));
            }
        }
        (CraftLivingEntity, "damage" | "damage_from_entity")
        | (CraftLivingEntity, "attack" | "swing_main_hand" | "swing_off_hand" | "swing_hand") => {
            state(
                !identity.generation,
                "Operation is unavailable during world generation",
            )?;
        }
        (CraftAbstractHorse, "set_domestication") => {
            if let [Value::Int(value)] = arguments {
                argument(
                    *value >= 0 && *value <= read::<i32>(entity, class, "get_max_domestication")?,
                    "Domestication must be between zero and maximum domestication",
                )?;
            }
        }
        (CraftAbstractHorse, "set_max_domestication") => {
            if let [Value::Int(value)] = arguments {
                argument(*value > 0, "Maximum domestication must be positive")?;
            }
        }
        (CraftAbstractHorse, "set_jump_strength") => {
            if let [Value::Double(value)] = arguments {
                argument(*value >= 0.0, "Jump strength must be nonnegative")?;
                // The adapter applies the base attribute. The engine clamps its effective value.
            }
        }
        (CraftAbstractCubeMob, "set_size") => {
            if let [Value::Int(size)] = arguments {
                *size = (*size).clamp(1, 127);
            }
        }
        (CraftAreaEffectCloud, "set_radius") => {
            if let [Value::Float(radius)] = arguments {
                *radius = radius.clamp(0.0, 32.0);
            }
        }
        (CraftDisplay, "set_teleport_duration") => {
            if let [Value::Int(duration)] = arguments {
                argument(
                    (0..=59).contains(duration),
                    "Teleport duration must be in 0..=59",
                )?;
            }
        }
        (CraftCreeper, "set_fuse_ticks") => {
            if let [Value::Int(ticks)] = arguments {
                argument(
                    *ticks >= 0 && *ticks <= read::<i32>(entity, class, "get_max_fuse_ticks")?,
                    "Fuse ticks must be between zero and maximum fuse ticks",
                )?;
            }
        }
        (CraftEnderSignal, "set_target_location_with_update") => {
            if let [Value::Location(location), Value::Bool(_)] = arguments {
                argument(
                    location.world == Some(identity.world),
                    "Cannot target EnderSignal across worlds",
                )?;
            }
        }
        (CraftEnderDragon, "set_podium") => {
            if let [Value::Location(location)] = arguments {
                argument(
                    location.world.is_none_or(|world| world == identity.world),
                    "Cannot set a podium in a different world",
                )?;
            }
        }
        (CraftHumanEntity, "sleep") => {
            if let [Value::Location(location), Value::Bool(_)] = arguments {
                argument(location.world.is_some(), "Location needs to be in a world")?;
                argument(
                    location.world == Some(identity.world),
                    "Cannot sleep across worlds",
                )?;
            }
        }
        (CraftHumanEntity, "wakeup" | "get_bed_location") => {
            state(
                read(entity, CraftLivingEntity, "is_sleeping")?,
                "Entity is not sleeping",
            )?;
        }
        (CraftHumanEntity, "start_riptide_attack") => {
            if let [Value::Int(duration), Value::Float(damage), _] = arguments {
                argument(*duration > 0, "Duration must be greater than zero")?;
                argument(*damage >= 0.0, "Damage must be nonnegative")?;
            }
        }
        (CraftHumanEntity, "drop_item_from_index") => {
            if let [Value::Int(slot), Value::Int(amount), ..] = arguments {
                argument(
                    *slot >= 0 && *slot < read::<i32>(entity, class, "inventory_size")?,
                    "Slot is outside the player inventory",
                )?;
                if *amount <= 0 {
                    return Ok(Value::Null);
                }
            }
        }
        (CraftHumanEntity, "drop_item_from_slot") => {
            if matches!(arguments, [_, Value::Int(i32::MIN..=0), ..]) {
                return Ok(Value::Null);
            }
        }
        (CraftHumanEntity, "can_use_equipment_slot") => {
            if matches!(
                arguments,
                [Value::Slot(EquipmentSlot::Body | EquipmentSlot::Saddle)]
            ) {
                return Ok(Value::Bool(false));
            }
            return invoke(entity, CraftLivingEntity, method, arguments);
        }
        (CraftHumanEntity, "open_merchant") => {
            if let [Value::Entity(merchant), ..] = arguments {
                let merchant = related(entity, *merchant)?;
                argument(
                    merchant.world == identity.world,
                    "Merchant is in a different world",
                )?;
            }
        }
        (CraftMannequin, "set_pose") => {
            if let [Value::Text(pose), _] = arguments {
                argument(
                    matches!(
                        pose.as_str(),
                        "standing" | "sneaking" | "swimming" | "fall_flying" | "sleeping"
                    ),
                    "Invalid mannequin pose",
                )?;
            }
        }
        (CraftMinecartMobSpawner, "set_spawned_type") => {
            argument(
                !matches!(arguments, [Value::EntityType(EntityType::Unknown)]),
                "Cannot spawn EntityType.UNKNOWN from a spawner",
            )?;
        }
        (CraftMinecartMobSpawner, "set_min_spawn_delay") => {
            if let [Value::Int(delay)] = arguments {
                argument(
                    *delay <= read::<i32>(entity, class, "get_max_spawn_delay")?,
                    "Minimum spawn delay exceeds maximum spawn delay",
                )?;
            }
        }
        (CraftMinecartMobSpawner, "set_max_spawn_delay") => {
            if let [Value::Int(delay)] = arguments {
                argument(
                    *delay > 0 && *delay >= read::<i32>(entity, class, "get_min_spawn_delay")?,
                    "Maximum spawn delay must be positive and at least minimum spawn delay",
                )?;
            }
        }
        (CraftArmorStand, "get_item" | "set_item") => {
            argument(
                !matches!(arguments.first(), Some(Value::Slot(EquipmentSlot::Body))),
                "Armor stands do not have a body item slot",
            )?;
        }
        (
            CraftArmorStand,
            "add_equipment_lock"
            | "remove_equipment_lock"
            | "has_equipment_lock"
            | "get_disabled_slots"
            | "set_disabled_slots"
            | "add_disabled_slots"
            | "remove_disabled_slots"
            | "is_slot_disabled",
        ) => {
            return armor_stand_slots(entity, op, arguments);
        }
        (CraftAllay, "start_dancing_at") => {
            let material_op = Operation::new(class, "block_material_at");
            let material = String::decode(entity.invoke(material_op, arguments)?, material_op)?;
            argument(
                material == "minecraft:jukebox",
                "The block at the location must be a jukebox",
            )?;
        }
        (CraftLivingEntity, "launch_projectile") => {
            state(
                !identity.generation,
                "Cannot launch a projectile during world generation",
            )?;
            if let [Value::EntityType(kind), velocity, _] = arguments {
                use EntityType::*;
                let supported = matches!(
                    kind,
                    Snowball
                        | Egg
                        | EnderPearl
                        | Arrow
                        | SpectralArrow
                        | Trident
                        | SplashPotion
                        | LingeringPotion
                        | ExperienceBottle
                        | Fireball
                        | SmallFireball
                        | WitherSkull
                        | DragonFireball
                        | WindCharge
                        | BreezeWindCharge
                        | LlamaSpit
                        | ShulkerBullet
                        | FireworkRocket
                ) || *kind == FishingBobber && identity.view.is_a(CraftHumanEntity);
                argument(supported, "Unsupported projectile type")?;
                if matches!(velocity, Value::Vector(_)) {
                    validate_limits(CraftEntity, "set_velocity", std::slice::from_ref(velocity))?;
                }
            }
        }
        (CraftLivingEntity, "set_active_item_remaining_time") => {
            if let [Value::Int(ticks)] = arguments {
                argument(
                    *ticks >= 0
                        && *ticks <= read::<i32>(entity, class, "active_item_use_duration")?,
                    "Remaining use time must be between zero and the item's use duration",
                )?;
            }
        }
        (CraftFox, "set_first_trusted_player") if matches!(arguments, [Value::Null]) => {
            let second: Option<Value> = read(entity, class, "get_second_trusted_player")?;
            state(second.is_none(), "Must remove second trusted player first")?;
        }
        (CraftFox, "set_second_trusted_player") if !matches!(arguments, [Value::Null]) => {
            let first: Option<Value> = read(entity, class, "get_first_trusted_player")?;
            state(first.is_some(), "Must add first trusted player first")?;
        }
        (CraftHoglin, "get_conversion_time") => {
            state(
                read(entity, class, "is_converting")?,
                "Entity not converting",
            )?;
        }
        (CraftFishHook, _) => validate_fishing(entity, method, arguments)?,
        _ => {}
    }

    validate_limits(class, method, arguments)?;
    validate_required_values(class, method, arguments)?;
    validate_references(entity, class, method, arguments)?;
    entity.invoke(op, arguments)
}

fn dispatch_to_parent(
    entity: &mut dyn EntityAccess,
    owner: ViewKind,
    method: &'static str,
    args: &mut [Value],
) -> EntityResult<Value> {
    let parent = read(entity, CraftComplexPart, "get_parent")?;
    entity.with_related(parent, &mut |parent| {
        require_view(parent.identity().view, owner)?;
        dispatch(parent, Operation::new(owner, method), args)
    })
}

fn related(
    entity: &mut dyn EntityAccess,
    handle: super::EntityHandle,
) -> EntityResult<super::EntityIdentity> {
    if handle.0 == 0 {
        return Err(EntityError::InvalidHandle(handle));
    }
    entity.related(handle)
}

fn validate_references(
    entity: &mut dyn EntityAccess,
    class: ViewKind,
    method: &str,
    args: &[Value],
) -> EntityResult<()> {
    let expected = match (class, method) {
        (CraftCreaking, "activate") => CraftPlayer,
        (CraftMob | CraftGuardian, "set_target")
        | (CraftAbstractSkeleton | CraftIllusioner, "ranged_attack") => CraftLivingEntity,
        (CraftLlama, "join_caravan") => CraftLlama,
        (PaperSchoolableFish, "start_following") => PaperSchoolableFish,
        (AbstractProjectile, "can_hit_entity" | "hit_entity" | "hit_entity_at" | "set_shooter")
        | (CraftAbstractArrow, "set_shooter_with_pickup_status")
        | (CraftEnderman, "teleport_towards")
        | (CraftFishHook, "set_hooked_entity")
        | (CraftFrog, "set_tongue_target")
        | (CraftCreeper, "ignite_with_entity")
        | (CraftHumanEntity, "can_critical_attack")
        | (CraftLivingEntity, "attack" | "set_leash_holder")
        | (CraftEntity, "add_passenger" | "remove_passenger") => CraftEntity,
        _ => return Ok(()),
    };
    if let Some(Value::Entity(handle)) = args.first() {
        require_view(related(entity, *handle)?.view, expected)?;
    }
    Ok(())
}

fn validate_limits(class: ViewKind, method: &str, args: &[Value]) -> EntityResult<()> {
    match (class, method, args) {
        (CraftAnimals, "set_love_mode_ticks", [Value::Int(ticks)])
        | (CraftGlowSquid, "set_dark_ticks_remaining", [Value::Int(ticks)])
        | (CraftMinecartFurnace, "set_fuel", [Value::Int(ticks)])
        | (CraftCreeper, "set_max_fuse_ticks" | "set_explosion_radius", [Value::Int(ticks)])
        | (CraftFallingBlock, "set_max_damage", [Value::Int(ticks)])
        | (
            CraftLivingEntity,
            "set_arrow_cooldown"
            | "set_bee_stinger_cooldown"
            | "set_bee_stingers_in_body"
            | "set_no_action_ticks",
            [Value::Int(ticks)],
        )
        | (CraftLivingEntity, "set_arrows_in_body", [Value::Int(ticks), ..])
        | (
            CraftHumanEntity,
            "set_cooldown_by_item_stack_and_int" | "set_cooldown_by_key_and_int",
            [_, Value::Int(ticks)],
        ) => argument(*ticks >= 0, "Value must be nonnegative"),
        (CraftGhast, "set_explosion_power", [Value::Int(power)]) => argument(
            (0..=127).contains(power),
            "Explosion power must be in 0..=127",
        ),
        (CraftMinecartTNT, "explode_with_power", [Value::Double(power)]) => argument(
            (0.0..=25.0).contains(power),
            "Explosion power must be in 0..=25",
        ),
        (CraftGuardian, "set_laser_ticks", [Value::Int(ticks)]) => {
            argument(*ticks >= -10, "Laser ticks must be at least -10")
        }
        (CraftLlama, "set_strength", [Value::Int(strength)]) => argument(
            (1..=5).contains(strength),
            "Llama strength must be in 1..=5",
        ),
        (CraftItemFrame, "set_item_drop_chance", [Value::Float(chance)]) => {
            argument((0.0..=1.0).contains(chance), "Drop chance must be in 0..=1")
        }
        (CraftFallingBlock, "set_damage_per_block", [Value::Float(damage)]) => {
            argument(*damage >= 0.0, "Damage per block must be nonnegative")
        }
        (CraftAbstractArrow, "set_damage", [Value::Double(damage)]) => {
            argument(*damage >= 0.0, "Arrow damage must be nonnegative")
        }
        (CraftAbstractArrow, "set_pierce_level", [Value::Int(level)]) => {
            argument((0..=127).contains(level), "Pierce level must be in 0..=127")
        }
        (CraftEntity, "set_velocity", [Value::Vector(vector)]) => argument(
            vector.x.is_finite() && vector.y.is_finite() && vector.z.is_finite(),
            "Velocity must be finite",
        ),
        (CraftLivingEntity, "knockback", [Value::Double(strength), ..]) => {
            argument(*strength > 0.0, "Knockback strength must be positive")
        }
        (
            CraftEntity | CraftItem | CraftAbstractArrow | CraftFallingBlock,
            "set_ticks_lived",
            [Value::Int(ticks)],
        ) => argument(*ticks > 0, "Ticks lived must be positive"),
        _ => Ok(()),
    }
}

fn validate_fishing(
    entity: &mut dyn EntityAccess,
    method: &str,
    args: &[Value],
) -> EntityResult<()> {
    let class = CraftFishHook;
    match (method, args) {
        ("set_min_wait_time" | "set_min_lure_time", [Value::Int(min)]) => {
            let max = if method == "set_min_wait_time" {
                "get_max_wait_time"
            } else {
                "get_max_lure_time"
            };
            argument(
                *min >= 0 && *min <= read::<i32>(entity, class, max)?,
                "Minimum time must be between zero and maximum time",
            )
        }
        ("set_max_wait_time" | "set_max_lure_time", [Value::Int(max)]) => {
            let min = if method == "set_max_wait_time" {
                "get_min_wait_time"
            } else {
                "get_min_lure_time"
            };
            argument(
                *max >= 0 && *max >= read::<i32>(entity, class, min)?,
                "Maximum time must be nonnegative and at least minimum time",
            )
        }
        ("set_wait_time_range" | "set_lure_time", [Value::Int(min), Value::Int(max)]) => argument(
            *min >= 0 && min <= max,
            "Times must be ordered and nonnegative",
        ),
        ("set_min_lure_angle", [Value::Float(min)]) => argument(
            *min <= read::<f32>(entity, class, "get_max_lure_angle")?,
            "Minimum angle exceeds maximum angle",
        ),
        ("set_max_lure_angle", [Value::Float(max)]) => argument(
            *max >= read::<f32>(entity, class, "get_min_lure_angle")?,
            "Maximum angle is below minimum angle",
        ),
        ("set_lure_angle", [Value::Float(min), Value::Float(max)]) => {
            argument(min <= max, "Minimum angle exceeds maximum angle")
        }
        ("set_bite_chance", [Value::Double(chance)]) => {
            argument((0.0..=1.0).contains(chance), "Bite chance must be in 0..=1")
        }
        ("set_time_until_bite", [Value::Int(ticks)]) => {
            argument(*ticks >= 1, "Time until bite must be at least one tick")
        }
        ("set_max_fish_hook_distance", [Value::Float(distance)]) => argument(
            *distance > 0.0 && distance.is_finite(),
            "Maximum fishing distance must be finite and positive",
        ),
        ("retrieve", [Value::Slot(slot)]) => argument(
            matches!(slot, EquipmentSlot::Hand | EquipmentSlot::OffHand),
            "Fishing requires a hand slot",
        ),
        _ => Ok(()),
    }
}

fn validate_required_values(class: ViewKind, method: &str, args: &[Value]) -> EntityResult<()> {
    let arg = match (class, method) {
        (CraftCat, "set_cat_type" | "set_sound_variant" | "set_collar_color")
        | (CraftCow | CraftChicken, "set_variant" | "set_sound_variant")
        | (CraftFrog, "set_variant")
        | (CraftCushion | CraftLlama, "set_color")
        | (CraftHorse, "set_color" | "set_style")
        | (CraftBlockDisplay, "set_block")
        | (CraftMannequin, "set_profile" | "set_skin_parts")
        | (CraftFallingBlock, "set_block_data" | "set_block_state")
        | (CraftTextDisplay, "set_alignment")
        | (CraftMinecartMobSpawner, "set_spawned_entry" | "add_potential_entry")
        | (CraftLivingEntity, "kill")
        | (
            CraftHumanEntity,
            "open_merchant"
            | "open_inventory"
            | "open_inventory_view"
            | "drop_item_stack"
            | "firework_boost"
            | "has_cooldown_by_material"
            | "has_cooldown_by_item_stack"
            | "get_cooldown_by_material"
            | "get_cooldown_by_item_stack"
            | "get_cooldown_by_key"
            | "set_cooldown_by_item_stack_and_int"
            | "set_cooldown_by_key_and_int",
        )
        | (CraftAbstractArrow, "set_pickup_status" | "set_weapon" | "set_item_stack") => 0,
        (CraftLivingEntity, "damage_with_source") => 1,
        _ => return Ok(()),
    };
    argument(
        !matches!(args.get(arg), Some(Value::Null) | None),
        "Required argument is missing",
    )
}

fn set_fireball_direction(entity: &mut dyn EntityAccess, vector: Vec3) -> EntityResult<Value> {
    let length =
        |vector: Vec3| (vector.x * vector.x + vector.y * vector.y + vector.z * vector.z).sqrt();
    let scale = |vector: Vec3, factor: f64| Vec3 {
        x: vector.x * factor,
        y: vector.y * factor,
        z: vector.z * factor,
    };

    if vector.x == 0.0 && vector.y == 0.0 && vector.z == 0.0 {
        return invoke(
            entity,
            CraftFireball,
            "set_direction_motion",
            &[Value::Vector(vector), Value::Vector(vector)],
        );
    }

    let direction = scale(vector, 1.0 / length(vector));
    let velocity = scale(
        direction,
        length(read(entity, CraftEntity, "get_velocity")?),
    );
    validate_limits(CraftEntity, "set_velocity", &[Value::Vector(velocity)])?;
    // The Craft getter reads delta movement, so it sees the newly calculated velocity.
    let acceleration = scale(direction, length(velocity));
    invoke(
        entity,
        CraftFireball,
        "set_direction_motion",
        &[Value::Vector(velocity), Value::Vector(acceleration)],
    )
}

fn armor_stand_rotation(
    entity: &mut dyn EntityAccess,
    method: &str,
    args: &[Value],
) -> Option<EntityResult<Value>> {
    const JOINTS: [[&str; 4]; 6] = [
        [
            "get_body_pose",
            "set_body_pose",
            "get_body_rotations",
            "set_body_rotations",
        ],
        [
            "get_head_pose",
            "set_head_pose",
            "get_head_rotations",
            "set_head_rotations",
        ],
        [
            "get_left_arm_pose",
            "set_left_arm_pose",
            "get_left_arm_rotations",
            "set_left_arm_rotations",
        ],
        [
            "get_right_arm_pose",
            "set_right_arm_pose",
            "get_right_arm_rotations",
            "set_right_arm_rotations",
        ],
        [
            "get_left_leg_pose",
            "set_left_leg_pose",
            "get_left_leg_rotations",
            "set_left_leg_rotations",
        ],
        [
            "get_right_leg_pose",
            "set_right_leg_pose",
            "get_right_leg_rotations",
            "set_right_leg_rotations",
        ],
    ];
    fn map(vector: Vec3, f: impl Fn(f64) -> f64) -> Vec3 {
        Vec3 {
            x: f(vector.x),
            y: f(vector.y),
            z: f(vector.z),
        }
    }

    let [get_pose, set_pose, get_rotation, set_rotation] =
        JOINTS.into_iter().find(|joint| joint.contains(&method))?;
    let class = CraftArmorStand;
    if method == get_pose {
        return Some(
            read::<Vec3>(entity, class, get_rotation)
                .map(|rotation| Value::Vector(map(rotation, f64::to_radians))),
        );
    }
    if method == get_rotation {
        return None;
    }
    let [Value::Vector(rotation)] = args else {
        return Some(Err(EntityError::IllegalArgument("Rotation is missing")));
    };
    let degrees = if method == set_pose {
        map(*rotation, f64::to_degrees)
    } else {
        *rotation
    };
    let wrapped = map(degrees, |angle| {
        let angle = angle as f32;
        if angle.is_finite() {
            f64::from(angle % 360.0)
        } else {
            0.0
        }
    });
    Some(invoke(
        entity,
        class,
        set_rotation,
        &[Value::Vector(wrapped)],
    ))
}

const SLOTS: [EquipmentSlot; 8] = [
    EquipmentSlot::Hand,
    EquipmentSlot::OffHand,
    EquipmentSlot::Feet,
    EquipmentSlot::Legs,
    EquipmentSlot::Chest,
    EquipmentSlot::Head,
    EquipmentSlot::Body,
    EquipmentSlot::Saddle,
];

fn slot_bit(slot: EquipmentSlot) -> u32 {
    match slot {
        EquipmentSlot::Hand => 0,
        EquipmentSlot::Feet => 1,
        EquipmentSlot::Legs => 2,
        EquipmentSlot::Chest => 3,
        EquipmentSlot::Head => 4,
        EquipmentSlot::OffHand => 5,
        EquipmentSlot::Body => 6,
        EquipmentSlot::Saddle => 7,
    }
}

fn disabled_slots(entity: &mut dyn EntityAccess, mask: i32) -> EntityResult<Vec<EquipmentSlot>> {
    let arms = read::<bool>(entity, CraftArmorStand, "has_arms")?;
    Ok(SLOTS
        .into_iter()
        .filter(|&slot| {
            mask & (1 << slot_bit(slot)) != 0
                || !arms && matches!(slot, EquipmentSlot::Hand | EquipmentSlot::OffHand)
        })
        .collect())
}

fn armor_stand_slots(
    entity: &mut dyn EntityAccess,
    op: Operation,
    args: &[Value],
) -> EntityResult<Value> {
    let class = CraftArmorStand;
    let set_mask = |entity: &mut dyn EntityAccess, mask| {
        invoke(
            entity,
            class,
            "set_disabled_slots_mask",
            &[Value::Int(mask)],
        )
    };
    let encode_slots = |slots: Vec<EquipmentSlot>| -> i32 {
        slots
            .into_iter()
            .filter(|&slot| slot != EquipmentSlot::OffHand)
            .fold(0_i32, |mask, slot| {
                mask.wrapping_add(0x010101 << slot_bit(slot))
            })
    };

    if op.method == "set_disabled_slots"
        && let [slots] = args
    {
        let slots = Vec::<EquipmentSlot>::decode(slots.clone(), op)?;
        return set_mask(entity, encode_slots(slots));
    }

    let mask: i32 = read(entity, class, "get_disabled_slots_mask")?;
    match (op.method, args) {
        (
            "add_equipment_lock" | "remove_equipment_lock" | "has_equipment_lock",
            [Value::Slot(slot), Value::Text(lock)],
        ) => {
            let offset = match lock.as_str() {
                "adding_or_changing" => 0,
                "removing_or_changing" => 8,
                "adding" => 16,
                _ => return Err(EntityError::IllegalArgument("Invalid equipment lock")),
            };
            let bit = 1 << (slot_bit(*slot) + offset);
            match op.method {
                "add_equipment_lock" => set_mask(entity, mask | bit),
                "remove_equipment_lock" => set_mask(entity, mask & !bit),
                _ => Ok(Value::Bool(mask & bit != 0)),
            }
        }
        ("get_disabled_slots", []) => Ok(disabled_slots(entity, mask)?.encode()),
        ("is_slot_disabled", [Value::Slot(slot)]) => {
            Ok(Value::Bool(disabled_slots(entity, mask)?.contains(slot)))
        }
        ("add_disabled_slots" | "remove_disabled_slots", [slots]) => {
            let mut disabled = disabled_slots(entity, mask)?;
            let slots = Vec::<EquipmentSlot>::decode(slots.clone(), op)?;
            if op.method == "add_disabled_slots" {
                for slot in slots {
                    if !disabled.contains(&slot) {
                        disabled.push(slot);
                    }
                }
            } else {
                disabled.retain(|slot| !slots.contains(slot));
            }
            set_mask(entity, encode_slots(disabled))
        }
        _ => Err(EntityError::InvalidResponse(op)),
    }
}
