//! 26.3 player NBT. PlayerDataStorage writes a gzip-compressed compound at
//! players/data/<uuid>.dat, without the Data wrapper used by level.dat.
//! Read arbitrary copies, but only publish updates inside the disposable lab.

mod abilities;
mod recipe_book;
pub(crate) use recipe_book::RecipeBookState;
mod region_bars;
mod respawn;
pub use region_bars::{BarPlacement, RegionBar, RegionBars};
pub use respawn::RespawnConfig;
mod effects;
mod experience;
mod exposure;
mod vitals;
mod warden;
pub use abilities::PlayerAbilities;
pub use experience::RespawnExperience;
pub use exposure::Exposure;
pub(crate) use vitals::FoodChange;
pub use vitals::Vitals;
pub(crate) use warden::WardenTracker;
pub use warden::WardenWarning;
mod import;
pub(crate) use import::ImportIdentity;
mod display;
mod inventory;
pub(crate) use display::PostEffects;
mod mount;
mod store;

pub use inventory::banner::BannerLayer;
pub(crate) use inventory::banner::{BANNER_PATTERNS, BASE_COLOR, DYE_COLORS, is_banner};
pub use inventory::stand::StandAppearance;
pub use inventory::{Item, MapPostProcessing};
pub use store::{PlayerStore, player_path};

use crate::chunk::DATA_VERSION;
use crate::level::BuiltinDimension;
use crate::nbt::{Compound, Tag};
use std::borrow::Cow;
use std::io::{self, ErrorKind};
use std::ops::Deref;

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, message.into())
}

fn integer(fields: &Compound, key: &str, default: i32) -> io::Result<i32> {
    match fields.get(key) {
        Some(&Tag::Int(n)) => Ok(n),
        Some(&Tag::Byte(n)) => Ok(n.into()),
        Some(&Tag::Short(n)) => Ok(n.into()),
        None => Ok(default),
        _ => Err(invalid(format!("invalid {key} integer"))),
    }
}

fn string(fields: &Compound, key: &str) -> io::Result<Option<String>> {
    match fields.get(key) {
        Some(Tag::String(s)) => Ok(Some(s.to_string_lossy())),
        None => Ok(None),
        _ => Err(invalid(format!("invalid {key} string"))),
    }
}

fn child<'a>(fields: &'a Compound, key: &str) -> io::Result<Option<&'a Compound>> {
    match fields.get(key) {
        Some(Tag::Compound(compound)) => Ok(Some(compound)),
        None => Ok(None),
        _ => Err(invalid(format!("invalid {key} compound"))),
    }
}

// Only used on fields validated during parsing and owned by this module.
fn child_mut<'a>(fields: &'a mut Compound, key: &str) -> &'a mut Compound {
    if fields.get(key).is_none() {
        fields.insert(key, Tag::Compound(Compound::new()));
    }
    let Some(Tag::Compound(compound)) = fields.get_mut(key) else {
        unreachable!()
    };
    compound
}

fn validate_name(name: &str) -> io::Result<()> {
    if !(1..=16).contains(&name.len())
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.'))
    {
        return Err(invalid("invalid profile name"));
    }
    Ok(())
}

fn uuid_tag(uuid: [u8; 16]) -> Tag {
    Tag::IntArray(
        uuid.as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(i32::from_be_bytes)
            .collect(),
    )
}

