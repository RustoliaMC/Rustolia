//! Bukkit player event payloads.

use super::{
    Block, BlockFace, Cancellable, Component, EquipmentSlot, Event, EventKind, EventPayload,
    EventResult, Handle, ItemStack, Key, Location, MainHand, PayloadError, PlayerProfile,
    RelativeTeleportFlag, SignSide, Uuid, Vector,
};
use std::collections::BTreeSet;
use std::net::{IpAddr, SocketAddr};

java_enum!(TeleportCause {
    EnderPearl => "ENDER_PEARL",
    Command => "COMMAND",
    Plugin => "PLUGIN",
    NetherPortal => "NETHER_PORTAL",
    EndPortal => "END_PORTAL",
    Spectate => "SPECTATE",
    EndGateway => "END_GATEWAY",
    ConsumableEffect => "CONSUMABLE_EFFECT",
    Dismount => "DISMOUNT",
    ExitBed => "EXIT_BED",
    Unknown => "UNKNOWN",
});

java_enum!(SignOpenCause {
    Interact => "INTERACT",
    Place => "PLACE",
    Plugin => "PLUGIN",
    Unknown => "UNKNOWN",
});

java_enum!(RespawnReason {
    Death => "DEATH",
    EndPortal => "END_PORTAL",
    Plugin => "PLUGIN",
});

java_enum!(RespawnFlag {
    BedSpawn => "BED_SPAWN",
    AnchorSpawn => "ANCHOR_SPAWN",
    EndPortal => "END_PORTAL",
});

java_enum!(QuitReason {
    Disconnected => "DISCONNECTED",
    Kicked => "KICKED",
    TimedOut => "TIMED_OUT",
    ErroneousState => "ERRONEOUS_STATE",
});

java_enum!(PreLoginResult {
    Allowed => "ALLOWED",
    KickFull => "KICK_FULL",
    KickBanned => "KICK_BANNED",
    KickWhitelist => "KICK_WHITELIST",
    KickOther => "KICK_OTHER",
});

java_enum!(LoginResult {
    Allowed => "ALLOWED",
    KickFull => "KICK_FULL",
    KickBanned => "KICK_BANNED",
    KickWhitelist => "KICK_WHITELIST",
    KickOther => "KICK_OTHER",
});

java_enum!(KickCause {
    Plugin => "PLUGIN",
    Whitelist => "WHITELIST",
    Banned => "BANNED",
    IpBanned => "IP_BANNED",
    Kicked => "KICKED",
    FlyingPlayer => "FLYING_PLAYER",
    FlyingVehicle => "FLYING_VEHICLE",
    Timeout => "TIMEOUT",
    Idling => "IDLING",
    InvalidVehicleMovement => "INVALID_VEHICLE_MOVEMENT",
    InvalidPlayerMovement => "INVALID_PLAYER_MOVEMENT",
    InvalidEntityAttacked => "INVALID_ENTITY_ATTACKED",
    InvalidPayload => "INVALID_PAYLOAD",
    InvalidCookie => "INVALID_COOKIE",
    Spam => "SPAM",
    IllegalAction => "ILLEGAL_ACTION",
    IllegalCharacters => "ILLEGAL_CHARACTERS",
    OutOfOrderChat => "OUT_OF_ORDER_CHAT",
    UnsignedChat => "UNSIGNED_CHAT",
    ChatValidationFailed => "CHAT_VALIDATION_FAILED",
    ExpiredProfilePublicKey => "EXPIRED_PROFILE_PUBLIC_KEY",
    InvalidPublicKeySignature => "INVALID_PUBLIC_KEY_SIGNATURE",
    TooManyPendingChats => "TOO_MANY_PENDING_CHATS",
    SelfInteraction => "SELF_INTERACTION",
    DuplicateLogin => "DUPLICATE_LOGIN",
    ResourcePackRejection => "RESOURCE_PACK_REJECTION",
    RestartCommand => "RESTART_COMMAND",
    Unknown => "UNKNOWN",
});

java_enum!(PlayerAnimationType {
    ArmSwing => "ARM_SWING",
    OffArmSwing => "OFF_ARM_SWING",
});

java_enum!(AsyncPreLoginResult {
    Allowed => "ALLOWED",
    KickFull => "KICK_FULL",
    KickBanned => "KICK_BANNED",
    KickWhitelist => "KICK_WHITELIST",
    KickOther => "KICK_OTHER",
});

event!(AbstractRespawnEvent: PlayerEvent, async = base, cancel = none, {
    respawn_location: Location,
    is_bed_spawn: bool,
    is_anchor_spawn: bool,
    missing_respawn_block: bool,
    respawn_reason: RespawnReason,
});
impl AbstractRespawnEvent {
    pub fn respawn_location(&self) -> Location {
        self.respawn_location
    }
    pub fn is_bed_spawn(&self) -> bool {
        self.is_bed_spawn
    }
    pub fn is_anchor_spawn(&self) -> bool {
        self.is_anchor_spawn
    }
    pub fn is_missing_respawn_block(&self) -> bool {
        self.missing_respawn_block
    }
    pub fn respawn_reason(&self) -> RespawnReason {
        self.respawn_reason
    }
    pub(crate) fn new(
        player: Handle,
        respawn_location: Location,
        is_bed_spawn: bool,
        is_anchor_spawn: bool,
        missing_respawn_block: bool,
        respawn_reason: RespawnReason,
    ) -> Self {
        Self {
            base: PlayerEvent::new(player),
            respawn_location,
            is_bed_spawn,
            is_anchor_spawn,
            missing_respawn_block,
            respawn_reason,
        }
    }

