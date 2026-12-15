//! Serializable OpenRPC metadata and the shared player selector.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Schema {
    #[serde(rename = "$ref", skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    #[serde(
        rename = "type",
        skip_serializing_if = "Vec::is_empty",
        serialize_with = "compact_types"
    )]
    pub types: Vec<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub items: Option<Box<Schema>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub properties: BTreeMap<&'static str, Schema>,
    #[serde(rename = "enum", skip_serializing_if = "Vec::is_empty")]
    pub enum_values: Vec<&'static str>,
}

fn compact_types<S: Serializer>(types: &[&str], serializer: S) -> Result<S::Ok, S::Error> {
    match types {
        [single] => serializer.serialize_str(single),
        _ => types.serialize(serializer),
    }
}

impl Schema {
    pub fn of_type(kind: &'static str) -> Self {
        Self {
            types: vec![kind],
            ..Self::default()
        }
    }

    pub fn of_enum(values: &[&'static str]) -> Self {
        Self {
            enum_values: values.to_vec(),
            ..Self::of_type("string")
        }
    }

    pub fn record(fields: impl IntoIterator<Item = (&'static str, Schema)>) -> Self {
        Self {
            properties: fields.into_iter().collect(),
            ..Self::of_type("object")
        }
    }

    pub fn as_array(self) -> Self {
        Self {
            items: Some(Box::new(self)),
            ..Self::of_type("array")
        }
    }

    pub fn of_ref(name: &str) -> Self {
        Self {
            reference: Some(ReferenceUtil::create_local_reference(name)),
            ..Self::default()
        }
    }

    pub fn registry() -> Vec<SchemaComponent> {
        let player = || Self::of_ref("player");
        let text = || Self::of_type("string");
        let boolean = || Self::of_type("boolean");
        let integer = || Self::of_type("integer");
        let rule = || Self {
            types: vec!["boolean", "integer"],
            ..Self::default()
        };
        let ban_fields = || [("reason", text()), ("source", text()), ("expires", text())];
        [
            (
                "difficulty",
                Self::of_enum(&["peaceful", "easy", "normal", "hard"]),
            ),
            (
                "game_type",
                Self::of_enum(&["survival", "creative", "adventure", "spectator"]),
            ),
            ("player", Self::record([("id", text()), ("name", text())])),
            (
                "version",
                Self::record([("name", text()), ("protocol", integer())]),
            ),
            (
                "server_state",
                Self::record([
                    ("started", boolean()),
                    ("players", player().as_array()),
                    ("version", Self::of_ref("version")),
                ]),
            ),
            (
                "typed_game_rule",
                Self::record([
                    ("key", text()),
                    ("value", rule()),
                    ("type", Self::of_enum(&["integer", "boolean"])),
                ]),
            ),
            (
                "untyped_game_rule",
                Self::record([("key", text()), ("value", rule())]),
            ),
            (
                "message",
                Self::record([
                    ("literal", text()),
                    ("translatable", text()),
                    ("translatableParams", text().as_array()),
                ]),
            ),
            (
                "system_message",
                Self::record([
                    ("message", Self::of_ref("message")),
                    ("overlay", boolean()),
                    ("receivingPlayers", player().as_array()),
                ]),
            ),
            (
                "kick_player",
                Self::record([("message", Self::of_ref("message")), ("player", player())]),
            ),
            (
                "operator",
                Self::record([
                    ("player", player()),
                    ("bypassesPlayerLimit", boolean()),
                    ("permissionLevel", integer()),
                ]),
            ),
            (
                "incoming_ip_ban",
                Self::record(
                    [("player", player()), ("ip", text())]
                        .into_iter()
                        .chain(ban_fields()),
                ),
            ),
            (
                "ip_ban",
                Self::record([("ip", text())].into_iter().chain(ban_fields())),
            ),
            (
                "user_ban",
                Self::record([("player", player())].into_iter().chain(ban_fields())),
            ),
        ]
        .into_iter()
        .map(|(name, schema)| SchemaComponent { name, schema })
        .collect()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SchemaComponent {
    pub name: &'static str,
    pub schema: Schema,
}

impl SchemaComponent {
    pub fn as_ref(&self) -> Schema {
        Schema::of_ref(self.name)
    }

    pub fn as_array(&self) -> Schema {
        self.as_ref().as_array()
    }
}

pub struct ReferenceUtil;

impl ReferenceUtil {
    pub fn create_local_reference(name: &str) -> String {
        format!("#/components/schemas/{name}")
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ParamInfo {
    pub name: &'static str,
    pub schema: Schema,
    pub required: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ResultInfo {
    pub name: &'static str,
    pub schema: Schema,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MethodInfo {
    pub name: &'static str,
    pub description: &'static str,
    pub params: Vec<ParamInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<ResultInfo>,
}

#[derive(Clone, Debug, Default, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub struct PlayerDto {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "uuid"
    )]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

fn uuid<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    let Some(id) = Option::<String>::deserialize(deserializer)? else {
        return Ok(None);
    };
    let invalid =
        || serde::de::Error::custom(format!("Invalid UUID {id}: Invalid UUID string: {id}"));
    if id.len() > 36 {
        return Err(serde::de::Error::custom(format!(
            "Invalid UUID {id}: UUID string too large"
        )));
    }
    let mut parts = id.split('-');
    let mut fields = [0; 5];
    for field in &mut fields {
        let part = parts.next().ok_or_else(invalid)?;
        *field = i64::from_str_radix(part, 16).map_err(|_| invalid())? as u64;
    }
    if parts.next().is_some() {
        return Err(invalid());
    }
    let [a, b, c, d, e] = fields;
    Ok(Some(format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        a as u32,
        b as u16,
        c as u16,
        d as u16,
        e & 0xffff_ffff_ffff
    )))
}