fn check_uuid(uuid: [u8; 16]) -> io::Result<()> {
    if uuid == [0; 16] {
        return Err(io::Error::new(ErrorKind::InvalidInput, "empty player UUID"));
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct PlayerPose {
    pub pos: [f64; 3],
    /// Yaw then pitch, in degrees.
    pub rotation: [f32; 2],
    pub grounded: bool,
}

impl PlayerPose {
    fn validate(self) -> io::Result<()> {
        if !self.pos.into_iter().all(f64::is_finite)
            || !self.rotation.into_iter().all(f32::is_finite)
        {
            return Err(invalid("non-finite player pose"));
        }
        Ok(())
    }

    fn parse(root: &Compound) -> io::Result<Self> {
        let Some(Tag::List(position)) = root.get("Pos") else {
            return Err(invalid("missing Pos"));
        };
        let Some(Tag::List(rotation)) = root.get("Rotation") else {
            return Err(invalid("missing Rotation"));
        };
        let [Tag::Double(x), Tag::Double(y), Tag::Double(z)] = position.as_slice() else {
            return Err(invalid("expected three doubles in Pos"));
        };
        let [Tag::Float(yaw), Tag::Float(pitch)] = rotation.as_slice() else {
            return Err(invalid("expected two floats in Rotation"));
        };
        let pose = Self {
            pos: [*x, *y, *z].map(f64::from_bits),
            rotation: [*yaw, *pitch].map(f32::from_bits),
            grounded: integer(root, "OnGround", 0)? != 0,
        };
        pose.validate()?;
        Ok(pose)
    }

    fn write(self, root: &mut Compound) {
        root.insert("Pos", vector(self.pos));
        root.insert(
            "Rotation",
            Tag::List(self.rotation.map(|n| Tag::Float(n.to_bits())).into()),
        );
        root.insert("OnGround", Tag::Byte(self.grounded.into()));
    }
}

fn vector(pos: [f64; 3]) -> Tag {
    Tag::List(pos.map(|n| Tag::Double(n.to_bits())).into())
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlayerInfo {
    pub uuid: [u8; 16],
    /// CraftPlayer's bukkit.lastKnownName. Vanilla files can omit this.
    pub name: Option<String>,
    pub dimension: String,
    pub pose: PlayerPose,
    pub game_type: i32,
    pub selected: usize,
    pub hotbar: [Option<Item>; 9],
    pub storage: [Option<Item>; 27],
    /// Feet, legs, chest, head, in player inventory order.
    pub armor: [Option<Item>; 4],
    pub offhand: Option<Item>,
    /// Body and saddle are equipment, outside the gameplay menu.
    pub hidden_equipment: [Option<Item>; 2],
}

/// The typed fields are read-only views. Setters also update the raw compound,
/// retaining unmodeled plugin fields, equipment and inventory data.
#[derive(Clone, Debug)]
pub struct PlayerData {
    root: Compound,
    info: PlayerInfo,
}

impl Deref for PlayerData {
    type Target = PlayerInfo;

    fn deref(&self) -> &Self::Target {
        &self.info
    }
}

impl PlayerData {
    /// Create the creative profile fields used by the local play server.
    /// Other player systems use their Java defaults when fields are absent.
    pub fn new_creative(name: &str, uuid: [u8; 16], pose: PlayerPose) -> io::Result<Self> {
        validate_name(name)?;
        check_uuid(uuid)?;
        pose.validate()?;
        let mut root: Compound = [
            ("DataVersion", Tag::Int(DATA_VERSION)),
            ("UUID", uuid_tag(uuid)),
            ("Dimension", Tag::String("minecraft:overworld".into())),
            ("Motion", vector([0.0; 3])),
            ("playerGameType", Tag::Int(1)),
            ("Inventory", Tag::List(Vec::new())),
            ("SelectedItemSlot", Tag::Int(0)),
        ]
        .into_iter()
        .collect();
        pose.write(&mut root);
        child_mut(&mut root, "bukkit").insert("lastKnownName", Tag::String(name.into()));
        let mut profile = Self::from_nbt(root, uuid)?;
        profile.set_abilities(PlayerAbilities::new(crate::properties::GameMode::Creative))?;
        Ok(profile)
    }

    /// Accept only this build's schema and the UUID supplied by login. Do not
    /// silently switch between online and offline data for a matching name.
    pub fn from_nbt(root: Compound, uuid: [u8; 16]) -> io::Result<Self> {
        check_uuid(uuid)?;
        let version = integer(&root, "DataVersion", -1)?;
        if version != DATA_VERSION {
            return Err(io::Error::new(
                ErrorKind::Unsupported,
                format!("player DataVersion {version}, expected {DATA_VERSION}"),
            ));
        }
        if root.get("UUID") != Some(&uuid_tag(uuid)) {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "missing or mismatched player UUID",
            ));
        }
        let name = child(&root, "bukkit")?
            .map(|fields| string(fields, "lastKnownName"))
            .transpose()?
            .flatten();
        let pose = PlayerPose::parse(&root)?;
        let dimension =
            string(&root, "Dimension")?.ok_or_else(|| invalid("missing player dimension"))?;
        crate::level::dimension_path(".", &dimension)?;
        let selected = integer(&root, "SelectedItemSlot", 0)? as usize;
        if selected >= 9 {
            return Err(invalid("selected player slot outside hotbar"));
        }
        let game_type = match integer(&root, "playerGameType", 0)? {
            ty @ 0..=3 => ty,
            _ => 0,
        };
        let mut inventory = inventory::main_inventory(&root)?.into_iter();
        let hotbar = std::array::from_fn(|_| inventory.next().unwrap());
        let storage = std::array::from_fn(|_| inventory.next().unwrap());
        let mut armor: [Option<Item>; 4] = Default::default();
        for (index, slot) in armor.iter_mut().enumerate() {
            *slot = inventory::equipment(&root, index)?;
        }
        let offhand = inventory::equipment(&root, 4)?;
        let info = PlayerInfo {
            uuid,
            name,
            dimension,
            pose,
            game_type,
            selected,
            hotbar,
            storage,
            armor,
            offhand,
            hidden_equipment: [
                inventory::equipment(&root, 5)?,
                inventory::equipment(&root, 6)?,
            ],
        };
        Ok(Self { root, info })
    }

    pub(crate) fn persistent_data(&self) -> crate::auxiliary::PersistentData {
        use crate::auxiliary::PersistentData;
        PersistentData::read(&self.root, PersistentData::ENTITY_KEY)
    }

    pub(crate) fn set_persistent_data(&mut self, data: &crate::auxiliary::PersistentData) {
        data.write(&mut self.root, crate::auxiliary::PersistentData::ENTITY_KEY);
    }

    pub fn as_nbt(&self) -> &Compound {
        &self.root
    }

    pub(crate) fn set_shoulders(&mut self, slots: [Option<&Tag>; 2]) {
        for (key, value) in ["ShoulderEntityLeft", "ShoulderEntityRight"]
            .into_iter()
            .zip(slots)
        {
            if let Some(tag) = value {
                self.root.insert(key, tag.clone());
            } else {
                self.root.remove(key);
            }
        }
    }

    pub fn into_nbt(self) -> Compound {
        self.root
    }

    /// The level key used to resolve this profile against the mounted worlds.
    pub fn dimension_key(&self) -> Cow<'_, str> {
        dimension_key(&self.dimension)
    }

    pub fn builtin_dimension(&self) -> io::Result<BuiltinDimension> {
        use BuiltinDimension::{End, Nether, Overworld};
        let key = self.dimension_key();
        [Overworld, Nether, End]
            .into_iter()
            .find(|dim| dim.id() == key.as_ref())
            .ok_or_else(|| invalid("unsupported player dimension"))
    }

    pub fn set_dimension(&mut self, dimension: BuiltinDimension) {
        self.write_dimension_key(dimension.id());
    }

    pub fn set_dimension_key(&mut self, key: &str) -> io::Result<()> {
        let key = dimension_key(key);
        crate::level::dimension_path(".", &key)?;
        self.write_dimension_key(&key);
        Ok(())
    }

    fn write_dimension_key(&mut self, key: &str) {
        if self.dimension_key() == key {
            return;
        }
        // PrepareSpawnTask looks up the Bukkit UUID or legacy world name
        // before Dimension. Never retain a previous world's routing keys.
        for key in ["WorldUUIDMost", "WorldUUIDLeast", "world"] {
            self.root.remove(key);
        }
        self.info.dimension = key.to_owned();
        self.root.insert("Dimension", Tag::String(key.into()));
    }

    /// Entity.load uses TagValueInput.getIntOr, including NumericTag
    /// narrowing and floor conversion for floating-point tags.
    pub fn portal_cooldown(&self) -> i32 {
        self.numeric_int("PortalCooldown")
    }

    pub(crate) fn fall_flying(&self) -> bool {
        self.numeric_int("FallFlying") as i8 != 0
    }

    pub(crate) fn set_glide_motion(&mut self, velocity: Option<[f64; 3]>) {
        if velocity.is_some() || self.fall_flying() {
            self.root
                .insert("FallFlying", Tag::Byte(velocity.is_some().into()));
            self.root
                .insert("Motion", vector(velocity.unwrap_or_default()));
        }
    }

    pub fn seen_credits(&self) -> bool {
        self.numeric_int("seenCredits") as i8 != 0
    }

    pub fn set_seen_credits(&mut self, seen: bool) {
        self.root.insert("seenCredits", Tag::Byte(seen.into()));
    }

    fn numeric_int(&self, key: &str) -> i32 {
        match self.root.get(key) {
            Some(&Tag::Byte(n)) => n.into(),
            Some(&Tag::Short(n)) => n.into(),
            Some(&Tag::Int(n)) => n,
            Some(&Tag::Long(n)) => n as i32,
            Some(&Tag::Float(bits)) => f32::from_bits(bits).floor() as i32,
            Some(&Tag::Double(bits)) => f64::from_bits(bits).floor() as i32,
            _ => 0,
        }
    }

    pub(crate) fn set_entity_tags(&mut self, tags: &crate::auxiliary::EntityTags) {
        tags.write(&mut self.root);
    }

    pub fn set_portal_cooldown(&mut self, ticks: i32) {
        self.root.insert("PortalCooldown", Tag::Int(ticks));
    }

    pub(crate) fn rebind_login(&mut self, uuid: [u8; 16], name: &str) -> io::Result<()> {
        check_uuid(uuid)?;
        if self.is_imported()
            || self.name.as_deref().is_some_and(|saved| saved != name)
            || self.uuid != crate::protocol::Profile::offline(name)?.id
        {
            return Err(invalid("offline profile identity does not match login"));
        }
        self.set_name(name)?;
        self.root.insert("UUID", uuid_tag(uuid));
        self.info.uuid = uuid;
        Ok(())
    }

    pub fn set_name(&mut self, name: &str) -> io::Result<()> {
        validate_name(name)?;
        child_mut(&mut self.root, "bukkit").insert("lastKnownName", Tag::String(name.into()));
        self.info.name = Some(name.to_owned());
        Ok(())
    }

    pub fn set_pose(&mut self, pose: PlayerPose) -> io::Result<()> {
        pose.validate()?;
        pose.write(&mut self.root);
        self.info.pose = pose;
        Ok(())
    }

    pub fn set_selected(&mut self, selected: usize) -> io::Result<()> {
        if selected >= 9 {
            return Err(invalid("selected player slot outside hotbar"));
        }
        self.root
            .insert("SelectedItemSlot", Tag::Int(selected as i32));
        self.info.selected = selected;
        Ok(())
    }
}

