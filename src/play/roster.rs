//! Connection-side input is staged for the entity owner. Other clients only
//! observe poses published by the scheduler on the entity's current region.
mod advancements;
mod camera;
mod channels;
mod cloud;
pub(in crate::play) mod combat;
mod connection;
mod console;
mod cooldowns;
pub use connection::ConnectionInfo;
pub(in crate::play) use connection::transfer_payload;
mod criteria;
mod distances;
pub(super) mod feedback;
pub use feedback::ClientFeedback;
mod viewer;
pub use viewer::ViewerChange;
mod xp;
pub use xp::ExperienceEdit;
mod effects;
mod statistics;
mod tags;
pub(super) mod visibility;
pub(super) use effects::{RangedHit, TrialPlayer};
mod ender;
mod equip;
mod handoff;
pub(super) use ender::EnderChest;
pub use ender::EnderSnapshot;
pub(super) use handoff::BoardMember;
mod player_list;
pub(super) mod player_state;
pub(super) mod presentation;
mod snow;
mod splash;
pub(super) use splash::{PotionDose, Splash};
mod recipes;
mod spawnpoint;
mod warden;
use super::game::command::mailbox;
use super::*;
use crate::entity::EntityHandle;
use crate::level::BuiltinDimension;
use crate::queue::Priority;
use crate::random::{LegacyRandomSource, RandomSource};
use crate::region::RegionId;
use crate::scheduler::TickWorld;
use crate::status::{ListedPlayer, StatusPlayers};
pub(super) use snow::{BlockLift, snow_top};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Weak, mpsc};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Pose {
    pub pos: [f64; 3],
    pub rotation: [f32; 2],
    pub grounded: bool,
}

impl Default for Pose {
    fn default() -> Self {
        Self {
            pos: SPAWN,
            rotation: [0.; 2],
            grounded: false,
        }
    }
}

impl Pose {
    pub fn chunk(&self) -> ChunkPos {
        ChunkPos::new(
            self.pos[0].floor() as i32 >> 4,
            self.pos[2].floor() as i32 >> 4,
        )
    }
}

/// Non-cancellable connection notifications begin after the first confirmed pose.
/// A completed final profile write and the end of disconnect are distinct events.
pub type PlayerEvents = Arc<dyn Fn(PlayerEvent) + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerEventKind {
    Join,
    Loaded { timeout: bool },
    Quit,
    Saved { quit: bool },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerEvent {
    pub kind: PlayerEventKind,
    pub id: i32,
    pub uuid: [u8; 16],
    pub name: String,
    pub chunk: ChunkPos,
}

/// Last pose observed by an entity owner, for local diagnostics.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerSnapshot {
    pub name: String,
    pub uuid: [u8; 16],
    pub id: i32,
    pub dimension: BuiltinDimension,
    pub pos: [f64; 3],
    pub region: RegionId,
}

pub(super) type Equipment = [Option<crate::player_data::Item>; 6];
pub(super) const MOB_STRIKE_CAPACITY: usize = 32;
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum MobContact {
    Axolotl(crate::registry::CollisionBox),
    Nautilus(bool),
    Dolphin,
    Fangs(i32, [u8; 16], crate::auxiliary::EntityPose),
    Spit(i32, [u8; 16], crate::auxiliary::EntityPose),
    Attack,
    AttackKnockback(f64),
    Thorns,
    RavagerRoar,
    SonicBoom([f64; 3]),
    ElderAppearance,
}
pub(super) const THROWN_CAPACITY: usize = 32;

// The bounded gameplay inboxes stay FIFO. A full queue retires this
// connection instead of skipping an effect while letting it keep playing.
fn admit_gameplay<T>(overloaded: &AtomicBool, queue: &mpsc::SyncSender<T>, event: T) {
    if !overloaded.load(Ordering::Acquire)
        && matches!(queue.try_send(event), Err(mpsc::TrySendError::Full(_)))
    {
        overloaded.store(true, Ordering::Release);
    }
}
// A stationary player's footprint spans at most four snow columns,
// each with seven possible new collision layers.
pub(super) const BLOCK_LIFT_CAPACITY: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ChatVisibility {
    Full,
    System,
    Hidden,
}

