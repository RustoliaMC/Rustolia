//! Owner-scoped vetoes for input before any associated state changes.
use super::*;
use crate::player_data::RespawnConfig;

/// Proposed contents of both hands after a swap.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlayerHands {
    pub main: Option<Item>,
    pub off: Option<Item>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TeleportCause {
    Command,
    Plugin,
    EnderPearl,
    EndGateway,
    /// Bukkit's explicit teleportAsync cause. This remains a plugin request
    /// even when the caller elects to label it as a pearl or a gateway.
    Api(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameModeCause {
    HardcoreDeath,
    Command,
    Switcher,
    Default,
    Plugin,
}

/// The impact owner captures the source before queuing an effect on its
/// recipient. A retired thrower cannot be replaced by a different login.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EffectCause {
    Nautilus,
    TurtleHelmet,
    Command,
    PotionDrink,
    Milk,
    Totem,
    Food,
    Unknown,
    Conduit,
    Beacon,
    Warden,
    Dolphin {
        uuid: [u8; 16],
        pose: crate::auxiliary::EntityPose,
        health: f32,
    },
    Axolotl {
        uuid: [u8; 16],
        pose: crate::auxiliary::EntityPose,
        health: f32,
    },
    Expiration,
    Arrow {
        id: i32,
        uuid: [u8; 16],
        pose: crate::auxiliary::EntityPose,
        ticks: i32,
        owner: i32,
        shooter: [u8; 16],
        shooter_mob: Option<(crate::auxiliary::EntityPose, f32)>,
        stray: bool,
        bogged: bool,
        parched: bool,
        player: bool,
        ammo: &'static str,
        potion: Option<u32>,
        pickup: u8,
    },
    Attack {
        uuid: [u8; 16],
        kind: &'static str,
        pose: crate::auxiliary::EntityPose,
        health: f32,
    },
    PotionSplash {
        id: i32,
        uuid: [u8; 16],
        pose: crate::auxiliary::EntityPose,
        ticks: i32,
    },
    AreaEffectCloud {
        id: i32,
        uuid: [u8; 16],
        pos: [f64; 3],
        age: i32,
        radius: f32,
        potion: u32,
        custom_effects: bool,
        custom_color: Option<i32>,
        owner: Option<[u8; 16]>,
    },
}

/// PlayerSetSpawnEvent maps a detached reset to PLAYER_RESPAWN.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpawnChangeCause {
    Bed,
    Reset,
    Command,
    Anchor,
}

/// ServerPlayer.getBedResult and the explicit denial case for a listener.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BedEnterResult {
    Ok,
    TooFarAway,
    Obstructed,
    NotPossibleNow,
    NotSafe,
    /// A destroy-on-use bed rule. Straw breaks without a blast.
    Explosion,
    /// Only for PlayerBedFailEnterEvent. The default message is null.
    OtherProblem,
}

/// The outcome of resolving a personal spawn before either Canvas event.
/// Redirecting the player does not change the source seen after placement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RespawnSource {
    World,
    Bed,
    /// A configured respawn block was missing or obstructed.
    Missing,
    Anchor,
}

/// Crystal ID, UUID, exact explosion coordinates and base visibility.
pub type CrystalSource = (i32, [u8; 16], [f64; 3], bool);

/// A command selector can resolve non-living actors as well as players and mobs.
/// Store their identity and position before scheduling the victim's callback.
pub type CommandDamageActor = (i32, [u8; 16], &'static str, [f64; 3]);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CommandDamageSource {
    pub direct: Option<CommandDamageActor>,
    pub cause: Option<CommandDamageActor>,
    pub at: Option<[f64; 3]>,
}

/// The explosion outlives the primed Creeper on remote player connections.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CreeperSource {
    pub id: i32,
    pub uuid: [u8; 16],
    pub pose: crate::auxiliary::EntityPose,
    pub health: f32,
    pub powered: bool,
    pub radius: f32,
}

/// Falling entity ID, UUID, landing pose, block state ID and age at impact.
pub type FallingSource = (i32, [u8; 16], crate::auxiliary::EntityPose, u32, i32);

/// Firework at launch, impact, or explosion, before removal.
#[derive(Clone, Debug, PartialEq)]
pub struct FireworkSource {
    pub villager: Option<(i32, crate::play::HitMob)>,
    pub attached: bool,
    pub shooter_uuid: [u8; 16],
    pub id: i32,
    pub uuid: [u8; 16],
    pub pose: crate::auxiliary::EntityPose,
    pub item: Item,
    pub lifetime: i32,
    pub age: i32,
}

/// Death proposal after fatal damage, while the player's inventory is still
/// intact. Retaining inventory or levels does not remove the proposed drops.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerDeath {
    pub cause: &'static str,
    pub command: Option<CommandDamageSource>,
    /// Login entity ID of the player credited with the fatal attack.
    pub attacker: Option<i32>,
    /// Player remembered by the native damage tracker, even if the final
    /// damage source (such as a fall) has no causing entity.
    pub credited_player: Option<[u8; 16]>,
    /// Charged anchor position and state ID captured before removal.
    pub anchor: Option<([i32; 3], u32)>,
    pub falling: Option<FallingSource>,
    pub crystal: Option<CrystalSource>,
    pub creeper: Option<CreeperSource>,
    pub tnt: Option<crate::play::TntSource>,
    pub firework: Option<FireworkSource>,
    pub fireball: Option<crate::play::FireballHit>,
    pub wind: Option<crate::play::WindContact>,
    pub fangs: Option<(i32, [u8; 16], crate::auxiliary::EntityPose)>,
    pub spit: Option<(i32, [u8; 16], crate::auxiliary::EntityPose)>,
    pub arrow: Option<crate::play::ArrowSource>,
    pub lightning: Option<crate::play::LightningSource>,
    pub bee: Option<(i32, crate::play::HitMob)>,
    pub revive_health: f32,
    pub keep_inventory: bool,
    pub drops: Vec<Item>,
    pub items_to_keep: Vec<Item>,
    pub keep_level: bool,
    pub drop_experience: bool,
    pub dropped_exp: i32,
    pub new_level: i32,
    pub new_total_exp: i32,
    pub new_exp: i32,
    pub show_death_messages: bool,
    pub message: String,
    pub message_component: Option<crate::nbt::Tag>,
    pub screen_override: Option<String>,
}