    pub fn respawn_flags(&self) -> impl Iterator<Item = RespawnFlag> {
        [
            (self.respawn_reason == RespawnReason::EndPortal).then_some(RespawnFlag::EndPortal),
            self.is_bed_spawn.then_some(RespawnFlag::BedSpawn),
            self.is_anchor_spawn.then_some(RespawnFlag::AnchorSpawn),
        ]
        .into_iter()
        .flatten()
    }
}

event!(AsyncPlayerChatEvent: PlayerEvent, async = base, cancel = yes(flag), {
    message: String,
    format: String,
    recipients: BTreeSet<Handle>,
    cancelled: bool,
});
impl AsyncPlayerChatEvent {
    pub fn new(
        asynchronous: bool,
        player: Handle,
        message: String,
        players: BTreeSet<Handle>,
    ) -> Self {
        Self {
            base: PlayerEvent::with_async(player, asynchronous),
            message,
            format: "<%1$s> %2$s".into(),
            recipients: players,
            cancelled: false,
        }
    }
    pub fn message(&self) -> &str {
        &self.message
    }
    pub fn set_message(&mut self, value: String) {
        self.message = value;
    }
    pub fn format(&self) -> &str {
        &self.format
    }
    pub fn recipients(&self) -> &BTreeSet<Handle> {
        &self.recipients
    }
    pub fn recipients_mut(&mut self) -> &mut BTreeSet<Handle> {
        &mut self.recipients
    }
    pub fn set_format(&mut self, format: String) -> Result<(), PayloadError> {
        self.set_format_with(format, validate_chat_format)
    }
    pub fn set_format_with(
        &mut self,
        format: String,
        validate: impl FnOnce(&str) -> bool,
    ) -> Result<(), PayloadError> {
        if !validate(&format) {
            return Err(PayloadError::InvalidChatFormat);
        }
        self.format = format;
        Ok(())
    }
}

event!(AsyncPlayerChatPreviewEvent: AsyncPlayerChatEvent, async = base, cancel = yes(base), {
});
impl AsyncPlayerChatPreviewEvent {
    pub fn new(
        asynchronous: bool,
        player: Handle,
        message: String,
        players: BTreeSet<Handle>,
    ) -> Self {
        Self {
            base: AsyncPlayerChatEvent::new(asynchronous, player, message, players),
        }
    }
}

event!(AsyncPlayerPreLoginEvent, async = always, cancel = none, {
    ip_address: IpAddr,
    raw_address: SocketAddr,
    hostname: String,
    transferred: bool,
    result: AsyncPreLoginResult,
    message: Component,
    profile: PlayerProfile,
    player_login_connection: Option<Handle>,
});
impl AsyncPlayerPreLoginEvent {
    pub fn login_result(&self) -> AsyncPreLoginResult {
        self.result
    }
    pub fn set_login_result(&mut self, value: AsyncPreLoginResult) {
        self.result = value;
    }
    pub fn kick_message(&self) -> &Component {
        &self.message
    }
    pub fn set_kick_message(&mut self, value: Component) {
        self.message = value;
    }
    pub fn address(&self) -> IpAddr {
        self.ip_address
    }
    pub fn player_profile(&self) -> &PlayerProfile {
        &self.profile
    }
    pub fn set_player_profile(&mut self, value: PlayerProfile) {
        self.profile = value;
    }
    pub fn raw_socket_address(&self) -> SocketAddr {
        self.raw_address
    }
    pub fn hostname(&self) -> &str {
        &self.hostname
    }
    pub fn is_transferred(&self) -> bool {
        self.transferred
    }
    pub fn connection(&self) -> Option<Handle> {
        self.player_login_connection
    }
    pub fn new(name: String, address: IpAddr, unique_id: Option<Uuid>, transferred: bool) -> Self {
        let profile = PlayerProfile {
            name: Some(name),
            id: unique_id,
            properties: Vec::new(),
        };
        Self::with_connection(
            profile,
            address,
            SocketAddr::new(address, 0),
            String::new(),
            transferred,
            None,
        )
    }

    pub fn with_connection(
        profile: PlayerProfile,
        ip_address: IpAddr,
        raw_address: SocketAddr,
        hostname: String,
        transferred: bool,
        player_login_connection: Option<Handle>,
    ) -> Self {
        Self {
            profile,
            ip_address,
            raw_address,
            hostname,
            transferred,
            player_login_connection,
            result: AsyncPreLoginResult::Allowed,
            message: Component::empty(),
        }
    }
    pub fn raw_address(&self) -> IpAddr {
        self.raw_address.ip()
    }
    pub fn name(&self) -> Option<&str> {
        self.profile.name.as_deref()
    }
    pub fn unique_id(&self) -> Option<Uuid> {
        self.profile.id
    }
    pub fn result(&self) -> PreLoginResult {
        self.result.into()
    }
    pub fn set_result(&mut self, result: PreLoginResult) {
        self.result = result.into();
    }
    pub fn allow(&mut self) {
        self.disallow(AsyncPreLoginResult::Allowed, Component::empty());
    }
    pub fn disallow(&mut self, result: AsyncPreLoginResult, message: Component) {
        self.result = result;
        self.message = message;
    }
}