impl ChatVisibility {
    fn by_id(id: u32) -> Self {
        // ChatVisiblity.STREAM_CODEC uses ByIdMap with WRAP.
        match (id as i32).rem_euclid(3) {
            1 => Self::System,
            2 => Self::Hidden,
            _ => Self::Full,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum Stance {
    #[default]
    Standing = 0,
    FallFlying = 1,
    Sleeping = 2,
    // Canvas uses the same pose for swimming and forced crawling. The
    // swimming bit in the shared entity flags tracks actual swimming.
    Swimming = 3,
    SpinAttack = 4,
    Crouching = 5,
    LongJumping,
    Dying,
    Croaking,
    UsingTongue,
    Sitting,
    Roaring,
    Sniffing,
    Emerging,
    Digging,
    Sliding,
    Shooting,
    Inhaling,
}

/// LivingEntity.getDimensions combines pose and scale. Sleeping dimensions
/// are fixed even for an entity with a non-default scale.
#[derive(Clone, Copy, Debug)]
pub(super) struct PlayerGeometry {
    pub stance: Stance,
    pub scale: f32,
}

impl Stance {
    pub(super) fn from_id(id: u8) -> Option<Self> {
        use Stance::*;
        const POSES: [Stance; 18] = [
            Standing, FallFlying, Sleeping, Swimming, SpinAttack, Crouching, LongJumping, Dying,
            Croaking, UsingTongue, Sitting, Roaring, Sniffing, Emerging, Digging, Sliding, Shooting, Inhaling,
        ];
        POSES.get(usize::from(id)).copied()
    }

    pub(super) fn scaled(self, scale: f32) -> PlayerGeometry {
        PlayerGeometry {
            stance: self,
            scale: if matches!(self, Stance::Sleeping | Stance::Dying) { 1. } else { scale },
        }
    }
}

// One visible layer per active kind. Roster snapshots don't need the
// durations, hidden layers or player-only status icon settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct EffectParticles {
    pub kinds: [Option<crate::effects::Kind>; crate::effects::Kind::ALL.len()],
    pub ambient_mask: u64,
    pub all_ambient: bool,
}

impl Default for EffectParticles {
    fn default() -> Self {
        Self {
            kinds: [None; crate::effects::Kind::ALL.len()],
            ambient_mask: 0,
            all_ambient: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct EffectAttributes {
    pub living: crate::effects::LivingModifiers,
    pub attack: crate::effects::AttackSpeed,
    pub luck: crate::effects::luck::LuckModifiers,
    pub health_boost: i32,
}

/// Server-side potion choice includes effects with hidden particles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct WitchTarget {
    pub healthy: bool,
    pub slowed: bool,
    pub poisoned: bool,
    pub weak: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Metadata {
    pub witch: WitchTarget,
    // Server-only input for Leashable.getHolderMovement.
    pub movement: [u64; 3],
    // Authoritative delta for pairing during flight, distinct from input.
    pub flight_motion: [u64; 3],
    pub vehicle: Option<i32>,
    pub input: u8,
    pub flying: bool,
    // Server-side isOnFire, before Canvas masks the visible flame bit.
    pub on_fire: bool,
    // Hero status remains active even when effect particles are hidden.
    pub hero: bool,
    pub air: i32,
    pub flags: u8,
    pub frozen: i32,
    pub stance: Stance,
    pub scale_bits: u32,
    // LivingEntity flags include ordinary item use and riptide spin.
    pub living: u8,
    pub dead: bool,
    pub arrow_count: i32,
    pub stinger_count: i32,
    pub particles: EffectParticles,
    pub attributes: EffectAttributes,
    // Equipment overlay only. None for ordinary shield and food use.
    pub blocking_sword: Option<u8>,
    pub sleeping_pos: Option<[i32; 3]>,
    pub absorption_bits: u32,
    /// Wire OPTIONAL_UNSIGNED_INT values. Zero means no parrot.
    pub shoulders: [u8; 2],
}

impl Metadata {
    pub(super) fn geometry(&self) -> PlayerGeometry {
        self.stance.scaled(f32::from_bits(self.scale_bits))
    }
}

impl Default for Metadata {
    fn default() -> Self {
        Self {
            movement: [0; 3],
            flight_motion: [0; 3],
            vehicle: None,
            air: 300,
            input: 0,
            flying: false,
            on_fire: false,
            hero: false,
            witch: WitchTarget::default(),
            flags: 0,
            frozen: 0,
            stance: Stance::Standing,
            scale_bits: 1f32.to_bits(),
            living: 0,
            dead: false,
            arrow_count: 0,
            stinger_count: 0,
            particles: EffectParticles::default(),
            attributes: EffectAttributes::default(),
            blocking_sword: None,
            sleeping_pos: None,
            absorption_bits: 0,
            shoulders: [0; 2],
        }
    }
}

pub(super) struct EntityEvent {
    pub source: i32,
    pub update: EntityUpdate,
}

#[derive(Clone)]
pub(super) enum EntityUpdate {
    Packet(u32, Vec<u8>, Option<Knockback>),
    Metadata(PluginMetadata),
}

#[derive(Clone, Copy)]
pub(super) enum PluginMetadata {
    Flags(u8),
    Effects {
        flags: u8,
        particles: EffectParticles,
    },
    Frozen(i32),
}

impl PluginMetadata {
    pub(super) fn apply(self, metadata: &mut Metadata) {
        match self {
            Self::Flags(flags) => metadata.flags = flags,
            Self::Effects { flags, particles } => {
                metadata.flags = flags;
                metadata.particles = particles;
            }
            Self::Frozen(ticks) => metadata.frozen = ticks,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Knockback {
    pub send_delta: bool,
    pub sync_velocity: bool,
}

impl Knockback {
    // ServerEntity advances the shared baseline on needsSync or while
    // fall-flying, even if Canvas suppresses the packet.
    fn new(last: &Cell<[f64; 3]>, velocity: [f64; 3], filter: bool, sync_velocity: bool) -> Self {
        let diff = last
            .get()
            .into_iter()
            .zip(velocity)
            .map(|(a, b)| (a - b) * (a - b))
            .sum::<f64>();
        let changed = diff > 1.0e-7 || (diff > 0. && velocity == [0.; 3]);
        if changed {
            last.set(velocity);
        }
        Self {
            send_delta: changed && !filter,
            sync_velocity,
        }
    }
}

#[derive(Clone)]
pub(super) struct Peer {
    pub profile: Profile,
    display_profile: Option<Arc<Profile>>,
    command_refresh: Arc<AtomicBool>,
    pub address: Option<std::net::IpAddr>,
    connection: Option<Arc<ConnectionInfo>>,
    pub visibility: Arc<visibility::Visibility>,
    channels: Arc<Mutex<channels::Channels>>,
    pub dimension: BuiltinDimension,
    dimension_key: Arc<str>,
    pub(super) live: Weak<TickWorld>,
    owner_revision: u64,
    // Last accepted living attacker and PvP attack target in this life.
    mob_threat: Option<CombatMemory>,
    player_attack: Option<CombatMemory>,
    wolf_last_damage: Option<(i64, bool)>,
    warden: Option<Arc<Mutex<crate::player_data::WardenTracker>>>,
    counted_against_limit: bool,
    ender: Option<Arc<ender::Access>>,
    entity: EntityHandle,
    staged: Weak<Mutex<Option<Staged>>>,
    stream_diagnostics: Arc<Mutex<StreamDiagnostics>>,
    pub pose: Option<(Pose, RegionId)>,
    pub(super) camera: Option<Arc<(i32, Option<crate::play::HitMob>)>>,
    pub(super) waypoint: crate::protocol::waypoint::Icon,
    advancements: Option<Arc<super::game::advancements::LiveProgress>>,
    recipe_book: Option<Arc<game::recipe_book::LiveBook>>,
    persistent_data: Option<Arc<Mutex<crate::auxiliary::PersistentData>>>,
    scoreboard_tags: Arc<Mutex<crate::auxiliary::EntityTags>>,
    presentation: Arc<presentation::Presentation>,
    selector_level: i32,
    pub pose_tick: i64,
    body_revision: u64,
    initial_latency: i32,
    pub equipment: Equipment,
    pub metadata: Metadata,
    pub rockets: Option<Arc<[game::boost::Rocket]>>,
    pub command_attributes: Option<Arc<[u8]>>,
    pub(super) attribute_values: crate::attributes::Attributes,
    pub mode: GameMode,
    chat_visibility: ChatVisibility,
    allow_listing: bool,
    distances: Arc<distances::Distances>,
    stat_awards: Arc<statistics::Pending>,
    patrol_delay: Arc<Mutex<i32>>,
    messages: mpsc::SyncSender<String>,
    pub chat_session: Option<Arc<crate::protocol::chat::SessionKey>>,
    player_chat: mpsc::SyncSender<crate::protocol::chat::Delivery>,
    announcements: mpsc::SyncSender<Arc<[u8]>>,
    command_send: mpsc::SyncSender<mailbox::Request>,
    plugin_effect_batch: Option<Arc<player_state::EffectBatch>>,
    inventory_batch_open: bool,
    kick: Arc<console::KickSlot>,
    gameplay_overloaded: Arc<AtomicBool>,
    events: mpsc::SyncSender<EntityEvent>,
    mob_active: bool,
    joining: bool,
    quitting: bool,
    hit_epoch: Arc<std::sync::atomic::AtomicU64>,
    hits: mpsc::SyncSender<combat::Request>,
    mob_strikes: mpsc::SyncSender<(MobContact, crate::mobs::Strike)>,
    thrown: mpsc::SyncSender<ThrownImpact>,
    pearl: mpsc::SyncSender<PearlDelivery>,
    splash: mpsc::SyncSender<Splash>,
    block_lift: mpsc::SyncSender<BlockLift>,
    effects: Arc<effects::Inbox>,
    spawnpoint: Arc<Mutex<spawnpoint::Mailbox>>,
}

#[derive(Clone, Copy)]
pub(super) struct CombatMemory {
    pub id: i32,
    pub uuid: [u8; 16],
    pub tick: i64,
    dimension: BuiltinDimension,
}

impl CombatMemory {
    fn recent(self, now: i64) -> bool {
        (0..=100).contains(&now.saturating_sub(self.tick))
    }
}

impl Peer {
    fn mob_target(&self, id: i32) -> Option<crate::mobs::Target> {
        if !self.mob_active || self.mode == GameMode::Spectator || self.kick.get().is_some() {
            return None;
        }
        let pos = self.pose?.0.pos;
        let stance = self.metadata.geometry();
        let (lures, tempt_range) =
            crate::mobs::Target::temptation(&self.equipment, self.metadata.flags);
        Some(crate::mobs::Target {
            id,
            lures,
            tempt_range,
            pos,
            eye: pos[1] + stance.eye(),
            body: stance.body(pos),
            vulnerable: matches!(self.mode, GameMode::Survival | GameMode::Adventure),
        })
    }
}

pub(super) struct TabPeer {
    pub profile: Profile,
    pub display_profile: Option<Arc<Profile>>,
    pub visibility: Arc<visibility::Visibility>,
    pub mode: GameMode,
    pub chat_session: Option<Arc<crate::protocol::chat::SessionKey>>,
}

pub(super) type TabRoster = BTreeMap<i32, TabPeer>;

type SelectorState = (
    GameMode,
    i32,
    [f32; 2],
    Arc<Mutex<crate::auxiliary::EntityTags>>,
);

#[derive(Clone)]
pub(super) struct Roster {
    pub(super) limits: Arc<super::limits::Limits>,
    pub checkpoints: Arc<checkpoint::Checkpoints>,
    pub operators: Option<Arc<Operators>>,
    pub admission: Option<Arc<Admission>>,
    pub(super) extra_events: admission::ExtraEvents,
    pub verified: bool,
    pub(super) command_profiles: Arc<std::sync::OnceLock<Arc<game::command::vanilla::Runtime>>>,
    controls: Option<PlayerControls>,
    pub(super) player_notice_events: Option<PlayerNoticeEvents>,
    pub(super) entity_notice_events: Option<EntityNoticeEvents>,
    peers: Arc<Mutex<BTreeMap<i32, Peer>>>,
    tab_roster: Arc<Mutex<Option<Arc<TabRoster>>>>,
    list: Arc<Mutex<player_list::PlayerList>>,
}

impl Default for Roster {
    fn default() -> Self {
        Self {
            limits: Arc::new(super::limits::Limits::new(
                MAX_PLAYERS,
                0,
                None,
                (
                    crate::config::DEFAULT_SPAWN_CAPS,
                    crate::config::DEFAULT_SPAWN_TICKS,
                ),
            )),
            checkpoints: Default::default(),
            operators: None,
            admission: None,
            extra_events: Default::default(),
            verified: false,
            command_profiles: Default::default(),
            controls: None,
            player_notice_events: None,
            entity_notice_events: None,
            peers: Default::default(),
            tab_roster: Default::default(),
            list: Default::default(),
        }
    }
}

/// A lookup for the current login's entity queue. An existing handle follows
/// region transfers, but a subsequent login gets a different queue. Holding
/// this lookup neither keeps the server alive nor delays player retirement.
#[derive(Clone)]
pub struct PlayerEntities {
    pub(super) limits: Arc<super::limits::Limits>,
    peers: Weak<Mutex<BTreeMap<i32, Peer>>>,
    pub(super) checkpoints: Weak<checkpoint::Checkpoints>,
    tab_roster: Weak<Mutex<Option<Arc<TabRoster>>>>,
    dimension: Option<BuiltinDimension>,
    dimension_key: Option<Arc<str>>,
}

pub(super) struct PatrolPlayer {
    pub id: i32,
    pub center: [i32; 3],
    pub spectator: bool,
    pub delay: Arc<Mutex<i32>>,
}

pub(in crate::play) struct VillagePlayer {
    pub id: i32,
    pub pos: [f64; 3],
    pub eyes: [f64; 3],
    pub range: f64,
    pub hero: bool,
}

pub(super) struct PearlImpact {
    pub projectile: i32,
    pub uuid: [u8; 16],
    pub destination: [f64; 3],
}

/// This mailbox belongs to a login, not the level holding the projectile.
/// Include the landing dimension so a concurrent handoff cannot reinterpret
/// the coordinates as a local target.
pub(super) struct PearlDelivery {
    pub dimension: Arc<str>,
    pub projectile: i32,
    pub uuid: [u8; 16],
    pub destination: [f64; 3],
}

pub(super) struct ThrownImpact {
    pub point: [f64; 3],
    pub tick: i64,
}

impl ThrownImpact {
    pub fn touches(&self, body: &crate::registry::CollisionBox) -> bool {
        // ProjectileUtil expands by at most 0.3F, including the clipped face.
        let margin = f64::from(0.3f32) + 1e-7;
        (0..3)
            .all(|i| self.point[i] >= body.min[i] - margin && self.point[i] <= body.max[i] + margin)
    }
}

/// Absolute coordinates and yaw/pitch in the local world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerLocation {
    pub pos: [f64; 3],
    pub rotation: [f32; 2],
}

impl From<Pose> for PlayerLocation {
    fn from(pose: Pose) -> Self {
        Self {
            pos: pose.pos,
            rotation: pose.rotation,
        }
    }
}

/// The last completed player input. A plugin may veto a change to the
/// sneaking flag without changing the raw client input.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerControlState {
    /// The dimension and pose belong to the same staged snapshot.
    pub dimension: BuiltinDimension,
    pub location: PlayerLocation,
    pub grounded: bool,
    pub eye_height: f64,
    pub mode: GameMode,
    pub flying: bool,
    pub input: u8,
    pub flags: u8,
    pub stance: u8,
    pub air: i32,
    pub frozen: i32,
}

/// Living-entity properties staged together with the player's pose.
#[derive(Clone, Copy, Debug)]
pub struct PlayerLivingState {
    pub living: u8,
    pub riding: bool,
    pub arrows: i32,
    pub stingers: i32,
    pub absorption: f32,
}

/// A plugin's queued edit to one field of a player's vitals.
#[derive(Clone, Copy, Debug)]
pub enum PluginVital {
    Health(f32),
    Food(i32),
    Saturation(f32),
    Exhaustion(f32),
}

/// Calls the host on the current player owner with a bounded menu payload.
pub type PluginMenuCallback = Arc<dyn Fn(i32, Vec<u8>) -> Option<Vec<u8>> + Send + Sync>;

/// The connection's current menu, independent of whether the JVM has
/// registered open or close listeners. Native generations are negative,
/// custom tokens positive. Window IDs alone wrap after 100 opens.
#[derive(Clone, Default)]
pub struct MenuSnapshot {
    pub token: i32,
    pub window: u8,
    pub kind: &'static str,
    pub title: String,
    pub top: Arc<[Option<crate::player_data::Item>]>,
    pub cursor: Option<crate::player_data::Item>,
    pub plugin_closed: bool,
    pub trade: Option<(i32, i32, Arc<[crate::trading::Offer]>)>,
    pub holder_entity: Option<i32>,
    pub disconnect_personal: Option<bool>,
    closing: bool,
}

impl MenuSnapshot {
    pub(super) fn update(
        &mut self,
        token: i32,
        menu: &crate::menu::Menu,
        kind: &'static str,
        title: &str,
        inventory: &crate::menu::Inventory,
    ) {
        if self.token != token {
            self.token = token;
            self.window = menu.id();
            self.kind = kind;
            self.title = title.to_owned();
            self.plugin_closed = false;
            self.closing = false;
        }
        if self.cursor.as_ref() != menu.cursor() {
            self.cursor = menu.cursor().cloned();
        }
        self.trade = menu.trader().map(|shop| (shop.entity, menu.trade_hint(), shop.offers.clone()));
        let size = match menu.id() {
            0 => 5,
            _ if menu.is_lectern() => 1,
            _ if menu.is_crafter() => 9,
            _ if token > 0 => 0, // the host owns custom contents
            _ => menu.slot_count() - 36,
        };
        let slots = || (0..size).map(|i| menu.slot(i, inventory).expect("visible menu slot"));
        if !slots().eq(self.top.iter()) {
            self.top = slots().cloned().collect();
        }
    }
}

#[derive(Default)]
struct MenuState {
    current: MenuSnapshot,
    opening: Option<MenuSnapshot>,
    holder_entity: Option<(i32, i32)>,
    next_holder: Option<i32>,
}

impl Slot {
    pub(super) fn refresh_menu(&self, update: impl FnOnce(&mut MenuSnapshot)) {
        if let Some(staged) = self.staged.lock().unwrap().as_mut() {
            let menu = &mut staged.menu.current;
            update(menu);
            menu.holder_entity = staged.menu.holder_entity
                .filter(|(token, _)| *token == menu.token)
                .map(|(_, holder)| holder);
            for batch in &staged.inventory_batches {
                if let Some((token, cursor)) = &batch.cursor
                    && menu.token == *token
                {
                    menu.cursor.clone_from(cursor);
                }
                batch.project_menu_slots(menu);
            }
        }
    }

    pub(super) fn opening_menu(&self, opening: Option<MenuSnapshot>) {
        if let Some(staged) = self.staged.lock().unwrap().as_mut() {
            staged.menu.opening = opening.map(|mut menu| {
                menu.holder_entity = staged.menu.next_holder.take();
                staged.menu.holder_entity = menu.holder_entity.map(|holder| (menu.token, holder));
                menu
            });
        }
    }

    pub(super) fn describe_menu_holder(&self, holder: Option<i32>) {
        if let Some(staged) = self.staged.lock().unwrap().as_mut() {
            staged.menu.next_holder = holder;
        }
    }

    /// Serialize the connection-side close with a synchronous owner claim.
    pub(super) fn begin_menu_close(&self, token: i32) -> bool {
        let mut staged = self.staged.lock().unwrap();
        let Some(staged) = staged.as_mut() else {
            return true;
        };
        let menu = &mut staged.menu.current;
        if menu.token != token {
            return true;
        }
        if menu.closing {
            return false;
        }
        menu.closing = true;
        true
    }
}

/// Optional, detached per-login view. Inventory slots follow PlayerData
/// order. An unchanged inventory is shared across consecutive snapshots.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerDetails {
    pub inventory: Arc<crate::menu::Inventory>,
    pub selected: usize,
    pub vitals: crate::player_data::Vitals,
    pub max_health: f32,
    pub experience: crate::experience::Experience,
    pub xp_delay: i32,
    pub sleep_ticks: i32,
}

pub(super) struct DetailSource<'a> {
    pub inventory: &'a crate::menu::Inventory,
    pub selected: usize,
    pub vitals: crate::player_data::Vitals,
    pub max_health: f32,
    pub experience: crate::experience::Experience,
    pub xp_delay: i32,
    pub sleep_ticks: i32,
}

impl DetailSource<'_> {
    fn snapshot(self, previous: Option<Box<PlayerDetails>>) -> Box<PlayerDetails> {
        let Some(mut current) = previous else {
            return Box::new(PlayerDetails {
                inventory: Arc::new(self.inventory.clone()),
                selected: self.selected,
                vitals: self.vitals,
                max_health: self.max_health,
                experience: self.experience,
                xp_delay: self.xp_delay,
                sleep_ticks: self.sleep_ticks,
            });
        };
        if current.inventory.as_ref() != self.inventory {
            if let Some(items) = Arc::get_mut(&mut current.inventory) {
                items.clone_from(self.inventory);
            } else {
                current.inventory = Arc::new(self.inventory.clone());
            }
        }
        current.selected = self.selected;
        current.vitals = self.vitals;
        current.max_health = self.max_health;
        current.experience = self.experience;
        current.xp_delay = self.xp_delay;
        current.sleep_ticks = self.sleep_ticks;
        current
    }
}

impl PlayerEntities {
    pub(crate) fn plugin_idle_timeout(&self) -> u32 {
        self.limits.idle_minutes().max(0) as u32
    }

    pub(crate) fn plugin_set_idle_timeout(&self, minutes: u32) -> io::Result<()> {
        let minutes = i32::try_from(minutes)
            .map_err(|_| invalid("idle timeout exceeds the supported range"))?;
        self.limits.set_idle(minutes)
    }

    pub(crate) fn plugin_update_resources(&self) -> io::Result<()> {
        let peers = self
            .peers
            .upgrade()
            .ok_or_else(|| invalid("server stopped"))?;
        let mut complete = true;
        for peer in peers
            .lock()
            .unwrap()
            .values_mut()
            .filter(|peer| !peer.quitting)
        {
            if peer
                .command_send
                .try_send(mailbox::Request::PluginUpdateInventory)
                .is_ok()
            {
                peer.plugin_effect_batch = None;
                peer.inventory_batch_open = false;
                peer.command_refresh.store(true, Ordering::Release);
            } else {
                complete = false;
            }
        }
        if !complete {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "player resource refresh queue is full",
            ));
        }
        Ok(())
    }

    pub(crate) fn plugin_save_players(&self, save_worlds: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
        if crate::scheduler::TickWorld::is_worker() {
            return Err(invalid("cannot wait for player saves on a tick owner"));
        }
        let checkpoints = self
            .checkpoints
            .upgrade()
            .ok_or_else(|| invalid("server stopped"))?;
        let _pause = checkpoints.pause(std::time::Duration::from_secs(10))?;
        // The player checkpoint cannot commit pickups or drops on only one side.
        save_worlds()
    }

    pub(super) fn enforce_default_mode(&self, mode: crate::properties::GameMode) {
        if let Some(peers) = self.peers.upgrade() {
            for peer in peers.lock().unwrap().values().filter(|peer| !peer.quitting) {
                let _ = peer
                    .command_send
                    .try_send(mailbox::Request::EnforceMode(mode));
            }
        }
    }

    /// Keep account identity and entity tracking keyed to the admitted UUID.
    /// Clients use that same entity UUID to find the replacement tab profile.
    pub fn set_display_profile(&self, id: i32, mut profile: Profile) -> bool {
        if !profile.valid_for(&profile.name) {
            return false;
        }
        let (Some(peers), Some(tab_roster)) = (self.peers.upgrade(), self.tab_roster.upgrade()) else {
            return false;
        };
        let mut peers = peers.lock().unwrap();
        let Some(peer) = peers.get_mut(&id).filter(|peer| !peer.quitting) else {
            return false;
        };
        profile.id = peer.profile.id;
        if peer.display_profile.as_deref() != Some(&profile) {
            peer.display_profile = Some(Arc::new(profile));
            tab_roster.lock().unwrap().take();
        }
        true
    }

    /// Request a fresh command tree from each affected connection writer.
    pub fn refresh_commands(&self, id: i32) -> bool {
        let Some(peers) = self.peers.upgrade() else {
            return false;
        };
        let peers = peers.lock().unwrap();
        if id == -1 {
            for peer in peers.values().filter(|peer| !peer.quitting) {
                peer.command_refresh.store(true, Ordering::Release);
            }
            return true;
        }
        let Some(peer) = peers.get(&id).filter(|peer| !peer.quitting) else {
            return false;
        };
        peer.command_refresh.store(true, Ordering::Release);
        true
    }

    #[cfg(test)]
    pub(crate) fn empty() -> Self {
        Roster::default().entities()
    }

    pub(super) fn operator_name(&self, id: i32, uuid: [u8; 16]) -> Option<String> {
        let peers = self.peers.upgrade()?;
        let peers = peers.lock().ok()?;
        let peer = self.peer(&peers, id)?;
        (peer.profile.id == uuid).then(|| peer.profile.name.clone())
    }

    pub fn max_players(&self) -> usize {
        self.limits.maximum()
    }

    pub fn set_max_players(&self, count: i32) -> bool {
        usize::try_from(count)
            .ok()
            .is_some_and(|n| self.limits.set_maximum(n, false).is_ok())
    }

    pub fn spawn_interval(&self, category: &str) -> Option<i32> {
        let id = crate::commands::canvas::CATEGORIES
            .iter()
            .position(|name| name.eq_ignore_ascii_case(category))?;
        Some(self.limits.intervals[id])
    }

    pub fn spawn_limit(&self, category: &str) -> Option<i32> {
        let id = crate::commands::canvas::CATEGORIES
            .iter()
            .position(|name| name.eq_ignore_ascii_case(category))?;
        Some(self.limits.limit(id))
    }

    // A region ID, chunk and position can all be identical in two loaded
    // dimensions. Limit both direct lookups and scans before inspecting
    // attachment, taking snapshots or queueing work for a world.
    fn peer<'a>(&self, peers: &'a BTreeMap<i32, Peer>, id: i32) -> Option<&'a Peer> {
        peers
            .get(&id)
            .filter(|peer| self.dimension_key.as_deref().is_none_or(|key| key == &*peer.dimension_key))
    }

    fn iter<'a>(
        &self,
        peers: &'a BTreeMap<i32, Peer>,
    ) -> impl Iterator<Item = (&'a i32, &'a Peer)> + use<'a> {
        let dimension = self.dimension_key.clone();
        peers
            .iter()
            .filter(move |(_, peer)| dimension.as_deref().is_none_or(|key| key == &*peer.dimension_key))
    }

    /// Read online players' published positions without dispatching to their owners.
    pub fn nearby_player_ids(
        &self,
        dimension: BuiltinDimension,
        pos: [f64; 3],
        max_distance_sq: f64,
    ) -> Vec<i32> {
        self.player_ids_matching(dimension, |pose| {
            let [dx, dy, dz] = std::array::from_fn(|axis| pose.pos[axis] - pos[axis]);
            dx * dx + dy * dy + dz * dz <= max_distance_sq
        })
    }

    pub fn player_ids_in_chunk(&self, dimension: BuiltinDimension, chunk: ChunkPos) -> Vec<i32> {
        self.player_ids_matching(dimension, |pose| pose.chunk() == chunk)
    }

    fn player_ids_matching(
        &self,
        dimension: BuiltinDimension,
        matches: impl Fn(Pose) -> bool,
    ) -> Vec<i32> {
        if self.dimension.is_some_and(|world| world != dimension) {
            return Vec::new();
        }
        let key = self.dimension_key.as_deref().unwrap_or(dimension.id());
        let Some(players) = self.peers.upgrade() else {
            return Vec::new();
        };
        use std::ops::Bound::{Excluded, Unbounded};

        let mut ids = Vec::new();
        let mut candidates = [const { None }; 16];
        let mut after = Unbounded;
        loop {
            let mut count = 0;
            {
                let peers = players.lock().unwrap();
                for (&id, peer) in peers.range((after, Unbounded)) {
                    if &*peer.dimension_key != key
                        || peer.joining
                        || peer.quitting
                        || peer.kick.get().is_some()
                    {
                        continue;
                    }
                    if let Some(staged) = peer.staged.upgrade() {
                        candidates[count] = Some((id, staged));
                        count += 1;
                        if count == candidates.len() {
                            after = Excluded(id);
                            break;
                        }
                    }
                }
            }
            // Bukkit's getLocation reads staged state, including during the
            // join event before a tracking pose exists. Take these locks
            // after releasing the roster to preserve the publisher's order.
            for candidate in &mut candidates[..count] {
                let (id, staged) = candidate.take().unwrap();
                if staged
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|player| &*player.dimension_key == key && matches(player.pose))
                {
                    ids.push(id);
                }
            }
            if count < candidates.len() {
                return ids;
            }
        }
    }

    /// Queue a plugin teleport against one login. False means no callback
    /// was retained. Accepted requests complete once, even on retirement.
    pub fn teleport(
        &self,
        id: i32,
        to: BuiltinDimension,
        location: PlayerLocation,
        cause: TeleportCause,
        completion: Box<dyn FnOnce(bool) + Send>,
    ) -> bool {
        self.teleport_to_key(id, to.id(), location, cause, completion)
    }

    pub fn teleport_to_key(
        &self,
        id: i32,
        to: &str,
        location: PlayerLocation,
        cause: TeleportCause,
        completion: Box<dyn FnOnce(bool) + Send>,
    ) -> bool {
        if !matches!(cause, TeleportCause::Api(_)) {
            return false;
        }
        let Some((entity, sender)) = self.peers.upgrade().and_then(|players| {
            let peers = players.lock().ok()?;
            let peer = self.peer(&peers, id)?;
            (peer.pose.is_some() && !peer.quitting && peer.kick.get().is_none())
                .then(|| (peer.entity.clone(), peer.command_send.clone()))
        }) else {
            return false;
        };
        entity.attached_chunk().is_some()
            && mailbox::Teleport::enqueue(&sender, to.to_owned(), location, cause, completion)
    }

    // ChatEvents uses markers outside the accepted chat alphabet to carry
    // rendered components through its string interface.
    pub(crate) const CHAT_COMPONENT_PREFIX: &str = "\0component:";
    pub(crate) const CHAT_NBT_PREFIX: &str = "\0nbt:";
    pub(crate) const MAX_ENCODED_CHAT_BYTES: usize = 256 * 1024;

    pub(crate) fn encode_chat_component(json: &str, fallback: String) -> String {
        if json.len() + Self::CHAT_COMPONENT_PREFIX.len() <= 8192 {
            format!("{}{json}", Self::CHAT_COMPONENT_PREFIX)
        } else {
            fallback
        }
    }

    /// Queue callback replies for this login, even before the owner publishes
    /// its first pose. A reconnect gets a different ID and a separate inbox.
    /// False means the login is absent. A hidden chat or unavailable inbox
    /// yields None.
    pub fn plugin_messages(&self, id: i32, messages: Vec<String>) -> Option<bool> {
        let players = self.peers.upgrade()?;
        let sender = {
            let peers = players.lock().ok()?;
            let Some(peer) = self
                .peer(&peers, id)
                .filter(|peer| peer.kick.get().is_none())
            else {
                return Some(false);
            };
            if peer.chat_visibility == ChatVisibility::Hidden {
                return None;
            }
            peer.messages.clone()
        };
        // Keep the roster unlocked. A full or closed inbox must never stall
        // a region or change the result of the action that sent the message.
        for message in messages {
            if message.len() <= 8192 && sender.try_send(message).is_err() {
                return None;
            }
        }
        Some(true)
    }

    /// Find a login's operator identity without borrowing its world data.
    pub fn plugin_player_uuid(&self, id: i32) -> Option<[u8; 16]> {
        let players = self.peers.upgrade()?;
        let peers = players.lock().ok()?;
        let peer = self.peer(&peers, id)?;
        (!peer.quitting && peer.kick.get().is_none()).then_some(peer.profile.id)
    }

    /// The viewer's tracking tick sends UPDATE_LISTED for this tab entry.
    pub fn plugin_set_listed(&self, viewer: i32, target: i32, listed: bool) -> Option<bool> {
        if self.plugin_player_uuid(viewer).is_none()
            || self.plugin_player_uuid(target).is_none()
            || !self.can_see(viewer, target)
        {
            return Some(false);
        }
        Some(self.set_listed(viewer, target, listed) || self.is_listed(viewer, target) == listed)
    }

    pub fn plugin_damage_player_lethal(
        &self,
        id: i32,
        amount: f32,
        source: i32,
        cause: &'static str,
        lethal: bool,
    ) -> Option<bool> {
        if self.plugin_player_uuid(id).is_none() {
            return Some(false);
        }
        if lethal {
            self.queue_explicit_plugin_damage(id, amount, source, cause, false)
                .ok()
        } else {
            self.plugin_damage_player(id, f64::from(amount), source)
                .ok()
        }
    }

    pub fn plugin_kill_player(&self, id: i32, cause: &'static str) -> Option<bool> {
        if self.plugin_player_uuid(id).is_none() {
            return Some(false);
        }
        self.queue_explicit_plugin_damage(id, f32::MAX, 0, cause, true)
            .ok()
    }

    /// Queue a cancellable mode change on the login's current owner. False
    /// means the login is absent. An unavailable mailbox yields None.
    pub fn plugin_game_mode(&self, id: i32, mode: GameMode) -> Option<bool> {
        self.plugin_command(id, mailbox::Request::PluginMode(mode))
    }

    /// Dispatch on the owner without either lock. The listener may inspect
    /// the old mode, cancel, or make other edits on the same login.
    pub fn plugin_change_game_mode(
        &self,
        id: i32,
        mode: GameMode,
        decide: impl FnOnce(GameMode) -> bool,
    ) -> Result<(), super::PluginBlockError> {
        use super::PluginBlockError::Unavailable;
        self.check_plugin_owner(id)?;
        let old = self.state(id).ok_or(Unavailable)?.mode;
        if old == mode || !decide(old) {
            return Ok(());
        }
        self.check_plugin_owner(id)?;
        let staged = self.staged(id).ok_or(Unavailable)?;
        let mut staged = staged.lock().unwrap();
        let current = staged.as_mut().ok_or(Unavailable)?;
        current.in_view(self).ok_or(Unavailable)?;
        if current.mode == mode {
            return Ok(());
        }
        if self.plugin_command(id, mailbox::Request::AcceptedMode(mode)) != Some(true) {
            return Err(Unavailable);
        }
        current.previous_mode = Some(current.mode);
        current.mode = mode;
        current.pending_modes += 1;
        Ok(())
    }

    pub fn previous_game_mode(&self, id: i32) -> Option<GameMode> {
        self.staged(id)?
            .lock()
            .ok()?
            .as_ref()?
            .in_view(self)?
            .previous_mode
    }

    pub fn plugin_set_item(
        &self,
        id: i32,
        slot: usize,
        item: Option<crate::player_data::Item>,
    ) -> Option<bool> {
        self.plugin_inventory(id, vec![(slot, item)], false, None)
    }

    /// The packet applies after its event, before the owner runs another task.
    /// The connection applies the same selection without a client correction.
    pub(in crate::play) fn accept_client_selection(&self, id: i32, selected: usize) {
        let Some(staged) = self.staged(id) else { return };
        let mut staged = staged.lock().unwrap();
        let Some(current) = staged.as_mut() else { return };
        let Some(view) = current.details.as_deref_mut() else { return };
        for batch in &mut current.inventory_batches {
            batch.selected = None;
        }
        view.selected = selected;
        current.equipment[0].clone_from(&view.inventory[selected]);
    }

    /// A single marker per run of inventory writes shares the bounded
    /// command mailbox. Only accepted edits are projected into reads.
    pub fn plugin_inventory(
        &self,
        id: i32,
        mut writes: Vec<(usize, Option<crate::player_data::Item>)>,
        silent: bool,
        selected: Option<usize>,
    ) -> Option<bool> {
        let mut seen = [false; 43];
        for (slot, item) in &writes {
            if std::mem::replace(seen.get_mut(*slot)?, true)
                || item
                    .as_ref()
                    .is_some_and(|item| !(1..=99).contains(&item.count))
            {
                return None;
            }
        }
        if selected.is_some_and(|slot| slot >= 9) {
            return None;
        }
        let Some(staged) = self.staged(id) else {
            return Some(false);
        };
        let mut staged = staged.lock().ok()?;
        let current = staged.as_mut()?;
        current.in_view(self)?;
        let players = self.peers.upgrade()?;
        let mut peers = players.lock().ok()?;
        let Some(peer) = self.plugin_command_peer(&mut peers, id) else {
            return Some(false);
        };
        let view = current.details.as_deref_mut()?;
        writes.retain(|(slot, item)| {
            let before = if *slot < 41 {
                &view.inventory[*slot]
            } else {
                &current.hidden_equipment[*slot - 41]
            };
            before != item
        });
        if writes.is_empty() && selected.is_none() {
            return Some(true);
        }
        if !peer.inventory_batch_open || current.inventory_batches.is_empty() {
            peer.command_send
                .try_send(mailbox::Request::PluginInventory)
                .ok()?;
            peer.plugin_effect_batch = None;
            peer.inventory_batch_open = true;
            current
                .inventory_batches
                .push_back(InventoryBatch::default());
        }
        let batch = current.inventory_batches.back_mut()?;
        for (slot, item) in writes {
            if slot < 41 {
                Arc::make_mut(&mut view.inventory)[slot] = item.clone();
            } else {
                current.hidden_equipment[slot - 41] = item.clone();
            }
            batch.writes.push((slot, item, silent));
        }
        if let Some(slot) = selected {
            view.selected = slot;
            batch.selected = Some(slot);
        }
        current.equipment = view.equipment();
        peer.equipment.clone_from(&current.equipment);
        Some(true)
    }

    /// Read the menu and both non-menu equipment slots under one lock.
    pub fn plugin_inventory_snapshot(
        &self,
        id: i32,
    ) -> Option<(PlayerDetails, [Option<crate::player_data::Item>; 2])> {
        let staged = self.staged(id)?;
        let staged = staged.lock().ok()?;
        let current = staged.as_ref()?.in_view(self)?;
        Some((
            current.details.as_deref()?.clone(),
            current.hidden_equipment.clone(),
        ))
    }

    /// Resend the active menu after earlier edits on this login's mailbox.
    pub fn plugin_update_inventory(&self, id: i32) -> Result<(), super::PluginBlockError> {
        self.check_plugin_owner(id)?;
        if self.plugin_command(id, mailbox::Request::PluginUpdateInventory) != Some(true) {
            return Err(super::PluginBlockError::Unavailable);
        }
        Ok(())
    }

    /// Queue a validated plugin menu on its player's connection.
    pub fn plugin_open_menu(
        &self,
        id: i32,
        token: i32,
        kind: crate::menu::PluginMenuKind,
        title: crate::nbt::Tag,
        contents: Vec<Option<crate::player_data::Item>>,
        callback: PluginMenuCallback,
    ) -> Option<bool> {
        if token <= 0
            || kind.slots() != contents.len()
            || matches!(kind, crate::menu::PluginMenuKind::Chest(rows) if !(1..=6).contains(&rows))
        {
            return None;
        }
        self.plugin_command(
            id,
            mailbox::Request::PluginOpenMenu {
                token,
                kind,
                title,
                contents,
                callback,
            },
        )
    }

    pub fn plugin_menu_snapshot(&self, id: i32, opening: bool) -> Option<MenuSnapshot> {
        let staged = self.staged(id)?;
        let staged = staged.lock().ok()?;
        let menu = &staged.as_ref()?.in_view(self)?.menu;
        if opening {
            menu.opening.clone()
        } else {
            Some(menu.current.clone())
        }
    }

    /// The owner fires the event synchronously only after this claim succeeds.
    pub fn plugin_close_menu(&self, id: i32, token: i32) -> Option<bool> {
        if token > 0 {
            // A custom open and close can be queued in the same owner task.
            return self.plugin_command(id, mailbox::Request::PluginCloseMenu(token));
        }
        let staged = self.staged(id)?;
        let mut staged = staged.lock().ok()?;
        let current = staged.as_mut()?;
        current.in_view(self)?;
        let menu = &mut current.menu.current;
        if token == 0 || menu.token != token || menu.closing || menu.window == 0 {
            return Some(false);
        }
        if !self.plugin_command(id, mailbox::Request::PluginCloseMenu(token))? {
            return Some(false);
        }
        menu.closing = true;
        menu.plugin_closed = true;
        Some(true)
    }

    pub fn plugin_menu_slots(
        &self,
        id: i32,
        token: i32,
        slots: Vec<(usize, Option<crate::player_data::Item>)>,
    ) -> Option<bool> {
        let staged = self.staged(id)?;
        let mut staged = staged.lock().ok()?;
        let current = staged.as_mut()?;
        current.in_view(self)?;
        let matching = |menu: &&MenuSnapshot| {
            token < 0 && menu.token == token && !menu.plugin_closed && !menu.closing
        };
        let Some(menu) = [Some(&current.menu.current), current.menu.opening.as_ref()]
            .into_iter().flatten().find(matching) else {
            return Some(false);
        };
        if slots.iter().any(|(slot, _)| *slot >= menu.top.len())
            || !self.plugin_command(id, mailbox::Request::PluginInventory)?
        {
            return Some(false);
        }
        let batch = InventoryBatch { menu_slots: Some((token, slots)), ..Default::default() };
        batch.project_menu_slots(&mut current.menu.current);
        if let Some(opening) = &mut current.menu.opening {
            batch.project_menu_slots(opening);
        }
        current.inventory_batches.push_back(batch);
        Some(true)
    }

    pub fn plugin_menu_cursor(
        &self,
        id: i32,
        token: i32,
        cursor: Option<crate::player_data::Item>,
    ) -> Option<bool> {
        let staged = self.staged(id)?;
        let mut staged = staged.lock().ok()?;
        let current = staged.as_mut()?;
        current.in_view(self)?;
        let menu = &mut current.menu.current;
        let opening = current.menu.opening.as_mut().filter(|opening| opening.token == token);
        if token == 0 || token < 0 && menu.token != token && opening.is_none()
            || menu.token == token && menu.closing
        {
            return Some(false);
        }
        if !self.plugin_command(id, mailbox::Request::PluginInventory)? {
            return Some(false);
        }
        if menu.token == token {
            menu.cursor.clone_from(&cursor);
        }
        if let Some(opening) = opening {
            opening.cursor.clone_from(&cursor);
        }
        current.inventory_batches.push_back(InventoryBatch {
            cursor: Some((token, cursor)),
            ..Default::default()
        });
        Some(true)
    }

    /// Close whichever menu (vanilla container or plugin menu) is currently open.
    pub fn plugin_close_any_menu(&self, id: i32) -> Option<bool> {
        self.plugin_command(id, mailbox::Request::PluginCloseMenu(0))
    }

    /// Queue a vitals edit for the current player owner.
    pub fn plugin_set_vital(&self, id: i32, vital: PluginVital) -> Option<bool> {
        match vital {
            PluginVital::Health(value) => {
                if !value.is_finite() || value <= 0. {
                    return None;
                }
                let Some(view) = self.details(id) else {
                    return self.plugin_player_uuid(id).is_none().then_some(false);
                };
                if view.vitals.health <= 0. || value > view.max_health {
                    return None;
                }
            }
            PluginVital::Saturation(value) | PluginVital::Exhaustion(value)
                if !value.is_finite() =>
            {
                return None;
            }
            _ => {}
        }
        self.plugin_command(id, mailbox::Request::PluginSetVital(vital))
    }

    fn plugin_command(&self, id: i32, request: mailbox::Request) -> Option<bool> {
        let players = self.peers.upgrade()?;
        let mut peers = players.lock().ok()?;
        let Some(peer) = self.plugin_command_peer(&mut peers, id) else {
            return Some(false);
        };
        peer.command_send.try_send(request).ok()?;
        // Further effects must follow this non-effect plugin edit.
        peer.plugin_effect_batch = None;
        peer.inventory_batch_open = false;
        Some(true)
    }

    fn plugin_effect_command(&self, id: i32, edit: player_state::EffectEdit) -> Option<bool> {
        let players = self.peers.upgrade()?;
        let mut peers = players.lock().ok()?;
        let Some(peer) = self.plugin_command_peer(&mut peers, id) else {
            return Some(false);
        };
        if peer
            .plugin_effect_batch
            .as_ref()
            .is_some_and(|batch| batch.push(edit))
        {
            return Some(true);
        }
        let batch = Arc::new(player_state::EffectBatch::new(edit));
        peer.command_send
            .try_send(mailbox::Request::PluginEffects(batch.clone()))
            .ok()?;
        peer.plugin_effect_batch = Some(batch);
        peer.inventory_batch_open = false;
        Some(true)
    }

    fn plugin_command_peer<'a>(
        &self,
        peers: &'a mut BTreeMap<i32, Peer>,
        id: i32,
    ) -> Option<&'a mut Peer> {
        peers.get_mut(&id).filter(|peer| {
            self.dimension_key.as_deref().is_none_or(|key| key == &*peer.dimension_key)
                && !peer.quitting
                && peer.kick.get().is_none()
        })
    }

    // Projectile.getOwner only exposes a player still on this tick
    // thread. Release the roster lock before inspecting their live owner.
    /// Login IDs can change between ticks. Resolve stored shooter UUIDs
    /// once per owner tick before collision tests and damage attribution.
    pub(super) fn shot_owners(&self) -> std::collections::HashMap<[u8; 16], i32> {
        let Some(players) = self.peers.upgrade() else {
            return Default::default();
        };
        self.iter(&players.lock().unwrap())
            .filter(|(_, p)| p.pose.is_some() && !p.quitting && p.kick.get().is_none())
            .map(|(&id, p)| (p.profile.id, id))
            .collect()
    }

    // ThrownEnderpearl.findOwnerIncludingDeadPlayer uses getEntityInAnyDimension
    // and the server player list. Keep ordinary projectiles dimension-local.
    pub(super) fn pearl_owners(&self) -> std::collections::HashMap<[u8; 16], i32> {
        Self {
            dimension: None,
            dimension_key: None,
            ..self.clone()
        }
        .shot_owners()
    }

    pub(super) fn vibration_player(&self, id: i32) -> Option<bool> {
        let players = self.peers.upgrade()?;
        let peers = players.lock().ok()?;
        let p = self.peer(&peers, id)?;
        (p.mode != GameMode::Spectator && p.mob_active && !p.quitting)
            .then_some(p.metadata.flags & 2 != 0)
    }

    pub(super) fn vibration_players(&self) -> Vec<(i32, [u8; 16], Pose, bool)> {
        let Some(players) = self.peers.upgrade() else {
            return Vec::new();
        };
        let peers = players.lock().unwrap();
        self.iter(&peers)
            .filter(|(_, p)| {
                p.mode != GameMode::Spectator
                    && p.mob_active
                    && !p.quitting
                    && p.kick.get().is_none()
            })
            .filter_map(|(&id, p)| Some((id, p.profile.id, p.pose?.0, p.metadata.flags & 2 != 0)))
            .collect()
    }

    pub(super) fn shot_player(&self, id: i32, live: &TickWorld) -> Option<[u8; 16]> {
        let (uuid, entity) = {
            let players = self.peers.upgrade()?;
            let peers = players.lock().ok()?;
            let peer = self.peer(&peers, id)?;
            if peer.quitting || peer.kick.get().is_some() {
                return None;
            }
            (peer.profile.id, peer.entity.clone())
        };
        (!entity.is_retired() && live.owns(entity.attached_chunk()?)).then_some(uuid)
    }

    pub(super) fn return_owner(&self, id: i32, uuid: [u8; 16]) -> crate::thrown::ReturnOwner {
        use crate::thrown::ReturnOwner::*;
        let Some(players) = self.peers.upgrade() else {
            return Unavailable;
        };
        let peers = players.lock().unwrap();
        let Some(peer) = self
            .peer(&peers, id)
            .filter(|peer| peer.profile.id == uuid && !peer.quitting && peer.kick.get().is_none())
        else {
            return Unavailable;
        };
        if peer.metadata.dead || peer.mode == GameMode::Spectator {
            return DeadOrSpectator;
        }
        let Some((pose, _)) = peer.pose.filter(|_| peer.mob_active) else {
            return Unavailable;
        };
        let [x, y, z] = pose.pos;
        Eye([x, y + peer.metadata.geometry().eye(), z])
    }

    pub(super) fn angler(&self, id: i32, uuid: [u8; 16], live: &TickWorld) -> Option<[f64; 3]> {
        let (pos, entity) = {
            let players = self.peers.upgrade()?;
            let peers = players.lock().unwrap();
            let peer = self.peer(&peers, id)?;
            if peer.profile.id != uuid
                || peer.quitting
                || !peer.mob_active
                || peer.mode == GameMode::Spectator
                || peer.kick.get().is_some()
                || !peer.equipment[..2]
                    .iter()
                    .flatten()
                    .any(|item| item.id == "minecraft:fishing_rod")
            {
                return None;
            }
            (peer.pose?.0.pos, peer.entity.clone())
        };
        (!entity.is_retired() && live.owns(entity.attached_chunk()?)).then_some(pos)
    }

    pub(super) fn leash_holder(
        &self,
        uuid: [u8; 16],
        id: Option<i32>,
        live: &TickWorld,
    ) -> Option<(crate::mobs::Target, [f64; 3], bool)> {
        let (target, motion, entity) = {
            let players = self.peers.upgrade()?;
            let peers = players.lock().unwrap();
            let (id, peer) = if let Some(id) = id {
                (id, self.peer(&peers, id)?)
            } else {
                let (&id, peer) = self.iter(&peers).find(|(_, p)| p.profile.id == uuid)?;
                (id, peer)
            };
            if peer.profile.id != uuid || peer.quitting {
                return None;
            }
            (
                peer.mob_target(id)?,
                peer.metadata.movement.map(f64::from_bits),
                peer.entity.clone(),
            )
        };
        (!entity.is_retired()).then_some((target, motion, live.owns(entity.attached_chunk()?)))
    }

    pub(super) fn witch_target(
        &self,
        id: i32,
        live: &TickWorld,
    ) -> Option<(WitchTarget, [f64; 3])> {
        let (target, motion, entity) = {
            let players = self.peers.upgrade()?;
            let peers = players.lock().ok()?;
            let p = self.peer(&peers, id)?;
            if p.quitting || !p.mob_target(id)?.vulnerable {
                return None;
            }
            (
                p.metadata.witch,
                p.metadata.movement.map(f64::from_bits),
                p.entity.clone(),
            )
        };
        (!entity.is_retired() && live.owns(entity.attached_chunk()?)).then_some((target, motion))
    }

    pub(super) fn chest_viewer(&self, id: i32, uuid: [u8; 16]) -> Option<([f64; 3], bool)> {
        let players = self.peers.upgrade()?;
        let peers = players.lock().unwrap();
        let peer = self.peer(&peers, id)?;
        if peer.profile.id != uuid
            || peer.quitting
            || !peer.mob_active
            || peer.mode == GameMode::Spectator
            || peer.kick.get().is_some()
        {
            return None;
        }
        let mut eye = peer.pose?.0.pos;
        eye[1] += peer.metadata.geometry().eye();
        Some((eye, peer.mode == GameMode::Creative))
    }

    pub(in crate::play) fn current_id(&self, uuid: [u8; 16]) -> Option<i32> {
        let players = self.peers.upgrade()?;
        let peers = players.lock().unwrap();
        peers.iter().find_map(|(&id, p)| {
            (p.profile.id == uuid && !p.quitting && self.dimension_key.as_deref().is_none_or(|key| key == &*p.dimension_key))
                .then_some(id)
        })
    }

    /// Read the staged selected hand, including changes not yet flushed to
    /// tracking peers. Drop the roster lock before taking the staging lock.
    pub(super) fn loot_player(&self, uuid: [u8; 16]) -> Option<crate::mobs::LootPlayer> {
        let (id, attributes, staged) = {
            let players = self.peers.upgrade()?;
            let peers = players.lock().unwrap();
            let (&id, peer) = peers.iter().find(|(_, p)| p.profile.id == uuid)?;
            if peer.quitting || peer.kick.get().is_some() {
                return None;
            }
            (id, peer.attribute_values.clone(), peer.staged.upgrade()?)
        };
        let staged = staged.lock().unwrap();
        let current = staged.as_ref()?.in_view(self)?;
        let luck = attributes.value(
            crate::attributes::Key::Luck,
            &current.metadata.attributes.luck.native(),
        );
        Some(crate::mobs::LootPlayer {
            id,
            pos: current.pose.pos,
            equipment: current.equipment.clone(),
            luck: luck as f32,
        })
    }

    pub(super) fn shooter_name(&self, id: i32, uuid: [u8; 16]) -> Option<String> {
        let players = self.peers.upgrade()?;
        let peers = players.lock().unwrap();
        let peer = self.peer(&peers, id)?;
        if peer.profile.id != uuid || peer.quitting {
            return None;
        }
        Some(peer.profile.name.clone())
    }

    pub(super) fn mob_target_name(&self, id: i32) -> Option<String> {
        let players = self.peers.upgrade()?;
        let peers = players.lock().unwrap();
        let peer = self.peer(&peers, id)?;
        (!peer.quitting && peer.mob_target(id)?.vulnerable).then(|| peer.profile.name.clone())
    }

    pub(super) fn piglin_player(&self, id: i32) -> Option<([u8; 16], bool)> {
        let players = self.peers.upgrade()?;
        let peers = players.lock().unwrap();
        let player = self.peer(&peers, id)?;
        let safe = player.equipment[2..].iter().flatten().any(|piece| {
            matches!(
                piece.id.as_str(),
                "minecraft:golden_boots"
                    | "minecraft:golden_leggings"
                    | "minecraft:golden_chestplate"
                    | "minecraft:golden_helmet"
            )
        });
        (!player.quitting).then_some((player.profile.id, safe))
    }

    pub(super) fn enderman_peaceful_player(&self, uuid: [u8; 16]) -> bool {
        let Some(players) = self.peers.upgrade() else {
            return false;
        };
        self.iter(&players.lock().unwrap()).any(|(_, peer)| {
            peer.profile.id == uuid && matches!(peer.mode, GameMode::Creative | GameMode::Spectator)
        })
    }

    pub(super) fn mob_view(&self, id: i32) -> Option<([f32; 2], Option<[i32; 3]>)> {
        let players = self.peers.upgrade()?;
        let peers = players.lock().unwrap();
        let peer = self.peer(&peers, id)?;
        (peer.mob_active && !peer.quitting)
            .then_some((peer.pose?.0.rotation, peer.metadata.sleeping_pos))
    }

    pub(super) fn enderman_view(&self, id: i32) -> Option<([u8; 16], [f32; 2], bool)> {
        let players = self.peers.upgrade()?;
        let peers = players.lock().unwrap();
        let peer = self.peer(&peers, id)?;
        let rotation = peer.pose?.0.rotation;
        let mask = peer.equipment[5]
            .as_ref()
            .is_some_and(|helmet| helmet.id == "minecraft:carved_pumpkin");
        Some((peer.profile.id, rotation, mask))
    }

    pub(super) fn owner_threat(&self, owner: i32, now: i64) -> Option<(i32, [u8; 16])> {
        let players = self.peers.upgrade()?;
        let peers = players.lock().unwrap();
        let peer = self.peer(&peers, owner)?;
        let hit = peer.mob_threat?;
        (hit.dimension == peer.dimension && hit.recent(now)).then_some((hit.id, hit.uuid))
    }

    pub(super) fn wolf_owner_combat(
        &self,
        owner: i32,
        now: i64,
    ) -> (Option<CombatMemory>, Option<CombatMemory>) {
        let Some(players) = self.peers.upgrade() else {
            return (None, None);
        };
        let peers = players.lock().unwrap();
        let Some(peer) = self.peer(&peers, owner).filter(|p| p.mob_active && !p.quitting) else {
            return (None, None);
        };
        let eligible = |hit: &CombatMemory| hit.dimension == peer.dimension && hit.recent(now);
        (
            peer.mob_threat.filter(|hit| {
                eligible(hit)
                    && peer.wolf_last_damage.is_some_and(|(tick, excluded)| {
                        !excluded && (0..=100).contains(&now.saturating_sub(tick))
                    })
            }),
            peer.player_attack.filter(eligible),
        )
    }

    // RegionizedWorldData.getRandomLocalPlayer selects living players,
    // including spectators. Drop the roster lock before resolving ownership.
    pub(super) fn spawner_players(&self, live: &TickWorld) -> Vec<[i32; 3]> {
        let Some(players) = self.peers.upgrade() else {
            return Vec::new();
        };
        let mut positions: Vec<_> = self
            .iter(&players.lock().unwrap())
            .filter(|(_, p)| p.mob_active && !p.quitting && p.kick.get().is_none())
            .filter_map(|(_, p)| Some(p.pose?.0.pos.map(|n| n.floor() as i32)))
            .collect();
        positions.retain(|&[x, _, z]| live.owns(ChunkPos::new(x >> 4, z >> 4)));
        positions
    }

    // PatrolSpawner chooses from local players before the spectator check.
    // Release the roster lock before querying region ownership.
    pub(super) fn patrol_players(&self, live: &TickWorld, out: &mut Vec<PatrolPlayer>) {
        out.clear();
        if let Some(players) = self.peers.upgrade() {
            let peers = players.lock().unwrap();
            out.extend(
                self.iter(&peers)
                    .filter(|(_, p)| p.mob_active && !p.quitting && p.kick.get().is_none())
                    .filter_map(|(&id, p)| {
                        Some(PatrolPlayer {
                            id,
                            center: p.pose?.0.pos.map(|v| v.floor() as i32),
                            spectator: p.mode == GameMode::Spectator,
                            delay: p.patrol_delay.clone(),
                        })
                    }),
            );
        }
        out.retain(|player| {
            let [x, _, z] = player.center;
            live.owns(ChunkPos::new(x >> 4, z >> 4))
        });
    }

    pub(in crate::play) fn is_hero(&self, id: i32) -> bool {
        let Some(players) = self.peers.upgrade() else {
            return false;
        };
        self.peer(&players.lock().unwrap(), id).is_some_and(|p| {
            p.metadata.hero
                && p.mob_active
                && !p.quitting
                && p.kick.get().is_none()
                && p.mode != GameMode::Spectator
                && p.pose.is_some()
        })
    }

    // PlayerSensor first selects the nearest visible player, who need
    // not be a hero. Skip the whole scan when no gift is possible.
    pub(in crate::play) fn village_players(&self) -> Vec<VillagePlayer> {
        let Some(players) = self.peers.upgrade() else {
            return Vec::new();
        };
        let peers = players.lock().unwrap();
        if !self.iter(&peers).any(|(_, p)| p.metadata.hero) {
            return Vec::new();
        }
        self.iter(&peers)
            .filter_map(|(&id, p)| {
                if !p.mob_active
                    || p.quitting
                    || p.kick.get().is_some()
                    || p.mode == GameMode::Spectator
                {
                    return None;
                }
                let pos = p.pose?.0.pos;
                let mut range: f64 = 16.;
                if p.metadata.flags & 2 != 0 {
                    range *= 0.8;
                }
                if p.metadata.flags & 32 != 0 {
                    let armor = p.equipment[2..].iter().flatten().count() as f32 / 4.;
                    range *= 0.7 * f64::from(armor.max(0.1));
                }
                Some(VillagePlayer {
                    id,
                    pos,
                    eyes: [pos[0], pos[1] + p.metadata.geometry().eye(), pos[2]],
                    hero: p.metadata.hero,
                    range: range.max(2.),
                })
            })
            .collect()
    }

    pub(super) fn dead_mob_targets(&self, live: &TickWorld) -> std::collections::HashSet<i32> {
        let Some(players) = self.peers.upgrade() else {
            return Default::default();
        };
        let peers = players.lock().unwrap();
        self.iter(&peers)
            .filter(|(_, p)| {
                p.metadata.dead && p.entity.attached_chunk().is_some_and(|pos| live.owns(pos))
            })
            .map(|(&id, _)| id)
            .collect()
    }

    pub(super) fn mob_targets(&self) -> Vec<crate::mobs::Target> {
        let Some(players) = self.peers.upgrade() else {
            return Vec::new();
        };
        self.iter(&players.lock().unwrap())
            .filter_map(|(&id, peer)| peer.mob_target(id))
            .collect()
    }

    pub(super) fn dragon_fireball_targets(
        &self,
    ) -> Vec<(i32, [f64; 3], crate::registry::CollisionBox)> {
        let Some(players) = self.peers.upgrade() else {
            return Vec::new();
        };
        self.iter(&players.lock().unwrap())
            .filter(|(_, peer)| peer.mob_active && !peer.quitting && peer.kick.get().is_none())
            .filter_map(|(&id, peer)| {
                let pos = peer.pose?.0.pos;
                Some((id, pos, peer.metadata.geometry().body(pos)))
            })
            .collect()
    }

    pub(super) fn mob_combat_targets(
        &self,
    ) -> (
        Vec<crate::mobs::Target>,
        HashMap<i32, crate::mobs::PlayerVisibility>,
    ) {
        let Some(players) = self.peers.upgrade() else {
            return Default::default();
        };
        let players = players.lock().unwrap();
        let mut targets = Vec::new();
        let mut visibility = HashMap::new();
        for (&id, peer) in self.iter(&players) {
            if let Some(target) = peer.mob_target(id) {
                targets.push(target);
                let profile = crate::mobs::PlayerVisibility::new(
                    peer.metadata.flags,
                    peer.equipment[2..].iter().flatten().count(),
                    peer.equipment[5].as_ref().map(|head| head.id.as_str()),
                );
                if profile.affects_range() {
                    visibility.insert(id, profile);
                }
            }
        }
        (targets, visibility)
    }

    pub(super) fn swimmers(&self, live: &TickWorld) -> std::collections::HashSet<i32> {
        let Some(players) = self.peers.upgrade() else {
            return Default::default();
        };
        let peers = players.lock().unwrap();
        self.iter(&peers)
            .filter(|(_, p)| {
                p.metadata.flags & 16 != 0
                    && p.mob_active
                    && p.mode != GameMode::Spectator
                    && p.entity.attached_chunk().is_some_and(|pos| live.owns(pos))
            })
            .map(|(&id, _)| id)
            .collect()
    }

    // The flight may be several regions from its owner. Hand off to the
    // same login whose UUID was resolved before the step. Never block an
    // owner waiting for the player, a chunk load or a plugin callback.
    pub(super) fn land_pearl(&self, id: i32, shooter: [u8; 16], impact: PearlImpact) -> bool {
        let Some(players) = self.peers.upgrade() else {
            return false;
        };
        players.lock().unwrap().get(&id).is_some_and(|peer| {
            peer.profile.id == shooter
                && !peer.quitting
                && peer.kick.get().is_none()
                && peer
                    .pearl
                    .try_send(PearlDelivery {
                        dimension: self.dimension_key.clone().unwrap_or_else(|| peer.dimension_key.clone()),
                        projectile: impact.projectile,
                        uuid: impact.uuid,
                        destination: impact.destination,
                    })
                    .is_ok()
        })
    }

    pub(super) fn thrown_impact(&self, id: i32, point: [f64; 3]) {
        let Some(players) = self.peers.upgrade() else {
            return;
        };
        let peers = players.lock().unwrap();
        if let Some(peer) = self.peer(&peers, id)
            && peer.mob_active
            && peer.mode != GameMode::Spectator
            && peer.kick.get().is_none()
            && let Some((pose, _)) = peer.pose
        {
            // Canvas applies this independently of zero-damage hurt and
            // creative immunity. Delivery stays bounded to this login.
            let hit = ThrownImpact {
                point,
                tick: peer.pose_tick,
            };
            if hit.touches(&peer.metadata.geometry().body(pose.pos)) {
                admit_gameplay(&peer.gameplay_overloaded, &peer.thrown, hit);
            }
        }
    }

    pub(super) fn mob_strike(&self, strike: crate::mobs::Strike) {
        self.mob_contact(MobContact::Attack, strike);
    }

    pub(super) fn mob_contact(&self, contact: MobContact, strike: crate::mobs::Strike) {
        let Some(players) = self.peers.upgrade() else {
            return;
        };
        let peers = players.lock().unwrap();
        if let Some(peer) = self.peer(&peers, strike.target)
            && peer.mob_target(strike.target).is_some_and(|t| {
                t.vulnerable
                    || matches!(
                        contact,
                        MobContact::Axolotl(_) | MobContact::Dolphin | MobContact::Nautilus(_)
                    )
            })
        {
            // A slow or retiring connection must never stall a region.
            admit_gameplay(
                &peer.gameplay_overloaded,
                &peer.mob_strikes,
                (contact, strike),
            );
        }
    }

    pub fn get(&self, uuid: [u8; 16]) -> Option<EntityHandle> {
        let players = self.peers.upgrade()?;
        let players = players.lock().ok()?;
        let (_, peer) = self
            .iter(&players)
            .find(|(_, peer)| peer.profile.id == uuid)?;
        Some(peer.entity.clone())
    }

    // Slot::set_mob_active also tracks death, loading and teleport waits.
    // Never hold the roster lock while checking the entity or its pose.
    pub(super) fn block_user(
        &self,
        id: i32,
        view: Option<ChunkPos>,
        pos: [i32; 3],
        buffer: f64,
    ) -> Option<GameMode> {
        let entity = {
            let players = self.peers.upgrade()?;
            let peers = players.lock().ok()?;
            let peer = self.peer(&peers, id)?;
            if !peer.mob_active || peer.kick.get().is_some() {
                return None;
            }
            peer.entity.clone()
        };
        let state = self.state(id)?;
        let [x, _, z] = state.location.pos;
        let center = ChunkPos::new(x.floor() as i32 >> 4, z.floor() as i32 >> 4);
        if view.is_some_and(|k| k != center) || state.mode == GameMode::Spectator {
            return None;
        }
        // Player.isWithinBlockInteractionRange tests eye to nearest point
        // of the block's unit cube, including the menu-specific buffer.
        let reach = buffer
            + if state.mode == GameMode::Creative {
                5.
            } else {
                4.5
            };
        let distance = [x, state.location.pos[1] + state.eye_height, z]
            .into_iter()
            .zip(pos)
            .map(|(eye, cell)| {
                let min = f64::from(cell);
                (eye - eye.clamp(min, min + 1.)).powi(2)
            })
            .sum::<f64>();
        if distance < reach * reach {
            entity.while_attached(center, || state.mode)
        } else {
            None
        }
    }

    fn staged(&self, id: i32) -> Option<Arc<Mutex<Option<Staged>>>> {
        // The publisher takes the staging lock before the roster lock.
        let players = self.peers.upgrade()?;
        let peers = players.lock().ok()?;
        self.peer(&peers, id)?.staged.upgrade()
    }

    /// Requires PlaySettings.player_details. The handle cannot outlive the
    /// roster, but a copy of a previous snapshot remains safe to inspect.
    pub fn details(&self, id: i32) -> Option<PlayerDetails> {
        let staged = self.staged(id)?;
        let staged = staged.lock().ok()?;
        staged.as_ref()?.in_view(self)?.details.as_deref().cloned()
    }

    pub(super) fn serialized_data(&self, id: i32) -> Option<Arc<crate::nbt::Compound>> {
        let staged = self.staged(id)?;
        let staged = staged.lock().ok()?;
        staged.as_ref()?.in_view(self)?.serialized_data.clone()
    }

    pub fn living_state(&self, id: i32) -> Option<PlayerLivingState> {
        let staged = self.staged(id)?;
        let staged = staged.lock().ok()?;
        let data = staged.as_ref()?.in_view(self)?.metadata;
        Some(PlayerLivingState {
            living: data.living,
            riding: data.vehicle.is_some(),
            arrows: data.arrow_count,
            stingers: data.stinger_count,
            absorption: f32::from_bits(data.absorption_bits),
        })
    }

    /// Read the latest staged snapshot, including changes not published to
    /// other connections until the next entity tick. IDs are per login.
    pub(super) fn dimensions(&self, id: i32) -> Option<[f64; 2]> {
        let staged = self.staged(id)?;
        let staged = staged.lock().ok()?;
        Some(
            staged
                .as_ref()?
                .in_view(self)?
                .metadata
                .geometry()
                .dimensions(),
        )
    }

    pub fn state(&self, id: i32) -> Option<PlayerControlState> {
        let staged = self.staged(id)?;
        let staged = staged.lock().ok()?;
        let player = staged.as_ref()?.in_view(self)?;
        let data = player.metadata;
        Some(PlayerControlState {
            dimension: player.dimension,
            location: player.pose.into(),
            grounded: player.pose.grounded,
            eye_height: data.geometry().eye(),
            mode: player.mode,
            flying: data.flying,
            input: data.input,
            flags: data.flags,
            stance: data.stance as u8,
            air: data.air,
            frozen: data.frozen,
        })
    }
}

