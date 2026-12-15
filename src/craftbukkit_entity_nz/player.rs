use std::future::Future;

use super::contracts::{Access, Reply, effect, member, require_state, set};
use super::*;

pub(crate) fn execute(
    access: Access<'_>,
    entity: EntityHandle,
    name: &str,
    args: &[Value],
) -> Option<Reply> {
    Some(match (name, args) {
        ("getPlayer", []) => Ok(Value::Entity(entity)),
        ("serialize", []) => access
            .read(entity, "name")
            .map(|name| Value::Map(vec![(Value::String("name".to_owned()), name)])),
        ("canSee" | "canSeeNMS" | "canSeeChunkMapUpdatePlayer", [Value::Entity(target)]) => {
            visible(access, entity, *target, name == "canSee").map(Value::Bool)
        }
        ("canSeePlayer", [Value::Uuid(uuid)]) => {
            (|| match member(access, entity, "findOnlinePlayer", &[Value::Uuid(*uuid)])? {
                Value::Entity(target) => visible(access, entity, target, true).map(Value::Bool),
                Value::Null => Ok(Value::Bool(false)),
                _ => Err(Error::InvalidResult("online player")),
            })()
        }
        ("isListed" | "listPlayer" | "unlistPlayer", [Value::Entity(target)]) => {
            listed(access, entity, *target, name)
        }
        ("getProtocolVersion", []) => access.read(entity, "connection.protocolVersion"),
        ("getSocketAddress", []) => access.read(entity, "connection.remoteAddress"),
        ("getVirtualHost", []) => access.read(entity, "connection.virtualHost"),
        ("getHAProxyAddress", []) => access.read(entity, "connection.haProxyAddress"),
        ("getClientBrandName", []) => access.read(entity, "connection.clientBrand"),
        ("getResourcePackStatus" | "getConnection", []) => (|| {
            if !access.read(entity, "hasConnection")?.bool()? {
                return Err(Error::InvalidState("player has no connection"));
            }
            access.read(
                entity,
                if name == "getConnection" {
                    "connection.playerGameConnection"
                } else {
                    "connection.resourcePackStatus"
                },
            )
        })(),
        ("setHealthScale", [Value::Double(scale)]) => (|| {
            if *scale <= 0.0 || scale.is_nan() {
                return Err(Error::InvalidArgument("health scale must be positive"));
            }
            access.write(entity, "healthScale", Value::Double(*scale))?;
            access.write(entity, "scaledHealth", Value::Bool(true))?;
            member(access, entity, "updateScaledHealth", &[Value::Bool(true)])
        })(),
        ("getHealthScale", []) => access.read(entity, "healthScale"),
        ("isHealthScaled", []) => access.read(entity, "scaledHealth"),
        ("getHealth", []) => access.read(entity, "health"),
        ("setRealHealth", [Value::Double(health)]) => {
            if health.is_nan() {
                Ok(Value::Unit)
            } else {
                set(access, entity, "health", Value::Double(*health))
            }
        }
        ("setHealthScaled", [Value::Bool(scaled)]) => (|| {
            let changed = access.read(entity, "scaledHealth")?.bool()? != *scaled;
            access.write(entity, "scaledHealth", Value::Bool(*scaled))?;
            if changed {
                member(access, entity, "updateScaledHealth", &[Value::Bool(true)])
            } else {
                Ok(Value::Unit)
            }
        })(),
        ("getScaledHealth", []) => (|| {
            let health = double(access.read(entity, "health")?)?;
            let scaled = if access.read(entity, "scaledHealth")?.bool()? {
                let scale = double(access.read(entity, "healthScale")?)?;
                let max = double(member(access, entity, "getMaxHealth", &[])?)?;
                health * scale / max
            } else {
                health
            };
            Ok(Value::Float(scaled as f32))
        })(),
        ("setPlayerWeather", [weather]) => member(
            access,
            entity,
            "setPlayerWeather",
            &[weather.clone(), Value::Bool(true)],
        ),
        ("setSleepingIgnored", [Value::Bool(ignored)]) => (|| {
            access.write(entity, "fauxSleeping", Value::Bool(*ignored))?;
            member(access, entity, "updateSleepingPlayerList", &[])
        })(),
        ("setCompassTarget", [Value::Location(location)]) => (|| {
            if !access.read(entity, "hasConnection")?.bool()? {
                return Ok(Value::Unit);
            }
            let world = location.world.clone().ok_or(Error::UnknownWorld)?;
            member(
                access,
                entity,
                "sendCompassTarget",
                &[
                    Value::Key(world),
                    Value::BlockPos(location.block_position()?),
                    Value::Float(location.yaw),
                    Value::Float(location.pitch),
                ],
            )
        })(),
        ("setExp", [Value::Float(value)]) => (|| {
            access.write(entity, "experienceProgress", Value::Float(*value))?;
            set(access, entity, "lastSentExp", Value::Int(-1))
        })(),
        ("calculateTotalExperiencePoints", []) => (|| {
            let level = access.read(entity, "experienceLevel")?.int()?;
            let Value::Float(progress) = access.read(entity, "experienceProgress")? else {
                return Err(Error::InvalidResult("experience progress"));
            };
            let next = member(access, entity, "getXpNeededForNextLevel", &[])?.int()?;
            let gained = (f64::from(next as f32 * progress) + 0.5).floor() as i32;
            Ok(Value::Int(experience_at_level(level).wrapping_add(gained)))
        })(),
        ("setExperienceLevelAndProgress", [Value::Int(points)]) => {
            set_experience(access, entity, *points)
        }
        ("sendExperienceChange", [Value::Float(progress)]) => (|| {
            let level = access.read(entity, "experienceLevel")?.int()?;
            send_experience(access, entity, *progress, level)
        })(),
        ("sendExperienceChange", [Value::Float(progress), Value::Int(level)]) => {
            send_experience(access, entity, *progress, *level)
        }
        ("isConnected", []) => member(access, entity, "hasDisconnected", &[])
            .and_then(|value| Ok(Value::Bool(!value.bool()?))),
        ("getEyeHeight", [Value::Bool(true)]) => Ok(Value::Double(1.62)),
        ("getEyeHeight", [Value::Bool(false)]) => member(access, entity, "getEyeHeight", &[]),
        ("getAllowFlight", []) => access.read(entity, "abilities.mayfly"),
        ("isFlying", []) => access.read(entity, "abilities.flying"),
        ("setFlying", [Value::Bool(flying)]) => player_flying(access, entity, *flying),
        ("setAllowFlight", [Value::Bool(allowed)]) => (|| {
            if !allowed && access.read(entity, "abilities.flying")?.bool()? {
                access.write(entity, "abilities.flying", Value::Bool(false))?;
            }
            access.write(entity, "abilities.mayfly", Value::Bool(*allowed))?;
            member(access, entity, "onUpdateAbilities", &[])
        })(),
        ("getFlySpeed" | "getWalkSpeed", []) => (|| {
            let field = if name == "getFlySpeed" {
                "abilities.flyingSpeed"
            } else {
                "abilities.walkingSpeed"
            };
            match access.read(entity, field)? {
                Value::Float(speed) => Ok(Value::Float(speed * 2.0)),
                _ => Err(Error::InvalidResult(field)),
            }
        })(),
        ("setFlySpeed" | "setWalkSpeed", [Value::Float(speed)]) => {
            player_speed(access, entity, name == "setFlySpeed", *speed)
        }
        ("getSidewaysMovement", []) => player_movement(
            access,
            entity,
            "lastClientInput.left",
            "lastClientInput.right",
        ),
        ("getForwardsMovement", []) => player_movement(
            access,
            entity,
            "lastClientInput.forward",
            "lastClientInput.backward",
        ),
        ("setPlayerTime", [Value::Long(time), Value::Bool(relative)]) => {
            player_time(access, entity, *time, *relative)
        }
        ("resetPlayerTime", []) => player_time(access, entity, 0, true),
        ("setWardenWarningCooldown", [Value::Int(ticks)]) => set(
            access,
            entity,
            "wardenSpawnTracker.cooldownTicks",
            Value::Int((*ticks).max(0)),
        ),
        ("setPlayerListOrder", [Value::Int(order)]) => (|| {
            access.write(entity, "listOrder", Value::Int(*order))?;
            if access.read(entity, "hasConnection")?.bool()? {
                member(access, entity, "broadcastPlayerListOrder", &[])
            } else {
                Ok(Value::Unit)
            }
        })(),
        ("sendOpLevel", [Value::Byte(level)]) if !(0..=4).contains(level) => {
            Err(Error::InvalidArgument("permission level"))
        }
        ("setResourcePack" | "addResourcePack", _)
            if args
                .iter()
                .any(|arg| matches!(arg, Value::Bytes(hash) if hash.len() != 20)) =>
        {
            Err(Error::InvalidArgument(
                "resource pack hash must be 20 bytes",
            ))
        }
        _ => return None,
    })
}