event!(PlayerAnimationEvent: PlayerEvent, async = base, cancel = yes(flag), {
    animation_type: PlayerAnimationType,
    cancelled: bool,
});
impl PlayerAnimationEvent {
    pub fn with_animation(player: Handle, player_animation_type: PlayerAnimationType) -> Self {
        Self {
            base: PlayerEvent::new(player),
            animation_type: player_animation_type,
            cancelled: false,
        }
    }
    pub fn animation_type(&self) -> PlayerAnimationType {
        self.animation_type
    }
    pub fn new(player: Handle) -> Self {
        Self::with_animation(player, PlayerAnimationType::ArmSwing)
    }
}

event!(PlayerChangedMainHandEvent: PlayerEvent, async = base, cancel = none, {
    new_main_hand: MainHand,
});
impl PlayerChangedMainHandEvent {
    pub fn new(player: Handle, new_main_hand: MainHand) -> Self {
        Self {
            base: PlayerEvent::new(player),
            new_main_hand,
        }
    }
    pub fn new_main_hand(&self) -> MainHand {
        self.new_main_hand
    }
    pub fn main_hand(&self) -> MainHand {
        match self.new_main_hand {
            MainHand::Left => MainHand::Right,
            MainHand::Right => MainHand::Left,
        }
    }
}

event!(PlayerChangedWorldEvent: PlayerEvent, async = base, cancel = none, {
    from: Handle,
});
impl PlayerChangedWorldEvent {
    pub fn new(player: Handle, from: Handle) -> Self {
        Self {
            base: PlayerEvent::new(player),
            from,
        }
    }
    pub fn from(&self) -> Handle {
        self.from
    }
}

event!(PlayerChannelEvent: PlayerEvent, async = base, cancel = none, {
    channel: String,
});
impl PlayerChannelEvent {
    pub(crate) fn new(player: Handle, channel: String) -> Self {
        Self {
            base: PlayerEvent::new(player),
            channel,
        }
    }
    pub fn channel(&self) -> &str {
        &self.channel
    }
}

event!(PlayerChatEvent: PlayerEvent, async = base, cancel = yes(flag), {
    recipients: BTreeSet<Handle>,
    message: String,
    format: String,
    cancelled: bool,
});
impl PlayerChatEvent {
    pub fn new(
        player: Handle,
        message: String,
        format: String,
        recipients: BTreeSet<Handle>,
    ) -> Self {
        Self {
            base: PlayerEvent::new(player),
            recipients,
            message,
            format,
            cancelled: false,
        }
    }
    pub fn message(&self) -> &str {
        &self.message
    }
    pub fn set_message(&mut self, value: String) {
        self.message = value;
    }
    pub fn format(&self) -> &str {
        &self.format
    }
    pub fn recipients(&self) -> &BTreeSet<Handle> {
        &self.recipients
    }
    pub fn recipients_mut(&mut self) -> &mut BTreeSet<Handle> {
        &mut self.recipients
    }
    pub fn set_player(&mut self, player: Handle) {
        self.base.player = player;
    }
    pub fn set_format(&mut self, format: String) -> Result<(), PayloadError> {
        self.set_format_with(format, validate_chat_format)
    }

    /// Supply the JVM formatter at the host boundary for Java-specific formatting.
    pub fn set_format_with(
        &mut self,
        format: String,
        validate: impl FnOnce(&str) -> bool,
    ) -> Result<(), PayloadError> {
        if !validate(&format) {
            return Err(PayloadError::InvalidChatFormat);
        }
        self.format = format;
        Ok(())
    }
    pub fn with_default_format(
        player: Handle,
        message: String,
        recipients: BTreeSet<Handle>,
    ) -> Self {
        Self::new(player, message, "<%1$s> %2$s".into(), recipients)
    }
}

event!(PlayerChatTabCompleteEvent: PlayerEvent, async = base, cancel = none, {
    message: String,
    last_token: String,
    completions: Vec<String>,
});
impl PlayerChatTabCompleteEvent {
    pub fn new(player: Handle, message: String, completions: Vec<String>) -> Self {
        let last_token = message.rsplit(' ').next().unwrap_or_default().to_owned();
        Self {
            base: PlayerEvent::new(player),
            message,
            last_token,
            completions,
        }
    }
    pub fn chat_message(&self) -> &str {
        &self.message
    }
    pub fn last_token(&self) -> &str {
        &self.last_token
    }
    pub fn tab_completions(&self) -> &[String] {
        &self.completions
    }
    pub fn tab_completions_mut(&mut self) -> &mut Vec<String> {
        &mut self.completions
    }
}