impl Roster {
    pub(in crate::play) fn announce_component(&self, message: Vec<u8>) {
        let message: Arc<[u8]> = message.into();
        for peer in self.peers.lock().unwrap().values() {
            if peer.pose.is_some() && peer.chat_visibility != ChatVisibility::Hidden {
                let _ = peer.announcements.try_send(message.clone());
            }
        }
    }

    pub(in crate::play) fn announce_admin_component(
        &self,
        issuer: i32,
        message: Vec<u8>,
        permissions: Option<&super::PlayerPermissions>,
    ) {
        let message: Arc<[u8]> = message.into();
        let recipients: Vec<_> = self.peers.lock().unwrap().iter()
            .filter(|(id, peer)| {
                **id != issuer && peer.pose.is_some() && !peer.quitting
                    && peer.kick.get().is_none() && peer.chat_visibility != ChatVisibility::Hidden
            })
            .map(|(&id, peer)| (id, peer.profile.id, peer.entity.clone(), peer.announcements.clone()))
            .collect();
        for (id, uuid, entity, output) in recipients {
            let operator = self.operators.as_ref().is_some_and(|ops| ops.level(uuid).is_some());
            if let Some(check) = permissions.cloned() {
                let message = message.clone();
                // Bukkit permissions must be queried on the recipient's current owner.
                entity.execute(1, move |_| {
                    if check(id, "minecraft.admin.command_feedback").unwrap_or(operator) {
                        let _ = output.try_send(message.clone());
                    }
                }, None);
            } else if operator {
                let _ = output.try_send(message.clone());
            }
        }
    }