fn double(value: Value) -> Result<f64, Error> {
    match value {
        Value::Double(value) => Ok(value),
        _ => Err(Error::InvalidResult("double")),
    }
}

fn entity_uuid(access: Access<'_>, entity: EntityHandle) -> Result<Uuid, Error> {
    match access.read(entity, "uuid")? {
        Value::Uuid(uuid) => Ok(uuid),
        _ => Err(Error::InvalidResult("entity UUID")),
    }
}

fn visible(
    access: Access<'_>,
    player: EntityHandle,
    target: EntityHandle,
    self_visible: bool,
) -> Result<bool, Error> {
    let uuid = entity_uuid(access, target)?;
    if self_visible && (player == target || uuid == entity_uuid(access, player)?) {
        return Ok(true);
    }
    let by_default = access.read(target, "visibleByDefault")?.bool()?;
    let inverted = member(
        access,
        player,
        "hasInvertedVisibility",
        &[Value::Uuid(uuid)],
    )?
    .bool()?;
    Ok(by_default ^ inverted)
}

fn listed(access: Access<'_>, player: EntityHandle, target: EntityHandle, name: &str) -> Reply {
    let uuid = Value::Uuid(entity_uuid(access, target)?);
    if name == "isListed" {
        return member(access, player, "isListed", &[uuid]);
    }
    if !access.read(player, "hasConnection")?.bool()? {
        return Ok(Value::Bool(false));
    }
    let listed = name == "listPlayer";
    if !visible(access, player, target, true)? {
        require_state(!listed, "player cannot see other player")?;
        return Ok(Value::Bool(false));
    }
    let changed = member(
        access,
        player,
        "setListed",
        &[uuid.clone(), Value::Bool(listed)],
    )?
    .bool()?;
    if changed {
        effect(
            access,
            player,
            "sendPlayerListed",
            &[uuid, Value::Bool(listed)],
        )?;
    }
    Ok(Value::Bool(changed))
}

