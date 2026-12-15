use std::collections::BTreeMap;

use super::*;

pub(crate) type Access<'a> = &'a mut dyn EntityAccess;
pub(crate) type Reply = Result<Value, Error>;

pub(crate) fn member(
    access: Access<'_>,
    entity: EntityHandle,
    name: &'static str,
    args: &[Value],
) -> Reply {
    access.call(entity, NativeCall::Member(name), args)
}

pub(crate) fn effect(
    access: Access<'_>,
    entity: EntityHandle,
    name: &'static str,
    args: &[Value],
) -> Result<(), Error> {
    match member(access, entity, name, args)? {
        Value::Unit => Ok(()),
        _ => Err(Error::InvalidResult(name)),
    }
}

pub(crate) fn set(
    access: Access<'_>,
    entity: EntityHandle,
    field: &'static str,
    value: Value,
) -> Reply {
    access.write(entity, field, value)?;
    Ok(Value::Unit)
}

fn registry_set(
    access: Access<'_>,
    entity: EntityHandle,
    registry: &'static str,
    field: &'static str,
    value: &Value,
) -> Reply {
    let Value::Key(key) = value else {
        return Err(Error::InvalidArgument(registry));
    };
    if !access.registry_contains(registry, key) {
        return Err(Error::UnregisteredKey(key.clone()));
    }
    set(access, entity, field, value.clone())
}

pub(crate) fn execute(
    method: &Method,
    access: Access<'_>,
    entity: EntityHandle,
    args: &[Value],
) -> Option<Reply> {
    use EntityClass::*;
    let name = method.name;
    match method.class {
        CraftWolf => wolf(access, entity, name, args),
        CraftVillager | CraftVillagerZombie => villager(access, entity, method.class, name, args),
        CraftWarden => Some(warden(access, entity, name, args)),
        CraftPlayer => super::player::execute(access, entity, name, args),
        _ => other(access, entity, method.class, name, args),
    }
}

fn wolf(access: Access<'_>, entity: EntityHandle, name: &str, args: &[Value]) -> Option<Reply> {
    Some(match (name, args) {
        ("setAngry", [Value::Bool(angry)]) => member(
            access,
            entity,
            if *angry {
                "startPersistentAngerTimer"
            } else {
                "stopBeingAngry"
            },
            &[],
        ),
        ("getCollarColor", []) => access.read(entity, "collarColorId").and_then(|color| {
            let id = u8::try_from(color.int()?)
                .ok()
                .and_then(DyeColor::from_wool_data);
            id.map(Value::Color)
                .ok_or(Error::InvalidResult("collar dye ID"))
        }),
        ("setCollarColor", [Value::Color(color)]) => member(
            access,
            entity,
            "setCollarColor",
            &[Value::Int(i32::from(color.wool_data()))],
        ),
        ("setCollarColor", [_]) => Err(Error::InvalidArgument("collar color")),
        ("getVariant", []) => access.read(entity, "variant"),
        ("setVariant", [value]) => registry_set(access, entity, "wolf_variant", "variant", value),
        ("getSoundVariant", []) => access.read(entity, "soundVariant"),
        ("setSoundVariant", [value]) => {
            registry_set(access, entity, "wolf_sound_variant", "soundVariant", value)
        }
        _ => return None,
    })
}

fn villager(
    access: Access<'_>,
    entity: EntityHandle,
    class: EntityClass,
    name: &str,
    args: &[Value],
) -> Option<Reply> {
    if class == EntityClass::CraftVillagerZombie
        && !matches!(
            name,
            "getVillagerProfession"
                | "setVillagerProfession"
                | "getVillagerType"
                | "setVillagerType"
        )
    {
        return other(access, entity, class, name, args);
    }
    Some(match (name, args) {
        ("getProfession" | "getVillagerProfession", []) => {
            access.read(entity, "villagerData.profession")
        }
        ("setProfession" | "setVillagerProfession", [value]) => registry_set(
            access,
            entity,
            "villager_profession",
            "villagerData.profession",
            value,
        ),
        ("getVillagerType", []) => access.read(entity, "villagerData.type"),
        ("setVillagerType", [value]) => {
            registry_set(access, entity, "villager_type", "villagerData.type", value)
        }
        ("getVillagerLevel", []) => access.read(entity, "villagerData.level"),
        ("setVillagerLevel", [Value::Int(level @ 1..=5)]) => {
            set(access, entity, "villagerData.level", Value::Int(*level))
        }
        ("setVillagerLevel", [_]) => Err(Error::InvalidArgument(
            "villager level must be between 1 and 5",
        )),
        ("increaseLevel", [Value::Int(amount)]) => villager_level_up(access, entity, *amount),
        ("addTrades", [Value::Int(amount)]) => {
            member(access, entity, "updateTrades", &[Value::Int(*amount)])
        }
        ("sleep", [Value::Location(location)]) => villager_sleep(access, entity, location),
        ("wakeup", []) => (|| {
            require_state(
                access.read(entity, "sleeping")?.bool()?,
                "villager is awake",
            )?;
            require_state(
                !access.read(entity, "generation")?.bool()?,
                "villager is in world generation",
            )?;
            member(access, entity, "stopSleeping", &[])
        })(),
        ("shakeHead", []) => member(access, entity, "setUnhappy", &[]),
        (
            "getReputation" | "getReputations" | "setReputation" | "setReputations"
            | "clearReputations",
            _,
        ) => villager_reputation(access, entity, name, args),
        ("remove", []) => (|| {
            effect(access, entity, "releaseAllPois", &[])?;
            member(access, entity, "remove", &[])
        })(),
        ("zombify", []) => member(
            access,
            entity,
            "convertVillagerToZombieVillager",
            &[
                Value::Enum("TransformReason", "INFECTION".to_owned()),
                Value::Enum("SpawnReason", "CUSTOM".to_owned()),
            ],
        ),
        _ => return None,
    })
}

fn villager_level_up(access: Access<'_>, entity: EntityHandle, amount: i32) -> Reply {
    let level = access.read(entity, "villagerData.level")?.int()?;
    if !(1..=5).contains(&level) {
        return Err(Error::InvalidResult("villager level"));
    }
    // Java adds two ints before the clamp.
    let steps = level.wrapping_add(amount).clamp(1, 5) - level;
    for _ in 0..steps {
        effect(access, entity, "increaseMerchantCareer", &[])?;
    }
    Ok(Value::Bool(steps != 0))
}

fn villager_sleep(access: Access<'_>, entity: EntityHandle, location: &Location) -> Reply {
    let world = location.world.as_ref().ok_or(Error::UnknownWorld)?;
    if access.read(entity, "world")? != Value::Key(world.clone()) {
        return Err(Error::InvalidArgument("cannot sleep across worlds"));
    }
    require_state(
        !access.read(entity, "generation")?.bool()?,
        "villager is in world generation",
    )?;
    let pos = Value::BlockPos(location.block_position()?);
    if !member(access, entity, "isBed", std::slice::from_ref(&pos))?.bool()? {
        return Ok(Value::Bool(false));
    }
    effect(access, entity, "startSleeping", &[pos])?;
    Ok(Value::Bool(true))
}