event!(PlayerCommandPreprocessEvent: PlayerEvent, async = base, cancel = yes(flag), {
    message: String,
    recipients: BTreeSet<Handle>,
    cancelled: bool,
});
impl PlayerCommandPreprocessEvent {
    pub fn new(player: Handle, message: String, recipients: BTreeSet<Handle>) -> Self {
        Self {
            base: PlayerEvent::new(player),
            message,
            recipients,
            cancelled: false,
        }
    }
    pub fn message(&self) -> &str {
        &self.message
    }
    pub fn recipients(&self) -> &BTreeSet<Handle> {
        &self.recipients
    }
    pub fn recipients_mut(&mut self) -> &mut BTreeSet<Handle> {
        &mut self.recipients
    }
    pub fn set_message(&mut self, command: String) -> Result<(), PayloadError> {
        if command.is_empty() {
            return Err(PayloadError::EmptyCommand);
        }
        self.message = command;
        Ok(())
    }
    pub fn set_player(&mut self, player: Handle) {
        self.base.player = player;
    }
    /// The default constructor captures the sender's current online recipients.
    pub fn with_online_players(
        player: Handle,
        message: String,
        online_players: impl IntoIterator<Item = Handle>,
    ) -> Self {
        Self::new(player, message, online_players.into_iter().collect())
    }
}

event!(PlayerCommandSendEvent: PlayerEvent, async = base, cancel = none, {
    commands: Vec<String>,
});
impl PlayerCommandSendEvent {
    pub fn new(player: Handle, commands: Vec<String>) -> Self {
        Self {
            base: PlayerEvent::new(player),
            commands,
        }
    }
    pub fn commands(&self) -> &[String] {
        &self.commands
    }
    pub fn commands_mut(&mut self) -> &mut Vec<String> {
        &mut self.commands
    }
}

event!(PlayerEvent, async = field, cancel = none, {
    player: Handle,
    asynchronous: bool,
});
impl PlayerEvent {
    pub fn player(&self) -> Handle {
        self.player
    }
    pub(crate) fn new(player: Handle) -> Self {
        Self::with_async(player, false)
    }
    pub(crate) fn with_async(player: Handle, asynchronous: bool) -> Self {
        Self {
            player,
            asynchronous,
        }
    }
}

event!(PlayerInteractAtEntityEvent: PlayerInteractEntityEvent, async = base, cancel = yes(base), {
    position: Vector,
});
impl PlayerInteractAtEntityEvent {
    pub fn with_hand(
        player: Handle,
        clicked_entity: Handle,
        position: Vector,
        hand: EquipmentSlot,
    ) -> Self {
        Self {
            base: PlayerInteractEntityEvent::with_hand(player, clicked_entity, hand),
            position,
        }
    }
    pub fn clicked_position(&self) -> Vector {
        self.position
    }
    pub fn new(player: Handle, entity: Handle, position: Vector) -> Self {
        Self::with_hand(player, entity, position, EquipmentSlot::Hand)
    }
}

event!(PlayerInteractEntityEvent: PlayerEvent, async = base, cancel = yes(flag), {
    clicked_entity: Handle,
    hand: EquipmentSlot,
    cancelled: bool,
});
impl PlayerInteractEntityEvent {
    pub fn with_hand(player: Handle, clicked_entity: Handle, hand: EquipmentSlot) -> Self {
        Self {
            base: PlayerEvent::new(player),
            clicked_entity,
            hand,
            cancelled: false,
        }
    }
    pub fn right_clicked(&self) -> Handle {
        self.clicked_entity
    }
    pub fn hand(&self) -> EquipmentSlot {
        self.hand
    }
    pub fn new(player: Handle, clicked_entity: Handle) -> Self {
        Self::with_hand(player, clicked_entity, EquipmentSlot::Hand)
    }
}

event!(PlayerInteractEvent: PlayerEvent, async = base, cancel = yes(custom), {
    action: Action,
    item: Option<ItemStack>,
    block_clicked: Option<Block>,
    block_face: BlockFace,
    hand: Option<EquipmentSlot>,
    clicked_position: Option<Vector>,
    use_item_in_hand: EventResult,
    use_clicked_block: EventResult,
});
impl PlayerInteractEvent {
    pub fn action(&self) -> Action {
        self.action
    }
    pub fn item(&self) -> Option<&ItemStack> {
        self.item.as_ref()
    }
    pub fn clicked_block(&self) -> Option<Block> {
        self.block_clicked
    }
    pub fn block_face(&self) -> BlockFace {
        self.block_face
    }
    pub fn hand(&self) -> Option<EquipmentSlot> {
        self.hand
    }
    pub fn use_interacted_block(&self) -> EventResult {
        self.use_clicked_block
    }
    pub fn set_use_interacted_block(&mut self, value: EventResult) {
        self.use_clicked_block = value;
    }
    pub fn use_item_in_hand(&self) -> EventResult {
        self.use_item_in_hand
    }
    pub fn set_use_item_in_hand(&mut self, value: EventResult) {
        self.use_item_in_hand = value;
    }
    pub fn new(
        player: Handle,
        action: Action,
        item: Option<ItemStack>,
        block: Option<Block>,
        face: BlockFace,
    ) -> Self {
        Self::with_interaction_point(
            player,
            action,
            item,
            block,
            face,
            Some(EquipmentSlot::Hand),
            None,
        )
    }

    pub fn with_interaction_point(
        player: Handle,
        action: Action,
        item: Option<ItemStack>,
        block_clicked: Option<Block>,
        block_face: BlockFace,
        hand: Option<EquipmentSlot>,
        clicked_position: Option<Vector>,
    ) -> Self {
        Self {
            base: PlayerEvent::new(player),
            action,
            item,
            block_clicked,
            block_face,
            hand,
            clicked_position,
            use_item_in_hand: EventResult::Default,
            use_clicked_block: if block_clicked.is_some() {
                EventResult::Allow
            } else {
                EventResult::Deny
            },
        }
    }

