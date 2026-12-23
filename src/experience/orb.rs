use crate::auxiliary::{EntityPose, EntityRecord};
use crate::drops::wire;
use crate::nbt::{Compound, Tag};
use crate::physics::PickupArea;
use crate::protocol::{invalid, put_varint};
use crate::random::RandomSource;
use crate::region::ChunkPos;
use crate::registry::{CollisionBox, RegistrySnapshot};
use std::io;
use std::sync::Arc;

mod unstuck;

/// Paper metadata attached to freshly spawned awards. A merge preserves
/// the receiving orb's original reason and UUID references.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrbOrigin {
    Furnace(Option<[u8; 16]>),
    Grindstone([u8; 16]),
    BlockBreak(Option<[u8; 16]>),
    PlayerDeath([u8; 16]),
    ExperienceBottle {
        source: [u8; 16],
        trigger: Option<[u8; 16]>,
    },
    Fishing {
        source: [u8; 16],
        trigger: [u8; 16],
    },
    Breed {
        source: [u8; 16],
        trigger: Option<[u8; 16]>,
    },
    VillagerTrade {
        source: [u8; 16],
        trigger: [u8; 16],
    },
    MobDeath {
        source: [u8; 16],
        trigger: [u8; 16],
    },
    /// Recent player credit enables XP, but the lethal damage had no entity.
    EnvironmentalDeath([u8; 16]),
}