fn experience_at_level(level: i32) -> i32 {
    let level = f64::from(level);
    if level <= 16.0 {
        (level * level + 6.0 * level) as i32
    } else if level <= 31.0 {
        (2.5 * level * level - 40.5 * level + 360.0) as i32
    } else {
        (4.5 * level * level - 162.5 * level + 2220.0) as i32
    }
}

fn set_experience(access: Access<'_>, entity: EntityHandle, points: i32) -> Reply {
    let level = if points <= 352 {
        (f64::from(points + 9).sqrt() - 3.0).floor()
    } else if points <= 1507 {
        (8.1 + (0.4 * (f64::from(points) - 7839.0 / 40.0)).sqrt()).floor()
    } else {
        (325.0 / 18.0 + ((2.0 / 9.0) * (f64::from(points) - 54215.0 / 72.0)).sqrt()).floor()
    } as i32;
    access.write(entity, "experienceLevel", Value::Int(level))?;
    let next = member(access, entity, "getXpNeededForNextLevel", &[])?.int()?;
    if next <= 0 {
        return Err(Error::InvalidResult("points needed for next level"));
    }
    access.write(
        entity,
        "experienceProgress",
        Value::Float((points - experience_at_level(level)) as f32 / next as f32),
    )?;
    set(access, entity, "lastSentExp", Value::Int(-1))
}

fn send_experience(access: Access<'_>, entity: EntityHandle, progress: f32, level: i32) -> Reply {
    if !(0.0..=1.0).contains(&progress) || level < 0 {
        return Err(Error::InvalidArgument("experience packet"));
    }
    if !access.read(entity, "hasConnection")?.bool()? {
        return Ok(Value::Unit);
    }
    let total = access.read(entity, "totalExperience")?.int()?;
    member(
        access,
        entity,
        "sendExperiencePacket",
        &[Value::Float(progress), Value::Int(total), Value::Int(level)],
    )
}