    pub fn has_block(&self) -> bool {
        self.block_clicked.is_some()
    }
    pub fn has_item(&self) -> bool {
        self.item.is_some()
    }
    pub fn material(&self) -> &str {
        self.item
            .as_ref()
            .map_or("minecraft:air", |item| &item.material)
    }

    /// Ask the server's material registry whether the captured item is a block.
    pub fn is_block_in_hand(&self, is_block: impl FnOnce(&str) -> bool) -> bool {
        self.item
            .as_ref()
            .is_some_and(|item| is_block(&item.material))
    }
    pub fn clicked_position(&self) -> Option<Vector> {
        self.clicked_position
    }
    pub fn interaction_point(&self) -> Option<Location> {
        let mut location = self.block_clicked?.location();
        let offset = self.clicked_position?;
        location.position = std::array::from_fn(|i| location.position[i] + offset[i]);
        Some(location)
    }
}

event!(PlayerItemBreakEvent: PlayerEvent, async = base, cancel = none, {
    broken_item: ItemStack,
});
impl PlayerItemBreakEvent {
    pub fn new(player: Handle, broken_item: ItemStack) -> Self {
        Self {
            base: PlayerEvent::new(player),
            broken_item,
        }
    }
    pub fn broken_item(&self) -> &ItemStack {
        &self.broken_item
    }
}

event!(PlayerJoinEvent: PlayerEvent, async = base, cancel = none, {
    join_message: Option<Component>,
});
impl PlayerJoinEvent {
    pub fn new(player_joined: Handle, join_message: Option<Component>) -> Self {
        Self {
            base: PlayerEvent::new(player_joined),
            join_message,
        }
    }
    pub fn join_message(&self) -> Option<&Component> {
        self.join_message.as_ref()
    }
    pub fn set_join_message(&mut self, value: Option<Component>) {
        self.join_message = value;
    }
}

event!(PlayerKickEvent: PlayerEvent, async = base, cancel = yes(flag), {
    kick_reason: Component,
    leave_message: Option<Component>,
    cause: KickCause,
    cancelled: bool,
});
impl PlayerKickEvent {
    pub fn with_cause(
        player_kicked: Handle,
        kick_reason: Component,
        leave_message: Option<Component>,
        cause: KickCause,
    ) -> Self {
        Self {
            base: PlayerEvent::new(player_kicked),
            kick_reason,
            leave_message,
            cause,
            cancelled: false,
        }
    }
    pub fn reason(&self) -> &Component {
        &self.kick_reason
    }
    pub fn set_reason(&mut self, value: Component) {
        self.kick_reason = value;
    }
    pub fn leave_message(&self) -> Option<&Component> {
        self.leave_message.as_ref()
    }
    pub fn set_leave_message(&mut self, value: Option<Component>) {
        self.leave_message = value;
    }
    pub fn cause(&self) -> KickCause {
        self.cause
    }
    pub fn new(player: Handle, reason: Component, leave_message: Option<Component>) -> Self {
        Self::with_cause(player, reason, leave_message, KickCause::Unknown)
    }
}

event!(PlayerLevelChangeEvent: PlayerEvent, async = base, cancel = none, {
    old_level: i32,
    new_level: i32,
});
impl PlayerLevelChangeEvent {
    pub fn new(player: Handle, old_level: i32, new_level: i32) -> Self {
        Self {
            base: PlayerEvent::new(player),
            old_level,
            new_level,
        }
    }
    pub fn old_level(&self) -> i32 {
        self.old_level
    }
    pub fn new_level(&self) -> i32 {
        self.new_level
    }
}

event!(PlayerLocaleChangeEvent: PlayerEvent, async = base, cancel = none, {
    locale: String,
});
impl PlayerLocaleChangeEvent {
    pub fn new(player: Handle, locale: String) -> Self {
        Self {
            base: PlayerEvent::new(player),
            locale,
        }
    }
    pub fn locale(&self) -> &str {
        &self.locale
    }
    /// Parsed language tag using the same US fallback as Adventure.
    pub fn locale_tag(&self) -> String {
        let mut parts = self.locale.splitn(3, '_');
        let Some(lang) = parts.next().filter(|lang| !lang.is_empty()) else {
            return "en-US".into();
        };
        let mut tag = lang.to_ascii_lowercase();
        if let Some(region) = parts.next().filter(|region| !region.is_empty()) {
            tag.push('-');
            tag.push_str(&region.to_ascii_uppercase());
        }
        if let Some(variant) = parts.next().filter(|variant| !variant.is_empty()) {
            tag.push('-');
            tag.push_str(variant);
        }
        tag
    }
}