fn dimension_key(key: &str) -> Cow<'_, str> {
    if key.contains(':') {
        Cow::Borrowed(key)
    } else {
        Cow::Owned(format!("minecraft:{key}"))
    }
}

#[test]
fn custom_player_dimension_key_round_trips_and_clears_stale_world_identity() -> io::Result<()> {
    let id = [5; 16];
    let mut root = PlayerData::new_creative("Traveler", id, PlayerPose::default())?.into_nbt();
    root.insert("Dimension", Tag::String("overworld".into()));
    root.insert("WorldUUIDMost", Tag::Long(11));
    root.insert("WorldUUIDLeast", Tag::Long(12));
    root.insert("world", Tag::String("old".into()));

    let mut data = PlayerData::from_nbt(root.clone(), id)?;
    assert_eq!(data.dimension_key(), "minecraft:overworld");
    data.set_dimension_key("minecraft:overworld")?;
    assert_eq!(data.as_nbt(), &root);

    data.set_dimension_key("demo:outer/sky")?;
    assert!(data.set_dimension_key("demo:../sky").is_err());
    let restored = PlayerData::from_nbt(data.into_nbt(), id)?;
    assert_eq!(restored.dimension_key(), "demo:outer/sky");
    assert!(restored.builtin_dimension().is_err());
    for key in ["WorldUUIDMost", "WorldUUIDLeast", "world"] {
        assert!(restored.as_nbt().get(key).is_none());
    }
    Ok(())
}
