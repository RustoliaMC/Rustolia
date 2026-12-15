//! Fan-out for server lifecycle, administration, and player notifications.

use super::ServerInterface;
use crate::jsonrpc::{
    JsonRpcNotificationService,
    api::PlayerDto,
    methods::{GameRuleUpdate, IpBanDto, OperatorDto, UserBanDto},
};
use crate::packs::ResourceId;
use std::sync::{Arc, Mutex, OnceLock, RwLock, Weak};
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub enum Notification<'a> {
    PlayerJoined(&'a PlayerDto),
    PlayerLeft(&'a PlayerDto),
    ServerStarted,
    ServerShuttingDown,
    ServerSaveStarted,
    ServerSaveCompleted,
    ServerActivityOccurred,
    WorldUpgradeStarted,
    WorldUpgradeProgress(f32),
    WorldUpgradeFinished,
    WorldUpgradeFailed(&'a str),
    PlayerOped(&'a OperatorDto),
    PlayerDeoped(&'a OperatorDto),
    PlayerAddedToAllowlist(&'a PlayerDto),
    PlayerRemovedFromAllowlist(&'a PlayerDto),
    IpBanned(&'a IpBanDto),
    IpUnbanned(&'a str),
    PlayerBanned(&'a UserBanDto),
    PlayerUnbanned(&'a PlayerDto),
    GameRuleChanged {
        level: &'a ResourceId,
        overworld: bool,
        rule: &'a GameRuleUpdate,
    },
    StatusHeartbeat,
}

pub trait NotificationService: Send + Sync {
    fn notify(&self, event: Notification<'_>);
}

pub struct EmptyNotificationService;
impl NotificationService for EmptyNotificationService {
    fn notify(&self, _: Notification<'_>) {}
}

impl NotificationService for JsonRpcNotificationService {
    fn notify(&self, event: Notification<'_>) {
        use Notification::*;
        let _ = match event {
            PlayerJoined(player) => self.player_joined(player),
            PlayerLeft(player) => self.player_left(player),
            ServerStarted => self.server_started(),
            ServerShuttingDown => self.server_shutting_down(),
            ServerSaveStarted => self.server_save_started(),
            ServerSaveCompleted => self.server_save_completed(),
            ServerActivityOccurred => self.server_activity_occurred(),
            WorldUpgradeStarted => self.world_upgrade_started(),
            WorldUpgradeProgress(progress) => self.world_upgrade_progress(progress),
            WorldUpgradeFinished => self.world_upgrade_finished(),
            WorldUpgradeFailed(reason) => self.world_upgrade_failed(reason),
            PlayerOped(operator) => self.player_oped(operator),
            PlayerDeoped(operator) => self.player_deoped(operator),
            PlayerAddedToAllowlist(player) => self.player_added_to_allowlist(player),
            PlayerRemovedFromAllowlist(player) => self.player_removed_from_allowlist(player),
            IpBanned(ban) => self.ip_banned(ban),
            IpUnbanned(ip) => self.ip_unbanned(ip),
            PlayerBanned(ban) => self.player_banned(ban),
            PlayerUnbanned(player) => self.player_unbanned(player),
            GameRuleChanged {
                overworld, rule, ..
            } => self.game_rule_changed(overworld, rule),
            StatusHeartbeat => self.status_heartbeat(),
        };
    }
}

#[derive(Default)]
pub struct NotificationManager {
    services: RwLock<Vec<Arc<dyn NotificationService>>>,
    server: OnceLock<Weak<dyn ServerInterface>>,
}

impl NotificationManager {
    pub fn register_service(&self, service: Arc<dyn NotificationService>) {
        self.services.write().unwrap().push(service);
    }

    pub fn set_server(&self, server: &Arc<dyn ServerInterface>) -> Result<(), &'static str> {
        self.server
            .set(Arc::downgrade(server))
            .map_err(|_| "Server already set")
    }

    pub fn server(&self) -> Option<Arc<dyn ServerInterface>> {
        self.server.get().and_then(Weak::upgrade)
    }
}
impl NotificationService for NotificationManager {
    fn notify(&self, event: Notification<'_>) {
        let services = self.services.read().unwrap().clone();
        for service in services {
            service.notify(event);
        }
    }
}

pub struct ServerActivityMonitor {
    interval: Duration,
    last_notification_time: Mutex<Option<Instant>>,
    notifications: Arc<NotificationManager>,
}

impl ServerActivityMonitor {
    pub fn new(
        notifications: Arc<NotificationManager>,
        seconds_between_notifications: i32,
    ) -> Self {
        Self {
            interval: Duration::from_secs(seconds_between_notifications.max(0) as u64),
            last_notification_time: Mutex::new(None),
            notifications,
        }
    }

    /// Login reports are processed immediately, so a tick has no pending work.
    pub fn tick(&self) {}
    pub fn report_login_activity(&self) -> bool {
        self.report_login_activity_at(Instant::now())
    }
    pub fn report_login_activity_at(&self, now: Instant) -> bool {
        let mut last = self.last_notification_time.lock().unwrap();
        if last.is_some_and(|previous| now.saturating_duration_since(previous) < self.interval) {
            return false;
        }
        *last = Some(now);
        drop(last);
        self.notifications
            .notify(Notification::ServerActivityOccurred);
        true
    }
}