event!(PlayerLoginEvent: PlayerEvent, async = base, cancel = none, {
    hostname: String,
    address: IpAddr,
    real_address: SocketAddr,
    result: LoginResult,
    message: Component,
});
impl PlayerLoginEvent {
    pub fn hostname(&self) -> &str {
        &self.hostname
    }
    pub fn address(&self) -> IpAddr {
        self.address
    }
    pub fn real_socket_address(&self) -> SocketAddr {
        self.real_address
    }
    pub fn result(&self) -> LoginResult {
        self.result
    }
    pub fn set_result(&mut self, value: LoginResult) {
        self.result = value;
    }
    pub fn kick_message(&self) -> &Component {
        &self.message
    }
    pub fn set_kick_message(&mut self, value: Component) {
        self.message = value;
    }
    pub fn new(player: Handle, hostname: String, address: IpAddr) -> Self {
        Self::with_real_address(player, hostname, address, SocketAddr::new(address, 0))
    }
    pub fn with_real_address(
        player: Handle,
        hostname: String,
        address: IpAddr,
        real_address: SocketAddr,
    ) -> Self {
        Self {
            base: PlayerEvent::new(player),
            hostname,
            address,
            real_address,
            result: LoginResult::Allowed,
            message: Component::empty(),
        }
    }
    pub fn real_address(&self) -> IpAddr {
        self.real_address.ip()
    }
    pub fn allow(&mut self) {
        self.disallow(LoginResult::Allowed, Component::empty());
    }
    pub fn disallow(&mut self, result: LoginResult, message: Component) {
        self.result = result;
        self.message = message;
    }
}

event!(PlayerMoveEvent: PlayerEvent, async = base, cancel = yes(flag), {
    from: Location,
    to: Option<Location>,
    cancelled: bool,
});
impl PlayerMoveEvent {
    pub fn from(&self) -> Location {
        self.from
    }
    pub fn new(player: Handle, from: Location, to: Location) -> Self {
        Self::with_destination(player, from, Some(to))
    }
    fn with_destination(player: Handle, from: Location, to: Option<Location>) -> Self {
        Self {
            base: PlayerEvent::new(player),
            from,
            to,
            cancelled: false,
        }
    }
    pub fn to(&self) -> Option<Location> {
        self.to
    }
    pub fn set_from(&mut self, from: Location) {
        self.from = from;
    }
    pub fn set_to(&mut self, to: Location) {
        self.to = Some(to);
    }
    pub fn has_changed_position(&self) -> bool {
        self.has_explicitly_changed_position()
            || self.to.is_some_and(|to| self.from.world != to.world)
    }
    pub fn has_explicitly_changed_position(&self) -> bool {
        self.to.is_some_and(|to| self.from.position != to.position)
    }
    pub fn has_changed_block(&self) -> bool {
        self.has_explicitly_changed_block() || self.to.is_some_and(|to| self.from.world != to.world)
    }
    pub fn has_explicitly_changed_block(&self) -> bool {
        self.to
            .is_some_and(|to| self.from.block_position() != to.block_position())
    }
    pub fn has_changed_orientation(&self) -> bool {
        self.to
            .is_some_and(|to| self.from.yaw != to.yaw || self.from.pitch != to.pitch)
    }
}

