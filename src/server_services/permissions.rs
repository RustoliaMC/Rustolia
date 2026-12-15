//! Permission types, checks, and sets as used by the server command dispatcher.

use crate::packs::ResourceId;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{fmt, sync::Arc};

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PermissionLevel {
    All,
    Moderators,
    Gamemasters,
    Admins,
    Owners,
}

impl PermissionLevel {
    pub fn by_id(id: i32) -> Self {
        [
            Self::All,
            Self::Moderators,
            Self::Gamemasters,
            Self::Admins,
            Self::Owners,
        ][id.clamp(0, 4) as usize]
    }

    pub const fn id(self) -> i32 {
        self as i32
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum Permission {
    Atom(ResourceId),
    HasCommandLevel(PermissionLevel),
}

pub struct PermissionTypes;
impl PermissionTypes {
    pub const ATOM: &str = "minecraft:atom";
    pub const COMMAND_LEVEL: &str = "minecraft:command_level";
    pub const REGISTERED: [&str; 2] = [Self::ATOM, Self::COMMAND_LEVEL];
}

pub struct PermissionCheckTypes;
impl PermissionCheckTypes {
    pub const ALWAYS_PASS: &str = "minecraft:always_pass";
    pub const REQUIRE: &str = "minecraft:require";
    pub const REGISTERED: [&str; 2] = [Self::ALWAYS_PASS, Self::REQUIRE];
}

#[derive(Deserialize)]
#[serde(untagged)]
enum PermissionInput {
    Full(PermissionObject),
    Atom(String),
}

#[derive(Deserialize)]
struct PermissionObject {
    #[serde(rename = "type")]
    kind: String,
    #[serde(flatten)]
    fields: serde_json::Map<String, serde_json::Value>,
}

fn required<T: serde::de::DeserializeOwned, E: serde::de::Error>(
    mut fields: serde_json::Map<String, serde_json::Value>,
    name: &'static str,
) -> Result<T, E> {
    serde_json::from_value(fields.remove(name).ok_or_else(|| E::missing_field(name))?)
        .map_err(E::custom)
}

impl Permission {
    fn decode_object<E: serde::de::Error>(object: PermissionObject) -> Result<Self, E> {
        let kind: ResourceId = object.kind.parse().map_err(E::custom)?;
        match kind.to_string().as_str() {
            PermissionTypes::ATOM => required::<String, E>(object.fields, "id")?
                .parse()
                .map(Self::Atom)
                .map_err(E::custom),
            PermissionTypes::COMMAND_LEVEL => {
                required(object.fields, "level").map(Self::HasCommandLevel)
            }
            _ => Err(E::custom(format_args!("unknown permission type {kind}"))),
        }
    }

    pub fn decode_full(value: serde_json::Value) -> serde_json::Result<Self> {
        Self::decode_object(serde_json::from_value(value)?)
    }

    pub fn encode_full(&self) -> serde_json::Value {
        use serde_json::json;
        match self {
            Self::Atom(id) => json!({"type":PermissionTypes::ATOM, "id":id.to_string()}),
            Self::HasCommandLevel(level) => {
                json!({"type":PermissionTypes::COMMAND_LEVEL, "level":level})
            }
        }
    }
}

impl Serialize for Permission {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Atom(id) => serializer.collect_str(id),
            Self::HasCommandLevel(_) => self.encode_full().serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for Permission {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match PermissionInput::deserialize(deserializer)? {
            PermissionInput::Full(object) => Self::decode_object(object),
            PermissionInput::Atom(id) => {
                id.parse().map(Self::Atom).map_err(serde::de::Error::custom)
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "type")]
pub enum PermissionCheck {
    #[serde(rename = "minecraft:always_pass")]
    AlwaysPass,
    #[serde(rename = "minecraft:require")]
    Require { permission: Permission },
}

impl<'de> Deserialize<'de> for PermissionCheck {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let object = PermissionObject::deserialize(deserializer)?;
        let kind: ResourceId = object.kind.parse().map_err(D::Error::custom)?;
        match kind.to_string().as_str() {
            PermissionCheckTypes::ALWAYS_PASS => Ok(Self::AlwaysPass),
            PermissionCheckTypes::REQUIRE => Ok(Self::Require {
                permission: required(object.fields, "permission")?,
            }),
            _ => Err(D::Error::custom(format_args!(
                "unknown permission check type {kind}"
            ))),
        }
    }
}

impl PermissionCheck {
    pub fn check(&self, source: &PermissionSet) -> bool {
        match self {
            Self::AlwaysPass => true,
            Self::Require { permission } => source.has_permission(permission),
        }
    }
}

pub struct Permissions;
impl Permissions {
    pub const COMMANDS_MODERATOR: Permission =
        Permission::HasCommandLevel(PermissionLevel::Moderators);
    pub const COMMANDS_GAMEMASTER: Permission =
        Permission::HasCommandLevel(PermissionLevel::Gamemasters);
    pub const COMMANDS_ADMIN: Permission = Permission::HasCommandLevel(PermissionLevel::Admins);
    pub const COMMANDS_OWNER: Permission = Permission::HasCommandLevel(PermissionLevel::Owners);
    pub const COMMANDS_ENTITY_SELECTORS: &str = "minecraft:commands/entity_selectors";
    pub const CHAT_SEND_MESSAGES: &str = "minecraft:chat/send_messages";
    pub const CHAT_SEND_COMMANDS: &str = "minecraft:chat/send_commands";
    pub const CHAT_RECEIVE_PLAYER_MESSAGES: &str = "minecraft:chat/receive_player_messages";
    pub const CHAT_RECEIVE_SYSTEM_MESSAGES: &str = "minecraft:chat/receive_system_messages";
    pub const CHAT_PERMISSIONS: [&str; 4] = [
        Self::CHAT_SEND_MESSAGES,
        Self::CHAT_SEND_COMMANDS,
        Self::CHAT_RECEIVE_PLAYER_MESSAGES,
        Self::CHAT_RECEIVE_SYSTEM_MESSAGES,
    ];
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LevelBasedPermissionSet(pub PermissionLevel);

impl LevelBasedPermissionSet {
    pub const ALL: Self = Self(PermissionLevel::All);
    pub const MODERATOR: Self = Self(PermissionLevel::Moderators);
    pub const GAMEMASTER: Self = Self(PermissionLevel::Gamemasters);
    pub const ADMIN: Self = Self(PermissionLevel::Admins);
    pub const OWNER: Self = Self(PermissionLevel::Owners);

    pub fn has_permission(self, permission: &Permission) -> bool {
        match permission {
            Permission::HasCommandLevel(level) => self.0 >= *level,
            Permission::Atom(id) => {
                self.0 >= PermissionLevel::Gamemasters
                    && id.namespace() == "minecraft"
                    && id.path() == "commands/entity_selectors"
            }
        }
    }
}

impl fmt::Display for LevelBasedPermissionSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "permission level: {}",
            format!("{:?}", self.0).to_ascii_uppercase()
        )
    }
}

type PermissionPredicate = dyn Fn(&Permission) -> bool + Send + Sync;

#[derive(Clone)]
pub enum PermissionSet {
    None,
    All,
    Level(LevelBasedPermissionSet),
    Predicate(Arc<PermissionPredicate>),
    Union(PermissionSetUnion),
}

impl PermissionSet {
    pub const NO_PERMISSIONS: Self = Self::None;
    pub const ALL_PERMISSIONS: Self = Self::All;