/// An optional override to a proposed health or consumption event.
#[derive(Clone, Debug, PartialEq)]
pub enum LifeChange {
    /// Explicit approval of a pre-cancelled, empty-hand resurrection.
    Resurrect,
    Landing(f64),
    /// A pre-mitigation edit from native controls.
    Damage {
        base: f32,
        damage: f32,
        blocking: f32,
    },
    /// The listener has already applied all Bukkit damage modifiers.
    FinalDamage(crate::armor::DamageOutcome),
    /// Only consulted when an existing effect would be updated.
    EffectOverride(bool),
    RecipeClick {
        recipe: String,
        make_all: bool,
    },
    RecipeNotification(bool),
    /// PlayerItemCooldownEvent replaces the duration in ticks.
    ItemCooldown(i32),
    /// A free crossbow load still charges the weapon with intangible copies.
    LoadCrossbow { consume: bool },
    /// Motion, projectile properties and consumption after both launch events.
    Launch {
        edit: crate::play::LaunchEdit,
        consume: bool,
    },
    WindAttack {
        reset: bool,
        deflect: bool,
    },
    RocketBoost(bool),
    FireballCombust(f32),
    ArrowCount(i32),
    ShieldCooldown(i32),
    Heal(f64),
    Food(i32),
    /// A signed PlayerItemDamageEvent override after Unbreaking.
    ItemDamage(i32),
    Exhaust(f32),
    /// An explicit post-use stack. None clears that hand.
    Replace(Option<Item>),
    /// A changed input from PlayerItemConsumeEvent.setItem. An optional
    /// explicit replacement overrides the result after the input is used.
    Consume {
        item: Option<Item>,
        replacement: Option<Option<Item>>,
    },
}