fn villager_reputation(
    access: Access<'_>,
    entity: EntityHandle,
    name: &str,
    args: &[Value],
) -> Reply {
    if name == "clearReputations" {
        return set(access, entity, "gossipReputations", Value::Map(Vec::new()));
    }
    let Value::Map(reputations) = access.read(entity, "gossipReputations")? else {
        return Err(Error::InvalidResult("villager reputations"));
    };
    let mut reputations = reputations
        .into_iter()
        .map(|(key, value)| match key {
            Value::Uuid(uuid) => Ok((uuid, value)),
            _ => Err(Error::InvalidResult("villager reputation UUID")),
        })
        .collect::<Result<BTreeMap<_, _>, _>>()?;
    match (name, args) {
        ("getReputation", [Value::Uuid(uuid)]) => {
            return Ok(reputations.remove(uuid).unwrap_or_else(|| Value::Object {
                class: "Reputation".to_owned(),
                fields: Vec::new(),
            }));
        }
        ("getReputations", []) => {}
        ("setReputation", [Value::Uuid(uuid), reputation]) if *reputation != Value::Null => {
            reputations.insert(*uuid, reputation.clone());
        }
        ("setReputations", [Value::Map(updates)]) => {
            for (uuid, reputation) in updates {
                let Value::Uuid(uuid) = uuid else {
                    return Err(Error::InvalidArgument("villager reputation UUID"));
                };
                reputations.insert(*uuid, reputation.clone());
            }
        }
        _ => return Err(Error::InvalidArgument("villager reputation")),
    }
    let reputations = Value::Map(
        reputations
            .into_iter()
            .map(|(uuid, value)| (Value::Uuid(uuid), value))
            .collect(),
    );
    if name == "getReputations" {
        Ok(reputations)
    } else {
        set(access, entity, "gossipReputations", reputations)
    }
}

pub(crate) fn require_state(condition: bool, message: &'static str) -> Result<(), Error> {
    if condition {
        Ok(())
    } else {
        Err(Error::InvalidState(message))
    }
}

/// Anger values as owned by the entity runtime. Only UUIDs survive an unload.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WardenAnger {
    pub suspects: BTreeMap<EntityHandle, i32>,
    pub unloaded: BTreeMap<Uuid, i32>,
}

impl WardenAnger {
    pub const MAX_ANGER: i32 = 150;

    pub fn increase(&mut self, suspect: EntityHandle, uuid: Uuid, delta: i32) -> i32 {
        use std::collections::btree_map::Entry;
        match self.suspects.entry(suspect) {
            Entry::Occupied(mut entry) => {
                let anger = entry.get().wrapping_add(delta).min(Self::MAX_ANGER);
                entry.insert(anger);
                anger
            }
            Entry::Vacant(entry) => {
                let restored = self.unloaded.remove(&uuid).unwrap_or(0);
                let anger = delta.min(Self::MAX_ANGER).wrapping_add(restored);
                *entry.insert(anger)
            }
        }
    }

    pub fn highest(&self) -> i32 {
        let highest = self.suspects.values().copied().max().unwrap_or(0);
        if self.suspects.len() == 1 {
            highest
        } else {
            highest.max(0)
        }
    }