    /// Bound concurrent sessions by the number of distinct bypass UUIDs at
    /// startup. Console grants always start without a bypass. The advertised
    /// player limit stays unchanged and lab sessions retain their hard cap.
    pub(super) fn configure_limit(
        &mut self,
        max_players: usize,
        root: Option<&std::path::Path>,
        caps: ([i32; 7], [i32; 7]),
    ) -> usize {
        let extra = if root.is_some() {
            self.operators.as_ref().map_or(0, |ops| ops.bypass_count())
        } else {
            0
        };
        self.limits = Arc::new(super::limits::Limits::new(max_players, extra, root, caps));
        self.limits.capacity()
    }

    pub fn entities(&self) -> PlayerEntities {
        PlayerEntities {
            limits: self.limits.clone(),
            peers: Arc::downgrade(&self.peers),
            checkpoints: Arc::downgrade(&self.checkpoints),
            tab_roster: Arc::downgrade(&self.tab_roster),
            dimension: None,
            dimension_key: None,
        }
    }

    pub fn entities_for(&self, dimension: BuiltinDimension) -> PlayerEntities {
        PlayerEntities {
            dimension: Some(dimension),
            dimension_key: Some(Arc::from(dimension.id())),
            ..self.entities()
        }
    }

    pub(super) fn entities_in(&self, world: &World) -> PlayerEntities {
        PlayerEntities {
            dimension: Some(world.dimension()),
            dimension_key: Some(Arc::from(world.dimension_key())),
            ..self.entities()
        }
    }

    /// Resolve command targets by login identity. A connecting caller
    /// can see itself before the first pose has been published.
    pub(super) fn waypoints(
        &self,
        dimension: BuiltinDimension,
        sender: Option<i32>,
    ) -> Vec<(String, [f64; 3], Option<i32>)> {
        let peers = self.peers.lock().unwrap();
        let viewer = sender.and_then(|id| peers.get(&id));
        peers
            .iter()
            .filter_map(|(&id, peer)| {
                let (pose, _) = peer.pose?;
                if peer.dimension != dimension
                    || peer.kick.get().is_some()
                    || viewer.is_some_and(|v| !v.visibility.sees(id, &peer.visibility))
                    || (!peer.transmits() && peer.waypoint.revision == 0)
                {
                    return None;
                }
                Some((peer.profile.name.clone(), pose.pos, peer.waypoint.color))
            })
            .collect()
    }

    pub(super) fn boss_targets(&self, sender: Option<[u8; 16]>) -> Vec<([u8; 16], String)> {
        self.peers
            .lock()
            .unwrap()
            .values()
            .filter(|peer| {
                (peer.pose.is_some() || Some(peer.profile.id) == sender)
                    && peer.kick.get().is_none()
            })
            .map(|peer| (peer.profile.id, peer.profile.name.clone()))
            .collect()
    }

    // EntityReference resolves the currently connected player by UUID.
    // Return a handle so ownership can be checked outside the roster lock.
    pub(super) fn credit_player(
        &self,
        uuid: [u8; 16],
        dimension: BuiltinDimension,
    ) -> Option<(String, EntityHandle)> {
        let peers = self.peers.lock().unwrap();
        let peer = peers.values().find(|p| {
            p.dimension == dimension
                && p.profile.id == uuid
                && p.pose.is_some()
                && p.kick.get().is_none()
        })?;
        Some((peer.profile.name.clone(), peer.entity.clone()))
    }

    pub(super) fn team_targets(&self) -> Vec<(String, BoardMember)> {
        self.peers
            .lock()
            .unwrap()
            .values()
            .filter(|peer| peer.pose.is_some())
            .map(|peer| self.board_member(peer))
            .collect()
    }

    /// Bind each target to its current login. Reconnecting never inherits
    /// queued messages or pending teleports.
    pub(super) fn command_targets(
        &self,
        sender: Option<i32>,
        target: &str,
    ) -> Vec<(String, mpsc::SyncSender<mailbox::Request>)> {
        self.peers
            .lock()
            .unwrap()
            .iter()
            .filter(|(id, peer)| {
                peer.pose.is_some()
                    && peer.kick.get().is_none()
                    && !peer.quitting
                    && match target {
                        "@a" => true,
                        "@s" => sender == Some(**id),
                        name => name.eq_ignore_ascii_case(&peer.profile.name),
                    }
            })
            .map(|(_, peer)| (peer.profile.name.clone(), peer.command_send.clone()))
            .collect()
    }

    pub(super) fn chat_targets(&self, sender: i32, target: &str) -> Vec<(i32, String)> {
        self.peers
            .lock()
            .unwrap()
            .iter()
            .filter(|(id, peer)| {
                peer.pose.is_some()
                    && peer.kick.get().is_none()
                    && !peer.quitting
                    && match target {
                        "@a" => true,
                        "@s" => sender == **id,
                        name => name.eq_ignore_ascii_case(&peer.profile.name),
                    }
            })
            .map(|(&id, p)| (id, p.profile.name.clone()))
            .collect()
    }

    pub(super) fn command_recipients(
        &self,
        except: Option<i32>,
    ) -> Vec<mpsc::SyncSender<mailbox::Request>> {
        self.peers
            .lock()
            .unwrap()
            .iter()
            .filter(|(id, peer)| {
                Some(**id) != except && peer.pose.is_some() && peer.kick.get().is_none()
            })
            .map(|(_, peer)| peer.command_send.clone())
            .collect()
    }

    // TeleportUtils captures the destination on its owner. Never retain
    // the roster lock across dispatch, bind a new login, or use coordinates
    // from one level with the identity of another.
    pub(super) fn teleport_destination(&self, name: &str) -> Option<mailbox::Action> {
        if TickWorld::is_worker() {
            return None;
        }
        let (name, dimension, owner, entity, staged, kick) = {
            let peers = self.peers.lock().unwrap();
            let peer = peers
                .values()
                .find(|p| p.pose.is_some() && p.profile.name.eq_ignore_ascii_case(name))?;
            (
                peer.profile.name.clone(),
                peer.dimension_key.clone(),
                peer.live.upgrade()?,
                peer.entity.clone(),
                peer.staged.upgrade()?,
                peer.kick.clone(),
            )
        };
        let chunk = entity.attached_chunk()?;
        Slot::on_region(&owner, chunk, move || {
            let state = staged.lock().unwrap();
            let player = state.as_ref()?;
            if player.dimension_key != dimension || player.pose.chunk() != chunk || kick.get().is_some()
            {
                return None;
            }
            entity.while_attached(chunk, || {
                mailbox::Action::Teleport(Some(name), dimension, player.pose.into())
            })
        })
        .ok()?
    }