#[derive(Clone, Debug, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "Preserve the public variant payloads and match patterns"
)]
pub enum PlayerControl {
    Land {
        pos: [i32; 3],
        distance: f64,
    },
    /// Network NBT preserves translation keys, styles and component children.
    Kick {
        reason: Vec<u8>,
        cause: String,
    },
    PluginPayload {
        channel: String,
        data: Vec<u8>,
    },
    CookieResponse {
        key: String,
        data: Option<Vec<u8>>,
    },
    ResourcePackStatus {
        uuid: [u8; 16],
        status: u8,
        previous: Option<u8>,
    },
    /// Paper checks this after eligibility and before EntityPotionEffectEvent.
    ElderGuardian {
        id: i32,
        mob: crate::play::HitMob,
    },
    /// Command text includes the initial slash, as in Bukkit.
    Command(String),
    /// Canonical recipe keys. Click redirects are resolved by the open menu.
    RecipeClick {
        recipe: String,
        make_all: bool,
    },
    DiscoverRecipe {
        recipe: String,
        notify: bool,
    },
    /// Vetoes opening a vanilla container.
    InventoryOpen {
        id: u64,
        title: String,
    },
    /// Observes a closed vanilla container.
    InventoryClose {
        id: u64,
        title: String,
    },
    /// Vetoes a click before its slot or cursor changes are committed.
    InventoryClick {
        id: u64,
        slot: i32,
        button: u8,
        mode: u8,
        clicked: Option<Item>,
        cursor: Option<Item>,
    },
    /// Observes a committed player slot. Suppression affects advancement checks only.
    InventorySlotChange {
        slot: i32,
        index: usize,
        old: Option<Item>,
        new: Option<Item>,
    },
    /// PlayerBundleItemSelectEvent observes the previous contents
    /// before the menu toggles the selected index.
    BundleSelect {
        slot: i32,
        kind: &'static str,
        slots: usize,
        top: Vec<Option<Item>>,
        inventory: Box<crate::menu::Inventory>,
        cursor: Option<Item>,
        selected: usize,
        previous: i32,
        index: i32,
    },
    /// Notification only, just before applying a recipe book tab change.
    RecipeSettings {
        kind: u8,
        open: bool,
        filter: bool,
    },
    /// After the chunk residency check, before looking up a real sign.
    /// Veto leaves the editor reservation and client display untouched.
    UncheckedSignChange {
        pos: [i32; 3],
        front: bool,
        lines: [String; 4],
    },
    /// Raw seven-bit forward/back/left/right/jump/shift/sprint state.
    /// Notification only. ToggleSneak can veto the shift state separately.
    Input(u8),
    ToggleSneak(bool),
    ToggleSprint(bool),
    ToggleGlide(bool),
    ToggleFlight(bool),
    SwapHands(PlayerHands),
    /// PlayerSwapWithEquipmentSlotEvent receives copies of the two
    /// pre-swap stacks. Armor slots use inventory indices 36 through 39.
    SwapEquipment {
        hand: Item,
        armor_slot: usize,
        equipped: Option<Item>,
    },
    /// A missing hand pre-cancels EntityResurrectEvent. A listener may
    /// still restore the player with the standard totem effects.
    Resurrect {
        hand: Option<u32>,
    },
    /// EntityEffectTickEvent guards an instant dose or periodic action.
    EffectTick {
        kind: crate::effects::Kind,
        amplifier: u8,
    },
    /// One EntityPotionEffectEvent per affected type before mutation.
    /// The old effect includes its suspended layers.
    EffectChange {
        cause: EffectCause,
        kind: crate::effects::Kind,
        old: Option<crate::effects::Instance>,
        new: Option<crate::effects::Details>,
        source: Option<i32>,
        clear_all: bool,
        will_override: bool,
    },
    /// Inside-block runs first, including during a portal cooldown.
    PortalInside([i32; 3]),
    PortalEnter([i32; 3]),
    EndPortalInside([i32; 3]),
    EndPortalEnter([i32; 3]),
    GatewayInside([i32; 3]),
    GatewayEnter([i32; 3]),
    ViewEndCredits {
        show: bool,
    },
    /// Canvas portal events carry worlds, not the eventual exit location.
    PortalTransfer {
        from: BuiltinDimension,
        to: BuiltinDimension,
        mounted: Arc<[BuiltinDimension]>,
    },
    PostPortalTransfer {
        from: BuiltinDimension,
        to: BuiltinDimension,
        mounted: Arc<[BuiltinDimension]>,
    },
    EndPortalTransfer {
        from: BuiltinDimension,
        to: BuiltinDimension,
        mounted: Arc<[BuiltinDimension]>,
    },
    PostEndPortalTransfer {
        from: BuiltinDimension,
        to: BuiltinDimension,
        mounted: Arc<[BuiltinDimension]>,
    },
    /// UseCooldown is read from the original stack, even on the final use.
    ItemCooldown {
        item: String,
        group: Option<String>,
        ticks: i32,
    },
    FireballCombust(crate::play::FireballHit),
    ArrowCombust(crate::play::ArrowSource),
    FireAspectCombust {
        attacker: i32,
        seconds: f32,
    },
    Spectate {
        previous: i32,
        next: Option<i32>,
        previous_mob: Option<crate::play::HitMob>,
        next_mob: Option<crate::play::HitMob>,
    },
    SpinAttack {
        id: i32,
        mob: Option<crate::play::HitMob>,
    },
    SmashAttack {
        id: i32,
        mob: Option<crate::play::HitMob>,
        weapon: Item,
        original: bool,
    },
    TridentLaunch {
        shot: crate::play::ArrowSource,
    },
    Riptide {
        item: Item,
        velocity: [f64; 3],
    },
    ReadyArrow {
        bow: Item,
        projectile: Item,
    },
    LoadCrossbow {
        crossbow: Item,
        off_hand: bool,
    },
    Bow {
        id: i32,
        uuid: [u8; 16],
        pose: crate::auxiliary::EntityPose,
        hand: u8,
        bow: Item,
        projectile: Item,
        force: f32,
        consume: bool,
        creative_only: bool,
    },
    ArrowCount {
        old: i32,
        new: i32,
        reset: bool,
    },
    LightningCombust(crate::play::LightningSource),
    RocketLaunch {
        id: i32,
        uuid: [u8; 16],
        pose: crate::auxiliary::EntityPose,
        item: Item,
        off_hand: bool,
        lifetime: i32,
    },
    RocketBoost {
        id: i32,
        uuid: [u8; 16],
        pose: crate::auxiliary::EntityPose,
        item: Item,
        off_hand: bool,
        lifetime: i32,
    },
    RocketExplode {
        id: i32,
        uuid: [u8; 16],
        pose: crate::auxiliary::EntityPose,
        item: Item,
        lifetime: i32,
        age: i32,
    },
    /// The delayed projectile and the full hand stack before use.
    Launch {
        projectile: i32,
        uuid: [u8; 16],
        pose: crate::auxiliary::EntityPose,
        item: Item,
    },
    /// A redirectable charge. Pre-attack cancellation aborts both the
    /// cooldown reset and the non-living damage event.
    WindAttack {
        shot: crate::play::WindContact,
        fireball: Option<crate::play::FireballHit>,
        cooled: f32,
        magic: f32,
    },
    /// One legal primary melee contact. The actor's cooled strength uses
    /// integer ticks, while attempted damage samples the half tick.
    Attack {
        target: i32,
        cooled: f32,
    },
    Damage {
        cause: &'static str,
        command: Option<CommandDamageSource>,
        /// Login entity ID for melee or the player who shattered the crystal.
        attacker: Option<i32>,
        /// Ender pearl event damager, separate from the damage source.
        pearl: Option<(i32, [u8; 16])>,
        falling: Option<FallingSource>,
        crystal: Option<CrystalSource>,
        creeper: Option<CreeperSource>,
        tnt: Option<crate::play::TntSource>,
        firework: Option<FireworkSource>,
        fireball: Option<crate::play::FireballHit>,
        wind: Option<crate::play::WindContact>,
        fangs: Option<(i32, [u8; 16], crate::auxiliary::EntityPose)>,
        spit: Option<(i32, [u8; 16], crate::auxiliary::EntityPose)>,
        arrow: Option<crate::play::ArrowSource>,
        lightning: Option<crate::play::LightningSource>,
        bee: Option<(i32, crate::play::HitMob)>,
        /// Detached explosion source, with no player or entity damager.
        anchor: Option<([i32; 3], u32)>,
        /// Damage already includes the attacker's configured multiplier.
        critical: bool,
        /// True for secondary victims only.
        sweep: bool,
        amount: f32,
        reduction: f32,
        mitigation: crate::armor::Mitigation,
        /// Negative blocked damage after the invulnerability reduction.
        blocking: f32,
        /// Applicable block damage functions in component order for BASE edits.
        block_reductions: Vec<[f32; 2]>,
    },
    /// A disable veto keeps the shield raised. A cooldown veto still
    /// lowers the shield and reports the remaining cooldown (zero).
    ShieldDisable {
        attacker: i32,
        item: String,
        group: Option<String>,
        warden: Option<crate::play::HitMob>,
        cooldown: i32,
    },
    Death(Box<PlayerDeath>),
    /// BED and COMMAND proposals run on the player's owner. A detached
    /// reset runs on the old point's owner with a null new Bukkit location.
    SetSpawn {
        point: RespawnConfig,
        cause: SpawnChangeCause,
        notify: bool,
    },
    /// Head position. The daylight rule is independent of reach and obstruction.
    BedEnter {
        pos: [i32; 3],
        result: BedEnterResult,
        dark: bool,
    },
    BedFail {
        pos: [i32; 3],
        result: BedEnterResult,
        dark: bool,
    },
    BedLeave {
        pos: [i32; 3],
    },
    /// At tick 100, before this sleeper can count toward skipping the night.
    DeepSleep,
    /// Non-cancellable Canvas death or End respawn. Runs on the proposed spawn
    /// region while the player is detached. Only the location is mutable.
    Respawn {
        dimension: BuiltinDimension,
        spawn: PlayerLocation,
        source: RespawnSource,
        alive: bool,
    },
    /// Destination owner, after placement. Canvas passes the original
    /// spawn here even when the pre-event redirected the player.
    PostRespawn {
        dimension: BuiltinDimension,
        spawn: PlayerLocation,
        source: RespawnSource,
        alive: bool,
    },
    Heal {
        reason: &'static str,
        amount: f32,
        fast: bool,
    },
    Exhaust {
        amount: f32,
        reason: &'static str,
    },
    Food {
        level: i32,
        item: Option<Item>,
    },
    LeftClickBlock {
        pos: [i32; 3],
        face: usize,
        sneaking: bool,
        item: Option<Item>,
    },
    LeftClickAir {
        offhand: bool,
        sneaking: bool,
        item: Option<Item>,
    },
    RightClickAir {
        offhand: bool,
        item: Item,
    },
    EmptyRightClickAir {
        offhand: bool,
    },
    InteractEntity {
        entity: [u8; 16],
        kind: String,
        offhand: bool,
        sneaking: bool,
    },
    StopUsingItem {
        item: Item,
        elapsed: i32,
    },
    EditBook {
        slot: u8,
        books: Box<[Item; 2]>,
    },
    Consume {
        offhand: bool,
        item: Item,
    },
    /// A prepared player drop after hand removal or container exchange.
    DropItem(Box<crate::drops::GroundItem>),
    EntityDropItem(Box<crate::drops::GroundItem>),
    /// The whole stack before pickup and the number that would stay behind.
    PickupItem {
        item: Box<crate::drops::GroundItem>,
        remaining: u8,
    },
    /// Runs on the picking player's region before taking an orb.
    PickupExperience {
        orb: Box<crate::experience::Orb>,
        cooldown: i32,
    },
    /// The candidate equipped stack before repair. Cost is recalculated
    /// after any repair amount override.
    Mend {
        orb: Box<crate::experience::Orb>,
        slot: usize,
        item: Item,
        repair: i32,
        cost: i32,
    },
    /// Slot in player inventory order. Damage is the remaining wear after
    /// Unbreaking. Original is the amount before the enchantment roll.
    ItemDamage {
        slot: usize,
        item: Item,
        damage: i32,
        original: i32,
    },
    /// Notification only. The broken stack is still equipped at max damage.
    ItemBreak {
        slot: usize,
        item: Item,
    },
    /// The points left after Mending. The orb has already been claimed.
    ExperienceChange {
        orb: Box<crate::experience::Orb>,
        amount: i32,
    },
    /// Non-cancellable end-of-tick notification, independent of XP source.
    LevelChanged {
        old: i32,
        new: i32,
    },
    Move {
        from: PlayerLocation,
        to: PlayerLocation,
    },
    /// An absolute network-listener correction in the player's current world.
    CorrectionTeleport {
        from: PlayerLocation,
        to: PlayerLocation,
    },
    /// Canvas publishes this notification on the destination owner.
    PostTeleport {
        from: PlayerLocation,
        to: PlayerLocation,
        origin: BuiltinDimension,
        cause: TeleportCause,
    },
    WorldTeleport {
        from: PlayerLocation,
        to: PlayerLocation,
        destination: BuiltinDimension,
        cause: TeleportCause,
    },
    Teleport {
        from: PlayerLocation,
        to: PlayerLocation,
        cause: TeleportCause,
    },
    HeldSlot {
        from: u8,
        to: u8,
    },
    GameMode {
        from: GameMode,
        to: GameMode,
        cause: GameModeCause,
    },
}