event!(PlayerPortalEvent: PlayerTeleportEvent, async = base, cancel = yes(base), {
    search_radius: i32,
    can_create_portal: bool,
    creation_radius: i32,
});
impl PlayerPortalEvent {
    pub fn with_portal_settings(
        player: Handle,
        from: Location,
        to: Option<Location>,
        cause: TeleportCause,
        search_radius: i32,
        can_create_portal: bool,
        creation_radius: i32,
    ) -> Self {
        Self {
            base: PlayerTeleportEvent::with_cause(player, from, to, cause),
            search_radius,
            can_create_portal,
            creation_radius,
        }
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
    pub fn new(player: Handle, from: Location, to: Option<Location>, cause: TeleportCause) -> Self {
        Self::with_portal_settings(player, from, to, cause, 128, true, 16)
    }
    pub fn set_to(&mut self, to: Location) {
        self.base.set_to(to);
    }
    pub fn with_unknown_cause(player: Handle, from: Location, to: Option<Location>) -> Self {
        Self::new(player, from, to, TeleportCause::Unknown)
    }
}

event!(PlayerPreLoginEvent, async = sync, cancel = none, {
    name: String,
    ip_address: IpAddr,
    unique_id: Option<Uuid>,
    result: PreLoginResult,
    message: Component,
});
impl PlayerPreLoginEvent {
    pub fn new(name: String, ip_address: IpAddr, unique_id: Option<Uuid>) -> Self {
        Self {
            name,
            ip_address,
            unique_id,
            result: PreLoginResult::Allowed,
            message: Component::empty(),
        }
    }
    pub fn result(&self) -> PreLoginResult {
        self.result
    }
    pub fn set_result(&mut self, value: PreLoginResult) {
        self.result = value;
    }
    pub fn kick_message(&self) -> &Component {
        &self.message
    }
    pub fn set_kick_message(&mut self, value: Component) {
        self.message = value;
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn address(&self) -> IpAddr {
        self.ip_address
    }
    pub fn unique_id(&self) -> Option<Uuid> {
        self.unique_id
    }
    pub fn allow(&mut self) {
        self.disallow(PreLoginResult::Allowed, Component::empty());
    }
    pub fn disallow(&mut self, result: PreLoginResult, message: Component) {
        self.result = result;
        self.message = message;
    }
}

event!(PlayerQuitEvent: PlayerEvent, async = base, cancel = none, {
    reason: QuitReason,
    quit_message: Option<Component>,
});
impl PlayerQuitEvent {
    pub fn new(
        player: Handle,
        quit_message: Option<Component>,
        quit_reason: Option<QuitReason>,
    ) -> Self {
        Self {
            base: PlayerEvent::new(player),
            reason: quit_reason.unwrap_or(QuitReason::Disconnected),
            quit_message,
        }
    }
    pub fn quit_message(&self) -> Option<&Component> {
        self.quit_message.as_ref()
    }
    pub fn set_quit_message(&mut self, value: Option<Component>) {
        self.quit_message = value;
    }
    pub fn reason(&self) -> QuitReason {
        self.reason
    }
}

event!(PlayerRegisterChannelEvent: PlayerChannelEvent, async = base, cancel = none, {
});
impl PlayerRegisterChannelEvent {
    pub fn new(player: Handle, channel: String) -> Self {
        Self {
            base: PlayerChannelEvent::new(player, channel),
        }
    }
}

event!(PlayerRespawnEvent: AbstractRespawnEvent, async = base, cancel = none, {
});
impl PlayerRespawnEvent {
    pub fn new(
        respawn_player: Handle,
        respawn_location: Location,
        is_bed_spawn: bool,
        is_anchor_spawn: bool,
        missing_respawn_block: bool,
        respawn_reason: RespawnReason,
    ) -> Self {
        Self {
            base: AbstractRespawnEvent::new(
                respawn_player,
                respawn_location,
                is_bed_spawn,
                is_anchor_spawn,
                missing_respawn_block,
                respawn_reason,
            ),
        }
    }
    pub fn set_respawn_location(&mut self, location: Location) {
        self.base.respawn_location = location;
    }
    pub fn for_plugin(
        player: Handle,
        location: Location,
        is_bed_spawn: bool,
        is_anchor_spawn: bool,
    ) -> Self {
        Self::new(
            player,
            location,
            is_bed_spawn,
            is_anchor_spawn,
            false,
            RespawnReason::Plugin,
        )
    }
}

event!(PlayerSignOpenEvent: PlayerEvent, async = base, cancel = yes(flag), {
    sign: Handle,
    side: SignSide,
    cause: SignOpenCause,
    cancelled: bool,
});
impl PlayerSignOpenEvent {
    pub fn new(player: Handle, sign: Handle, side: SignSide, cause: SignOpenCause) -> Self {
        Self {
            base: PlayerEvent::new(player),
            sign,
            side,
            cause,
            cancelled: false,
        }
    }
    pub fn sign(&self) -> Handle {
        self.sign
    }
    pub fn side(&self) -> SignSide {
        self.side
    }
    pub fn cause(&self) -> SignOpenCause {
        self.cause
    }
}

event!(PlayerStatisticIncrementEvent: PlayerEvent, async = base, cancel = yes(flag), {
    statistic: Key,
    initial_value: i32,
    new_value: i32,
    entity_type: Option<Key>,
    material: Option<Key>,
    cancelled: bool,
});
impl PlayerStatisticIncrementEvent {
    pub fn statistic(&self) -> &str {
        &self.statistic
    }
    pub fn previous_value(&self) -> i32 {
        self.initial_value
    }
    pub fn new_value(&self) -> i32 {
        self.new_value
    }
    pub fn entity_type(&self) -> Option<&str> {
        self.entity_type.as_deref()
    }
    pub fn material(&self) -> Option<&str> {
        self.material.as_deref()
    }
    pub fn new(player: Handle, statistic: Key, previous: i32, current: i32) -> Self {
        Self::with_subject(player, statistic, previous, current, None)
    }

    pub fn with_subject(
        player: Handle,
        statistic: Key,
        previous: i32,
        current: i32,
        subject: Option<StatisticSubject>,
    ) -> Self {
        let (entity_type, material) = match subject {
            Some(StatisticSubject::Entity(entity_type)) => (Some(entity_type), None),
            Some(StatisticSubject::Material(material)) => (None, Some(material)),
            None => (None, None),
        };
        Self {
            base: PlayerEvent::new(player),
            statistic,
            initial_value: previous,
            new_value: current,
            entity_type,
            material,
            cancelled: false,
        }
    }
}

event!(PlayerTeleportEvent: PlayerMoveEvent, async = base, cancel = yes(base), {
    teleport_flags: BTreeSet<RelativeTeleportFlag>,
    cause: TeleportCause,
});
impl PlayerTeleportEvent {
    pub fn with_flags(
        player: Handle,
        from: Location,
        to: Option<Location>,
        cause: TeleportCause,
        teleport_flags: BTreeSet<RelativeTeleportFlag>,
    ) -> Self {
        Self {
            base: PlayerMoveEvent::with_destination(player, from, to),
            teleport_flags,
            cause,
        }
    }
    pub fn cause(&self) -> TeleportCause {
        self.cause
    }
    pub fn relative_teleportation_flags(&self) -> &BTreeSet<RelativeTeleportFlag> {
        &self.teleport_flags
    }

