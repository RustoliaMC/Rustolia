use std::sync::Weak;

use serde::Serialize;

use super::api::PlayerDto;
use super::errors::RpcError;
use super::methods::{
    GameRuleUpdate, IpBanDto, OperatorDto, ServerStateService, UserBanDto, encode,
};
use super::registry::{OutgoingRpcMethod, OutgoingRpcMethods as Methods};
use super::server::Runtime;

#[derive(Clone)]
pub struct JsonRpcNotificationService {
    runtime: Weak<Runtime>,
}

macro_rules! notification_methods {
    ($($method:ident => $registration:ident $(($param:ident: $value:ty))?;)*) => {
        $(pub fn $method(&self $(, $param: $value)?) -> Result<usize, RpcError> {
            self.broadcast(Methods::$registration, notification_methods!(@param $($param)?))
        })*
    };
    (@param) => { None::<()> };
    (@param $param:ident) => { Some($param) };
}

impl JsonRpcNotificationService {
    pub(super) fn new(runtime: Weak<Runtime>) -> Self {
        Self { runtime }
    }

    pub fn broadcast<T: Serialize>(
        &self,
        method: OutgoingRpcMethod,
        param: Option<T>,
    ) -> Result<usize, RpcError> {
        match self.runtime.upgrade() {
            Some(runtime) => runtime.broadcast(method, param.map(encode).transpose()?),
            None => Ok(0),
        }
    }

    notification_methods! {
        player_joined => PLAYER_JOINED(player: &PlayerDto);
        player_left => PLAYER_LEFT(player: &PlayerDto);
        server_started => SERVER_STARTED;
        server_shutting_down => SERVER_SHUTTING_DOWN;
        server_save_started => SERVER_SAVE_STARTED;
        server_save_completed => SERVER_SAVE_COMPLETED;
        server_activity_occurred => SERVER_ACTIVITY_OCCURRED;
        world_upgrade_started => WORLD_UPGRADE_STARTED;
        world_upgrade_progress => WORLD_UPGRADE_PROGRESS(progress: f32);
        world_upgrade_finished => WORLD_UPGRADE_FINISHED;
        world_upgrade_failed => WORLD_UPGRADE_FAILED(reason: &str);
        player_oped => PLAYER_OPED(operator: &OperatorDto);
        player_deoped => PLAYER_DEOPED(operator: &OperatorDto);
        player_added_to_allowlist => PLAYER_ADDED_TO_ALLOWLIST(player: &PlayerDto);
        player_removed_from_allowlist => PLAYER_REMOVED_FROM_ALLOWLIST(player: &PlayerDto);
        ip_banned => IP_BANNED(ban: &IpBanDto);
        ip_unbanned => IP_UNBANNED(ip: &str);
        player_banned => PLAYER_BANNED(ban: &UserBanDto);
        player_unbanned => PLAYER_UNBANNED(player: &PlayerDto);
    }

    pub fn game_rule_changed(
        &self,
        overworld: bool,
        rule: &GameRuleUpdate,
    ) -> Result<usize, RpcError> {
        if overworld {
            self.broadcast(Methods::GAMERULE_CHANGED, Some(rule))
        } else {
            Ok(0)
        }
    }

    pub fn status_heartbeat(&self) -> Result<usize, RpcError> {
        if let Some(runtime) = self.runtime.upgrade() {
            runtime.broadcast(
                Methods::STATUS_HEARTBEAT,
                Some(encode(ServerStateService::status(&runtime.api))?),
            )
        } else {
            Ok(0)
        }
    }
}