#[derive(Default, Clone, Debug, PartialEq)]
pub struct ControlReply {
    pub kick_reason: Option<Vec<u8>>,
    /// A veto of the cooldown reset alone leaves the attack in progress.
    pub keep_attack_charge: bool,
    pub cancelled: bool,
    /// Explicit PlayerBedEnterEvent ALLOW overrides the native result.
    pub allow_bed: bool,
    /// A non-default EntityAttemptSmashAttackEvent result.
    pub smash_attack: Option<bool>,
    /// PlayerBedFailEnterEvent override. Some(None) clears the overlay.
    pub bed_message: Option<Option<crate::nbt::Tag>>,
    /// PlayerBedFailEnterEvent.getWillExplode, including destroy-on-use straw.
    pub bed_explode: Option<bool>,
    /// A replacement personal point and override for the standard message.
    pub spawn: Option<RespawnConfig>,
    pub spawn_notify: Option<bool>,
    /// Optional replacement including the slash. Only used for commands.
    pub command: Option<String>,
    /// Replacement for the complete proposed swap, including empty hands.
    pub hands: Option<PlayerHands>,
    /// An override for a move, teleport or respawn. Synchronous corrections
    /// can supply a destination even when cancelled.
    pub destination: Option<PlayerLocation>,
    /// The original PlayerMoveEvent from object after listener mutations.
    pub move_rollback: Option<(Option<BuiltinDimension>, PlayerLocation)>,
    /// A mounted dimension to use for the pre-respawn destination.
    pub respawn_dimension: Option<BuiltinDimension>,
    /// Only a pre-transfer or movement listener may replace the requested world.
    pub portal_destination: Option<BuiltinDimension>,
    pub show_credits: Option<bool>,
    pub life: Option<LifeChange>,
    pub food_saturation: Option<f32>,
    /// Styled replacement for the player death broadcast and default screen.
    pub death_component: Option<crate::nbt::Tag>,
    pub death_screen_component: Option<crate::nbt::Tag>,
    /// A cancelled death uses only the revive health from this proposal.
    pub death: Option<Box<PlayerDeath>>,
    /// Pickup cooldown, repair amount for Mend, or credited points.
    pub experience: Option<i32>,
    /// Value and count of the orb at the end of the callback.
    pub orb_reward: Option<(i32, i32)>,
    /// The callback's item edit, including an explicitly emptied stack.
    pub mend_item: Option<Option<Item>>,

