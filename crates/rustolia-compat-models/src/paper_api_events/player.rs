//! Player events from both Java namespaces.
use std::collections::{BTreeMap, BTreeSet};

use super::inventory::InventoryClickEvent;
use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedMessage {
    pub identity: Uuid,
    pub timestamp_millis: i64,
    pub salt: i64,
    pub signature: Option<Vec<u8>>,
    pub message: String,
    pub unsigned_content: Option<Component>,
}

payload! { AbstractChatEvent {
    player: Handle, viewers: BTreeSet<Handle> => set_viewers, renderer: Handle => set_renderer,
    message: Component => set_message, original_message: Component, signed_message: SignedMessage,
} }

impl AbstractChatEvent {
    pub fn add_viewer(&self, viewer: Handle) -> bool {
        self.viewers.borrow_mut().insert(viewer)
    }

    pub fn remove_viewer(&self, viewer: Handle) -> bool {
        self.viewers.borrow_mut().remove(&viewer)
    }
}

payload! { AsyncChatEvent: (base: AbstractChatEvent) {} }
payload! { ChatEvent: (base: AbstractChatEvent) {} }

payload! { AsyncChatDecorateEvent {
    player: Option<Handle>, original_message: Component,
} defaults { result: Component => set_result = original_message.clone() } }
payload! { AsyncChatCommandDecorateEvent: (base: AsyncChatDecorateEvent) {} }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RespawnReason {
    Death,
    EndPortal,
    Plugin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RespawnFlag {
    BedSpawn,
    AnchorSpawn,
    EndPortal,
}

payload! { AbstractRespawnEvent {
    player: Handle, respawn_location: Location, is_bed_spawn: bool, is_anchor_spawn: bool,
    missing_respawn_block: bool, respawn_reason: RespawnReason,
} }

impl AbstractRespawnEvent {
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

payload! { PlayerPostRespawnEvent: (base: AbstractRespawnEvent) {} }
payload! { AsyncPlayerSpawnLocationEvent {
    connection: Handle, spawn_location: Location => set_spawn_location, new_player: bool,
} }
payload! { CartographyItemEvent: (base: InventoryClickEvent) {} }

payload! { IllegalPacketEvent {
    player: Handle, packet_type: Option<String>, exception_message: Option<String>,
    kick_message: Option<String> => set_kick_message,
} defaults { should_kick: bool => set_should_kick = true } }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArmorSlot {
    Head,
    Chest,
    Legs,
    Feet,
}

impl ArmorSlot {
    pub fn equipment_slot(self) -> EquipmentSlot {
        match self {
            Self::Head => EquipmentSlot::Head,
            Self::Chest => EquipmentSlot::Chest,
            Self::Legs => EquipmentSlot::Legs,
            Self::Feet => EquipmentSlot::Feet,
        }
    }

    pub fn materials(self) -> &'static [&'static str] {
        match self {
            Self::Head => &[
                "minecraft:copper_helmet",
                "minecraft:netherite_helmet",
                "minecraft:diamond_helmet",
                "minecraft:golden_helmet",
                "minecraft:iron_helmet",
                "minecraft:chainmail_helmet",
                "minecraft:leather_helmet",
                "minecraft:carved_pumpkin",
                "minecraft:player_head",
                "minecraft:skeleton_skull",
                "minecraft:zombie_head",
                "minecraft:creeper_head",
                "minecraft:wither_skeleton_skull",
                "minecraft:turtle_helmet",
                "minecraft:dragon_head",
                "minecraft:piglin_head",
            ],
            Self::Chest => &[
                "minecraft:copper_chestplate",
                "minecraft:netherite_chestplate",
                "minecraft:diamond_chestplate",
                "minecraft:golden_chestplate",
                "minecraft:iron_chestplate",
                "minecraft:chainmail_chestplate",
                "minecraft:leather_chestplate",
                "minecraft:elytra",
            ],
            Self::Legs => &[
                "minecraft:copper_leggings",
                "minecraft:netherite_leggings",
                "minecraft:diamond_leggings",
                "minecraft:golden_leggings",
                "minecraft:iron_leggings",
                "minecraft:chainmail_leggings",
                "minecraft:leather_leggings",
            ],
            Self::Feet => &[
                "minecraft:copper_boots",
                "minecraft:netherite_boots",
                "minecraft:diamond_boots",
                "minecraft:golden_boots",
                "minecraft:iron_boots",
                "minecraft:chainmail_boots",
                "minecraft:leather_boots",
            ],
        }
    }

    pub fn from_material(material: &str) -> Option<Self> {
        [Self::Head, Self::Chest, Self::Legs, Self::Feet]
            .into_iter()
            .find(|slot| slot.materials().contains(&material))
    }
}

payload! { PlayerArmorChangeEvent {
    player: Handle, slot_type: ArmorSlot, old_item: ItemStack, new_item: ItemStack,
} }

impl PlayerArmorChangeEvent {
    pub fn slot(&self) -> EquipmentSlot {
        self.slot_type.equipment_slot()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatVisibility {
    Full,
    System,
    Hidden,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParticleVisibility {
    All,
    Decreased,
    Minimal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MainHand {
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientOptions {
    pub locale: String,
    pub view_distance: i32,
    pub chat_visibility: ChatVisibility,
    pub chat_colors: bool,
    pub skin_parts: u8,
    pub main_hand: MainHand,
    pub allows_server_listings: bool,
    pub text_filtering_enabled: bool,
    pub particle_visibility: ParticleVisibility,
}

payload! { PlayerClientOptionsChangeEvent { player: Handle, previous: ClientOptions, options: ClientOptions } }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientOption {
    Locale,
    ViewDistance,
    ChatVisibility,
    ChatColors,
    SkinParts,
    MainHand,
    ServerListings,
    TextFiltering,
    ParticleVisibility,
}

impl PlayerClientOptionsChangeEvent {
    pub fn has_changed(&self, option: ClientOption) -> bool {
        let old = &self.previous;
        let new = &self.options;
        match option {
            ClientOption::Locale => old.locale != new.locale,
            ClientOption::ViewDistance => old.view_distance != new.view_distance,
            ClientOption::ChatVisibility => old.chat_visibility != new.chat_visibility,
            ClientOption::ChatColors => old.chat_colors != new.chat_colors,
            ClientOption::SkinParts => old.skin_parts != new.skin_parts,
            ClientOption::MainHand => old.main_hand != new.main_hand,
            ClientOption::ServerListings => {
                old.allows_server_listings != new.allows_server_listings
            }
            ClientOption::TextFiltering => old.text_filtering_enabled != new.text_filtering_enabled,
            ClientOption::ParticleVisibility => old.particle_visibility != new.particle_visibility,
        }
    }
}

payload! { PlayerConnectionCloseEvent { player_unique_id: Uuid, player_name: String, socket_address: ConnectionAddress } }

impl PlayerConnectionCloseEvent {
    pub fn ip_address(&self) -> std::net::IpAddr {
        self.socket_address.ip_address()
    }
}

payload! { PlayerHandshakeEvent {
    original_handshake: String, original_socket_address_hostname: String,
} defaults {
    server_hostname: Option<String> => set_server_hostname = None,
    socket_address_hostname: Option<String> => set_socket_address_hostname = None,
    unique_id: Option<Uuid> => set_unique_id = None,
    properties_json: Option<String> => set_properties_json = None,
    failed: bool => set_failed = false,
    fail_message: Component => set_fail_message = Component::Json(
        String::from(r#"{"text":"If you wish to use IP forwarding, please enable it in your BungeeCord config as well!","color":"yellow"}"#)
    ),
} }

impl PlayerHandshakeEvent {
    pub fn into_event(self, initially_cancelled: bool) -> Result<Event<Self>, EventError> {
        let event = Event::new(self, DispatchThread::Other)?;
        event.context().set_cancelled(initially_cancelled)?;
        Ok(event)
    }
}

payload! { PlayerJumpEvent { player: Handle, from: Location => set_from, to: Location } }
payload! { PlayerReadyArrowEvent { player: Handle, bow: ItemStack, arrow: ItemStack } }
payload! { PlayerPickupExperienceEvent { player: Handle, experience_orb: Handle } }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    Unknown,
}

payload! { PlayerTeleportEvent {
    player: Handle, from: Location => set_from, to: Location => set_to,
    cause: TeleportCause, relative_flags: BTreeSet<String>, will_dismount: bool,
} }
payload! { PlayerTeleportEndGatewayEvent using from_base: (base: PlayerTeleportEvent) { gateway: BlockSnapshot } }

impl PlayerTeleportEndGatewayEvent {
    pub fn new(player: Handle, from: Location, to: Location, gateway: BlockSnapshot) -> Self {
        Self::from_base(
            PlayerTeleportEvent::new(
                player,
                from,
                to,
                TeleportCause::EndGateway,
                BTreeSet::new(),
                true,
            ),
            gateway,
        )
    }
}

payload! { PlayerUseUnknownEntityEvent {
    player: Handle, entity_id: i32, attack: bool, hand: EquipmentSlot,
    clicked_relative_position: Option<Vector>,
} }

payload! { PlayerAdvancementCriterionRevokeEvent {
    player: Handle, advancement: Key, criterion: String, advancement_progress: Handle,
} }
payload! { PlayerAdvancementRevokeEvent { player: Handle, advancement: Key } }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimationType {
    ArmSwing,
    OffArmSwing,
}

payload! { PlayerAnimationEvent { player: Handle, animation_type: AnimationType } }
payload! { PlayerArmSwingEvent using from_base: (base: PlayerAnimationEvent) { hand: EquipmentSlot } }

impl PlayerArmSwingEvent {
    pub fn new(player: Handle, hand: EquipmentSlot) -> Self {
        let animation_type = if hand == EquipmentSlot::Hand {
            AnimationType::ArmSwing
        } else {
            AnimationType::OffArmSwing
        };
        Self::from_base(PlayerAnimationEvent::new(player, animation_type), hand)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum DialogValue {
    Text(String),
    Boolean(bool),
    Float(f32),
}

payload! { PlayerCustomClickEvent {
    identifier: Key, common_connection: Handle, tag: Option<String>,
    dialog_response: Option<BTreeMap<String, DialogValue>>,
} }
payload! { PaperPlayerCustomClickEvent: (base: PlayerCustomClickEvent) {} }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailMoveReason {
    MovedIntoUnloadedChunk,
    MovedTooQuickly,
    MovedWrongly,
    ClippedIntoBlock,
}

payload! { PlayerFailMoveEvent {
    player: Handle, fail_reason: FailMoveReason, allowed: bool => set_allowed,
    log_warning: bool => set_log_warning, from: Location, to: Location,
} }
payload! { PlayerItemGroupCooldownEvent {
    player: Handle, cooldown_group: Key, cooldown: Quantity => set_cooldown,
} }
payload! { PlayerItemCooldownEvent: (base: PlayerItemGroupCooldownEvent) { material: Key } }
payload! { PlayerLoomPatternSelectEvent {
    player: Handle, loom_inventory: Handle, pattern_type: Key => set_pattern_type,
} }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenSignCause {
    Place,
    Interact,
    Plugin,
    Unknown,
}

payload! { PlayerOpenSignEvent { player: Handle, sign: BlockSnapshot, side: SignSide, cause: OpenSignCause } }

#[derive(Clone, Debug, PartialEq)]
pub struct MerchantRecipe {
    pub result: ItemStack,
    pub ingredients: Vec<ItemStack>,
    pub uses: Quantity,
    pub max_uses: Quantity,
    pub experience_reward: bool,
    pub villager_experience: Quantity,
    pub price_multiplier: f32,
    pub demand: i32,
    pub special_price: i32,
    pub ignore_discounts: bool,
}

payload! { PlayerPurchaseEvent {
    player: Handle, merchant: Handle, trade: MerchantRecipe => set_trade,
    reward_exp: bool => set_reward_exp, increase_trade_uses: bool => set_increase_trade_uses,
} }

payload! { PlayerServerFullCheckEvent using from_allowed {
    profile: PlayerProfile, kick_message: Component => _, allowed: bool => set_allowed,
} }

impl PlayerServerFullCheckEvent {
    pub fn new(profile: PlayerProfile, kick_message: Component, should_kick: bool) -> Self {
        Self::from_allowed(profile, kick_message, !should_kick)
    }

    pub fn deny(&self, kick_message: Component) {
        self.kick_message.replace(kick_message);
        self.set_allowed(false);
    }
}

payload! { PlayerCommandPreprocessEvent {
    player: Handle => set_player, message: String => _, recipients: BTreeSet<Handle> => set_recipients,
} }

impl PlayerCommandPreprocessEvent {
    pub fn set_message(&self, message: String) -> Result<(), InvalidField> {
        if message.is_empty() {
            return Err(InvalidField {
                field: "command message",
                requirement: "non-empty",
            });
        }
        self.message.replace(message);
        Ok(())
    }
}

payload! { PlayerSignCommandPreprocessEvent: (base: PlayerCommandPreprocessEvent) {
    sign: BlockSnapshot, side: SignSide,
} }

payload! { PlayerStonecutterRecipeSelectEvent {
    player: Handle, stonecutter_inventory: Handle, stonecutting_recipe: Key => set_stonecutting_recipe,
} }
payload! { PlayerToggleEntityAgeLockEvent {
    player: Handle, entity: Handle, item: ItemStack, hand: EquipmentSlot, age_locked: bool,
} }
payload! { PlayerTrackEntityEvent { player: Handle, entity: Handle } }
payload! { PlayerUntrackEntityEvent { player: Handle, entity: Handle } }
payload! { PlayerInventorySlotChangeEvent {
    player: Handle, raw_slot: i32, slot: i32, old_item_stack: ItemStack, new_item_stack: ItemStack,
} defaults { trigger_advancements: bool => set_trigger_advancements = true } }
payload! { PlayerDeepSleepEvent { player: Handle } }
payload! { PlayerStopUsingItemEvent { player: Handle, item: ItemStack, ticks_held_for: Quantity } }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PickSlots {
    target: u8,
    source: Option<u8>,
}

impl PickSlots {
    pub fn new(target: i32, source: i32) -> Result<Self, InvalidField> {
        let mut slots = Self {
            target: 0,
            source: None,
        };
        slots.set_target(target)?;
        slots.set_source(source)?;
        Ok(slots)
    }

    pub fn target(self) -> u8 {
        self.target
    }
    pub fn source(self) -> Option<u8> {
        self.source
    }

    pub fn set_target(&mut self, target: i32) -> Result<(), InvalidField> {
        if !(0..=8).contains(&target) {
            return Err(InvalidField {
                field: "target slot",
                requirement: "in 0..=8",
            });
        }
        self.target = target as u8;
        Ok(())
    }

    pub fn set_source(&mut self, source: i32) -> Result<(), InvalidField> {
        if !(-1..=35).contains(&source) {
            return Err(InvalidField {
                field: "source slot",
                requirement: "in -1..=35",
            });
        }
        self.source = u8::try_from(source).ok();
        Ok(())
    }
}

payload! { PlayerPickItemEvent {
    player: Handle, item: ItemStack, include_data: bool, slots: PickSlots => set_slots,
} }

impl PlayerPickItemEvent {
    pub fn set_target_slot(&self, index: i32) -> Result<(), InvalidField> {
        self.slots.borrow_mut().set_target(index)
    }

    pub fn set_source_slot(&self, index: i32) -> Result<(), InvalidField> {
        self.slots.borrow_mut().set_source(index)
    }
}

payload! { PlayerPickBlockEvent: (base: PlayerPickItemEvent) { block: BlockSnapshot } }
payload! { PlayerPickEntityEvent: (base: PlayerPickItemEvent) { entity: Handle } }
payload! { PlayerNameEntityEvent {
    player: Handle, entity: Handle => set_entity, name: Option<Component> => set_name,
    persistent: bool => set_persistent,
} }