    pub fn active(&self, target: Option<EntityHandle>) -> i32 {
        target.map_or_else(
            || self.highest(),
            |entity| self.suspects.get(&entity).copied().unwrap_or(0),
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AngerLevel {
    Calm,
    Agitated,
    Angry,
}

impl AngerLevel {
    pub const fn for_anger(anger: i32) -> Self {
        match anger {
            80.. => Self::Angry,
            40.. => Self::Agitated,
            _ => Self::Calm,
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Calm => "CALM",
            Self::Agitated => "AGITATED",
            Self::Angry => "ANGRY",
        }
    }
}

fn warden(access: Access<'_>, entity: EntityHandle, name: &str, args: &[Value]) -> Reply {
    if let ("setDisturbanceLocation", [Value::Location(location)]) = (name, args) {
        return member(
            access,
            entity,
            "setDisturbanceLocation",
            &[Value::BlockPos(location.block_position()?)],
        );
    }
    if name == "getEntityAngryAt" {
        return member(access, entity, "getEntityAngryAt", &[]);
    }
    let Value::WardenAnger(mut state) = access.read(entity, "angerManagement")? else {
        return Err(Error::InvalidResult("warden anger management"));
    };
    match (name, args) {
        ("getHighestAnger", []) => Ok(Value::Int(state.highest())),
        ("getAnger", [Value::Entity(target)]) => Ok(Value::Int(state.active(Some(*target)))),
        ("getAnger" | "getAngerLevel", []) => {
            let target = match access.read(entity, "target")? {
                Value::Entity(handle) => Some(handle),
                Value::Null => None,
                _ => return Err(Error::InvalidResult("warden target")),
            };
            let active = state.active(target);
            if name == "getAnger" {
                Ok(Value::Int(active))
            } else {
                Ok(Value::Enum(
                    "AngerLevel",
                    AngerLevel::for_anger(active).name().to_owned(),
                ))
            }
        }
        ("increaseAnger" | "setAnger", [Value::Entity(target), Value::Int(delta)]) => {
            let Value::Uuid(uuid) = access.read(*target, "uuid")? else {
                return Err(Error::InvalidResult("suspect UUID"));
            };
            if name == "setAnger" {
                state.suspects.remove(target);
            }
            state.increase(*target, uuid, *delta);
            set(access, entity, "angerManagement", Value::WardenAnger(state))
        }
        ("clearAnger", [Value::Entity(target)]) => {
            state.suspects.remove(target);
            set(access, entity, "angerManagement", Value::WardenAnger(state))
        }
        _ => Err(Error::InvalidArgument("warden operation")),
    }
}

fn other(
    access: Access<'_>,
    entity: EntityHandle,
    class: EntityClass,
    name: &str,
    args: &[Value],
) -> Option<Reply> {
    use EntityClass::*;
    if let Some(wood) = class.descriptor().boat_wood {
        return boat(access, entity, class, wood, name, args);
    }
    Some(match (class, name, args) {
        (
            CraftMushroomCow,
            "hasEffectsForNextStew"
            | "getEffectsForNextStew"
            | "getStewEffects"
            | "setStewEffects"
            | "addEffectToNextStew"
            | "removeEffectFromNextStew"
            | "hasEffectForNextStew"
            | "clearEffectsForNextStew",
            _,
        ) => stew_effects(access, entity, name, args),
        (
            CraftTropicalFish,
            "getPatternColor" | "setPatternColor" | "getBodyColor" | "setBodyColor" | "getPattern"
            | "setPattern",
            _,
        ) => tropical_fish(access, entity, name, args),
        (CraftPig, "getVariant", []) | (CraftZombieNautilus, "getVariant", []) => {
            access.read(entity, "variant")
        }
        (CraftPig, "setVariant", [variant]) => {
            registry_set(access, entity, "pig_variant", "variant", variant)
        }
        (CraftPig, "getSoundVariant", []) => access.read(entity, "soundVariant"),
        (CraftPig, "setSoundVariant", [variant]) => {
            registry_set(access, entity, "pig_sound_variant", "soundVariant", variant)
        }
        (CraftZombieNautilus, "setVariant", [variant]) => registry_set(
            access,
            entity,
            "zombie_nautilus_variant",
            "variant",
            variant,
        ),
        (CraftPanda, "getHiddenGene", []) => member(access, entity, "getHiddenGene", &[]),
        (CraftPanda, "getMainGene", []) => member(access, entity, "getMainGene", &[]),
        (CraftPanda, "getCombinedGene", []) => member(access, entity, "getVariant", &[]),
        (CraftPanda, "setMainGene" | "setHiddenGene", [Value::Enum(_, gene)]) => {
            panda_gene(access, entity, name, gene, args)
        }
        (CraftPanda, "setMainGene" | "setHiddenGene", _) => {
            Err(Error::InvalidArgument("panda gene"))
        }
        (CraftOminousItemSpawner | CraftThrowableProjectile, "getItem", []) => {
            member(access, entity, "getItem", &[])
        }
        (CraftOminousItemSpawner | CraftThrowableProjectile, "setItem", [_]) => {
            member(access, entity, "setItemCopy", args)
        }
        (CraftVillagerZombie, "getConversionPlayer", []) => (|| {
            let starter = access.read(entity, "conversionStarter")?;
            if starter == Value::Null {
                Ok(starter)
            } else {
                member(access, entity, "getOfflinePlayer", &[starter])
            }
        })(),
        (CraftVillagerZombie, "setConversionPlayer", [player]) => (|| {
            if !member(access, entity, "isConverting", &[])?.bool()? {
                return Ok(Value::Unit);
            }
            let uuid = if *player == Value::Null {
                Value::Null
            } else {
                member(access, entity, "offlinePlayerUuid", args)?
            };
            set(access, entity, "conversionStarter", uuid)
        })(),
        (CraftShulker, "getPeek", []) => member(access, entity, "getRawPeekAmount", &[])
            .and_then(|value| Ok(Value::Float(value.int()? as f32 / 100.0))),
        (CraftShulker, "setPeek", [Value::Float(value)]) => member(
            access,
            entity,
            "setRawPeekAmount",
            &[Value::Int((value * 100.0) as i32)],
        ),
        (CraftShulker | CraftSheep, "getColor", []) => (|| {
            let id = access.read(entity, "colorId")?.int()?;
            Ok(u8::try_from(id)
                .ok()
                .and_then(DyeColor::from_wool_data)
                .map_or(Value::Null, Value::Color))
        })(),
        (CraftShulker | CraftSheep, "setColor", [Value::Color(color)]) => member(
            access,
            entity,
            "setColorId",
            &[Value::Int(i32::from(color.wool_data()))],
        ),
        (CraftShulker, "setColor", [Value::Null]) => {
            member(access, entity, "setColorId", &[Value::Int(16)])
        }
        (CraftSheep, "setColor", [Value::Null]) => Err(Error::InvalidArgument("color")),
        (CraftShulker, "setAttachedFace", [Value::Enum(_, face)]) => {
            if matches!(
                face.as_str(),
                "NORTH" | "SOUTH" | "EAST" | "WEST" | "UP" | "DOWN"
            ) {
                member(access, entity, "setAttachFace", args)
            } else {
                Err(Error::InvalidArgument("attachment face must be Cartesian"))
            }
        }
        (CraftSnowman, "isDerp", []) => member(access, entity, "hasPumpkin", &[])
            .and_then(|value| Ok(Value::Bool(!value.bool()?))),
        (CraftSnowman, "setDerp", [Value::Bool(value)]) => {
            member(access, entity, "setPumpkin", &[Value::Bool(!value)])
        }
        (CraftPhantom, "setSize", [Value::Int(size)]) => member(
            access,
            entity,
            "setPhantomSize",
            &[Value::Int((*size).clamp(0, 64))],
        ),
        (CraftShulkerBullet, "setTarget", [_]) => (|| {
            require_state(
                !access.read(entity, "generation")?.bool()?,
                "cannot set target during generation",
            )?;
            member(access, entity, "setTarget", args)
        })(),
        (CraftTrident, "setLoyaltyLevel", [Value::Int(level)]) => {
            member(access, entity, "setLoyalty", &[Value::Byte(*level as i8)])
        }
        (CraftSulfurCube, "setFuseTicks", [Value::Int(ticks)]) if *ticks == -1 || *ticks > 0 => {
            (|| {
                effect(access, entity, "setFuse", args)?;
                set(access, entity, "maxFuse", Value::Int(*ticks))
            })()
        }
        (CraftSulfurCube, "setFuseTicks", [_]) => {
            Err(Error::InvalidArgument("fuse must be positive or -1"))
        }
        (
            CraftPig | CraftStrider,
            "getBoostTicks" | "getCurrentBoostTicks" | "setCurrentBoostTicks",
            _,
        ) => boost(access, entity, name, args),
        (CraftTameableAnimal, "getOwnerUUID" | "getOwnerUniqueId", []) => {
            access.read(entity, "ownerUuid")
        }
        (CraftTameableAnimal, "setOwnerUUID", [value]) => {
            set(access, entity, "ownerUuid", value.clone())
        }
        (CraftTameableAnimal, "setTamed", [Value::Bool(tamed)]) => tame(access, entity, *tamed),
        (CraftTameableAnimal, "setSitting", [Value::Bool(sitting)]) => (|| {
            effect(access, entity, "setInSittingPose", args)?;
            member(access, entity, "setOrderedToSit", &[Value::Bool(*sitting)])
        })(),
        (CraftPiglinAbstract | CraftZoglin | CraftZombie, "getAge", []) => {
            baby(access, entity).map(|baby| Value::Int(if baby { -1 } else { 0 }))
        }
        (CraftPiglinAbstract | CraftZoglin | CraftZombie | CraftSulfurCube, "isAdult", []) => {
            baby(access, entity).map(|baby| Value::Bool(!baby))
        }
        (CraftPiglinAbstract | CraftZoglin | CraftZombie, "setAge", [Value::Int(age)]) => {
            member(access, entity, "setBaby", &[Value::Bool(*age < 0)])
        }
        (CraftPiglinAbstract | CraftZoglin | CraftZombie | CraftSulfurCube, "setBaby", []) => {
            set_baby(access, entity, true)
        }
        (CraftPiglinAbstract | CraftZoglin | CraftZombie | CraftSulfurCube, "setAdult", []) => {
            set_baby(access, entity, false)
        }
        (CraftPiglinAbstract | CraftZoglin | CraftZombie, "setBaby", [Value::Bool(value)]) => {
            set_baby(access, entity, *value)
        }
        (CraftZombie, "isVillager", []) => Ok(Value::Bool(
            access
                .identity(entity)
                .is_some_and(|id| id.class == Some(CraftVillagerZombie)),
        )),
        (CraftPigZombie, "setAngry", [Value::Bool(value)]) => member(
            access,
            entity,
            "setTimeToRemainAngry",
            &[Value::Int(if *value { 400 } else { 0 })],
        ),
        (CraftPigZombie, "getAnger" | "isAngry", []) => pig_zombie_anger(access, entity, name),
        (
            CraftSkeleton | CraftPiglinAbstract | CraftZombie | CraftVillagerZombie,
            "getConversionTime",
            [],
        ) => conversion_time(access, entity, class),
        (
            CraftSkeleton | CraftPiglinAbstract | CraftZombie | CraftVillagerZombie,
            "setConversionTime",
            [Value::Int(time), ..],
        ) => conversion(access, entity, class, *time, args),
        (CraftZombie, "stopDrowning", []) => conversion(access, entity, class, -1, &[]),
        (CraftPainting, "getArt", []) => access.read(entity, "paintingVariant"),
        (CraftPainting, "setArt", [art]) => painting(access, entity, art, false),
        (CraftPainting, "setArt", [art, Value::Bool(force)]) => {
            painting(access, entity, art, *force)
        }
        (CraftWanderingTrader, "getWanderingTowards", []) => {
            position_to_location(access, entity, "wanderTarget")
        }
        (CraftVex, "getBound", []) => position_to_location(access, entity, "boundOrigin"),
        (CraftPhantom, "getAnchorLocation", []) => {
            position_to_location(access, entity, "anchorPoint")
        }
        (CraftTurtle, "getHome", []) => position_to_location(access, entity, "homePos"),
        (CraftVex, "setBound", [location]) => {
            set_position(access, entity, "boundOrigin", location, true)
        }
        (CraftPhantom, "setAnchorLocation", [location]) => {
            set_position(access, entity, "anchorPoint", location, false)
        }
        (CraftWanderingTrader, "setWanderingTowards", [location]) => {
            set_position(access, entity, "wanderTarget", location, false)
        }
        (CraftTurtle, "setHome", [Value::Location(_)]) => {
            set_position(access, entity, "homePos", &args[0], false)
        }
        (
            CraftTextDisplay,
            "getAlignment"
            | "setAlignment"
            | "isShadowed"
            | "setShadowed"
            | "isSeeThrough"
            | "setSeeThrough"
            | "isDefaultBackground"
            | "setDefaultBackground",
            _,
        ) => text_display_flags(access, entity, name, args),
        (CraftPainting, "setFacingDirection", _) => (|| {
            let applied = member(access, entity, "tryHangingFacingDirection", args)?.bool()?;
            if applied {
                effect(access, entity, "refreshHangingTracker", &[])?;
            }
            Ok(Value::Bool(applied))
        })(),
        (CraftPig | CraftStrider, "setSaddle", [Value::Bool(value)]) => {
            member(access, entity, "setSaddleSlot", &[Value::Bool(*value)])
        }
        (CraftPiglin, "isAbleToHunt", []) => access
            .read(entity, "cannotHunt")
            .and_then(|value| Ok(Value::Bool(!value.bool()?))),
        (CraftPiglin, "setIsAbleToHunt", [Value::Bool(value)]) => {
            set(access, entity, "cannotHunt", Value::Bool(!value))
        }
        (
            CraftPiglin,
            "addBarterMaterial"
            | "removeBarterMaterial"
            | "addMaterialOfInterest"
            | "removeMaterialOfInterest"
            | "getBarterList"
            | "getInterestList",
            _,
        ) => piglin_items(access, entity, name, args),
        (CraftPiglin | CraftPillager, "getInventory", []) => {
            member(access, entity, "projectInventory", &[])
        }
        (CraftPiglin, "setDancing", [Value::Bool(false)]) => {
            member(access, entity, "clearCelebrationMemories", &[])
        }
        (CraftPiglin, "setDancing", [Value::Bool(true) | Value::Long(_)]) => member(
            access,
            entity,
            "setCelebrationMemoriesAtCurrentPosition",
            args,
        ),
        (CraftRabbit, "getRabbitType", []) => member(access, entity, "getRabbitVariant", &[]),
        (CraftRabbit, "setRabbitType", [Value::Enum(_, value)]) => {
            if matches!(
                value.as_str(),
                "BROWN"
                    | "WHITE"
                    | "BLACK"
                    | "BLACK_AND_WHITE"
                    | "GOLD"
                    | "SALT_AND_PEPPER"
                    | "THE_KILLER_BUNNY"
            ) {
                member(access, entity, "setRabbitVariant", args)
            } else {
                Err(Error::InvalidArgument("rabbit type"))
            }
        }
        (CraftRabbit, "setRabbitType", [_]) => Err(Error::InvalidArgument("rabbit type")),
        (CraftRaider, "setRaid", [_]) => member(access, entity, "setCurrentRaid", args),
        (CraftRaider, "getRaid", []) => member(access, entity, "projectCurrentRaid", &[]),
        (CraftRaider, "getPatrolTarget", []) => {
            member(access, entity, "projectPatrolTargetBlock", &[])
        }
        (CraftRaider, "setPatrolTarget", [block]) => set_patrol_target(access, entity, block),
        (CraftRaider, "getCelebrationSound", []) => {
            member(access, entity, "getCelebrateSound", &[])
        }
        (CraftShulker, "getAttachedFace", []) => member(access, entity, "getAttachFace", &[]),
        (CraftShulkerBullet, "getTarget", []) => member(access, entity, "getTarget", &[]),
        (CraftShulkerBullet, "getTargetDelta", []) => access.read(entity, "targetDelta"),
        (CraftShulkerBullet, "setTargetDelta", [Value::Vector(value)]) => {
            set(access, entity, "targetDelta", Value::Vector(*value))
        }
        (CraftShulkerBullet, "getCurrentMovementDirection", []) => {
            access.read(entity, "currentMoveDirection")
        }
        (CraftShulkerBullet, "setCurrentMovementDirection", [face]) => {
            set(access, entity, "currentMoveDirection", face.clone())
        }
        (CraftSizedFireball, "getDisplayItem", []) => (|| {
            let stack = member(access, entity, "getItem", &[])?;
            if stack == Value::Null {
                member(
                    access,
                    entity,
                    "newItemStack",
                    &[Value::Enum("Material", "FIRE_CHARGE".to_owned())],
                )
            } else {
                Ok(stack)
            }
        })(),
        (CraftSizedFireball, "setDisplayItem", [_]) => member(access, entity, "setItemCopy", args),
        (CraftSniffer, "getState", []) => member(access, entity, "getState", &[]),
        (CraftSniffer, "setState", [Value::Enum(_, state)]) => {
            if matches!(
                state.as_str(),
                "IDLING"
                    | "FEELING_HAPPY"
                    | "SCENTING"
                    | "SNIFFING"
                    | "SEARCHING"
                    | "DIGGING"
                    | "RISING"
            ) {
                member(access, entity, "transitionTo", args)
            } else {
                Err(Error::InvalidArgument("sniffer state"))
            }
        }
        (
            CraftSniffer,
            "getExploredLocations"
            | "removeExploredLocation"
            | "addExploredLocation"
            | "findPossibleDigLocation",
            _,
        ) => sniffer_locations(access, entity, name, args),
        (CraftSpellcaster, "getSpell", []) => member(access, entity, "getCurrentSpell", &[]),
        (CraftSpellcaster, "setSpell", [Value::Enum(_, spell)]) => {
            if matches!(
                spell.as_str(),
                "NONE" | "SUMMON_VEX" | "FANGS" | "WOLOLO" | "DISAPPEAR" | "BLINDNESS"
            ) {
                member(access, entity, "setIsCastingSpell", args)
            } else {
                Err(Error::InvalidArgument("spell"))
            }
        }
        (CraftSulfurCube, "swallow", [_]) => member(access, entity, "equipItemCopy", args),
        (CraftTNTPrimed, "getSource", []) => member(access, entity, "getOwner", &[]),
        (CraftTNTPrimed, "setSource", [source]) => {
            let source = if let Value::Entity(source_handle) = source {
                match access.read(*source_handle, "isLivingEntity") {
                    Ok(Value::Bool(true)) => source.clone(),
                    Ok(Value::Bool(false)) => Value::Null,
                    Err(error) => return Some(Err(error)),
                    _ => return Some(Err(Error::InvalidResult("living entity flag"))),
                }
            } else {
                Value::Null
            };
            set(access, entity, "ownerReference", source)
        }
        (CraftTNTPrimed, "setBlockData", [_]) => member(access, entity, "setBlockState", args),
        (CraftTNTPrimed, "getBlockData", []) => member(access, entity, "projectBlockState", &[]),
        (CraftTameableAnimal, "getOwner", []) => tameable_owner(access, entity),
        (CraftTameableAnimal, "setOwner", [owner]) => set_tameable_owner(access, entity, owner),
        (CraftTextDisplay, "getText", []) => member(access, entity, "getLegacyText", &[]),
        (CraftTextDisplay, "setText", [_]) => member(access, entity, "setLegacyText", args),
        (CraftTextDisplay, "text", []) => member(access, entity, "getAdventureText", &[]),
        (CraftTextDisplay, "text", [_]) => member(access, entity, "setAdventureTextOrEmpty", args),
        (CraftTextDisplay, "setLineWidth", [width]) => {
            set(access, entity, "lineWidth", width.clone())
        }
        (CraftTextDisplay, "getBackgroundColor", []) => (|| {
            let color = access.read(entity, "backgroundColor")?.int()?;
            Ok(if color == 0x4000_0000 {
                Value::Null
            } else {
                Value::ArgbColor(color as u32)
            })
        })(),
        (CraftTextDisplay, "setBackgroundColor", [color]) => {
            let argb = match color {
                Value::Null => 0x4000_0000,
                Value::ArgbColor(color) => *color as i32,
                _ => return Some(Err(Error::InvalidArgument("background color"))),
            };
            set(access, entity, "backgroundColor", Value::Int(argb))
        }
        (CraftThrownLingeringPotion, "getPotionMeta", []) => member(
            access,
            entity,
            "getPotionMeta",
            &[Value::Enum("Material", "LINGERING_POTION".to_owned())],
        ),
        (CraftThrownSplashPotion, "getPotionMeta", []) => member(
            access,
            entity,
            "getPotionMeta",
            &[Value::Enum("Material", "SPLASH_POTION".to_owned())],
        ),
        (CraftThrownPotion, "getEffects", []) => {
            member(access, entity, "getItemPotionEffects", &[])
        }
        (CraftThrownPotion, "setPotionMeta", [_]) => {
            member(access, entity, "applyPotionMetaAndSetItem", args)
        }
        (CraftThrownPotion, "splash", []) => member(access, entity, "splash", &[Value::Null]),
        (CraftVex, "getOwner", []) => member(access, entity, "getOwner", &[]),
        (CraftVex, "setOwner", [owner]) => set(access, entity, "ownerReference", owner.clone()),
        (CraftVex, "setLifeTicks", [Value::Int(ticks)]) => (|| {
            effect(access, entity, "setLimitedLife", args)?;
            if *ticks < 0 {
                set(access, entity, "hasLimitedLife", Value::Bool(false))
            } else {
                Ok(Value::Unit)
            }
        })(),
        (CraftWitch, "getDrinkingPotion", []) => member(access, entity, "getMainHandItem", &[]),
        (CraftWitch, "setDrinkingPotion", [potion]) => (|| {
            if *potion != Value::Null
                && !member(access, entity, "isRegularPotionOrEmpty", args)?.bool()?
            {
                return Err(Error::InvalidArgument(
                    "witch potion must be a regular potion or empty",
                ));
            }
            member(access, entity, "setDrinkingPotionCopy", args)
        })(),
        (CraftWither, "getBossBar", []) => access.read(entity, "bossBar"),
        (CraftWither, "getTarget" | "setTarget", [Value::Enum(_, head), ..]) => {
            wither_target(access, entity, name, head, args)
        }
        (CraftWither, "canTravelThroughPortals", []) => {
            member(access, entity, "canUsePortal", &[Value::Bool(false)])
        }
        _ => return None,
    })
}

fn boat(
    access: Access<'_>,
    entity: EntityHandle,
    class: EntityClass,
    wood: &str,
    name: &str,
    args: &[Value],
) -> Option<Reply> {
    let enum_value = |tag, value: &str| Ok(Value::Enum(tag, value.to_ascii_uppercase()));
    Some(match (name, args) {
        ("getWoodType", []) => enum_value(
            "TreeSpecies",
            match wood {
                "spruce" => "redwood",
                "birch" | "jungle" | "acacia" | "dark_oak" => wood,
                _ => "generic",
            },
        ),
        ("getBoatType", []) => {
            if matches!(wood, "pale_oak" | "poplar") {
                Err(Error::Unsupported("boat type has no legacy mapping"))
            } else {
                enum_value("Type", wood)
            }
        }
        ("getBoatMaterial", []) => enum_value(
            "Material",
            class
                .descriptor()
                .entity_type
                .and_then(|key| key.strip_prefix("minecraft:"))
                .unwrap_or_default(),
        ),
        ("setMaxSpeed" | "setOccupiedDeceleration", [Value::Double(speed)]) => {
            if *speed >= 0.0 {
                set(
                    access,
                    entity,
                    if name == "setMaxSpeed" {
                        "maxSpeed"
                    } else {
                        "occupiedDeceleration"
                    },
                    Value::Double(*speed),
                )
            } else {
                Ok(Value::Unit)
            }
        }
        ("getStatus", []) => (|| {
            let cached = access.read(entity, "status")?;
            if cached != Value::Null {
                return Ok(cached);
            }
            if !access.read(entity, "valid")?.bool()? {
                return enum_value("Status", "NOT_IN_WORLD");
            }
            member(access, entity, "getStatus", &[])
        })(),
        _ => return None,
    })
}

fn boost(access: Access<'_>, entity: EntityHandle, name: &str, args: &[Value]) -> Reply {
    if !access.read(entity, "steering.boosting")?.bool()? {
        return Ok(if name == "setCurrentBoostTicks" {
            Value::Unit
        } else {
            Value::Int(0)
        });
    }
    match (name, args) {
        ("getBoostTicks", []) => member(access, entity, "steering.boostTimeTotal", &[]),
        ("getCurrentBoostTicks", []) => access.read(entity, "steering.boostTime"),
        ("setCurrentBoostTicks", [Value::Int(ticks)]) => {
            let max = member(access, entity, "steering.boostTimeTotal", &[])?.int()?;
            if (0..=max).contains(ticks) {
                set(access, entity, "steering.boostTime", Value::Int(*ticks))
            } else {
                Err(Error::InvalidArgument("current boost ticks"))
            }
        }
        _ => Err(Error::InvalidArgument("boost operation")),
    }
}

fn tame(access: Access<'_>, entity: EntityHandle, tame: bool) -> Reply {
    effect(
        access,
        entity,
        "setTame",
        &[Value::Bool(tame), Value::Bool(true)],
    )?;
    if !tame {
        set(access, entity, "ownerUuid", Value::Null)
    } else {
        Ok(Value::Unit)
    }
}

fn baby(access: Access<'_>, entity: EntityHandle) -> Result<bool, Error> {
    member(access, entity, "isBaby", &[])?.bool()
}

fn set_baby(access: Access<'_>, entity: EntityHandle, value: bool) -> Reply {
    if baby(access, entity)? == value {
        return Ok(Value::Unit);
    }
    member(access, entity, "setBaby", &[Value::Bool(value)])
}

fn pig_zombie_anger(access: Access<'_>, entity: EntityHandle, name: &str) -> Reply {
    let Value::Long(end) = member(access, entity, "getPersistentAngerEndTime", &[])? else {
        return Err(Error::InvalidResult("anger end time"));
    };
    let Value::Long(game_time) = access.read(entity, "gameTime")? else {
        return Err(Error::InvalidResult("game time"));
    };
    let anger = end.wrapping_sub(game_time).max(0) as i32;
    Ok(if name == "getAnger" {
        Value::Int(anger)
    } else {
        Value::Bool(anger > 0)
    })
}

fn conversion_time(access: Access<'_>, entity: EntityHandle, class: EntityClass) -> Reply {
    let (state, timer) = match class {
        EntityClass::CraftSkeleton => ("isShaking", "freezingTracker.conversionTime"),
        EntityClass::CraftZombie => ("isUnderWaterConverting", "drowningTracker.conversionTime"),
        EntityClass::CraftVillagerZombie => ("isConverting", "villagerConversionTime"),
        _ => ("isConverting", "timeInOverworld"),
    };
    require_state(
        member(access, entity, state, &[])?.bool()?,
        "entity is not converting",
    )?;
    access.read(entity, timer)
}

fn conversion(
    access: Access<'_>,
    entity: EntityHandle,
    class: EntityClass,
    time: i32,
    args: &[Value],
) -> Reply {
    use EntityClass::*;
    let timer = Value::Int(time);
    match (class, time < 0) {
        (CraftSkeleton, true) => {
            effect(
                access,
                entity,
                "freezingTracker.setConverting",
                &[Value::Bool(false)],
            )?;
            member(
                access,
                entity,
                "freezingTracker.setAfflictionTime",
                &[Value::Int(-1)],
            )
        }
        (CraftSkeleton, false) => member(access, entity, "startFreezeConversion", &[timer]),
        (CraftZombie, true) => {
            effect(
                access,
                entity,
                "drowningTracker.setConverting",
                &[Value::Bool(false)],
            )?;
            member(
                access,
                entity,
                "drowningTracker.setAfflictionTime",
                &[Value::Int(-1)],
            )
        }
        (CraftZombie, false) => member(access, entity, "drowningTracker.startConversion", &[timer]),
        (CraftPiglinAbstract, true) => {
            effect(access, entity, "setTimeInOverworld", &[Value::Int(-1)])?;
            member(
                access,
                entity,
                "setImmuneToZombification",
                &[Value::Bool(false)],
            )
        }
        (CraftPiglinAbstract, false) => member(access, entity, "setTimeInOverworld", &[timer]),
        (CraftVillagerZombie, true) => {
            effect(
                access,
                entity,
                "setVillagerConversionTime",
                &[Value::Int(-1)],
            )?;
            access.write(entity, "converting", Value::Bool(false))?;
            access.write(entity, "conversionStarter", Value::Null)?;
            member(
                access,
                entity,
                "removeEffect",
                &[
                    Value::Enum("PotionEffectType", "STRENGTH".to_owned()),
                    Value::Enum("PotionEffectCause", "CONVERSION".to_owned()),
                ],
            )
        }
        (CraftVillagerZombie, false) => {
            let broadcast = args.get(1).cloned().unwrap_or(Value::Bool(true));
            member(
                access,
                entity,
                "startConverting",
                &[Value::Null, timer, broadcast],
            )
        }
        _ => Err(Error::UnknownMethod),
    }
}

fn painting(access: Access<'_>, entity: EntityHandle, art: &Value, force: bool) -> Reply {
    let Value::Key(key) = art else {
        return Err(Error::InvalidArgument("painting art"));
    };
    if !access.registry_contains("painting_variant", key) {
        return Err(Error::UnregisteredKey(key.clone()));
    }
    let old = access.read(entity, "paintingVariant")?;
    let check_survival = !force && !access.read(entity, "generation")?.bool()?;
    effect(access, entity, "setVariant", std::slice::from_ref(art))?;
    let trial = (|| {
        effect(access, entity, "refreshPaintingDirection", &[])?;
        Ok(!check_survival || member(access, entity, "survives", &[])?.bool()?)
    })();
    if trial != Ok(true) {
        effect(access, entity, "setVariant", &[old])?;
        effect(access, entity, "refreshPaintingDirection", &[])?;
    }
    trial.map(Value::Bool)
}

fn position_to_location(access: Access<'_>, entity: EntityHandle, field: &'static str) -> Reply {
    let pos = match access.read(entity, field)? {
        Value::Null => return Ok(Value::Null),
        Value::BlockPos(pos) => pos,
        _ => return Err(Error::InvalidResult(field)),
    };
    let Value::Key(world) = access.read(entity, "world")? else {
        return Err(Error::UnknownWorld);
    };
    Ok(Value::Location(Location::at_block(world, pos)))
}

fn set_position(
    access: Access<'_>,
    entity: EntityHandle,
    field: &'static str,
    location: &Value,
    same_world: bool,
) -> Reply {
    let value = match location {
        Value::Null => Value::Null,
        Value::Location(location) => {
            if same_world
                && location.world.clone().map(Value::Key) != Some(access.read(entity, "world")?)
            {
                return Err(Error::InvalidArgument(
                    "location must be in the entity world",
                ));
            }
            Value::BlockPos(location.block_position()?)
        }
        _ => return Err(Error::InvalidArgument(field)),
    };
    set(access, entity, field, value)
}

fn text_display_flags(
    access: Access<'_>,
    entity: EntityHandle,
    name: &str,
    args: &[Value],
) -> Reply {
    let Value::Byte(flags) = access.read(entity, "flags")? else {
        return Err(Error::InvalidResult("text display flags"));
    };
    let flag = match name {
        "isShadowed" | "setShadowed" => 1,
        "isSeeThrough" | "setSeeThrough" => 2,
        "isDefaultBackground" | "setDefaultBackground" => 4,
        _ => 0,
    };
    match (name, args) {
        ("getAlignment", []) => {
            let align = if flags & 8 != 0 {
                "LEFT"
            } else if flags & 16 != 0 {
                "RIGHT"
            } else {
                "CENTER"
            };
            Ok(Value::Enum("TextAlignment", align.to_owned()))
        }
        ("setAlignment", [Value::Enum(_, alignment)]) => {
            let alignment = match alignment.as_str() {
                "LEFT" => 8,
                "RIGHT" => 16,
                "CENTER" => 0,
                _ => return Err(Error::InvalidArgument("text alignment")),
            };
            member(
                access,
                entity,
                "setFlags",
                &[Value::Byte((flags & !24) | alignment)],
            )
        }
        (_, []) => Ok(Value::Bool(flags & flag != 0)),
        (_, [Value::Bool(enabled)]) => {
            let flags = if *enabled {
                flags | flag
            } else {
                flags & !flag
            };
            member(access, entity, "setFlags", &[Value::Byte(flags)])
        }
        _ => Err(Error::InvalidArgument("text display flags")),
    }
}

fn panda_gene(
    access: Access<'_>,
    entity: EntityHandle,
    name: &str,
    gene: &str,
    args: &[Value],
) -> Reply {
    if !matches!(
        gene,
        "NORMAL" | "LAZY" | "WORRIED" | "PLAYFUL" | "BROWN" | "WEAK" | "AGGRESSIVE"
    ) {
        return Err(Error::InvalidArgument("panda gene"));
    }
    member(
        access,
        entity,
        if name == "setMainGene" {
            "setMainGene"
        } else {
            "setHiddenGene"
        },
        args,
    )
}

fn tropical_fish(access: Access<'_>, entity: EntityHandle, name: &str, args: &[Value]) -> Reply {
    const PATTERNS: [&str; 12] = [
        "KOB",
        "SUNSTREAK",
        "SNOOPER",
        "DASHER",
        "BRINELY",
        "SPOTTY",
        "FLOPPER",
        "STRIPEY",
        "GLITTER",
        "BLOCKFISH",
        "BETTY",
        "CLAYFISH",
    ];
    let data = member(access, entity, "getPackedVariant", &[])?.int()?;
    let color = |shift: u32| DyeColor::from_wool_data((data >> shift) as u8);
    let pattern = (0..12)
        .find(|i| ((i % 6) << 8) | (i / 6) == (data & 0xffff))
        .unwrap_or(0);
    match (name, args) {
        ("getPatternColor", []) => return Ok(color(24).map_or(Value::Null, Value::Color)),
        ("getBodyColor", []) => return Ok(color(16).map_or(Value::Null, Value::Color)),
        ("getPattern", []) => {
            return Ok(Value::Enum(
                "Pattern",
                PATTERNS[pattern as usize].to_owned(),
            ));
        }
        _ => {}
    }
    let (pattern_color, body_color, pattern) = match (name, args) {
        ("setPatternColor", [Value::Color(color_value)]) => {
            (Some(*color_value), color(16), pattern)
        }
        ("setBodyColor", [Value::Color(color_value)]) => (color(24), Some(*color_value), pattern),
        ("setPattern", [Value::Enum(_, value)]) => {
            let index = PATTERNS
                .iter()
                .position(|pattern| pattern == value)
                .ok_or(Error::InvalidArgument("fish pattern"))?;
            (color(24), color(16), index as i32)
        }
        _ => return Err(Error::InvalidArgument("tropical fish variant")),
    };
    let (Some(pattern_color), Some(body_color)) = (pattern_color, body_color) else {
        return Err(Error::InvalidResult("tropical fish dye ID"));
    };
    let packed = (i32::from(pattern_color.wool_data()) << 24)
        | (i32::from(body_color.wool_data()) << 16)
        | ((pattern % 6) << 8)
        | (pattern / 6);
    member(access, entity, "setPackedVariant", &[Value::Int(packed)])
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StewEffect {
    pub effect: NamespacedKey,
    pub duration: i32,
}

fn stew_effects(access: Access<'_>, entity: EntityHandle, name: &str, args: &[Value]) -> Reply {
    if name == "clearEffectsForNextStew" {
        return set(access, entity, "stewEffects", Value::Null);
    }
    if let ("setStewEffects", [Value::List(effects)]) = (name, args) {
        let effects = effects
            .iter()
            .map(stew_entry)
            .collect::<Result<Vec<_>, _>>()?;
        let value = if effects.is_empty() {
            Value::Null
        } else {
            Value::StewEffects(effects)
        };
        return set(access, entity, "stewEffects", value);
    }
    let mut effects = match access.read(entity, "stewEffects")? {
        Value::Null => Vec::new(),
        Value::StewEffects(effects) => effects,
        _ => return Err(Error::InvalidResult("suspicious stew effects")),
    };
    match (name, args) {
        ("hasEffectsForNextStew", []) => Ok(Value::Bool(!effects.is_empty())),
        ("getEffectsForNextStew" | "getStewEffects", []) => Ok(Value::List(
            effects
                .into_iter()
                .map(|entry| Value::Object {
                    class: if name == "getStewEffects" {
                        "SuspiciousEffectEntry"
                    } else {
                        "PotionEffect"
                    }
                    .to_owned(),
                    fields: vec![
                        ("effect".to_owned(), Value::Key(entry.effect)),
                        ("duration".to_owned(), Value::Int(entry.duration)),
                    ],
                })
                .collect(),
        )),
        ("addEffectToNextStew", [value, Value::Bool(overwrite)]) => {
            let entry = stew_entry(value)?;
            if !access.registry_contains("mob_effect", &entry.effect) {
                return Err(Error::UnregisteredKey(entry.effect));
            }
            if !overwrite && effects.iter().any(|effect| effect.effect == entry.effect) {
                return Ok(Value::Bool(false));
            }
            // The Java method captures stewEffects before removing an existing effect.
            effects.push(entry);
            access.write(entity, "stewEffects", Value::StewEffects(effects))?;
            Ok(Value::Bool(true))
        }
        ("hasEffectForNextStew", [Value::Key(key)]) => Ok(Value::Bool(
            effects.iter().any(|effect| &effect.effect == key),
        )),
        ("removeEffectFromNextStew", [Value::Key(key)]) => {
            let before = effects.len();
            effects.retain(|effect| &effect.effect != key);
            let removed = before != effects.len();
            if removed {
                access.write(entity, "stewEffects", Value::StewEffects(effects))?;
            }
            Ok(Value::Bool(removed))
        }
        _ => Err(Error::InvalidArgument("suspicious stew effects")),
    }
}

fn stew_entry(value: &Value) -> Result<StewEffect, Error> {
    let Value::Object { fields, .. } = value else {
        return Err(Error::InvalidArgument("stew entry"));
    };
    let find = |name| {
        fields
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value)
    };
    match (find("effect"), find("duration")) {
        (Some(Value::Key(effect)), Some(Value::Int(duration))) => Ok(StewEffect {
            effect: effect.clone(),
            duration: *duration,
        }),
        _ => Err(Error::InvalidArgument("stew entry")),
    }
}

fn piglin_items(access: Access<'_>, entity: EntityHandle, name: &str, args: &[Value]) -> Reply {
    let field = match name {
        "getBarterList" | "addBarterMaterial" | "removeBarterMaterial" => "allowedBarterItems",
        _ => "interestItems",
    };
    let Value::List(mut items) = access.read(entity, field)? else {
        return Err(Error::InvalidResult(field));
    };
    if args.is_empty() {
        return items
            .iter()
            .map(|item| {
                member(
                    access,
                    entity,
                    "projectItemMaterial",
                    std::slice::from_ref(item),
                )
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Value::List);
    }
    let item = member(access, entity, "resolveMaterialItem", args)?;
    let Value::Key(_) = item else {
        return Err(Error::InvalidArgument("item material"));
    };
    let found = items.iter().position(|entry| entry == &item);
    if name.starts_with("add") {
        if found.is_some() {
            return Ok(Value::Bool(false));
        }
        items.push(item);
    } else if let Some(index) = found {
        items.remove(index);
    } else {
        return Ok(Value::Bool(false));
    }
    access.write(entity, field, Value::List(items))?;
    Ok(Value::Bool(true))
}

fn set_patrol_target(access: Access<'_>, entity: EntityHandle, block: &Value) -> Reply {
    if *block == Value::Null {
        return member(access, entity, "setPatrolTarget", &[Value::Null]);
    }
    let world = member(access, entity, "blockWorld", std::slice::from_ref(block))?;
    if world != access.read(entity, "world")? {
        return Err(Error::InvalidArgument(
            "patrol target must be in the entity world",
        ));
    }
    let pos = member(access, entity, "blockPosition", std::slice::from_ref(block))?;
    member(access, entity, "setPatrolTarget", &[pos])
}

fn tameable_owner(access: Access<'_>, entity: EntityHandle) -> Reply {
    let uuid = access.read(entity, "ownerUuid")?;
    if uuid == Value::Null {
        return Ok(Value::Null);
    }
    let owner = member(
        access,
        entity,
        "findOnlinePlayer",
        std::slice::from_ref(&uuid),
    )?;
    if owner != Value::Null {
        Ok(owner)
    } else {
        member(access, entity, "getOfflinePlayer", &[uuid])
    }
}

fn set_tameable_owner(access: Access<'_>, entity: EntityHandle, owner: &Value) -> Reply {
    if *owner == Value::Null {
        return tame(access, entity, false);
    }
    let uuid = member(
        access,
        entity,
        "animalTamerUuid",
        std::slice::from_ref(owner),
    )?;
    if !matches!(uuid, Value::Uuid(_)) {
        return Err(Error::InvalidResult("animal tamer UUID"));
    }
    tame(access, entity, true)?;
    effect(access, entity, "setTarget", &[Value::Null, Value::Null])?;
    set(access, entity, "ownerUuid", uuid)
}

fn sniffer_locations(
    access: Access<'_>,
    entity: EntityHandle,
    name: &str,
    args: &[Value],
) -> Reply {
    match (name, args) {
        ("getExploredLocations", []) => member(access, entity, "projectExploredPositions", &[]),
        ("findPossibleDigLocation", []) => {
            match member(access, entity, "calculateDigPosition", &[])? {
                Value::Null => Ok(Value::Null),
                Value::BlockPos(pos) => {
                    let Value::Key(world) = access.read(entity, "world")? else {
                        return Err(Error::UnknownWorld);
                    };
                    Ok(Value::Location(Location::at_block(world, pos)))
                }
                _ => Err(Error::InvalidResult("sniffer dig position")),
            }
        }
        ("addExploredLocation", [Value::Location(location)]) => {
            let world = access.read(entity, "world")?;
            if location.world.clone().map(Value::Key) != Some(world) {
                return Ok(Value::Unit);
            }
            member(
                access,
                entity,
                "storeExploredPosition",
                &[Value::BlockPos(location.block_position()?)],
            )
        }
        ("removeExploredLocation", [Value::Location(location)]) => {
            let world = match &location.world {
                Some(world) => Value::Key(world.clone()),
                None => access.read(entity, "world")?,
            };
            member(
                access,
                entity,
                "forgetExploredPosition",
                &[world, Value::BlockPos(location.block_position()?)],
            )
        }
        _ => Err(Error::InvalidArgument("sniffer explored location")),
    }
}

fn wither_target(
    access: Access<'_>,
    entity: EntityHandle,
    name: &str,
    head: &str,
    args: &[Value],
) -> Reply {
    let slot = match head {
        "CENTER" => 0,
        "LEFT" => 1,
        "RIGHT" => 2,
        _ => return Err(Error::InvalidArgument("wither head")),
    };
    if name == "getTarget" {
        let id = member(access, entity, "getAlternativeTarget", &[Value::Int(slot)])?.int()?;
        return if id == 0 {
            Ok(Value::Null)
        } else {
            member(
                access,
                entity,
                "findLivingEntityByNetworkId",
                &[Value::Int(id)],
            )
        };
    }
    let id = match args.get(1) {
        Some(Value::Null) => 0,
        Some(Value::Entity(source)) => access.read(*source, "networkId")?.int()?,
        _ => return Err(Error::InvalidArgument("wither target")),
    };
    member(
        access,
        entity,
        "setAlternativeTarget",
        &[Value::Int(slot), Value::Int(id)],
    )
}