    /// An explicitly replaced item on a player throw or pickup.
    pub ground_item: Option<Item>,
    pub ground_pickup: crate::drops::PickupEdits,
    /// Collection animation for a pickup attempt.
    pub fly_at_player: Option<bool>,
    pub menu_edits: crate::menu::EventMenuEdits,
    pub messages: Vec<String>,
}

pub type PlayerControls = Arc<dyn Fn(i32, PlayerControl) -> ControlReply + Send + Sync>;

impl Session<'_> {
    pub(super) fn set_spawn(
        &mut self,
        current: &mut Option<RespawnConfig>,
        proposed: Option<RespawnConfig>,
    ) -> io::Result<()> {
        let cause = if proposed.is_none() {
            SpawnChangeCause::Reset
        } else {
            SpawnChangeCause::Bed
        };
        self.change_spawn(current, proposed, cause).map(|_| ())
    }

    pub(super) fn set_anchor_spawn(
        &mut self,
        current: &mut Option<RespawnConfig>,
        pos: [i32; 3],
    ) -> io::Result<bool> {
        let dimension = self.world.dimension_key();
        // RespawnConfig.isSamePosition ignores rotation and the forced bit.
        if current
            .as_ref()
            .is_some_and(|old| old.dimension == dimension && old.pos == pos)
        {
            return Ok(false);
        }
        self.change_spawn(
            current,
            Some(RespawnConfig {
                dimension: dimension.into(),
                pos,
                rotation: [0.; 2],
                forced: false,
            }),
            SpawnChangeCause::Anchor,
        )
    }

    fn change_spawn(
        &mut self,
        current: &mut Option<RespawnConfig>,
        proposed: Option<RespawnConfig>,
        cause: SpawnChangeCause,
    ) -> io::Result<bool> {
        let Some(point) = proposed.as_ref().or(current.as_ref()) else {
            return Ok(false);
        };
        let Some(origin) = self.resolve_world(&point.dimension) else {
            return Ok(false);
        };
        let origin_key = origin.dimension_key().to_owned();
        let origin_range = origin.build_range();
        let mounted: Vec<_> = self
            .worlds
            .into_iter()
            .flat_map(dimensions::Worlds::active_levels)
            .map(|level| level.world.clone())
            .collect();
        let reset = proposed.is_none();
        let notify = !reset
            && current
                .as_ref()
                .is_none_or(|old| old.dimension != point.dimension || old.pos != point.pos);
        let id = self.slot.id;
        let [x, _, z] = point.pos;
        let action = PlayerControl::SetSpawn {
            point: point.clone(),
            cause,
            notify,
        };
        let controls = self.controls.cloned();
        let commit = self.slot.spawnpoint_writer();
        let callback = move || {
            let reply =
                controls.map_or_else(ControlReply::default, |provider| provider(id, action));
            let accepted = !reply.cancelled
                && reply.spawn.as_ref().is_none_or(|target| {
                    let range = if target.dimension == origin_key {
                        Some(origin_range.clone())
                    } else {
                        mounted.iter().find_map(|world| {
                            (world.mount.is_active() && world.matches_dimension_key(&target.dimension))
                                .then(|| world.build_range())
                        })
                    };
                    range.is_some_and(|range| range.contains(&target.pos[1]))
                        && allowed(target.pos.map(f64::from))
                        && (-180.0..=180.0).contains(&target.rotation[0])
                        && (-90.0..=90.0).contains(&target.rotation[1])
                });
            // A null event location keeps the original proposal, including a reset.
            let accepted = accepted.then(|| {
                let point = reply.spawn.or(proposed);
                commit(point.clone());
                point
            });
            (
                accepted,
                reply.spawn_notify.unwrap_or(notify),
                reply.messages,
            )
        };
        let (accepted, notify, messages) = if self.controls.is_none() {
            callback()
        } else if reset {
            Slot::on_region(&origin.live, ChunkPos::new(x >> 4, z >> 4), callback)?
        } else {
            self.slot.on_owner(&self.world.live, callback)?
        };
        for text in &messages {
            self.message(text)?;
        }
        let Some(point) = accepted else {
            return Ok(false);
        };
        *current = point;
        if current.is_some() && notify {
            self.spawn_notification()?;
        }
        Ok(true)
    }

    pub(super) fn spawn_notification(&mut self) -> io::Result<()> {
        use crate::nbt::Tag;
        self.system_message(Tag::Compound(
            [("translate", Tag::String("block.minecraft.set_spawn".into()))]
                .into_iter()
                .collect(),
        ))
    }

    pub(super) fn respawn_target(
        &self,
        destination: &World,
        original: Pose,
        source: RespawnSource,
        alive: bool,
    ) -> io::Result<(BuiltinDimension, Pose)> {
        let dimension = destination.dimension();
        let Some(provider) = self.controls.cloned() else {
            return Ok((dimension, original));
        };
        let id = self.slot.id;
        let reply = Slot::on_region(&destination.live, original.chunk(), move || {
            provider(
                id,
                PlayerControl::Respawn {
                    dimension,
                    spawn: original.into(),
                    source,
                    alive,
                },
            )
        })?;
        // The event has no cancellation contract. A malformed or unsupported
        // plugin location cannot replace an already valid spawn.
        let target_dimension = reply.respawn_dimension.unwrap_or(dimension);
        if target_dimension != dimension && self.resolve_world(target_dimension.id()).is_none() {
            return Ok((dimension, original));
        }
        match reply.destination {
            Some(target) if target.valid() => Ok((
                target_dimension,
                Pose {
                    pos: target.pos,
                    rotation: target.rotation,
                    grounded: false,
                },
            )),
            None => Ok((target_dimension, original)),
            Some(_) => Ok((dimension, original)),
        }
    }

    pub(super) fn allow_player_action(&self, action: PlayerAction) -> io::Result<bool> {
        let Some(handler) = self.world.player_action_events.clone() else {
            return Ok(true);
        };
        let actor = self.slot.actor();
        self.slot
            .on_owner(&self.world.live, move || handler(actor, action))
    }

    pub(super) fn allow_entity_interaction(
        &mut self,
        target: i32,
        (entity, kind): ([u8; 16], &str),
        offhand: bool,
        sneaking: bool,
        hit: [f64; 3],
    ) -> io::Result<bool> {
        // Canvas dispatches the precise subtype on PlayerInteractEntityEvent's
        // handler list before performing the interaction.
        if !self.allow_player_action(PlayerAction::InteractAtEntity {
            target,
            offhand,
            hit,
        })? {
            return Ok(false);
        }
        let reply = self.control(PlayerControl::InteractEntity {
            entity,
            kind: kind.into(),
            offhand,
            sneaking,
        })?;
        Ok(!reply.cancelled)
    }

    pub(super) fn control(&mut self, action: PlayerControl) -> io::Result<ControlReply> {
        let provider = self.controls.cloned();
        let selection = match &action {
            PlayerControl::HeldSlot { to, .. } if self.player_details => Some(usize::from(*to)),
            _ => None,
        };
        if provider.is_none() && selection.is_none() {
            return Ok(ControlReply::default());
        }
        let id = self.slot.id;
        let players = self.slot.roster.entities();
        let result = self
            .slot
            .on_owner(&self.world.live, move || {
                let result =
                    provider.map_or_else(ControlReply::default, |provider| provider(id, action));
                if let Some(selected) = selection.filter(|_| !result.cancelled) {
                    players.accept_client_selection(id, selected);
                }
                result
            })?;
        for text in &result.messages {
            self.message(text)?;
        }
        Ok(result)
    }
}