    pub fn new(player: Handle, from: Location, to: Location) -> Self {
        Self::with_cause(player, from, Some(to), TeleportCause::Unknown)
    }
    pub fn with_cause(
        player: Handle,
        from: Location,
        to: Option<Location>,
        cause: TeleportCause,
    ) -> Self {
        Self::with_flags(player, from, to, cause, BTreeSet::new())
    }
    pub fn will_dismount_player(&self) -> bool {
        true
    }
}

event!(PlayerUnregisterChannelEvent: PlayerChannelEvent, async = base, cancel = none, {
});
impl PlayerUnregisterChannelEvent {
    pub fn new(player: Handle, channel: String) -> Self {
        Self {
            base: PlayerChannelEvent::new(player, channel),
        }
    }
}

event!(PlayerVelocityEvent: PlayerEvent, async = base, cancel = yes(flag), {
    velocity: Vector,
    cancelled: bool,
});
impl PlayerVelocityEvent {
    pub fn new(player: Handle, velocity: Vector) -> Self {
        Self {
            base: PlayerEvent::new(player),
            velocity,
            cancelled: false,
        }
    }
    pub fn velocity(&self) -> Vector {
        self.velocity
    }
    pub fn set_velocity(&mut self, value: Vector) {
        self.velocity = value;
    }
}

use super::block::Action;

impl Cancellable for PlayerInteractEvent {
    fn is_cancelled(&self) -> bool {
        self.use_clicked_block == EventResult::Deny
    }

    fn set_cancelled(&mut self, cancelled: bool) {
        for result in [&mut self.use_clicked_block, &mut self.use_item_in_hand] {
            if cancelled {
                *result = EventResult::Deny;
            } else if *result == EventResult::Deny {
                *result = EventResult::Default;
            }
        }
    }
}

impl TeleportCause {
    #[deprecated(note = "use ConsumableEffect")]
    pub const CHORUS_FRUIT: Self = Self::ConsumableEffect;
}

impl KickCause {
    #[deprecated(note = "use Kicked")]
    pub const KICK_COMMAND: Self = Self::Kicked;
}

impl From<PreLoginResult> for AsyncPreLoginResult {
    fn from(result: PreLoginResult) -> Self {
        match result {
            PreLoginResult::Allowed => Self::Allowed,
            PreLoginResult::KickFull => Self::KickFull,
            PreLoginResult::KickBanned => Self::KickBanned,
            PreLoginResult::KickWhitelist => Self::KickWhitelist,
            PreLoginResult::KickOther => Self::KickOther,
        }
    }
}

impl From<AsyncPreLoginResult> for PreLoginResult {
    fn from(result: AsyncPreLoginResult) -> Self {
        match result {
            AsyncPreLoginResult::Allowed => Self::Allowed,
            AsyncPreLoginResult::KickFull => Self::KickFull,
            AsyncPreLoginResult::KickBanned => Self::KickBanned,
            AsyncPreLoginResult::KickWhitelist => Self::KickWhitelist,
            AsyncPreLoginResult::KickOther => Self::KickOther,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StatisticSubject {
    Entity(Key),
    Material(Key),
}

// Java String.format receives a player object and the message string.
fn validate_chat_format(format: &str) -> bool {
    const FLAGS: &[u8] = b"-#+ 0,(<";
    let mut rest = format.as_bytes();
    let mut ordinary = 0;
    let mut previous = None;
    while let Some(percent) = rest.iter().position(|byte| *byte == b'%') {
        rest = &rest[percent + 1..];

        let mut explicit = None;
        let digits = digit_count(rest);
        if digits > 0 && rest.get(digits) == Some(&b'$') {
            explicit = parse_decimal(&rest[..digits]).filter(|index| *index > 0);
            if explicit.is_none() {
                return false;
            }
            rest = &rest[digits + 1..];
        }

        let flag_count = rest.iter().take_while(|byte| FLAGS.contains(byte)).count();
        let (flags, tail) = rest.split_at(flag_count);
        rest = tail;
        if flags
            .iter()
            .enumerate()
            .any(|(index, flag)| flags[..index].contains(flag))
        {
            return false;
        }

        let width = digit_count(rest);
        if width > 0 && parse_decimal(&rest[..width]).is_none()
            || flags.contains(&b'-') && width == 0
        {
            return false;
        }
        rest = &rest[width..];

        let precision = rest.first() == Some(&b'.');
        if precision {
            rest = &rest[1..];
            let digits = digit_count(rest);
            if parse_decimal(&rest[..digits]).is_none() {
                return false;
            }
            rest = &rest[digits..];
        }

        let Some((&conversion, tail)) = rest.split_first() else {
            return false;
        };
        rest = tail;
        match conversion {
            b'%' if !precision && flags.iter().all(|flag| *flag == b'-') => {}
            b'n' if !precision && flags.is_empty() && width == 0 => {}
            b's' | b'S' | b'b' | b'B' | b'h' | b'H'
                if flags.iter().all(|flag| matches!(flag, b'-' | b'<')) =>
            {
                let argument = if flags.contains(&b'<') {
                    previous
                } else if explicit.is_some() {
                    explicit
                } else {
                    ordinary += 1;
                    Some(ordinary)
                };
                if !matches!(argument, Some(1 | 2)) {
                    return false;
                }
                previous = argument;
            }
            _ => return false,
        }
    }
    true
}

fn digit_count(bytes: &[u8]) -> usize {
    bytes
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count()
}

fn parse_decimal(bytes: &[u8]) -> Option<i32> {
    std::str::from_utf8(bytes).ok()?.parse().ok()
}