fn player_flying(access: Access<'_>, entity: EntityHandle, flying: bool) -> Reply {
    let changed = access.read(entity, "abilities.flying")?.bool()? != flying;
    if flying && !access.read(entity, "abilities.mayfly")?.bool()? {
        return Err(Error::InvalidArgument("player is not allowed to fly"));
    }
    access.write(entity, "abilities.flying", Value::Bool(flying))?;
    if changed {
        member(access, entity, "onUpdateAbilities", &[])
    } else {
        Ok(Value::Unit)
    }
}

fn player_speed(access: Access<'_>, entity: EntityHandle, flying: bool, speed: f32) -> Reply {
    if !(-1.0..=1.0).contains(&speed) {
        return Err(Error::InvalidArgument(
            "player speed must be between -1 and 1",
        ));
    }
    let field = if flying {
        "abilities.flyingSpeed"
    } else {
        "abilities.walkingSpeed"
    };
    access.write(entity, field, Value::Float(speed / 2.0))?;
    effect(access, entity, "onUpdateAbilities", &[])?;
    if flying {
        Ok(Value::Unit)
    } else {
        member(
            access,
            entity,
            "setMovementSpeedBaseValue",
            &[Value::Double(f64::from(speed / 2.0))],
        )
    }
}

fn player_movement(
    access: Access<'_>,
    entity: EntityHandle,
    positive: &'static str,
    negative: &'static str,
) -> Reply {
    let positive = access.read(entity, positive)?.bool()?;
    let negative = access.read(entity, negative)?.bool()?;
    Ok(Value::Float(
        f32::from(u8::from(positive)) - f32::from(u8::from(negative)),
    ))
}

fn player_time(access: Access<'_>, entity: EntityHandle, time: i64, relative: bool) -> Reply {
    access.write(entity, "timeOffset", Value::Long(time))?;
    access.write(entity, "relativeTime", Value::Bool(relative))?;
    if access.read(entity, "hasConnection")?.bool()?
        && access.read(entity, "worldHasDefaultClock")?.bool()?
    {
        member(access, entity, "sendClockFullSync", &[])
    } else {
        Ok(Value::Unit)
    }
}

/// Synchronous teleports are unsupported by the region-threaded player projection.
impl CraftPlayer {
    pub fn teleport(
        self,
        host: &mut impl EntityHost,
        _destination: &Location,
    ) -> Result<bool, Error> {
        self.view().access(host, |_, _| {
            Err(Error::Unsupported("use asynchronous player teleportation"))
        })
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TeleportCause {
    EnderPearl,
    Command,
    Plugin,
    NetherPortal,
    EndPortal,
    Spectate,
    EndGateway,
    ConsumableEffect,
    Dismount,
    ExitBed,
    #[default]
    Unknown,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlayerTeleportRequest {
    pub player: EntityHandle,
    pub owner: RegionToken,
    pub destination: Location,
    pub cause: TeleportCause,
}

/// The scheduler completes the future with false when submission fails or the player retires.
/// It validates the handle, ownership generation and generation state on the owning region,
/// then starts region transfer with chunk loading and passenger transfer enabled.
pub trait PlayerTeleportHost: EntityHost {
    type Completion: Future<Output = Result<bool, Error>>;
    fn schedule_player_teleport(
        &mut self,
        request: PlayerTeleportRequest,
    ) -> Result<Self::Completion, Error>;
}

impl CraftPlayer {
    /// Queue an owned destination without holding a view into the player's live state.
    pub fn teleport_async<H: PlayerTeleportHost>(
        self,
        host: &mut H,
        destination: Location,
        cause: Option<TeleportCause>,
    ) -> Result<H::Completion, Error> {
        if destination.world.is_none() {
            return Err(Error::UnknownWorld);
        }
        if !destination.position.into_iter().all(f64::is_finite)
            || !destination.yaw.is_finite()
            || !destination.pitch.is_finite()
        {
            return Err(Error::InvalidArgument("non-finite teleport destination"));
        }
        host.schedule_player_teleport(PlayerTeleportRequest {
            player: self.handle(),
            owner: self.view().owner(),
            destination,
            cause: cause.unwrap_or_default(),
        })
    }
}