impl Player {
    pub(super) fn correction_teleport(
        &mut self,
        session: &mut Session<'_>,
        to: PlayerLocation,
    ) -> io::Result<()> {
        let from: PlayerLocation = self.pose.into();
        let target = if from.pos.map(f64::to_bits) == to.pos.map(f64::to_bits)
            && from.rotation.map(f32::to_bits) == to.rotation.map(f32::to_bits)
        {
            to
        } else {
            let reply = session.control(PlayerControl::CorrectionTeleport { from, to })?;
            reply
                .destination
                .filter(|target| target.valid())
                .unwrap_or(if reply.cancelled { from } else { to })
        };
        self.velocity = [0.; 3];
        self.pose.rotation = [target.rotation[0], target.rotation[1].clamp(-90., 90.)];
        self.begin_teleport(target.pos);
        session
            .conn
            .send(73, &position_packet(self.teleport, self.pose))
    }

    /// PlayerLaunchProjectileEvent precedes the actual spawn attempt. Both
    /// vetoes retain the stack. An approved launch may skip consumption.
    pub(super) fn call_launch(
        &self,
        session: &mut Session<'_>,
        shot: &mut crate::thrown::Thrown,
        original: Item,
    ) -> io::Result<Option<bool>> {
        if session.controls.is_none() {
            return Ok(Some(true));
        }
        let mut display = original.clone();
        display.count = 1;
        if shot.owner != session.slot.id
            || shot.item != display
            || shot.pose.chunk() != self.pose.chunk()
        {
            return Ok(None);
        }
        if session.player_details {
            session.slot.refresh_details(self.details());
        }
        let reply = session.control(PlayerControl::Launch {
            projectile: shot.id,
            uuid: shot.uuid,
            pose: shot.pose,
            item: original,
        })?;
        if reply.cancelled {
            return Ok(None);
        }
        match reply.life {
            Some(LifeChange::Launch { edit, consume }) if shot.apply_launch(edit) => {
                Ok(Some(consume))
            }
            None => Ok(Some(true)),
            _ => Ok(None),
        }
    }

    /// Canvas's teleportAsync path validates the destination again after
    /// EntityTeleportAsyncEvent, before starting the owner transfer.
    /// Only an accepted teleport should run the pearl's completion effects.
    pub(super) fn controlled_teleport(
        &mut self,
        session: &mut Session<'_>,
        to: PlayerLocation,
        cause: TeleportCause,
    ) -> io::Result<bool> {
        let key = session.world.dimension_key();
        self.controlled_teleport_to_key(session, key, to, cause)
    }

    pub(super) fn controlled_teleport_to(
        &mut self,
        session: &mut Session<'_>,
        dimension: BuiltinDimension,
        to: PlayerLocation,
        cause: TeleportCause,
    ) -> io::Result<bool> {
        self.controlled_teleport_to_key(session, dimension.id(), to, cause)
    }