    pub(super) fn command_target(&self, name: &str) -> Option<mpsc::SyncSender<mailbox::Request>> {
        self.peers
            .lock()
            .unwrap()
            .values()
            .find(|peer| {
                peer.pose.is_some()
                    && peer.kick.get().is_none()
                    && peer.profile.name.eq_ignore_ascii_case(name)
            })
            .map(|peer| peer.command_send.clone())
    }

    pub fn online(&self) -> usize {
        self.peers
            .lock()
            .unwrap()
            .values()
            .filter(|peer| peer.pose.is_some())
            .count()
    }

    pub fn status(&self, limit: usize) -> StatusPlayers {
        if limit == 0 {
            return StatusPlayers {
                maximum: self.limits.maximum(),
                online: self.online(),
                sample: Vec::new(),
            };
        }
        // MinecraftServer.buildPlayerStatus chooses a contiguous window,
        // substitutes anonymous profiles, then shuffles that window.
        let mut random = LegacyRandomSource::new(getrandom::u64().unwrap_or_default() as i64);
        let peers = self.peers.lock().unwrap();
        let published = peers.values().filter(|peer| peer.pose.is_some());
        let online = published.clone().count();
        let size = online.min(limit);
        let offset = if online > size {
            random.next_bounded((online - size + 1) as i32) as usize
        } else {
            0
        };
        let mut sample: Vec<_> = published
            .skip(offset)
            .take(size)
            .map(|peer| {
                if peer.allow_listing {
                    ListedPlayer {
                        id: operators::format_uuid(peer.profile.id),
                        name: peer.profile.name.clone(),
                    }
                } else {
                    ListedPlayer {
                        id: operators::format_uuid([0; 16]),
                        name: "Anonymous Player".into(),
                    }
                }
            })
            .collect();
        drop(peers);
        for n in (2..=size).rev() {
            sample.swap(n - 1, random.next_bounded(n as i32) as usize);
        }
        StatusPlayers {
            maximum: self.limits.maximum(),
            online,
            sample,
        }
    }

    pub(super) fn attribute_values(
        &self,
        id: i32,
        uuid: [u8; 16],
    ) -> Option<crate::attributes::Attributes> {
        let peers = self.peers.lock().unwrap();
        let peer = peers
            .get(&id)
            .filter(|p| p.profile.id == uuid && !p.quitting)?;
        Some(peer.attribute_values.clone())
    }

    pub(super) fn selector_state(&self, id: i32, uuid: [u8; 16]) -> Option<SelectorState> {
        let peers = self.peers.lock().unwrap();
        let p = peers
            .get(&id)
            .filter(|p| p.profile.id == uuid && !p.quitting)?;
        Some((
            p.mode,
            p.selector_level,
            p.pose?.0.rotation,
            p.scoreboard_tags.clone(),
        ))
    }

    pub(super) fn on_command_player<T: Send + 'static>(
        &self,
        id: i32,
        uuid: [u8; 16],
        op: impl FnOnce() -> T + Send + 'static,
    ) -> io::Result<Option<T>> {
        let (entity, live) = {
            let peers = self.peers.lock().unwrap();
            let Some(peer) = peers
                .get(&id)
                .filter(|p| p.profile.id == uuid && !p.quitting)
            else {
                return Ok(None);
            };
            (peer.entity.clone(), peer.live.upgrade())
        };
        let (Some(live), Some(chunk)) = (live, entity.attached_chunk()) else {
            return Ok(None);
        };
        Slot::on_region(&live, chunk, move || entity.while_attached(chunk, op))
    }

    pub(super) fn command_tags<R: Send + 'static>(
        &self,
        id: i32,
        uuid: [u8; 16],
        op: impl FnOnce(&mut crate::auxiliary::EntityTags) -> R + Send + 'static,
    ) -> Option<R> {
        let (entity, live, tags) = {
            let peers = self.peers.lock().unwrap();
            let peer = peers
                .get(&id)
                .filter(|p| p.profile.id == uuid && !p.quitting)?;
            (
                peer.entity.clone(),
                peer.live.upgrade()?,
                peer.scoreboard_tags.clone(),
            )
        };
        let key = entity.attached_chunk()?;
        Slot::on_region(&live, key, move || {
            entity.while_attached(key, || op(&mut tags.lock().unwrap()))
        })
        .ok()?
    }

    pub fn snapshots(&self) -> Vec<PlayerSnapshot> {
        self.peers
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(&id, peer)| {
                let (pose, region) = peer.pose?;
                Some(PlayerSnapshot {
                    name: peer.profile.name.clone(),
                    uuid: peer.profile.id,
                    id,
                    dimension: peer.dimension,
                    pos: pose.pos,
                    region,
                })
            })
            .collect()
    }

    pub(in crate::play) fn address_names(&self, address: std::net::IpAddr) -> Vec<String> {
        self.peers
            .lock()
            .unwrap()
            .values()
            .filter(|p| p.pose.is_some() && p.address == Some(address))
            .map(|p| p.profile.name.clone())
            .collect()
    }

    pub(in crate::play) fn player_address(&self, name: &str) -> Option<std::net::IpAddr> {
        self.peers
            .lock()
            .unwrap()
            .values()
            .find(|p| p.pose.is_some() && p.profile.name.eq_ignore_ascii_case(name))?
            .address
    }

    pub(in crate::play) fn player_stream_diagnostics(
        &self,
    ) -> Vec<(String, BuiltinDimension, StreamDiagnostics)> {
        self.peers
            .lock()
            .unwrap()
            .values()
            .filter(|peer| !peer.quitting)
            .map(|peer| {
                (
                    peer.profile.name.clone(),
                    peer.dimension,
                    *peer.stream_diagnostics.lock().unwrap(),
                )
            })
            .collect()
    }

    fn duplicate(peers: &BTreeMap<i32, Peer>, profile: &Profile) -> bool {
        peers.values().any(|peer| {
            peer.profile.id == profile.id || peer.profile.name.eq_ignore_ascii_case(&profile.name)
        })
    }

    fn capacity_state(&self, peers: &BTreeMap<i32, Peer>, uuid: [u8; 16]) -> (bool, bool) {
        let counted = peers
            .values()
            .filter(|peer| peer.counted_against_limit)
            .count();
        let ordinary_slot = counted < self.limits.maximum();
        let full = peers.len() >= self.limits.capacity()
            || (!ordinary_slot
                && !self
                    .operators
                    .as_ref()
                    .is_some_and(|ops| ops.can_bypass_player_limit(uuid)));
        (ordinary_slot, full)
    }

    pub(super) fn login_denial(&self, profile: &Profile) -> Option<super::LoginDenial> {
        let peers = self.peers.lock().unwrap();
        if !Self::duplicate(&peers, profile) && self.capacity_state(&peers, profile.id).1 {
            Some(Self::full_denial())
        } else {
            None
        }
    }

    pub(super) fn request_duplicate_disconnect(&self, id: i32) {
        let mut component = crate::nbt::Compound::new();
        component.insert(
            "translate",
            crate::nbt::Tag::String("multiplayer.disconnect.duplicate_login".into()),
        );
        if let Ok(reason) = crate::nbt::write_network(&crate::nbt::Tag::Compound(component)) {
            self.entities().request_kick(id, reason, "DUPLICATE_LOGIN".into());
        }
    }

    fn full_denial() -> super::LoginDenial {
        super::LoginDenial::text(super::LoginDenialKind::Full, super::RESERVATION_DENIED)
    }

    #[cfg(test)]
    pub fn reserve(&self, world: &World, profile: &Profile) -> io::Result<Option<Slot>> {
        Ok(self
            .reserve_from(world, profile, None, false)?
            .map(|(slot, _)| slot))
    }

    pub(super) fn reserve_from(
        &self,
        world: &World,
        profile: &Profile,
        handshake: Option<crate::status::Handshake>,
        plugin_login: bool,
    ) -> io::Result<Option<(Slot, Option<super::LoginDenial>)>> {
        let Some(_arrival) = world.mount.arrive() else {
            return Ok(None);
        };
        let mut peers = self.peers.lock().unwrap();
        if Self::duplicate(&peers, profile) {
            return Ok(None);
        }
        // Extra admissions stay uncounted for the life of the connection.
        let (ordinary_slot, full) = self.capacity_state(&peers, profile.id);
        if full && !plugin_login {
            return Ok(None);
        }
        let counted_against_limit = ordinary_slot && !full;
        let (entity, region_samples) = world
            .live
            .spawn_player(world.spawn().chunk(), NonZeroUsize::new(32).unwrap())
            .map_err(io::Error::other)?;
        let id = i32::try_from(entity.id()).map_err(io::Error::other)?;
        let (events, notifications) = mpsc::sync_channel(128);
        let (hits, incoming_hits) = mpsc::sync_channel(combat::CAPACITY);
        let (strikes, mob_strikes) = mpsc::sync_channel(MOB_STRIKE_CAPACITY);
        let (pearl, pearls) = mpsc::sync_channel(THROWN_CAPACITY);
        let (thrown, thrown_impacts) = mpsc::sync_channel(THROWN_CAPACITY);
        let (splash, splashes) = mpsc::sync_channel(THROWN_CAPACITY);
        let (block_lift, block_lifts) = mpsc::sync_channel(BLOCK_LIFT_CAPACITY);
        let effects = Arc::new(effects::Inbox::default());
        let spawnpoint = Arc::new(Mutex::new(spawnpoint::Mailbox::default()));
        let distances = Arc::new(distances::Distances::new(world));
        let visibility = Arc::new(visibility::Visibility::default());
        let channels = Arc::new(Mutex::new(channels::Channels::default()));
        let presentation = Arc::new(presentation::Presentation::default());
        let stat_awards = Arc::new(statistics::Pending::default());
        let (latency_tx, latency) = mpsc::sync_channel(1);
        let (messages, inbox) = mpsc::sync_channel(128);
        let (player_chat, chat_inbox) = mpsc::sync_channel(128);
        let (announcements, received) = mpsc::sync_channel(128);
        let command_refresh = Arc::new(AtomicBool::new(false));
        let (command_send, command_requests) = mpsc::sync_channel(mailbox::CAPACITY);
        let kick = Arc::new(console::KickSlot::default());
        let gameplay_overloaded = Arc::new(AtomicBool::new(false));
        let staged = Arc::new(Mutex::new(None));
        let stream_diagnostics = Arc::new(Mutex::new(StreamDiagnostics::default()));
        peers.insert(
            id,
            Peer {
                visibility: visibility.clone(),
                channels: channels.clone(),
                address: handshake.as_ref().map(|h| h.remote.ip().to_canonical()),
                connection: handshake.map(|h| Arc::new(ConnectionInfo::from(h))),
                profile: profile.clone(),
                display_profile: Default::default(),
                command_refresh: command_refresh.clone(),
                dimension: world.dimension(),
                dimension_key: Arc::from(world.dimension_key()),
                live: Arc::downgrade(&world.live),
                owner_revision: 0,
                mob_threat: None,
                player_attack: None,
                wolf_last_damage: None,
                warden: None,
                counted_against_limit,
                ender: None,
                entity: entity.clone(),
                staged: Arc::downgrade(&staged),
                stream_diagnostics: stream_diagnostics.clone(),
                pose: None,
                advancements: None,
                recipe_book: None,
                persistent_data: None,
                scoreboard_tags: Default::default(),
                camera: None,
                waypoint: Default::default(),
                selector_level: 0,
                pose_tick: 0,
                body_revision: 0,
                initial_latency: 0,
                equipment: Default::default(),
                metadata: Metadata::default(),
                rockets: None,
                command_attributes: None,
                attribute_values: Default::default(),
                mode: GameMode::Creative,
                chat_visibility: ChatVisibility::Full,
                allow_listing: false,
                distances: distances.clone(),
                presentation: presentation.clone(),
                stat_awards: stat_awards.clone(),
                patrol_delay: Default::default(),
                messages,
                chat_session: None,
                player_chat,
                announcements,
                command_send,
                plugin_effect_batch: None,
                inventory_batch_open: false,
                kick: kick.clone(),
                gameplay_overloaded: gameplay_overloaded.clone(),
                events,
                mob_active: false,
                joining: true,
                quitting: false,
                hit_epoch: Arc::default(),
                hits,
                mob_strikes: strikes,
                thrown,
                pearl,
                splash,
                block_lift,
                effects: effects.clone(),
                spawnpoint: spawnpoint.clone(),
            },
        );
        drop(peers);
        let slot = Slot {
            visibility: ViewerVisibility {
                inner: visibility,
                viewer: id,
                peers: Arc::downgrade(&self.peers),
                notices: self.player_notice_events.clone(),
            },
            channels,
            distances,
            presentation,
            stat_awards,
            profile_id: profile.id,
            dimension: Cell::new(world.dimension()),
            dimension_key: RefCell::new(Arc::from(world.dimension_key())),
            live: RefCell::new(world.live.clone()),
            name: profile.name.clone(),
            id,
            entity,
            region_samples,
            inbox,
            chat_inbox,
            announcements: received,
            command_requests,
            command_refresh,
            kick,
            gameplay_overloaded,
            latency,
            notifications,
            last_knockback: Cell::default(),
            mob_active: Cell::new(false),
            combat: Cell::new(
                !world
                    .visual_settings()
                    .dont_track_players_in_entity_tracking,
            ),
            incoming_hits,
            mob_strikes,
            thrown_impacts,
            pearls,
            splashes,
            block_lifts,
            effects: effects::Receiver(RefCell::new(effects)),
            spawnpoint,
            roster: self.clone(),
            staged,
            stream_diagnostics,
            lifecycle: OnceCell::new(),
            quit: OnceCell::new(),
        };
        let staged = slot.staged.clone();
        // The roster now holds a queue producer. Keep the queue's publisher
        // from retaining the roster through its repeating callback.
        let roster = Arc::downgrade(&self.peers);
        let tab_roster = self.tab_roster.clone();
        let list = self.list.clone();
        slot.entity
            .add(
                1,
                Some(1),
                move |_, tick| {
                    let staged = staged.lock().unwrap();
                    let Some(Staged {
                        pose: next,
                        body_revision,
                        equipment,
                        mode,
                        metadata,
                        ..
                    }) = &*staged
                    else {
                        return;
                    };
                    if next.chunk() == tick.chunk
                        && let Some(roster) = roster.upgrade()
                        && let Some(peer) = roster.lock().unwrap().get_mut(&id)
                    {
                        if peer.pose.is_none() || peer.mode != *mode {
                            tab_roster.lock().unwrap().take();
                        }
                        if peer.pose.is_none() {
                            list.lock().unwrap().add_visible(
                                peer.visibility.clone(),
                                id,
                                peer.profile.id,
                                peer.initial_latency,
                                latency_tx.clone(),
                            );
                        }
                        peer.pose = Some((*next, tick.region.region));
                        peer.pose_tick = tick.number;
                        peer.body_revision = *body_revision;
                        peer.mode = *mode;
                        peer.metadata = *metadata;
                        if peer.equipment != *equipment {
                            peer.equipment.clone_from(equipment);
                        }
                    }
                },
                None,
            )
            .map_err(io::Error::other)?;
        Ok(Some((slot, full.then(Self::full_denial))))
    }
}

pub(super) type MenuSlotWrites = (i32, Vec<(usize, Option<crate::player_data::Item>)>);

#[derive(Default)]
pub(super) struct InventoryBatch {
    pub writes: Vec<(usize, Option<crate::player_data::Item>, bool)>,
    pub selected: Option<usize>,
    pub cursor: Option<(i32, Option<crate::player_data::Item>)>,
    pub menu_slots: Option<MenuSlotWrites>,
}

impl PlayerDetails {
    fn equipment(&self) -> Equipment {
        [self.selected, 40, 36, 37, 38, 39].map(|slot| self.inventory[slot].clone())
    }
}

impl InventoryBatch {
    fn project_menu_slots(&self, menu: &mut MenuSnapshot) {
        if let Some((token, slots)) = &self.menu_slots && *token == menu.token {
            let top = Arc::make_mut(&mut menu.top);
            for (slot, item) in slots {
                if let Some(value) = top.get_mut(*slot) {
                    value.clone_from(item);
                }
            }
        }
    }

    fn project(
        &self,
        details: &mut PlayerDetails,
        hidden: &mut [Option<crate::player_data::Item>; 2],
    ) {
        for (slot, item, _) in &self.writes {
            if *slot < 41 {
                Arc::make_mut(&mut details.inventory)[*slot].clone_from(item);
            } else {
                hidden[*slot - 41].clone_from(item);
            }
        }
        if let Some(slot) = self.selected {
            details.selected = slot;
        }
    }
}

struct Staged {
    dimension: BuiltinDimension,
    dimension_key: Arc<str>,
    pose: Pose,
    body_revision: u64,
    equipment: Equipment,
    mode: GameMode,
    metadata: Metadata,
    details: Option<Box<PlayerDetails>>,
    serialized_data: Option<Arc<crate::nbt::Compound>>,
    menu: MenuState,
    hidden_equipment: [Option<crate::player_data::Item>; 2],
    inventory_batches: VecDeque<InventoryBatch>,
    previous_mode: Option<GameMode>,
    pending_modes: usize,
    plugin_state: Option<player_state::Snapshot>,
    plugin_state_edits: VecDeque<player_state::Pending>,
    plugin_combat: VecDeque<player_state::Damage>,
    item_cooldowns: cooldowns::View,
    xp_edits: Vec<ExperienceEdit>,
    mends: Vec<xp::Mend>,
}

#[derive(Clone, Copy, Debug, Default)]
pub(in crate::play) struct StreamDiagnostics {
    pub chunk_x: i32,
    pub chunk_z: i32,
    pub sent: usize,
    pub waiting: usize,
    pub jobs: usize,
    pub ready: usize,
    pub pending: u32,
    pub limit: u32,
    pub blocked_secs: u64,
    pub failed: usize,
}

/// Only the viewer's connection changes pairings. Resolve the current
/// owner after a transfer and release both locks before notifying plugins.
pub(super) struct ViewerVisibility {
    inner: Arc<visibility::Visibility>,
    viewer: i32,
    peers: Weak<Mutex<BTreeMap<i32, Peer>>>,
    notices: Option<PlayerNoticeEvents>,
}

impl std::ops::Deref for ViewerVisibility {
    type Target = visibility::Visibility;
    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

impl ViewerVisibility {
    pub(super) fn track(&self, target: i32, uuid: [u8; 16]) -> bool {
        if !self.notify(PlayerNotice::Track {
            target,
            cancelled: Default::default(),
        }) {
            return false;
        }
        self.inner.track(target, uuid);
        true
    }
    pub(super) fn untrack(&self, target: i32, uuid: [u8; 16]) {
        self.inner.untrack(target, uuid);
        self.notify(PlayerNotice::Untrack { target });
    }
    fn notify(&self, notice: PlayerNotice) -> bool {
        let Some(handler) = self.notices.clone() else {
            return true;
        };
        let Some(peers) = self.peers.upgrade() else {
            return false;
        };
        let (actor, live, chunk) = {
            let peers = peers.lock().unwrap();
            let Some(peer) = peers.get(&self.viewer) else {
                return false;
            };
            let Some(live) = peer.live.upgrade() else {
                return false;
            };
            (
                GameplayActor {
                    world: peer.dimension,
                    id: self.viewer,
                },
                live,
                peer.entity.chunk(),
            )
        };
        Slot::on_region(&live, chunk, move || {
            handler(actor, &notice);
            notice.tracking_allowed()
        })
        .unwrap_or(false)
    }
}

pub(super) struct Slot {
    pub visibility: ViewerVisibility,
    channels: Arc<Mutex<channels::Channels>>,
    pub presentation: Arc<presentation::Presentation>,
    pub profile_id: [u8; 16],
    distances: Arc<distances::Distances>,
    stat_awards: Arc<statistics::Pending>,
    dimension: Cell<BuiltinDimension>,
    dimension_key: RefCell<Arc<str>>,
    live: RefCell<Arc<TickWorld>>,
    pub name: String,
    pub id: i32,
    entity: EntityHandle,
    pub region_samples: Arc<crate::scheduler::RegionSamples>,
    pub inbox: mpsc::Receiver<String>,
    pub chat_inbox: mpsc::Receiver<crate::protocol::chat::Delivery>,
    pub announcements: mpsc::Receiver<Arc<[u8]>>,
    pub command_requests: mpsc::Receiver<mailbox::Request>,
    command_refresh: Arc<AtomicBool>,
    kick: Arc<console::KickSlot>,
    gameplay_overloaded: Arc<AtomicBool>,
    pub latency: mpsc::Receiver<Arc<[u8]>>,
    pub notifications: mpsc::Receiver<EntityEvent>,
    last_knockback: Cell<[f64; 3]>,
    mob_active: Cell<bool>,
    combat: Cell<bool>,
    pub incoming_hits: mpsc::Receiver<combat::Request>,
    pub mob_strikes: mpsc::Receiver<(MobContact, crate::mobs::Strike)>,
    pub thrown_impacts: mpsc::Receiver<ThrownImpact>,
    pub pearls: mpsc::Receiver<PearlDelivery>,
    pub splashes: mpsc::Receiver<Splash>,
    pub block_lifts: mpsc::Receiver<BlockLift>,
    pub effects: effects::Receiver,
    spawnpoint: Arc<Mutex<spawnpoint::Mailbox>>,
    pub(super) roster: Roster,
    staged: Arc<Mutex<Option<Staged>>>,
    stream_diagnostics: Arc<Mutex<StreamDiagnostics>>,
    lifecycle: OnceCell<PlayerEvents>,
    quit: OnceCell<()>,
}

impl Slot {
    pub(in crate::play) fn publish_stream_diagnostics(&self, diagnostics: StreamDiagnostics) {
        *self.stream_diagnostics.lock().unwrap() = diagnostics;
    }