impl OrbOrigin {
    fn tag(self) -> Tag {
        let mut data = Compound::new();
        let (reason, source, trigger) = match self {
            Self::Furnace(trigger) => ("FURNACE", None, trigger),
            Self::Grindstone(trigger) => ("GRINDSTONE", None, Some(trigger)),
            Self::BlockBreak(trigger) => ("BLOCK_BREAK", None, trigger),
            Self::PlayerDeath(source) => ("PLAYER_DEATH", Some(source), None),
            Self::ExperienceBottle { source, trigger } => ("EXP_BOTTLE", Some(source), trigger),
            Self::Fishing { source, trigger } => ("FISHING", Some(source), Some(trigger)),
            Self::Breed { source, trigger } => ("BREED", Some(source), trigger),
            Self::VillagerTrade { source, trigger } => {
                ("VILLAGER_TRADE", Some(source), Some(trigger))
            }
            Self::MobDeath { source, trigger } => ("ENTITY_DEATH", Some(source), Some(trigger)),
            Self::EnvironmentalDeath(source) => ("ENTITY_DEATH", Some(source), None),
        };
        data.insert("reason", Tag::String(reason.into()));
        for (key, id) in [("source", source), ("trigger", trigger)] {
            let Some(id) = id else { continue };
            data.insert(
                key,
                Tag::IntArray(
                    id.as_chunks::<4>()
                        .0
                        .iter()
                        .copied()
                        .map(i32::from_be_bytes)
                        .collect(),
                ),
            );
        }
        Tag::Compound(data)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OrbSettings {
    pub fast_orbs: bool,
    pub fire_resistant: bool,
    pub groups_per_area: i32,
    pub explosion_immune: bool,
    pub min_y: i32,
}
impl Default for OrbSettings {
    fn default() -> Self {
        Self {
            fast_orbs: false,
            fire_resistant: false,
            groups_per_area: 40,
            explosion_immune: false,
            min_y: -64,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Collector {
    pub id: i32,
    pub pos: [f64; 3],
    pub eye_height: f64,
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrbTick {
    pub moved: bool,
    pub needs_sync: bool,
    pub merge_due: bool,
    pub removed: bool,
}

/// The non-default values for pairing use the same field order as dirty
/// updates. In particular, a cleared flag must be sent to an existing viewer.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OrbMetadata {
    on_fire: bool,
    no_gravity: bool,
    value: i32,
}

impl OrbMetadata {
    pub(crate) fn packet(self, id: i32, previous: Self) -> Vec<u8> {
        let mut bytes = wire::header(id);
        if self.on_fire != previous.on_fire {
            bytes.extend([0, 0, u8::from(self.on_fire)]);
        }
        if self.no_gravity != previous.no_gravity {
            bytes.extend([5, 8, u8::from(self.no_gravity)]);
        }
        if self.value != previous.value {
            bytes.extend([8, 1]);
            put_varint(&mut bytes, self.value as usize);
        }
        bytes.push(0xff);
        bytes
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Orb {
    id: i32,
    uuid: [u8; 16],
    pub(super) pose: EntityPose,
    pub(crate) scoreboard_tags: crate::auxiliary::EntityTags,
    pub(crate) portal_cooldown: i32,
    pub(super) age: i32,
    pub(super) ticks: i32,
    pub(super) hints: wire::MotionHints,
    pub(super) ticks_lived: i32,
    pub(super) following: Option<i32>,
    pub(super) no_gravity: bool,
    pub(crate) health: i16,
    pub(super) fire_ticks: i16,
    pub(super) on_fire: bool,
    pub(super) fire_override: Option<bool>,
    pub(super) hits: u32,
    pub(super) invulnerable: bool,
    value: i32,
    pub(super) count: i32,
    source: Option<Arc<Compound>>,
}

const VALUES: [i32; 11] = [1, 3, 7, 17, 37, 73, 149, 307, 617, 1237, 2477];
const LARGE: [i32; 15] = [
    4957, 9923, 19853, 39709, 79423, 158849, 317701, 635413, 1270849, 2541701, 5083423, 10166857,
    20333759, 40667527, 81335063,
];

/// CraftBukkit's extra thresholds above 2477 use strict greater-than.
pub fn orb_value(max: i32) -> i32 {
    if max > 162670129 {
        return max - 100000;
    }
    LARGE
        .into_iter()
        .rev()
        .find(|n| max > *n)
        .or_else(|| VALUES.into_iter().rev().find(|n| max >= *n))
        .unwrap_or(1)
}

/// Preserve Canvas's fastOrbs early return after the first denomination.
pub fn split(mut points: i32, settings: &OrbSettings) -> Vec<i32> {
    let mut values = Vec::new();
    while points > 0 {
        let value = orb_value(points);
        values.push(value);
        if settings.fast_orbs {
            break;
        }
        points -= value;
    }
    values
}

impl Orb {
    pub fn new(
        id: i32,
        uuid: [u8; 16],
        value: i32,
        pos: [f64; 3],
        motion: [f64; 3],
    ) -> io::Result<Self> {
        let pose = EntityPose {
            pos,
            motion,
            ..Default::default()
        };
        pose.validate()?;
        if value <= 0 {
            return Err(invalid("non-positive experience orb value"));
        }
        Ok(Self {
            id,
            uuid,
            pose,
            scoreboard_tags: Default::default(),
            portal_cooldown: 0,
            value,
            health: 5,
            fire_ticks: 0,
            on_fire: false,
            fire_override: None,
            hits: 0,
            invulnerable: false,
            count: 1,
            age: 0,
            ticks: 0,
            hints: Default::default(),
            ticks_lived: 0,
            following: None,
            no_gravity: false,
            source: None,
        })
    }

    // The owner preflights the shifted chunk before committing an impact.
    pub(crate) fn spawn_position(pos: [f64; 3], direction: [f64; 3]) -> io::Result<[f64; 3]> {
        let length = direction.into_iter().map(|n| n * n).sum::<f64>().sqrt();
        if !length.is_finite() {
            return Err(invalid("invalid orb direction"));
        }
        Ok(if length < f64::from(1.0e-5f32) {
            pos
        } else {
            std::array::from_fn(|i| pos[i] + direction[i] / length * 0.25)
        })
    }

    pub fn spawn(
        id: i32,
        uuid: [u8; 16],
        value: i32,
        pos: [f64; 3],
        direction: [f64; 3],
        random: &mut impl RandomSource,
    ) -> io::Result<Self> {
        let angle = random.next_float() * 360.;
        let mut motion = [
            (random.next_double() * 0.2 - 0.1) * 2.,
            random.next_double() * 0.2 * 2.,
            (random.next_double() * 0.2 - 0.1) * 2.,
        ];
        let dot = direction
            .into_iter()
            .zip(motion)
            .map(|(a, b)| a * b)
            .sum::<f64>();
        if dot < 0. {
            motion = motion.map(|n| -n);
        }
        let pos = Self::spawn_position(pos, direction)?;
        let mut orb = Self::new(id, uuid, value, pos, motion)?;
        orb.pose.rotation[0] = angle;
        Ok(orb)
    }

    pub fn with_origin(mut self, origin: OrbOrigin) -> Self {
        Arc::make_mut(self.source.get_or_insert_with(Default::default))
            .insert("Paper.ExpData", origin.tag());
        self
    }

    pub fn id(&self) -> i32 {
        self.id
    }
    pub fn uuid(&self) -> [u8; 16] {
        self.uuid
    }
    pub fn value(&self) -> i32 {
        self.value
    }
    pub(crate) fn set_reward(&mut self, (value, count): (i32, i32)) {
        self.value = value;
        self.count = count;
    }

    pub(crate) fn collect_unit(&mut self) {
        self.count = self.count.saturating_sub(1);
    }

    pub fn count(&self) -> i32 {
        self.count
    }
    pub fn age(&self) -> i32 {
        self.age
    }
    pub fn following(&self) -> Option<i32> {
        self.following
    }
    pub fn icon(&self) -> u8 {
        VALUES
            .partition_point(|v| *v <= self.value)
            .saturating_sub(1) as u8
    }
    pub fn pos(&self) -> [f64; 3] {
        self.pose.pos
    }
    pub(crate) fn rotate_command(&mut self, turn: crate::commands::view::Turn) {
        self.pose.rotation = turn.rotation(self.pose.pos, self.pose.rotation);
        self.hints.syncs = self.hints.syncs.wrapping_add(1);
    }
    pub(crate) fn moved_by_piston(&mut self, pose: EntityPose) {
        self.pose = pose;
        self.hints.syncs = self.hints.syncs.wrapping_add(1);
    }
    pub(crate) fn raise_to(&mut self, height: f64) {
        self.pose.pos[1] = height;
        self.hints.syncs = self.hints.syncs.wrapping_add(1);
    }
    pub(crate) fn lightning(&mut self) {
        if !self.invulnerable {
            self.health = self.health.saturating_sub(5);
            if self.health <= 0 {
                self.count = 0;
            }
        }
    }

    pub(crate) fn command_hurt(&mut self, cause: &str, damage: f32) -> bool {
        if self.invulnerable && !crate::armor::tags::bypasses_invulnerability(cause) {
            return false;
        }
        self.health = (f32::from(self.health) - damage) as i16;
        if self.health <= 0 {
            self.discard();
        }
        true
    }

    pub(crate) fn explosion(&mut self, damage: f32, impulse: [f64; 3], immune: bool) {
        if damage > 0. && !immune && !self.invulnerable {
            self.health = (f32::from(self.health) - damage) as i16;
            if self.health <= 0 {
                self.count = 0;
                return;
            }
        }
        crate::drops::motion::push(&mut self.pose.motion, impulse);
        self.hints.syncs = self.hints.syncs.wrapping_add(1);
    }
    pub fn motion(&self) -> [f64; 3] {
        self.pose.motion
    }
    pub(crate) fn tracking_pose(&self) -> wire::GroundPose {
        wire::GroundPose {
            pose: self.pose,
            ticks: self.ticks,
            hints: self.hints,
        }
    }

    pub fn grounded(&self) -> bool {
        self.pose.grounded
    }
    pub fn chunk(&self) -> ChunkPos {
        self.pose.chunk()
    }
    pub(crate) fn arrive_portal(&mut self, pose: EntityPose) {
        self.pose = pose;
        self.portal_cooldown = 300;
    }
    pub(crate) fn discard(&mut self) {
        self.count = 0;
    }
    pub fn is_removed(&self) -> bool {
        self.count <= 0
    }
    pub fn bounds(&self) -> CollisionBox {
        let [x, y, z] = self.pos();
        CollisionBox {
            min: [x - 0.25, y, z - 0.25],
            max: [x + 0.25, y + 0.5, z + 0.25],
        }
    }

    fn matches_group(&self, id: i32, value: i32, settings: &OrbSettings) -> bool {
        !self.is_removed()
            && (settings.fast_orbs
                || self.value == value
                    && self.id.wrapping_sub(id) % settings.groups_per_area.max(1) == 0)
    }

    fn absorb(&mut self, count: i32, value: i32, settings: &OrbSettings) -> bool {
        let (destination, n) = if settings.fast_orbs {
            (&mut self.value, value)
        } else {
            (&mut self.count, count)
        };
        let Some(total) = destination.checked_add(n) else {
            return false;
        };
        *destination = total;
        true
    }

    pub fn merge_award(
        orbs: &mut [Self],
        pos: [f64; 3],
        value: i32,
        settings: &OrbSettings,
        random: &mut impl RandomSource,
    ) -> bool {
        if value <= 0 {
            return false;
        }
        let area = CollisionBox {
            min: pos.map(|n| n - 0.5),
            max: pos.map(|n| n + 0.5),
        };
        let id = if settings.fast_orbs {
            -1
        } else {
            random.next_bounded(settings.groups_per_area.max(1))
        };
        for orb in orbs {
            if orb.matches_group(id, value, settings)
                && area.intersects_entity(&orb.bounds())
                && orb.absorb(1, value, settings)
            {
                orb.age = 0;
                return true;
            }
        }
        false
    }

    pub fn try_merge(&mut self, other: &mut Self, settings: &OrbSettings) -> bool {
        self.try_merge_with(other, settings, |_, _| true)
    }

    pub(crate) fn try_merge_with(
        &mut self,
        other: &mut Self,
        settings: &OrbSettings,
        permit: impl FnOnce(&Self, &Self) -> bool,
    ) -> bool {
        if self.is_removed()
            || other.id == self.id
            || other.uuid == self.uuid
            || !other.matches_group(self.id, self.value, settings)
        {
            return false;
        }
        let radius = if settings.fast_orbs { 0.9 } else { 0.5 };
        let body = self.bounds();
        let area = CollisionBox {
            min: body.min.map(|n| n - radius),
            max: body.max.map(|n| n + radius),
        };
        let total = if settings.fast_orbs {
            self.value.checked_add(other.value)
        } else {
            self.count.checked_add(other.count)
        };
        let Some(total) = total else {
            return false;
        };
        if !area.intersects_entity(&other.bounds()) || !permit(self, other) {
            return false;
        }
        if settings.fast_orbs {
            self.value = total;
        } else {
            self.count = total;
        }
        self.age = self.age.min(other.age);
        other.count = 0;
        true
    }

    /// Scan before applying this tick's movement.
    pub fn merge_due(&self, settings: &OrbSettings) -> bool {
        let next = self.ticks.wrapping_add(1);
        let due = if settings.fast_orbs {
            next % 2 == 0
        } else {
            next % 20 == 1
        };
        due && !self.is_removed()
    }

    pub fn touches(&self, player_pos: [f64; 3]) -> bool {
        self.touches_area(PickupArea::new(CollisionBox::standing(player_pos)))
    }

    pub fn touches_area(&self, area: PickupArea) -> bool {
        !self.is_removed() && area.touches(&self.bounds())
    }

    /// One unit from a grouped orb. The owner decrements the player's
    /// cooldown once per game tick, independently of the orb update.
    pub fn pickup(&mut self, player_pos: [f64; 3], delay: &mut i32, settings: &OrbSettings) -> i32 {
        self.pickup_in(
            PickupArea::new(CollisionBox::standing(player_pos)),
            delay,
            settings,
        )
    }

    pub fn pickup_in(&mut self, area: PickupArea, delay: &mut i32, settings: &OrbSettings) -> i32 {
        if *delay != 0 || !self.touches_area(area) {
            return 0;
        }
        *delay = if settings.fast_orbs { 0 } else { 2 };
        self.collect_unit();
        self.value
    }

    pub fn from_nbt(id: i32, root: &Compound) -> io::Result<Self> {
        let record = EntityRecord::read(root)?;
        if record.id != "minecraft:experience_orb"
            || root
                .get("Passengers")
                .is_some_and(|n| !matches!(n,Tag::List(entries) if entries.is_empty()))
        {
            return Err(invalid("expected an experience orb"));
        }
        let short = |key: &str, default| match root.get(key) {
            None => Ok(default),
            Some(&Tag::Short(n)) => Ok(n),
            _ => Err(invalid("invalid orb health, fire or age")),
        };
        let value = match root.get("Value") {
            Some(&Tag::Int(n)) => n,
            Some(&Tag::Short(n)) => i32::from(n),
            _ => return Err(invalid("invalid orb value")),
        };
        let mut orb = Self::new(
            id,
            record.uuid,
            value.max(1),
            record.pose.pos,
            record.pose.loaded_motion(),
        )?;
        orb.value = value;
        orb.pose.grounded = record.pose.grounded;
        orb.pose.rotation = record.pose.rotation;
        orb.health = short("Health", 5)?;
        orb.fire_ticks = short("Fire", 0)?;
        orb.fire_override = match root.get("Paper.FireOverride") {
            Some(Tag::String(value)) if *value == "TRUE" => Some(true),
            Some(Tag::String(value)) if *value == "FALSE" => Some(false),
            Some(Tag::String(_)) => None,
            _ => match root.get("HasVisualFire") {
                Some(Tag::Byte(value)) => Some(*value != 0),
                _ => None,
            },
        };
        orb.invulnerable = record.state.invulnerable;
        orb.scoreboard_tags = crate::auxiliary::EntityTags::read(root);
        orb.portal_cooldown = record.state.portal_cooldown;
        orb.age = short("Age", 0)?.into();
        orb.no_gravity = record.state.no_gravity;
        orb.ticks_lived = record.ticks_lived;
        orb.count = match root.get("Count") {
            None => 1,
            Some(&Tag::Int(n)) if n > 0 => n,
            _ => return Err(invalid("invalid orb count")),
        };
        if !matches!(root.get("Paper.ExpData"), None | Some(Tag::Compound(_))) {
            return Err(invalid("invalid Paper orb metadata"));
        }
        orb.source = Some(Arc::new(root.clone()));
        Ok(orb)
    }

    pub fn to_nbt(&self) -> io::Result<Compound> {
        if self.is_removed() {
            return Err(invalid("cannot save a removed orb"));
        }
        self.snapshot_nbt()
    }

    /// The owner may still be processing a pickup when a plugin sets count to zero.
    pub fn snapshot_nbt(&self) -> io::Result<Compound> {
        let mut root = self.source.as_deref().cloned().unwrap_or_default();
        self.scoreboard_tags.write(&mut root);
        let base = EntityRecord::create("minecraft:experience_orb", self.uuid, self.pose)?;
        for (name, value) in base.iter() {
            root.insert(name.clone(), value.clone());
        }
        root.insert("Health", Tag::Short(self.health));
        if self.fire_ticks != 0 || root.get("Fire").is_some() {
            root.insert("Fire", Tag::Short(self.fire_ticks));
        }
        root.insert("Age", Tag::Short(self.age as i16));
        root.insert("Value", Tag::Int(self.value));
        root.insert("Count", Tag::Int(self.count));
        if self.portal_cooldown != 0 || root.get("PortalCooldown").is_some() {
            root.insert("PortalCooldown", Tag::Int(self.portal_cooldown));
        }
        root.insert("Spigot.ticksLived", Tag::Int(self.ticks_lived));
        if root.get("Paper.ExpData").is_none() {
            root.insert("Paper.ExpData", Tag::Compound(Compound::new()));
        }
        Ok(root)
    }

    pub fn spawn_packet(&self, registry: &RegistrySnapshot) -> io::Result<Vec<u8>> {
        if self.is_removed() {
            return Err(invalid("cannot spawn a removed orb"));
        }
        let kind = registry
            .id("minecraft:entity_type", "minecraft:experience_orb")
            .ok_or_else(|| invalid("missing orb type"))?;
        Ok(wire::spawn(self.id, self.uuid, self.pose, kind))
    }
    pub(crate) fn hits(&self) -> u32 {
        self.hits
    }
    pub(crate) fn metadata(&self) -> OrbMetadata {
        OrbMetadata {
            on_fire: self.on_fire,
            no_gravity: self.no_gravity,
            value: self.value,
        }
    }
    pub fn metadata_packet(&self) -> Vec<u8> {
        self.metadata().packet(self.id, OrbMetadata::default())
    }
    pub fn position_packet(&self) -> Vec<u8> {
        wire::position(self.id, self.pose)
    }
    pub fn motion_packet(&self) -> Vec<u8> {
        wire::motion(self.id, self.motion())
    }
    pub fn collect_packet(&self, player_id: i32) -> Vec<u8> {
        wire::collect(self.id, player_id, 1)
    }
    pub fn remove_packet(&self) -> Vec<u8> {
        wire::remove(self.id)
    }
}