    pub(super) fn controlled_teleport_to_key(
        &mut self,
        session: &mut Session<'_>,
        key: &str,
        to: PlayerLocation,
        cause: TeleportCause,
    ) -> io::Result<bool> {
        let from = self.pose.into();
        let current = session.world.dimension();
        let Some(destination) = session.resolve_world(key).filter(|_| to.valid()) else {
            return Ok(false);
        };
        let same_world = std::ptr::eq(destination, session.world);
        let reply = session.control(if same_world {
            PlayerControl::Teleport { from, to, cause }
        } else {
            PlayerControl::WorldTeleport {
                from,
                to,
                cause,
                destination: destination.dimension(),
            }
        })?;
        let target = reply.destination.unwrap_or(to);
        if reply.cancelled || !target.valid() {
            return Ok(false);
        }
        let destination = if let Some(edited) = reply.portal_destination {
            let Some(world) = session.resolve_world(edited.id()) else {
                return Ok(false);
            };
            world
        } else {
            destination
        };
        // ThrownEnderpearl passes null velocity to teleportAsync, retaining
        // the player's server motion, including across dimensions.
        let velocity = if cause == TeleportCause::EnderPearl {
            self.attack.known_movement()
        } else {
            [0.; 3]
        };
        if std::ptr::eq(destination, session.world) {
            let placed = self.place_teleport_with_motion(session, target, velocity)?;
            if placed && !matches!(cause, TeleportCause::EnderPearl | TeleportCause::Api(_)) {
                self.post_teleport(session, current, from, target, cause)?;
            }
            return Ok(placed);
        }
        let unmounted = cause == TeleportCause::EnderPearl
            && self
                .life
                .dismount_correction
                .is_some_and(|(id, _)| id == self.teleport);
        if self.dead() || (self.waiting && !unmounted) || self.ride.is_some() {
            return Ok(false);
        }
        self.leave_bed(session, beds::Wake::Teleport)?;
        self.cancel_use(session)?;
        self.close_for_transfer(session)?;
        session.world.save_chunks()?;
        let detached = session.slot.detach_for_respawn(&session.world.live)?;
        let pose = Pose {
            pos: target.pos,
            rotation: target.rotation,
            ..self.pose
        };
        self.complete_travel(
            session,
            detached,
            destination,
            pose,
            velocity,
            |player, session| {
                // The pearl callback still needs to apply damage and sound.
                if !matches!(cause, TeleportCause::EnderPearl | TeleportCause::Api(_)) {
                    player.post_teleport(session, current, from, target, cause)?;
                }
                Ok(())
            },
        )
    }

    pub(super) fn post_teleport(
        &self,
        session: &mut Session<'_>,
        origin: BuiltinDimension,
        mut from: PlayerLocation,
        to: PlayerLocation,
        cause: TeleportCause,
    ) -> io::Result<()> {
        if session.controls.is_none() {
            return Ok(());
        }
        // Canvas builds the origin from the old coordinates and the
        // rotation after teleportComplete. The player getter already
        // includes any gateway exit adjustment performed by that callback.
        from.rotation = self.pose.rotation;
        session.recenter(self.pose.chunk())?;
        session.publish(self);
        session.control(PlayerControl::PostTeleport {
            from,
            to,
            origin,
            cause,
        })?;
        Ok(())
    }

    pub(super) fn place_teleport_with_motion(
        &mut self,
        session: &mut Session<'_>,
        target: PlayerLocation,
        velocity: [f64; 3],
    ) -> io::Result<bool> {
        if !target.valid() || !velocity.into_iter().all(f64::is_finite) {
            return Ok(false);
        }
        let destination = Pose {
            pos: target.pos,
            rotation: target.rotation,
            ..self.pose
        };
        let transfer = self.needs_transfer(session, destination)?;
        self.leave_bed(session, beds::Wake::Teleport)?;
        if transfer {
            self.cancel_use(session)?;
            self.close_for_transfer(session)?;
            if session.transfer_screen {
                let mut fields = spawn_info(self, session.world, session.registry)?;
                fields.push(3); // ClientboundRespawnPacket.KEEP_ALL_DATA
                session.conn.send(84, &fields)?;
            }
        }
        self.pose.rotation = target.rotation;
        self.begin_teleport(target.pos);
        if self.life.dismount_correction.is_some() && !transfer {
            self.life.dismount_correction = Some((self.teleport, velocity));
        } else {
            session.conn.send(
                73,
                &position_with_motion(self.teleport, self.pose, velocity),
            )?;
        }
        if transfer {
            let ticking = session.transfer_tick_state(destination.chunk())?;
            if session.transfer_screen {
                self.refresh_after_transfer(session, ticking, velocity)?;
            }
        }
        Ok(true)
    }

    fn needs_transfer(&self, session: &Session<'_>, destination: Pose) -> io::Result<bool> {
        use crate::physics::EPSILON;
        let access = session.world.access();
        let body = self.geometry().body(destination.pos);
        session.slot.on_owner(&session.world.live, move || {
            if !access.scheduler().owns_teleport_area(destination.chunk()) {
                return true;
            }
            // TELEPORT_FLAG_LOAD_CHUNK also requires the padded collision
            // bounds in ServerLevel.areChunksLoadedForMove to be resident.
            let min = body.min.map(|c| ((c - EPSILON).floor() as i32 - 3) >> 4);
            let max = body.max.map(|c| ((c + EPSILON).floor() as i32 + 3) >> 4);
            (min[0]..=max[0]).any(|x| {
                (min[2]..=max[2]).any(|z| access.owned_chunk(ChunkPos::new(x, z)).is_none())
            })
        })
    }