    pub fn has_permission(&self, permission: &Permission) -> bool {
        match self {
            Self::None => false,
            Self::All => true,
            Self::Level(level) => level.has_permission(permission),
            Self::Predicate(test) => test(permission),
            Self::Union(union) => union
                .sets()
                .iter()
                .any(|set| set.has_permission(permission)),
        }
    }

    pub fn union(self, other: Self) -> Self {
        match (self, other) {
            (Self::Level(a), Self::Level(b)) => Self::Level(LevelBasedPermissionSet(a.0.min(b.0))),
            (a, Self::Union(b)) if !matches!(a, Self::Union(_)) => Self::Union(b.extend(a)),
            (Self::Union(a), b) => Self::Union(a.extend(b)),
            (a, b) => Self::Union(PermissionSetUnion(vec![a]).extend(b)),
        }
    }
}

#[derive(Clone)]
pub struct PermissionSetUnion(Vec<PermissionSet>);
impl PermissionSetUnion {
    pub fn sets(&self) -> &[PermissionSet] {
        &self.0
    }

    fn extend(mut self, other: PermissionSet) -> Self {
        let items = match other {
            PermissionSet::Union(union) => union.0,
            set => vec![set],
        };
        for item in items {
            if !self.0.iter().any(|set| match (set, &item) {
                (PermissionSet::None, PermissionSet::None)
                | (PermissionSet::All, PermissionSet::All) => true,
                (PermissionSet::Level(a), PermissionSet::Level(b)) => a == b,
                (PermissionSet::Predicate(a), PermissionSet::Predicate(b)) => Arc::ptr_eq(a, b),
                _ => false,
            }) {
                self.0.push(item);
            }
        }
        self
    }
}

pub trait PermissionSetSupplier {
    fn permissions(&self) -> &PermissionSet;
}

impl PermissionSetSupplier for PermissionSet {
    fn permissions(&self) -> &PermissionSet {
        self
    }
}