    #[cfg(test)]
    fn set_test_dimension(&self, dimension: BuiltinDimension) {
        let key: Arc<str> = Arc::from(dimension.id());
        self.dimension.set(dimension);
        self.dimension_key.replace(key.clone());
        let mut staged = self.staged.lock().unwrap();
        let mut peers = self.roster.peers.lock().unwrap();
        let peer = peers.get_mut(&self.id).unwrap();
        peer.dimension = dimension;
        peer.dimension_key = key.clone();
        if let Some(player) = staged.as_mut() {
            player.dimension = dimension;
            player.dimension_key = key;
        }
    }

    pub fn dimension(&self) -> BuiltinDimension {
        self.dimension.get()
    }

    pub(super) fn rocket_contacts(&self) -> Vec<crate::registry::CollisionBox> {
        let peers = self.roster.peers.lock().unwrap();
        peers
            .iter()
            .filter(|(id, peer)| **id != self.id && peer.dimension_key == *self.dimension_key.borrow())
            .filter_map(|(&id, peer)| peer.mob_target(id).map(|target| target.body))
            .collect()
    }

    pub(super) fn remember_waypoint(&self, icon: &crate::protocol::waypoint::Icon) {
        if let Some(peer) = self.roster.peers.lock().unwrap().get_mut(&self.id) {
            peer.waypoint = icon.clone();
        }
    }

    pub(super) fn remember_attributes(&self, values: &crate::attributes::Attributes) {
        if let Some(peer) = self.roster.peers.lock().unwrap().get_mut(&self.id) {
            peer.attribute_values = values.clone();
        }
    }

    pub(super) fn publish_attributes(&self, packet: Option<Arc<[u8]>>) {
        if let Some(peer) = self.roster.peers.lock().unwrap().get_mut(&self.id) {
            peer.command_attributes = packet;
        }
    }

    pub(super) fn publish_rockets(&self, rockets: &[game::boost::Rocket]) {
        let view = (!rockets.is_empty()).then(|| Arc::from(rockets));
        if let Some(peer) = self.roster.peers.lock().unwrap().get_mut(&self.id) {
            peer.rockets = view;
        }
    }

    pub(super) fn gameplay_overloaded(&self) -> bool {
        self.gameplay_overloaded.load(Ordering::Acquire)
    }

    pub(super) fn record_owner_combat(
        &self,
        attacker: Option<(i32, [u8; 16])>,
        player_attack: Option<(i32, [u8; 16])>,
        tick: i64,
        retaliation_excluded: Option<bool>,
    ) {
        let mut peers = self.roster.peers.lock().unwrap();
        let Some(victim) = peers.get_mut(&self.id).filter(|peer| peer.mob_active) else {
            return;
        };
        if let Some(excluded) = retaliation_excluded {
            victim.wolf_last_damage = Some((tick, excluded));
        }
        let dimension = victim.dimension;
        if let Some((id, uuid)) = attacker.filter(|(id, _)| *id != self.id) {
            victim.mob_threat = Some(CombatMemory { id, uuid, tick, dimension });
        }
        if let Some((id, uuid)) = player_attack.filter(|(id, _)| *id != self.id)
            && let Some(source) = peers.get_mut(&id)
            && source.profile.id == uuid
            && source.mob_active
            && source.dimension == dimension
            && !source.quitting
        {
            source.player_attack = Some(CombatMemory {
                id: self.id,
                uuid: self.profile_id,
                tick,
                dimension,
            });
        }
    }

    /// The connection owns loading and death state even when detailed
    /// player snapshots are disabled. Only transitions need the roster lock.
    pub fn set_mob_active(&self, active: bool) {
        if self.mob_active.replace(active) == active {
            return;
        }
        if let Some(peer) = self.roster.peers.lock().unwrap().get_mut(&self.id) {
            peer.mob_active = active;
            if !active {
                peer.mob_threat = None;
                peer.player_attack = None;
                peer.wolf_last_damage = None;
                peer.rockets = None;
                self.invalidate_hits(peer);
            }
        }
        if !active {
            // No sender can enqueue after deactivation. A subsequent life
            // or teleport must not inherit hits or lifts from the previous one.
            while self.mob_strikes.try_recv().is_ok() {}
            while self.thrown_impacts.try_recv().is_ok() {}
            while self.splashes.try_recv().is_ok() {}
            while self.block_lifts.try_recv().is_ok() {}
            if let Some(staged) = self.staged.lock().unwrap().as_mut() {
                staged.body_revision = staged.body_revision.wrapping_add(1);
            }
        }
    }

    pub fn max_players(&self) -> usize {
        self.roster.limits.maximum()
    }

    /// None is the unrestricted, unconfigured lab. Otherwise absence
    /// from the UUID list is Minecraft's ALL level.
    pub fn operator_level(&self) -> Option<u8> {
        self.roster
            .operators
            .as_ref()
            .map(|ops| ops.level(self.profile_id).unwrap_or(0))
    }

    pub(super) fn is_operator(&self) -> bool {
        self.roster
            .operators
            .as_ref()
            .is_some_and(|ops| ops.level(self.profile_id).is_some())
    }

    pub fn register_saves(&self) -> checkpoint::Session<'_> {
        self.roster.checkpoints.register()
    }

    pub(super) fn take_command_refresh(&self) -> bool {
        self.command_refresh.swap(false, Ordering::AcqRel)
    }

    pub(super) fn display_profile(&self) -> Option<Arc<Profile>> {
        let peers = self.roster.peers.lock().unwrap();
        peers.get(&self.id)?.display_profile.clone()
    }

    pub(super) fn finish_joining(&self) {
        if let Some(peer) = self.roster.peers.lock().unwrap().get_mut(&self.id) {
            peer.joining = false;
        }
    }

    pub(super) fn login(
        &self,
        world: &World,
        events: super::LoginProfileEvents,
        mut event: super::LoginEvent,
    ) -> io::Result<Option<super::LoginDenial>> {
        event.player = Some((self.id, self.entity.chunk()));
        self.on_owner(&world.live, move || events(event).map(|decision| decision.denial))?
    }

    pub fn join(&self, world: &World, events: &PlayerEvents) -> io::Result<()> {
        if self.lifecycle.get().is_some() {
            return Err(invalid("duplicate player join"));
        }
        self.notify(&world.live, events.clone(), PlayerEventKind::Join)?;
        self.lifecycle
            .set(events.clone())
            .map_err(|_| invalid("duplicate player join"))
    }

    pub fn notify_loaded(&self, timeout: bool) -> io::Result<()> {
        if let Some(events) = self.lifecycle.get() {
            self.notify(
                &self.live.borrow(),
                events.clone(),
                PlayerEventKind::Loaded { timeout },
            )?;
        }
        Ok(())
    }

    /// PlayerList.save notifies after writing the profile, statistics and
    /// advancements. PlayerList.remove then sends a separate quit notification.
    pub fn notify_saved(&self, quit: bool) {
        // An End-credits save can occur while this entity is detached.
        // No region may lend the host a live handle until it is attached.
        if let Some(events) = self.lifecycle.get()
            && self.entity.attached_chunk().is_some()
            && let Err(error) = self.notify(
                &self.live.borrow(),
                events.clone(),
                PlayerEventKind::Saved { quit },
            )
        {
            eprintln!("Player save notification failed: {error}");
        }
    }

    // The connection thread serializes transfers with these calls. Use an
    // owner task, independent of the bounded entity scheduler, so a plugin
    // filling its task queue cannot suppress the disconnect notification.
    fn notify(
        &self,
        world: &TickWorld,
        callback: PlayerEvents,
        kind: PlayerEventKind,
    ) -> io::Result<()> {
        let event = PlayerEvent {
            kind,
            id: self.id,
            uuid: self.profile_id,
            name: self.name.clone(),
            chunk: self.entity.chunk(),
        };
        self.on_owner(world, move || callback(event))
    }

    pub(super) fn actor(&self) -> GameplayActor {
        GameplayActor {
            world: self.dimension(),
            id: self.id,
        }
    }

    pub(super) fn player_notice(&self, notice: PlayerNotice) {
        if let Some(handler) = self.roster.player_notice_events.clone() {
            let actor = self.actor();
            let _ = self.on_owner(&self.live.borrow(), move || handler(actor, &notice));
        }
    }

    pub fn on_owner<T: Send + 'static>(
        &self,
        world: &TickWorld,
        callback: impl FnOnce() -> T + Send + 'static,
    ) -> io::Result<T> {
        if !std::ptr::eq(self.live.borrow().as_ref(), world) {
            return Err(invalid("player no longer belongs to this world"));
        }
        Self::on_region(world, self.entity.chunk(), callback)
    }

    pub fn detach_for_respawn(
        &self,
        world: &TickWorld,
    ) -> io::Result<crate::entity::DetachedEntity> {
        let entity = self.entity.clone();
        let detached = self
            .on_owner(world, move || entity.detach())?
            .ok_or_else(|| invalid("player could not be detached for respawn"))?;
        self.set_mob_active(false);
        self.last_knockback.set([0.; 3]);
        Ok(detached)
    }

    pub fn on_region<T: Send + 'static>(
        world: &TickWorld,
        chunk: ChunkPos,
        callback: impl FnOnce() -> T + Send + 'static,
    ) -> io::Result<T> {
        if TickWorld::is_worker() && !world.owns(chunk) {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let (send, receipt) = mpsc::channel();
        let pending = world
            .queue_or_execute(chunk, Priority::Normal, move || {
                let _ = send.send(callback());
            })
            .map_err(io::Error::other)?;
        match receipt.recv_timeout(Duration::from_secs(5)) {
            Ok(result) => Ok(result),
            Err(error) => {
                if let Some(task) = pending {
                    task.cancel();
                }
                Err(io::Error::other(error))
            }
        }
    }

    #[cfg(test)]
    pub fn stage(&self, pose: Pose, equipment: Equipment, mode: GameMode, metadata: Metadata) {
        self.publish(pose, equipment, (mode, None), metadata, None, None, None);
    }

    pub fn publish(
        &self,
        pose: Pose,
        mut equipment: Equipment,
        (mut mode, mut previous_mode): (GameMode, Option<GameMode>),
        metadata: Metadata,
        source: Option<(DetailSource<'_>, &[Option<crate::player_data::Item>; 2])>,
        plugin_state: Option<player_state::Snapshot>,
        serialized_data: Option<Arc<crate::nbt::Compound>>,
    ) {
        self.set_loading_mode(mode);
        let mut staged = self.staged.lock().unwrap();
        // Keep rotation-only packets from invalidating a contact, but
        // distinguish a return to the same coordinates after movement.
        let pose_changed = staged
            .as_ref()
            .is_some_and(|s| s.metadata.stance != metadata.stance);
        let body_revision = staged.as_ref().map_or(0, |prior| {
            let changed = prior.pose.pos != pose.pos
                || prior.metadata.stance != metadata.stance
                || prior.metadata.scale_bits != metadata.scale_bits;
            prior.body_revision.wrapping_add(u64::from(changed))
        });
        let mends = staged
            .as_mut()
            .map(|s| std::mem::take(&mut s.mends))
            .unwrap_or_default();
        let xp_edits = staged
            .as_mut()
            .map(|s| std::mem::take(&mut s.xp_edits))
            .unwrap_or_default();
        let plugin_state_edits = staged
            .as_mut()
            .map(|s| std::mem::take(&mut s.plugin_state_edits))
            .unwrap_or_default();
        let plugin_combat = staged
            .as_mut()
            .map(|s| std::mem::take(&mut s.plugin_combat))
            .unwrap_or_default();
        let mut hidden_equipment = Default::default();
        let inventory_batches = staged
            .as_mut()
            .map(|s| std::mem::take(&mut s.inventory_batches))
            .unwrap_or_default();
        let pending_modes = staged.as_ref().map_or(0, |s| s.pending_modes);
        if let Some(s) = staged.as_ref().filter(|s| s.pending_modes != 0) {
            mode = s.mode;
            previous_mode = s.previous_mode;
        }
        let details = source.map(|(input, hidden)| {
            hidden_equipment = hidden.clone();
            let mut current = input.snapshot(staged.as_mut().and_then(|s| s.details.take()));
            for batch in &inventory_batches {
                batch.project(&mut current, &mut hidden_equipment);
            }
            if !inventory_batches.is_empty() {
                equipment = current.equipment();
            }
            xp::project(&xp_edits, &mends, &mut current);
            current
        });
        let item_cooldowns = staged
            .as_mut()
            .map(|s| std::mem::take(&mut s.item_cooldowns))
            .unwrap_or_default();
        let menu = staged
            .as_mut()
            .map(|s| std::mem::take(&mut s.menu))
            .unwrap_or_default();
        *staged = Some(Staged {
            menu,
            dimension: self.dimension(),
            dimension_key: self.dimension_key.borrow().clone(),
            pose,
            body_revision,
            equipment,
            mode,
            metadata,
            details,
            serialized_data,
            hidden_equipment,
            inventory_batches,
            pending_modes,
            previous_mode,
            plugin_state,
            plugin_state_edits,
            plugin_combat,
            item_cooldowns,
            xp_edits,
            mends,
        });
        drop(staged);
        if pose_changed && let Some(handler) = self.roster.entity_notice_events.clone() {
            let actor = self.actor();
            let _ = self.on_owner(&self.live.borrow(), move || {
                handler(actor, EntityNotice::Pose(metadata.stance as u8))
            });
        }
    }

    pub(super) fn attach_tags(&self, tags: Arc<Mutex<crate::auxiliary::EntityTags>>, level: i32) {
        if let Some(peer) = self.roster.peers.lock().unwrap().get_mut(&self.id) {
            peer.scoreboard_tags = tags;
            peer.selector_level = level;
        }
    }

    pub(super) fn selector_level(&self, level: i32) {
        if let Some(peer) = self.roster.peers.lock().unwrap().get_mut(&self.id) {
            peer.selector_level = level;
        }
    }

    pub fn pending_player_edits(&self) -> bool {
        self.staged.lock().unwrap().as_ref().is_some_and(|s| {
            !s.inventory_batches.is_empty() || s.pending_modes != 0 || s.menu.current.plugin_closed
        })
    }

    pub fn take_inventory_batch(&self) -> Option<InventoryBatch> {
        self.staged
            .lock()
            .unwrap()
            .as_mut()?
            .inventory_batches
            .pop_front()
    }

    pub fn retire_mode(&self) {
        if let Some(s) = self.staged.lock().unwrap().as_mut() {
            s.pending_modes -= 1;
        }
    }

    pub fn refresh_details(&self, source: DetailSource<'_>) {
        Self::project_details(&self.staged, source);
    }

    pub fn detail_publisher(&self) -> impl for<'a> Fn(DetailSource<'a>) + Send + use<> {
        let staged = self.staged.clone();
        move |source| Self::project_details(&staged, source)
    }

    fn project_details(staged: &Mutex<Option<Staged>>, source: DetailSource<'_>) {
        let mut staged = staged.lock().unwrap();
        if let Some(current) = staged.as_mut() {
            let mut details = source.snapshot(current.details.take());
            for batch in &current.inventory_batches {
                batch.project(&mut details, &mut current.hidden_equipment);
            }
            xp::project(&current.xp_edits, &current.mends, &mut details);
            current.details = Some(details);
        }
    }

    pub fn move_to(&self, target: ChunkPos) -> io::Result<()> {
        if target == self.entity.chunk() {
            return Ok(());
        }
        if TickWorld::is_worker() {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let receipt = self
            .entity
            .move_player(target)
            .ok_or_else(|| invalid("entity transfer already pending"))?;
        if let Some(peer) = self.roster.peers.lock().unwrap().get(&self.id) {
            self.invalidate_hits(peer);
        }
        if receipt
            .recv_timeout(Duration::from_secs(5))
            .map_err(io::Error::other)?
            != target
        {
            return Err(invalid("entity did not reach destination"));
        }
        Ok(())
    }

    pub(super) fn entity_handle(&self) -> EntityHandle {
        self.entity.clone()
    }

    pub(super) fn team_targets(&self) -> Vec<(String, BoardMember)> {
        self.roster.team_targets()
    }

    /// Only the connection worker initiates a transfer. A stale view must
    /// never consume drops on the owner's behalf after that transfer.
    pub fn require_location(&self, center: ChunkPos) -> io::Result<()> {
        if self.entity.is_retired() || self.entity.chunk() != center {
            return Err(invalid("player no longer belongs to this view"));
        }
        Ok(())
    }

    pub fn tick(&self) -> i64 {
        self.entity.current_tick()
    }

    pub fn names(&self) -> Vec<String> {
        self.roster
            .peers
            .lock()
            .unwrap()
            .iter()
            .filter(|(id, peer)| {
                **id == self.id
                    || (peer.pose.is_some() && self.visibility.sees(**id, &peer.visibility))
            })
            .map(|(_, peer)| peer.profile.name.clone())
            .collect()
    }

    #[cfg(test)]
    pub fn set_client_info(&self, chat_visibility: u32, allow_listing: bool) {
        let mut peers = self.roster.peers.lock().unwrap();
        if let Some(peer) = peers.get_mut(&self.id) {
            peer.chat_visibility = ChatVisibility::by_id(chat_visibility);
            peer.allow_listing = allow_listing;
        }
    }

    pub fn chat_visibility(&self) -> ChatVisibility {
        self.roster.peers.lock().unwrap()[&self.id].chat_visibility
    }

    pub fn set_chat_key(&self, key: Arc<crate::protocol::chat::SessionKey>) {
        if let Some(peer) = self.roster.peers.lock().unwrap().get_mut(&self.id) {
            peer.chat_session = Some(key);
            self.roster.tab_roster.lock().unwrap().take();
        }
    }

    pub fn queue_chat(&self, target: Option<i32>, mut delivery: crate::protocol::chat::Delivery) {
        use crate::nbt::{self, Tag};

        if let Some(Tag::String(text)) = delivery.unsigned.as_deref() {
            let raw = text.to_string_lossy();
            if let Some(encoded) = raw.strip_prefix(PlayerEntities::CHAT_NBT_PREFIX) {
                let Ok(bytes) =
                    base64::Engine::decode(&base64::engine::general_purpose::STANDARD, encoded)
                else {
                    return;
                };
                // The encoded line is already bounded. Dense NBT can exceed
                // the default heap quota even within that wire size.
                let Ok(tag @ (Tag::Compound(_) | Tag::String(_) | Tag::List(_))) =
                    nbt::read_network(&bytes, nbt::Limits::uncompressed())
                else {
                    return;
                };
                delivery.unsigned = Some(tag.into());
            } else if let Some(component) = raw.strip_prefix(PlayerEntities::CHAT_COMPONENT_PREFIX)
                && let Ok(json) = serde_json::from_str(component)
                && let Ok(component) = crate::chat::ComponentSerialization::from_json(&json)
                && let Ok(tag) = crate::chat::ComponentSerialization::to_nbt(&component)
            {
                delivery.unsigned = Some(tag.into());
            }
        }
        let peers = self.roster.peers.lock().unwrap();
        let enqueue = |id, peer: &Peer| {
            if peer.chat_visibility == ChatVisibility::Full
                && (id == self.id || peer.pose.is_some())
                && !peer.quitting
            {
                let _ = peer.player_chat.try_send(delivery.clone());
            }
        };
        if let Some(id) = target {
            if let Some(peer) = peers.get(&id) {
                enqueue(id, peer);
            }
        } else {
            for (&id, peer) in peers.iter() {
                enqueue(id, peer);
            }
        }
    }

    /// Local unsigned player chat travels as system text on the wire.
    /// Apply player visibility before queuing it, including for the sender.
    #[cfg(test)]
    pub fn chat(&self, text: &str, events: Option<&ChatEvents>) {
        // Plugin code may query the roster. Never call it under the lock.
        let rendered = events.map(|callback| callback(self.id, text));
        let peers = self.roster.peers.lock().unwrap();
        let send = |id: i32, peer: &Peer, message: &str| {
            if peer.chat_visibility == ChatVisibility::Full
                && (id == self.id || peer.pose.is_some())
                && message.len() <= 8192
            {
                let _ = peer.messages.try_send(message.to_owned());
            }
        };
        if let Some(deliveries) = rendered {
            for (id, message) in deliveries {
                if let Some(peer) = peers.get(&id) {
                    send(id, peer, &message);
                }
            }
        } else {
            let message = format!("<{}> {text}", self.name);
            for (&id, peer) in peers.iter() {
                send(id, peer, &message);
            }
        }
    }

    pub fn announce_advancement(&self, message: Vec<u8>) {
        self.roster.announce_component(message);
    }

    pub fn notify_death(&self, text: &str, visible: impl Fn(&str) -> bool) {
        for (&id, peer) in self.roster.peers.lock().unwrap().iter() {
            if id != self.id
                && peer.pose.is_some()
                && peer.chat_visibility != ChatVisibility::Hidden
                && visible(&peer.profile.name)
            {
                let _ = peer.messages.try_send(text.to_owned());
            }
        }
    }

    pub fn entity_event(&self, source: ChunkPos, packet: u32, data: &[u8]) {
        self.notify_trackers(source, EntityUpdate::Packet(packet, data.to_vec(), None));
    }

    pub(super) fn swing_event(&self, data: &[u8]) {
        self.paired_event(crate::commands::view::Swing::PACKET_ID, data);
    }

    pub(super) fn paired_event(&self, packet: u32, data: &[u8]) {
        // Use actual entity pairings, like Canvas sendToTrackingPlayers.
        // A tab entry or a chunk-distance estimate does not establish one.
        let peers = self.roster.peers.lock().unwrap();
        for (&id, peer) in peers.iter() {
            if id != self.id
                && !peer.quitting
                && peer.dimension_key == *self.dimension_key.borrow()
                && peer.visibility.tracks(self.id, self.profile_id)
                && peer.visibility.sees(self.id, &self.visibility)
            {
                let _ = peer.events.try_send(EntityEvent {
                    source: self.id,
                    update: EntityUpdate::Packet(packet, data.to_vec(), None),
                });
            }
        }
    }

    pub(super) fn plugin_metadata(&self, source: ChunkPos, metadata: PluginMetadata) {
        self.notify_trackers(source, EntityUpdate::Metadata(metadata));
    }

    pub(super) fn publish_glide(&self, source: ChunkPos, velocity: [f64; 3], filter: bool) {
        let update = Knockback::new(&self.last_knockback, velocity, filter, false);
        if update.send_delta {
            self.notify_trackers(
                source,
                EntityUpdate::Packet(
                    crate::drops::wire::SET_ENTITY_MOTION,
                    crate::drops::wire::motion(self.id, velocity),
                    Some(update),
                ),
            );
        }
    }

    pub fn knockback(
        &self,
        source: ChunkPos,
        velocity: [f64; 3],
        filter: bool,
        data: &[u8],
        sync_velocity: bool,
    ) {
        let update = Knockback::new(&self.last_knockback, velocity, filter, sync_velocity);
        self.notify_trackers(
            source,
            EntityUpdate::Packet(
                crate::drops::wire::SET_ENTITY_MOTION,
                data.to_vec(),
                Some(update),
            ),
        );
    }

    // Sample only owner-confirmed coordinates, never the connection's
    // staged movement or a teleport waiting for acknowledgement.
    pub fn tracked_pose(&self, id: i32) -> Option<(Pose, i64)> {
        let peers = self.roster.peers.lock().unwrap();
        let peer = peers
            .get(&id)
            .filter(|peer| peer.dimension_key == *self.dimension_key.borrow())?;
        Some((peer.pose?.0, peer.pose_tick))
    }

    fn notify_trackers(&self, source: ChunkPos, update: EntityUpdate) {
        let mut peers = self.roster.peers.lock().unwrap();
        if let EntityUpdate::Metadata(change) = update
            && let Some(peer) = peers.get_mut(&self.id)
        {
            // Keep this field current before queuing the transition. The
            // next owner tick can still publish passive changes normally.
            change.apply(&mut peer.metadata);
        }
        for (&id, peer) in peers.iter() {
            if id != self.id
                && peer.dimension_key == *self.dimension_key.borrow()
                && peer.pose.is_some_and(|(pose, _)| {
                    let p = pose.chunk();
                    let send = u32::from(peer.distances.applied()[1]);
                    p.x.abs_diff(source.x).max(p.z.abs_diff(source.z)) <= send
                })
            {
                let _ = peer.events.try_send(EntityEvent {
                    source: self.id,
                    update: update.clone(),
                });
            }
        }
    }

    #[cfg(test)]
    pub fn say(&self, text: &str) {
        let message = format!("[{}] {text}", self.name);
        let _ = self.roster.announce(Some(self.id), &message);
    }

    pub fn others(&self) -> BTreeMap<i32, Peer> {
        self.other_peers(&self.roster.peers.lock().unwrap(), true)
    }

    // Take only the IDs intersecting this step. Never hold the roster
    // across a spin event or while waiting for another connection's hit.
    pub(super) fn spin_contacts(&self, bounds: crate::registry::CollisionBox) -> Vec<i32> {
        self.roster
            .peers
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(&id, peer)| {
                if id == self.id
                    || peer.dimension_key != *self.dimension_key.borrow()
                    || !peer.mob_active
                    || peer.metadata.dead
                    || peer.quitting
                    || peer.mode == GameMode::Spectator
                    || peer.kick.get().is_some()
                {
                    return None;
                }
                let body = peer.metadata.geometry().body(peer.pose?.0.pos);
                bounds.intersects_entity(&body).then_some(id)
            })
            .collect()
    }

    #[cfg(test)]
    pub fn listed_peers(&self) -> BTreeMap<i32, Peer> {
        self.other_peers(&self.roster.peers.lock().unwrap(), false)
    }

    pub(super) fn tracking_updates(
        &self,
        track_entity: impl Fn(&Peer, Pose) -> bool,
        waypoints: bool,
    ) -> (Arc<TabRoster>, BTreeMap<i32, Peer>, Vec<EntityEvent>) {
        let peers = self.roster.peers.lock().unwrap();
        // The global tab data is shared across viewers until a published
        // login, logout, mode or chat key changes it. Visibility remains live.
        let tab = self
            .roster
            .tab_roster
            .lock()
            .unwrap()
            .get_or_insert_with(|| {
                Arc::new(
                    peers
                        .iter()
                        .filter(|(_, peer)| peer.pose.is_some())
                        .map(|(&id, peer)| {
                            (
                                id,
                                TabPeer {
                                    profile: peer.profile.clone(),
                                    display_profile: peer.display_profile.clone(),
                                    visibility: peer.visibility.clone(),
                                    mode: peer.mode,
                                    chat_session: peer.chat_session.clone(),
                                },
                            )
                        })
                        .collect(),
                )
            })
            .clone();
        let events = self.notifications.try_iter().collect();
        let spatial = peers
            .iter()
            .filter_map(|(&id, peer)| {
                let (pose, _) = peer.pose?;
                (id != self.id
                    && peer.dimension_key == *self.dimension_key.borrow()
                    && (track_entity(peer, pose) || waypoints && peer.transmits())
                    && self.sees_peer(id, &peer.visibility))
                .then(|| (id, peer.clone()))
            })
            .collect();
        (tab, spatial, events)
    }

    pub(super) fn sees_peer(&self, id: i32, visibility: &visibility::Visibility) -> bool {
        self.visibility.sees(id, visibility)
    }

    fn other_peers(&self, peers: &BTreeMap<i32, Peer>, local: bool) -> BTreeMap<i32, Peer> {
        peers
            .iter()
            .filter(|(id, peer)| {
                **id != self.id
                    && peer.pose.is_some()
                    && self.visibility.sees(**id, &peer.visibility)
                    && (!local || peer.dimension_key == *self.dimension_key.borrow())
            })
            .map(|(&id, peer)| (id, peer.clone()))
            .collect()
    }
}