    /// ServerPlayer.refresh(false) supersedes the placement teleport. Only
    /// the final ID unlocks movement. Same-world transfers never restart
    /// the death/dimension-change client-load timer.
    fn refresh_after_transfer(
        &mut self,
        session: &mut Session<'_>,
        ticking: (TickRate, bool),
        velocity: [f64; 3],
    ) -> io::Result<()> {
        session.conn.send(65, &self.abilities.packet())?;
        self.begin_teleport(self.pose.pos);
        session.conn.send(
            73,
            &position_with_motion(self.teleport, self.pose, velocity),
        )?;
        command::send_level(
            session.conn,
            session.slot.id,
            session.slot.operator_level().unwrap_or(4),
        )?;
        session.send_level_info_with(ticking)?;
        self.sync_contents(session)?;
        self.refresh_self_data(session)?;
        session.conn.send(107, &[self.selected as u8])?;
        session.send_rules_after_respawn()?;
        session
            .conn
            .send(crate::experience::SET_EXPERIENCE, &self.experience.packet())?;
        // Modifiers were already sent in the combined attribute snapshot.
        for effect in self.life.effects.iter() {
            session.conn.send(
                crate::effects::UPDATE_MOB_EFFECT,
                &effect.packet(session.slot.id, session.registry, false)?,
            )?;
        }
        self.life.sent = None;
        self.sync_health(session)
    }

    /// Movement thresholds are cumulative from the last event, while the
    /// player getter keeps exposing the immediately preceding accepted pose.
    pub(super) fn redirect_move(
        &mut self,
        session: &mut Session<'_>,
        old: Pose,
    ) -> io::Result<bool> {
        if !self.waiting
            && old.grounded
            && !self.pose.grounded
            && self.pose.pos[1] > old.pos[1]
            && self.ride.is_none()
            && !self.abilities.flying
            && self.abilities.mode != GameMode::Spectator
            && !session.allow_player_action(PlayerAction::Jump {
                from: old.into(),
                to: self.pose.into(),
            })?
        {
            self.pose = old;
            self.begin_teleport(old.pos);
            session
                .conn
                .send(73, &position_packet(self.teleport, old))?;
            return Ok(true);
        }
        if self.waiting || session.controls.is_none() {
            return Ok(false);
        }
        let from = *self.last_move.get_or_insert_with(|| old.into());
        let to = self.pose.into();
        if !from.changed(to) {
            return Ok(false);
        }
        self.last_move = Some(to);
        let reply = session.control(PlayerControl::Move { from, to })?;
        let mut dimension = session.world.dimension();
        let destination = if reply.cancelled {
            if let Some((world, rollback)) = reply.move_rollback.filter(|(_, target)| target.valid()) {
                dimension = world.unwrap_or(dimension);
                rollback
            } else {
                from
            }
        } else if let Some(replacement) = reply.destination.filter(|target| {
            *target != to
                || reply
                    .portal_destination
                    .is_some_and(|dest| dest != dimension)
        }) {
            if replacement.valid() {
                dimension = reply.portal_destination.unwrap_or(dimension);
                replacement
            } else {
                from
            }
        } else {
            return Ok(false);
        };
        self.pose = old;
        self.controlled_teleport_to(session, dimension, destination, TeleportCause::Plugin)?;
        Ok(true)
    }

    pub(super) fn swap_hands(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        if self.waiting || self.abilities.mode == GameMode::Spectator {
            return Ok(());
        }
        let replacement = if session.controls.is_some() {
            let result = session.control(PlayerControl::SwapHands(PlayerHands {
                main: self.inventory[40].clone(),
                off: self.inventory[self.selected].clone(),
            }))?;
            if result.cancelled {
                return Ok(());
            }
            result.hands
        } else {
            None
        };
        // Both halves must be valid before either slot changes. A veto also
        // leaves any currently active item use running.
        if let Some(hands) = &replacement
            && [&hands.main, &hands.off]
                .into_iter()
                .flatten()
                .any(|item| crate::drops::stack_limit(item, session.registry).is_err())
        {
            return Ok(());
        }
        self.cancel_use(session)?;
        if let Some(hands) = replacement {
            self.inventory[self.selected] = hands.main;
            self.inventory[40] = hands.off;
        } else {
            self.inventory.swap(self.selected, 40);
        }
        self.send_slot(session.conn, session.registry, self.selected)?;
        self.send_slot(session.conn, session.registry, 40)
    }
}

impl PlayerLocation {
    pub(crate) fn valid(self) -> bool {
        allowed(self.pos) && self.rotation.into_iter().all(f32::is_finite)
    }

    fn changed(self, next: Self) -> bool {
        let distance = self
            .pos
            .into_iter()
            .zip(next.pos)
            .map(|(before, after)| (after - before).powi(2))
            .sum::<f64>();
        let yaw = (self.rotation[0] - next.rotation[0]) % 360.;
        let yaw = if yaw >= 180. {
            yaw - 360.
        } else if yaw < -180. {
            yaw + 360.
        } else {
            yaw
        };
        let angle = yaw.abs() + (self.rotation[1] - next.rotation[1]).abs();
        distance > 1. / 256. || angle > 10.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn movement_event_thresholds_use_squared_distance_and_wrapped_yaw() {
        let from = PlayerLocation {
            pos: [0., 64., 0.],
            rotation: [179., 0.],
        };
        let mut to = from;
        to.pos[0] = 1. / 16.;
        to.rotation = [-179., 8.];
        assert!(!from.changed(to));
        to.rotation[1] = 8.01;
        assert!(from.changed(to));
        to.rotation = from.rotation;
        to.pos[2] = 1. / 256.;
        assert!(from.changed(to));
        assert!(to.valid());
        to.rotation[0] = f32::NAN;
        assert!(!to.valid());
        to.rotation = from.rotation;
        to.pos[1] = f64::INFINITY;
        assert!(!to.valid());
    }
}