impl Slot {
    /// Deliver quit before the final player save so owner edits persist.
    /// Drop still covers early exits from the network handler.
    pub fn notify_quit(&self) {
        self.set_mob_active(false);
        if self.quit.set(()).is_err() {
            return;
        }
        // Suspend pearls before the final checkpoint. The slot and its
        // published pose remain present until the quit callback and saves
        // finish, but this connection no longer polls landing requests.
        if let Some(peer) = self.roster.peers.lock().unwrap().get_mut(&self.id) {
            peer.quitting = true;
        }
        if let Some(events) = self.lifecycle.get()
            && let Err(error) =
                self.notify(&self.live.borrow(), events.clone(), PlayerEventKind::Quit)
        {
            eprintln!("Player quit notification failed: {error}");
        }
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.notify_quit();
        {
            let mut peers = self.roster.peers.lock().unwrap();
            if peers
                .remove(&self.id)
                .is_some_and(|peer| peer.pose.is_some())
            {
                self.roster.tab_roster.lock().unwrap().take();
            }
            for peer in peers.values() {
                peer.visibility.forget(self.id)
            }
        }
        self.roster.list.lock().unwrap().remove(self.id);
        self.entity.request_retire();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearby_player_ids_use_dimension_and_three_dimensional_distance() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let (world, executor) = World::open(dir.path(), TickRate::default())?;
        let roster = Roster::default();
        let players = roster.entities();
        let dimension = BuiltinDimension::Overworld;
        let center = [-1., 64., -1.];
        assert_eq!(
            players.nearby_player_ids(dimension, center, 25.).capacity(),
            0
        );

        let mut slots = Vec::new();
        for id in 1..=4 {
            slots.push(
                roster
                    .reserve(
                        &world,
                        &Profile {
                            name: format!("Player{id}"),
                            id: [id; 16],
                            properties: Vec::new(),
                        },
                    )?
                    .unwrap(),
            );
        }
        slots[2].set_test_dimension(BuiltinDimension::Nether);
        for (slot, pos) in slots
            .iter()
            .zip([[2., 68., -1.], [-1., 70., -1.], center, center])
        {
            slot.stage(
                Pose {
                    pos,
                    ..Default::default()
                },
                Default::default(),
                GameMode::Survival,
                Default::default(),
            );
            slot.finish_joining();
        }
        {
            let mut peers = roster.peers.lock().unwrap();
            peers.get_mut(&slots[3].id).unwrap().quitting = true;
        }
        assert_eq!(
            players.nearby_player_ids(dimension, center, 25.),
            [slots[0].id]
        );
        let empty = players.nearby_player_ids(dimension, center, 24.99);
        assert!(empty.is_empty());
        assert_eq!(empty.capacity(), 0);
        assert_eq!(
            players.nearby_player_ids(BuiltinDimension::Nether, center, 0.),
            [slots[2].id]
        );
        assert_eq!(
            players.player_ids_in_chunk(dimension, ChunkPos::new(-1, -1)),
            [slots[1].id]
        );

        drop(slots);
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn tracking_filters_spatial_peers_and_shares_the_global_tab_snapshot() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let (world, executor) = World::open(dir.path(), TickRate::new(100.).unwrap())?;
        let roster = Roster::default();
        let login = |name: &str, id: u8| {
            roster
                .reserve(
                    &world,
                    &Profile {
                        name: name.into(),
                        id: [id; 16],
                        properties: Vec::new(),
                    },
                )
                .map(Option::unwrap)
        };
        let viewer = login("Viewer", 1)?;
        let nearby = login("Nearby", 2)?;
        let far = login("Far", 3)?;
        let remote = login("Remote", 4)?;
        {
            let mut peers = roster.peers.lock().unwrap();
            for (id, x) in [(nearby.id, 1.), (far.id, 1024.), (remote.id, 1.)] {
                peers.get_mut(&id).unwrap().pose = Some((
                    Pose {
                        pos: [x, 64., 0.],
                        ..Default::default()
                    },
                    1,
                ));
            }
        }
        remote.set_test_dimension(BuiltinDimension::Nether);

        let (tab, spatial, _) = viewer.tracking_updates(|_, pose| pose.pos[0] < 16., false);
        assert_eq!(spatial.into_keys().collect::<Vec<_>>(), [nearby.id]);
        assert!(tab.contains_key(&far.id) && tab.contains_key(&remote.id));
        let (same_tab, spatial, _) = viewer.tracking_updates(|_, pose| pose.pos[0] > 16., false);
        assert!(Arc::ptr_eq(&tab, &same_tab));
        assert_eq!(spatial.into_keys().collect::<Vec<_>>(), [far.id]);

        let remote_id = remote.id;
        drop(remote);
        let (new_tab, _, _) = viewer.tracking_updates(|_, _| false, false);
        assert!(!Arc::ptr_eq(&tab, &new_tab));
        assert!(!new_tab.contains_key(&remote_id));
        drop((viewer, nearby, far));
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn tracking_veto_prevents_pairing_for_only_that_viewer() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let (world, executor) = World::open(dir.path(), TickRate::new(100.).unwrap())?;
        let blocked_id = Arc::new(std::sync::atomic::AtomicI32::new(-1));
        let blocked_viewer = blocked_id.clone();
        let roster = Roster {
            player_notice_events: Some(Arc::new(move |viewer, notice| {
                if viewer.id == blocked_viewer.load(std::sync::atomic::Ordering::Relaxed) {
                    notice.cancel_tracking();
                }
            })),
            ..Default::default()
        };
        let login = |name, id| {
            roster
                .reserve(
                    &world,
                    &Profile {
                        name,
                        id,
                        properties: Vec::new(),
                    },
                )
                .map(Option::unwrap)
        };
        let actor = login("Actor".into(), [1; 16])?;
        let blocked = login("Blocked".into(), [2; 16])?;
        let allowed = login("Allowed".into(), [3; 16])?;
        blocked_id.store(blocked.id, std::sync::atomic::Ordering::Relaxed);

        assert!(!blocked.visibility.track(actor.id, actor.profile_id));
        assert!(allowed.visibility.track(actor.id, actor.profile_id));
        let players = roster.entities();
        assert!(!players.tracks(blocked.id, actor.id, actor.profile_id));
        assert!(players.tracks(allowed.id, actor.id, actor.profile_id));

        drop((actor, blocked, allowed));
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn swing_broadcast_uses_paired_viewers_and_protocol_777_body() -> io::Result<()> {
        use crate::commands::view::Swing;
        let dir = tempfile::tempdir()?;
        let (world, executor) = World::open(dir.path(), TickRate::new(100.).unwrap())?;
        let roster = Roster::default();
        let login = |name| -> io::Result<_> {
            let offline = crate::protocol::Profile::offline(name)?;
            Ok(roster
                .reserve(
                    &world,
                    &Profile {
                        id: offline.id,
                        name: offline.name,
                        properties: Vec::new(),
                    },
                )?
                .unwrap())
        };
        let actor = login("Actor")?;
        let first = login("FirstViewer")?;
        let second = login("SecondViewer")?;
        let unpaired = login("Unpaired")?;
        for viewer in [&first, &second] {
            viewer.visibility.track(actor.id, actor.profile_id);
        }
        let swing = Swing {
            offhand: true,
            animation: 2,
            duration: 130,
        };
        actor.swing_event(&swing.body(actor.id));
        for viewer in [&first, &second] {
            let EntityEvent {
                source,
                update: EntityUpdate::Packet(packet, body, None),
            } = viewer.notifications.try_recv().unwrap()
            else {
                panic!("expected a swing packet");
            };
            assert_eq!(source, actor.id);
            assert_eq!(packet, 123);
            let mut expected = Vec::new();
            crate::protocol::put_varint(&mut expected, actor.id as usize);
            expected.extend([1, 2, 0x82, 1]);
            assert_eq!(body, expected);
        }
        assert!(actor.notifications.try_recv().is_err());
        assert!(unpaired.notifications.try_recv().is_err());
        drop((actor, first, second, unpaired));
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn thrown_impacts_require_active_contact_and_expire_on_deactivation() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let (world, executor) = World::open(dir.path(), TickRate::new(100.).unwrap())?;
        let roster = Roster::default();
        let players = roster.entities();
        let profile = Profile {
            name: "Target".into(),
            id: [1; 16],
            properties: Vec::new(),
        };
        let slot = roster.reserve(&world, &profile)?.unwrap();
        let impact = || players.thrown_impact(slot.id, SPAWN);
        {
            let mut peers = roster.peers.lock().unwrap();
            let peer = peers.get_mut(&slot.id).unwrap();
            peer.pose = Some((Pose::default(), 1));
            peer.mode = GameMode::Creative;
        }
        impact();
        slot.set_mob_active(true);
        players.thrown_impact(slot.id, [f64::NAN; 3]);
        players.thrown_impact(slot.id, [0.; 3]);
        assert!(slot.thrown_impacts.try_recv().is_err());
        impact();
        assert_eq!(slot.thrown_impacts.try_recv().unwrap().point, SPAWN);
        impact();
        slot.set_mob_active(false);
        slot.set_mob_active(true);
        assert!(slot.thrown_impacts.try_recv().is_err());
        assert_eq!(players.shot_owners().get(&profile.id), Some(&slot.id));
        slot.notify_quit();
        assert!(!players.shot_owners().contains_key(&profile.id));
        assert!(!players.land_pearl(
            slot.id,
            profile.id,
            PearlImpact {
                projectile: 99,
                uuid: [2; 16],
                destination: SPAWN
            },
        ));
        drop(slot);
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn gameplay_queue_overload_is_terminal_and_preserves_queued_events() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let (world, executor) = World::open(dir.path(), TickRate::new(100.).unwrap())?;
        let roster = Roster::default();
        let players = roster.entities();
        let (_view, _) = world.watch(CENTER)?;
        for queue in 0..3 {
            let profile = Profile {
                name: format!("Recipient{queue}"),
                id: [queue + 1; 16],
                properties: Vec::new(),
            };
            let slot = roster.reserve(&world, &profile)?.unwrap();
            slot.move_to(CENTER)?;
            let id = slot.id;
            let region = world.live.owner(CENTER).unwrap();
            {
                let mut peers = roster.peers.lock().unwrap();
                let peer = peers.get_mut(&id).unwrap();
                peer.pose = Some((Pose::default(), region));
                peer.mode = GameMode::Survival;
                peer.metadata.on_fire = true;
            }
            slot.set_mob_active(true);
            let capacity = if queue == 0 {
                MOB_STRIKE_CAPACITY
            } else {
                THROWN_CAPACITY
            };
            let send = |sequence| {
                match queue {
                    0 => players.mob_strike(crate::mobs::Strike {
                        kind: crate::mobs::Kind::Wolf,
                        dimensions: [0.6, 0.85],
                        damage: 3.,
                        target: id,
                        source: sequence,
                        uuid: [2; 16],
                        pose: Default::default(),
                        health: 20.,
                        burning: false,
                        armed: false,
                        trial_knockback: false,
                        baby_zombie: false,
                    }),
                    1 => players.thrown_impact(id, SPAWN),
                    _ => {
                        let players = players.clone();
                        let live = world.live.clone();
                        let mut shot = crate::thrown::Thrown::launch(
                            sequence,
                            0,
                            crate::player_data::Item::new("splash_potion", 1)?,
                            crate::auxiliary::EntityPose {
                                pos: SPAWN,
                                ..Default::default()
                            },
                            1.,
                            &mut LegacyRandomSource::new(31),
                        )?;
                        shot.pose.pos = SPAWN;
                        slot.on_owner(&world.live, move || {
                            players.splash(&shot, &[], &live, true, None, None)
                        })?;
                    }
                }
                Ok::<(), io::Error>(())
            };
            let first = 100;
            for n in 0..capacity {
                send(first + n as i32)?;
            }
            assert!(!slot.gameplay_overloaded());
            send(first + capacity as i32)?;
            assert!(slot.gameplay_overloaded(), "queue {queue}");
            match queue {
                0 => assert!(
                    slot.mob_strikes.try_iter().map(|(_, hit)| hit.source)
                        .eq(first..first + capacity as i32)
                ),
                1 => assert_eq!(slot.thrown_impacts.try_iter().count(), capacity),
                _ => assert!(
                    slot.splashes.try_iter().map(|hit| hit.projectile)
                        .eq(first..first + capacity as i32)
                ),
            }
            send(first + capacity as i32 + 1)?;
            assert!(slot.mob_strikes.try_recv().is_err());
            assert!(slot.thrown_impacts.try_recv().is_err());
            assert!(slot.splashes.try_recv().is_err());
        }
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn knockback_velocity_uses_the_last_changed_vector_even_when_filtered() {
        let last = Cell::default();
        let hit = [0.4, 0.4, 0.];
        let delta = |velocity, filter| Knockback::new(&last, velocity, filter, true).send_delta;
        assert!(delta(hit, false));
        assert!(!delta(hit, false));
        assert!(!delta([0.4002, 0.4, 0.], false));
        assert!(delta([0.4004, 0.4, 0.], false));
        assert!(!delta(hit, true));
        assert!(!delta(hit, false));
    }

    #[test]
    fn plugin_messages_follow_one_login_and_respect_visibility_and_backpressure() {
        let dir = tempfile::tempdir().unwrap();
        let (world, executor) = World::open(dir.path(), TickRate::new(200.).unwrap()).unwrap();
        let roster = Roster::default();
        let lookup = roster.entities();
        let profile = Profile {
            name: "Gardener".into(),
            id: [1; 16],
            properties: Vec::new(),
        };
        let first = roster.reserve(&world, &profile).unwrap().unwrap();
        let id = first.id;
        first.stage(
            Pose::default(),
            Default::default(),
            GameMode::Survival,
            Metadata::default(),
        );
        first.set_client_info(1, false);
        let max = "🌱".repeat(2048);
        lookup.plugin_messages(id, vec![max.clone(), format!("{max}!"), "done".into()]);
        assert_eq!(
            first.inbox.try_iter().collect::<Vec<_>>(),
            [max, "done".into()]
        );
        first.set_client_info(2, false);
        lookup.plugin_messages(id, vec!["hidden".into()]);
        assert!(first.inbox.try_recv().is_err());
        first.set_client_info(0, false);
        lookup.plugin_messages(id, (0..130).map(|n| n.to_string()).collect());
        assert!(first.inbox.try_iter().eq((0..128).map(|n| n.to_string())));
        drop(first);
        let second = roster.reserve(&world, &profile).unwrap().unwrap();
        lookup.plugin_messages(id, vec!["stale".into()]);
        lookup.plugin_messages(second.id, vec!["new".into()]);
        assert!(second.inbox.try_iter().eq(["new"]));
        drop(second);
        executor.shutdown().unwrap();
    }

    #[test]
    fn queued_network_nbt_chat_preserves_the_component_in_the_packet() -> io::Result<()> {
        use crate::nbt::{self, Tag};
        use crate::protocol::chat::{Bound, Delivery, LastSeen, Message};
        use base64::{Engine, engine::general_purpose::STANDARD};

        let dir = tempfile::tempdir()?;
        let (world, executor) = World::open(dir.path(), TickRate::new(100.).unwrap())?;
        let roster = Roster::default();
        let player = roster
            .reserve(
                &world,
                &Profile {
                    id: [1; 16],
                    name: "Player".into(),
                    properties: Vec::new(),
                },
            )?
            .unwrap();
        let component = nbt::snbt::value(&format!(
            r##"{{text:"[Badge] 🌱",color:"#ff55aa",bold:1b,
                hover_event:{{action:"show_text",value:"View profile"}},
                click_event:{{action:"suggest_command",command:"/msg Player "}},
                extra:[{{text:"{}",color:"#ff5599",italic:1b}}]}}"##,
            "a".repeat(12 * 1024)
        ))?;
        let bytes = nbt::write_network(&component).map_err(io::Error::other)?;
        let delivery = Delivery {
            message: Arc::new(Message::unsigned(player.profile_id, "hello")),
            unsigned: None,
            bound: Arc::new(Bound::default()),
        };
        let queue_encoded = |encoded: &str| {
            let text = format!("{}{encoded}", PlayerEntities::CHAT_NBT_PREFIX);
            player.queue_chat(
                Some(player.id),
                Delivery {
                    unsigned: Some(Tag::String(text.into()).into()),
                    ..delivery.clone()
                },
            );
        };
        queue_encoded(&STANDARD.encode(&bytes));
        let queued = player.chat_inbox.try_recv().unwrap();
        assert_eq!(queued.unsigned.as_deref(), Some(&component));

        let state = LastSeen::default();
        let mut expected = delivery.packet(&state)?;
        // Insert the component between the presence flag and the filter mask.
        let flag = expected.len() - 2;
        expected.splice(flag..flag + 1, std::iter::once(1).chain(bytes));
        assert_eq!(queued.packet(&state)?, expected);

        for malformed in [
            "!".into(),
            STANDARD.encode([1, 1]),
            STANDARD.encode([8, 0, 0, 0]),
        ] {
            queue_encoded(&malformed);
            assert!(player.chat_inbox.try_recv().is_err());
        }

        drop(player);
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn unsigned_chat_follows_visibility_and_allows_per_viewer_plugin_results() {
        let dir = tempfile::tempdir().unwrap();
        let (world, executor) = World::open(dir.path(), TickRate::new(200.).unwrap()).unwrap();
        let roster = Roster::default();
        let login = |id: u8, name: &str| {
            let profile = Profile {
                name: name.into(),
                id: [id; 16],
                properties: Vec::new(),
            };
            roster.reserve(&world, &profile).unwrap().unwrap()
        };
        let a = login(1, "A");
        let b = login(2, "B");
        a.chat("early", None);
        assert_eq!(a.inbox.try_recv().unwrap(), "<A> early");
        assert!(b.inbox.try_recv().is_err());
        for peer in roster.peers.lock().unwrap().values_mut() {
            peer.pose = Some((Pose::default(), 1));
        }
        a.chat("hi 🌱", None);
        for player in [&a, &b] {
            assert_eq!(player.inbox.try_recv().unwrap(), "<A> hi 🌱");
        }
        b.set_client_info(4, false);
        assert_eq!(b.chat_visibility(), ChatVisibility::System);
        a.chat("no", None);
        a.say("yes");
        assert_eq!(b.inbox.try_recv().unwrap(), "[A] yes");
        b.set_client_info(u32::MAX, false);
        assert_eq!(b.chat_visibility(), ChatVisibility::Hidden);
        a.say("no");
        assert!(b.inbox.try_recv().is_err());
        b.set_client_info(0, false);
        let other = b.id;
        let roster_copy = roster.clone();
        let handler: ChatEvents = Arc::new(move |id, text| {
            assert_eq!(roster_copy.online(), 2);
            vec![
                (0, "unknown".into()),
                (id, "!".repeat(8193)),
                (other, text.into()),
            ]
        });
        let _ = a.inbox.try_iter().count();
        a.chat("rendered", Some(&handler));
        assert_eq!(b.inbox.try_recv().unwrap(), "rendered");
        assert!(a.inbox.try_recv().is_err());
        drop((a, b));
        executor.shutdown().unwrap();
    }

    #[test]
    fn lifecycle_notifies_current_owner_once_even_with_a_full_entity_queue() {
        let dir = tempfile::tempdir().unwrap();
        let (world, executor) = World::open(dir.path(), TickRate::new(200.).unwrap()).unwrap();
        let roster = Roster::default();
        let lookup = roster.entities();
        let scheduler = world.live.clone();
        let profile = Profile {
            name: "Lifecycle".into(),
            id: [7; 16],
            properties: Vec::new(),
        };
        let (send, receive) = mpsc::channel();
        let events: PlayerEvents = Arc::new(move |event| {
            let player = lookup.get(event.uuid).unwrap();
            assert_eq!(player.id(), event.id as u64);
            assert_eq!(player.chunk(), event.chunk);
            assert!(scheduler.owns(event.chunk));
            assert!(!player.is_retired());
            send.send(event).unwrap();
        });
        let slot = roster.reserve(&world, &profile).unwrap().unwrap();
        let id = slot.id;
        slot.join(&world, &events).unwrap();
        assert!(slot.join(&world, &events).is_err());
        let destination = ChunkPos::new(98, 2);
        slot.move_to(destination).unwrap();
        while slot.entity.add(12_000, None, |_, _| {}, None).is_ok() {}
        drop(slot);
        let received: Vec<_> = receive.try_iter().collect();
        assert_eq!(received.len(), 2);
        for (event, kind, chunk) in [
            (&received[0], PlayerEventKind::Join, CENTER),
            (&received[1], PlayerEventKind::Quit, destination),
        ] {
            assert_eq!(event.kind, kind);
            assert_eq!(event.id, id);
            assert_eq!(event.name, profile.name);
            assert_eq!(event.uuid, profile.id);
            assert_eq!(event.chunk, chunk);
        }
        executor.shutdown().unwrap();
    }

    #[test]
    fn plugin_inventory_batch_orders_writes_and_retires_before_drop_preview() -> io::Result<()> {
        use crate::player_data::Item;
        let dir = tempfile::tempdir()?;
        let (world, executor) = World::open(dir.path(), TickRate::new(100.).unwrap())?;
        let roster = Roster::default();
        let players = roster.entities();
        let profile = Profile {
            id: [6; 16],
            name: "Inventory".into(),
            properties: vec![],
        };
        let slot = roster.reserve(&world, &profile)?.unwrap();
        let id = slot.id;
        slot.stage(
            Pose::default(),
            Default::default(),
            GameMode::Creative,
            Default::default(),
        );
        let empty: crate::menu::Inventory = std::array::from_fn(|_| None);
        let publish = || {
            slot.refresh_details(DetailSource {
                inventory: &empty,
                selected: 0,
                xp_delay: 0,
                sleep_ticks: 0,
                max_health: 20.,
                vitals: Default::default(),
                experience: Default::default(),
            })
        };
        publish();
        for index in std::iter::repeat_n(1, 36).chain((0..36).cycle().take(72)) {
            assert_eq!(players.plugin_set_item(id, index, None), Some(true));
        }
        assert!(slot.command_requests.try_recv().is_err());
        let diamonds = Some(Item::new("diamond", 3)?);
        let apple = Some(Item::new("apple", 1)?);
        assert_eq!(
            players.plugin_inventory(id, vec![(2, diamonds.clone()), (43, None)], false, None),
            None
        );
        assert_eq!(players.plugin_inventory(id, vec![], false, Some(9)), None);
        assert!(players.details(id).unwrap().inventory[2].is_none());
        assert!(slot.command_requests.try_recv().is_err());
        for i in 0..37 {
            let item = if i % 2 == 0 { &diamonds } else { &apple };
            assert_eq!(players.plugin_set_item(id, 2, item.clone()), Some(true));
            assert_eq!(players.details(id).unwrap().inventory[2], *item);
        }
        let extras = [
            Some(Item::new("wolf_armor", 1)?),
            Some(Item::new("saddle", 1)?),
        ];
        assert_eq!(
            players.plugin_inventory(
                id,
                vec![
                    (40, apple.clone()),
                    (41, extras[0].clone()),
                    (42, extras[1].clone())
                ],
                true,
                Some(2)
            ),
            Some(true)
        );
        publish();
        let (view, hidden) = players.plugin_inventory_snapshot(id).unwrap();
        assert_eq!(view.selected, 2);
        assert_eq!(view.inventory[2], diamonds);
        assert_eq!(view.inventory[40], apple);
        assert_eq!(hidden, extras);
        assert_eq!(roster.peers.lock().unwrap()[&id].equipment[0], diamonds);
        assert!(matches!(
            slot.command_requests.try_recv(),
            Ok(mailbox::Request::PluginInventory)
        ));
        assert!(slot.command_requests.try_recv().is_err());
        let batch = slot.take_inventory_batch().unwrap();
        assert_eq!(batch.writes.len(), 40);
        assert_eq!(batch.writes[0], (2, diamonds.clone(), false));
        assert_eq!(batch.writes[1], (2, apple, false));
        assert_eq!(batch.writes[2], (2, diamonds.clone(), false));
        assert!(batch.writes[37..].iter().all(|write| write.2));
        publish();
        assert!(players.details(id).unwrap().inventory[2].is_none());

        // A different owner command separates batches. Acknowledging the
        // first cannot retire a later clear of the same slot.
        for index in 0..36 {
            assert_eq!(
                players.plugin_set_item(id, index, diamonds.clone()),
                Some(true)
            );
        }
        assert_eq!(
            players.plugin_set_vital(id, PluginVital::Food(12)),
            Some(true)
        );
        assert_eq!(players.plugin_set_item(id, 2, None), Some(true));
        assert!(matches!(
            slot.command_requests.try_recv(),
            Ok(mailbox::Request::PluginInventory)
        ));
        assert_eq!(slot.take_inventory_batch().unwrap().writes.len(), 36);
        assert!(matches!(
            slot.command_requests.try_recv(),
            Ok(mailbox::Request::PluginSetVital(_))
        ));
        assert!(matches!(
            slot.command_requests.try_recv(),
            Ok(mailbox::Request::PluginInventory)
        ));
        assert_eq!(
            slot.take_inventory_batch().unwrap().writes,
            [(2, None, false)]
        );
        for _ in 0..mailbox::CAPACITY {
            assert_eq!(
                players.plugin_set_vital(id, PluginVital::Food(10)),
                Some(true)
            );
        }
        assert_eq!(players.plugin_set_item(id, 2, diamonds), None);
        assert!(players.details(id).unwrap().inventory[2].is_none());
        assert_eq!(players.plugin_set_item(id, 2, None), Some(true));
        drop(slot);
        assert_eq!(players.plugin_set_item(id, 2, None), Some(false));
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn inline_plugin_mode_is_cancellable_reentrant_and_ordered() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let (world, executor) = World::open(dir.path(), TickRate::new(100.).unwrap())?;
        let roster = Roster::default();
        let players = roster.entities();
        let profile = Profile {
            id: [8; 16],
            name: "Mode".into(),
            properties: vec![],
        };
        let slot = roster.reserve(&world, &profile)?.unwrap();
        let id = slot.id;
        let publish = || {
            slot.stage(
                Pose::default(),
                Default::default(),
                GameMode::Survival,
                Default::default(),
            )
        };
        publish();
        assert_eq!(
            players.plugin_change_game_mode(id, GameMode::Creative, |_| panic!()),
            Err(PluginBlockError::WrongOwner)
        );
        let owner = players.clone();
        slot.on_owner(&world.live, move || {
            owner
                .plugin_change_game_mode(id, GameMode::Survival, |_| panic!())
                .unwrap();
            owner
                .plugin_change_game_mode(id, GameMode::Adventure, |old| {
                    assert_eq!(owner.state(id).unwrap().mode, old);
                    false
                })
                .unwrap();
            assert_eq!(owner.state(id).unwrap().mode, GameMode::Survival);
            assert_eq!(owner.previous_game_mode(id), None);
            for (from, to) in [
                (GameMode::Survival, GameMode::Creative),
                (GameMode::Creative, GameMode::Adventure),
            ] {
                let mut calls = 0;
                owner
                    .plugin_change_game_mode(id, to, |old| {
                        calls += 1;
                        assert_eq!(from, old);
                        assert_eq!(owner.state(id).unwrap().mode, from);
                        true
                    })
                    .unwrap();
                assert_eq!(calls, 1);
                assert_eq!(owner.state(id).unwrap().mode, to);
                assert_eq!(owner.previous_game_mode(id), Some(from));
            }
        })?;
        for expected in [GameMode::Creative, GameMode::Adventure] {
            publish();
            assert_eq!(players.state(id).unwrap().mode, GameMode::Adventure);
            assert_eq!(players.previous_game_mode(id), Some(GameMode::Creative));
            assert!(
                matches!(slot.command_requests.try_recv(), Ok(mailbox::Request::AcceptedMode(mode)) if mode == expected)
            );
            slot.retire_mode();
        }
        assert!(slot.command_requests.try_recv().is_err());
        drop(slot);
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn entity_lookup_tracks_login_lifetime_and_never_rebinds_an_old_queue() {
        let dir = tempfile::tempdir().unwrap();
        let (world, executor) = World::open(dir.path(), TickRate::new(200.).unwrap()).unwrap();
        let roster = Roster::default();
        let lookup = roster.entities();
        let profile = Profile {
            id: [9; 16],
            name: "EntityTest".to_owned(),
            properties: Vec::new(),
        };
        let first = roster.reserve(&world, &profile).unwrap().unwrap();
        let old = lookup.get(profile.id).unwrap();
        assert_eq!(old.id(), first.entity.id());
        assert!(lookup.get([8; 16]).is_none());
        let id = first.id;
        assert_eq!(lookup.state(id), None);
        assert_eq!(lookup.details(id), None);
        first.stage(
            Pose::default(),
            Default::default(),
            GameMode::Survival,
            Metadata {
                input: 32,
                flags: 8,
                air: -2,
                frozen: 27,
                ..Default::default()
            },
        );
        assert_eq!(
            lookup.state(id),
            Some(PlayerControlState {
                dimension: BuiltinDimension::Overworld,
                location: Pose::default().into(),
                grounded: false,
                eye_height: f64::from(1.62_f32),
                mode: GameMode::Survival,
                flying: false,
                input: 32,
                flags: 8,
                air: -2,
                frozen: 27,
                stance: 0,
            })
        );
        assert_eq!(lookup.details(id), None);
        let mut inventory: crate::menu::Inventory = std::array::from_fn(|_| None);
        inventory[3] = Some(crate::player_data::Item::new("apple", 3).unwrap());
        let publish = |inventory: &crate::menu::Inventory, health, level| {
            first.refresh_details(DetailSource {
                inventory,
                selected: 3,
                xp_delay: 2,
                sleep_ticks: 0,
                max_health: 20.,
                vitals: crate::player_data::Vitals {
                    health,
                    ..Default::default()
                },
                experience: crate::experience::Experience {
                    level,
                    ..Default::default()
                },
            });
        };
        publish(&inventory, 17., 5);
        let before = lookup.details(id).unwrap();
        assert_eq!(before.selected, 3);
        publish(&inventory, 18., 6);
        let healed = lookup.details(id).unwrap();
        assert!(Arc::ptr_eq(&before.inventory, &healed.inventory));
        assert_eq!(before.vitals.health, 17.);
        assert_eq!(healed.vitals.health, 18.);
        assert_eq!(healed.experience.level, 6);
        inventory[3].as_mut().unwrap().count -= 1;
        publish(&inventory, 18., 6);
        let after = lookup.details(id).unwrap();
        assert!(!Arc::ptr_eq(&before.inventory, &after.inventory));
        assert_eq!(after.inventory[3].as_ref().unwrap().count, 2);
        drop(first);
        assert_eq!(lookup.state(id), None);
        assert_eq!(lookup.details(id), None);
        assert_eq!(before.inventory[3].as_ref().unwrap().count, 3);
        assert!(lookup.get(profile.id).is_none());
        let second = roster.reserve(&world, &profile).unwrap().unwrap();
        let current = lookup.get(profile.id).unwrap();
        assert_eq!(lookup.state(id), None);
        assert_eq!(lookup.details(second.id), None);
        assert_ne!(current.id(), old.id());
        assert!(old.is_retired());
        assert!(!old.execute(1, |_| panic!("stale queue executed"), None));
        assert!(!current.is_retired());
        drop(second);
        drop(roster);
        assert!(lookup.peers.upgrade().is_none());
        executor.shutdown().unwrap();
    }
}
