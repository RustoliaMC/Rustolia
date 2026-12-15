//! Entry builders share field validation and retain native-only fields when copied.

use super::catalog::RegistryId;
use super::registry::{PaperRegistryAccess, RegistryError};
use super::sets::{Key, RegistryHolder, RegistrySet, TypedKey, check_registry};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Bool(bool),
    Integer(i32),
    Float(f32),
    Text(String),
    Key(Key),
    Texture {
        identifier: Key,
        texture_path: Key,
    },
    EnchantmentCost {
        base_cost: i32,
        additional_per_level: i32,
    },
    Reference(TypedKey),
    Holder(Box<RegistryHolder>),
    Set(RegistrySet),
    List(Vec<Value>),
    Record(BTreeMap<String, Value>),
    Bytes(Vec<u8>),
}

/// Fields use the Paper builder names in snake case. Native codec data can be
/// carried in records or bytes and is retained across entry-add events.
#[derive(Clone, Debug, PartialEq)]
pub struct EntryData {
    registry: RegistryId,
    fields: BTreeMap<String, Value>,
}

impl EntryData {
    pub fn from_native(registry: RegistryId, fields: BTreeMap<String, Value>) -> Self {
        Self { registry, fields }
    }
    pub fn registry(&self) -> RegistryId {
        self.registry
    }
    pub fn fields(&self) -> &BTreeMap<String, Value> {
        &self.fields
    }
    pub fn field(&self, field: &str) -> Option<&Value> {
        self.fields.get(field)
    }
}

#[derive(Clone, Copy)]
enum Rule {
    Bool,
    Text,
    Component,
    Key,
    Integer(i32, i32),
    Float,
    MinimumFloat(f32, bool),
    Choice(&'static [&'static str]),
    Sound,
    Texture,
    EnchantmentCost,
    KeySet(RegistryId),
    Reference(RegistryId),
    Record,
    List,
}

use Rule::*;

struct Field {
    name: &'static str,
    rule: Rule,
    required: bool,
}

macro_rules! fields {
    ($($name:ident $required:literal : $rule:expr),* $(,)?) => {
        &[$(Field { name: stringify!($name), rule: $rule, required: $required },)*]
    };
}

fn schema(registry: RegistryId) -> &'static [Field] {
    use RegistryId::*;
    const NON_NEGATIVE: Rule = Integer(0, i32::MAX);
    const NORMAL_COLD: Rule = Choice(&["normal", "cold"]);
    match registry {
        BANNER_PATTERN => fields![asset_id true: Key, translation_key true: Text],
        CAT_VARIANT => {
            fields![client_texture_asset true: Texture, baby_client_texture_asset true: Texture]
        }
        CHICKEN_VARIANT | PIG_VARIANT => fields![
            client_texture_asset true: Texture, baby_client_texture_asset true: Texture, model true: NORMAL_COLD,
        ],
        COW_VARIANT => fields![
            client_texture_asset true: Texture, baby_client_texture_asset true: Texture,
            model true: Choice(&["normal", "cold", "warm"]),
        ],
        DAMAGE_TYPE => fields![
            message_id true: Text,
            damage_scaling true: Choice(&["never", "when_caused_by_living_non_player", "always"]),
            exhaustion true: Float,
            damage_effect false: Choice(&["hurt", "thorns", "drowning", "burning", "poking", "freezing"]),
            death_message_type false: Choice(&["default", "fall_variants", "intentional_game_design"]),
        ],
        DECORATED_POT_PATTERN => fields![asset_id true: Key],
        ENCHANTMENT => fields![
            description true: Component, supported_items true: KeySet(ITEM), primary_items false: KeySet(ITEM),
            weight true: Integer(1, 1024), max_level true: Integer(1, 255),
            minimum_cost true: EnchantmentCost, maximum_cost true: EnchantmentCost, anvil_cost true: NON_NEGATIVE,
            active_slots true: List, exclusive_with false: KeySet(ENCHANTMENT),
        ],
        FROG_VARIANT => fields![client_texture_asset true: Texture],
        GAME_EVENT => fields![range true: NON_NEGATIVE],
        INSTRUMENT => fields![
            sound_event true: Sound, duration true: MinimumFloat(0.0, true),
            range true: MinimumFloat(0.0, false), durability_damage false: NON_NEGATIVE,
            description true: Component,
        ],
        JUKEBOX_SONG => fields![
            sound_event true: Sound, description true: Component,
            length_in_seconds true: MinimumFloat(0.0, false), comparator_output true: Integer(0, 15),
        ],
        PAINTING_VARIANT => fields![
            width true: Integer(1, 16), height true: Integer(1, 16),
            title false: Component, author false: Component, asset_id true: Key,
        ],
        SOUND_EVENT => fields![location true: Key, fixed_range false: Float],
        SULFUR_CUBE_ARCHETYPE => fields![
            items true: KeySet(ITEM), attribute_modifiers false: List, buoyant false: Bool,
            explosion false: Record, contact_damage false: Record,
            knockback_modifiers true: Record, sound_settings true: Record,
        ],
        TIMELINE => fields![
            clock true: Reference(WORLD_CLOCK), period_ticks false: Integer(1, i32::MAX),
            time_markers false: Record,
        ],
        TRIM_MATERIAL => fields![palette_id true: Key, description true: Component],
        TRIM_PATTERN => fields![asset_id true: Key, description true: Component, decal false: Bool],
        WOLF_VARIANT => fields![
            angry_client_texture_asset true: Texture, wild_client_texture_asset true: Texture,
            tame_client_texture_asset true: Texture, baby_angry_client_texture_asset true: Texture,
            baby_wild_client_texture_asset true: Texture, baby_tame_client_texture_asset true: Texture,
        ],
        ZOMBIE_NAUTILUS_VARIANT => fields![
            client_texture_asset true: Texture, model true: Choice(&["normal", "warm"]),
        ],
        DIALOG => fields![base true: Record, type_data true: Record],
        _ => &[],
    }
}

fn accepts(rule: Rule, value: &Value) -> bool {
    match (rule, value) {
        (Bool, Value::Bool(_))
        | (Text | Component, Value::Text(_))
        | (Component | Record, Value::Record(_))
        | (Key, Value::Key(_))
        | (List, Value::List(_))
        | (Float, Value::Float(_)) => true,
        (Texture, Value::Texture { .. }) | (EnchantmentCost, Value::EnchantmentCost { .. }) => true,
        (Integer(min, max), Value::Integer(value)) => (min..=max).contains(value),
        (MinimumFloat(min, inclusive), Value::Float(value)) => {
            *value > min || inclusive && *value == min
        }
        (Choice(choices), Value::Text(value)) => choices.contains(&value.as_str()),
        (Sound, Value::Holder(value)) => value.registry() == RegistryId::SOUND_EVENT,
        (Sound, Value::Reference(key)) => key.registry == RegistryId::SOUND_EVENT,
        (KeySet(id), Value::Set(value)) => {
            value.registry() == id && !matches!(value, RegistrySet::Values { .. })
        }
        (Reference(id), Value::Reference(value)) => value.registry == id,
        _ => false,
    }
}

pub struct PaperRegistryBuilder {
    data: EntryData,
}

impl PaperRegistryBuilder {
    pub fn empty(registry: RegistryId) -> Result<Self, RegistryError> {
        use RegistryId::*;
        if !registry.entry().meta.buildable {
            return Err(RegistryError::Unsupported(registry));
        }
        let mut fields = BTreeMap::new();
        match registry {
            CAT_VARIANT
            | CHICKEN_VARIANT
            | COW_VARIANT
            | PIG_VARIANT
            | FROG_VARIANT
            | WOLF_VARIANT
            | ZOMBIE_NAUTILUS_VARIANT => {
                fields.insert("spawn_conditions".into(), Value::List(Vec::new()));
            }
            DAMAGE_TYPE => {
                fields.insert("damage_effect".into(), Value::Text("hurt".into()));
                fields.insert("death_message_type".into(), Value::Text("default".into()));
            }
            ENCHANTMENT => {
                fields.insert("effects".into(), Value::Record(BTreeMap::new()));
                fields.insert(
                    "exclusive_with".into(),
                    Value::Set(RegistrySet::Keys {
                        registry,
                        keys: Vec::new(),
                    }),
                );
            }
            INSTRUMENT => {
                fields.insert("durability_damage".into(), Value::Integer(0));
            }
            TRIM_PATTERN => {
                fields.insert("decal".into(), Value::Bool(false));
            }
            SULFUR_CUBE_ARCHETYPE => {
                fields.insert("attribute_modifiers".into(), Value::List(Vec::new()));
                fields.insert("buoyant".into(), Value::Bool(false));
            }
            TIMELINE => {
                fields.insert("time_markers".into(), Value::Record(BTreeMap::new()));
            }
            _ => {}
        }
        Ok(Self {
            data: EntryData { registry, fields },
        })
    }

    pub fn copy(data: &EntryData) -> Result<Self, RegistryError> {
        if !data.registry.entry().meta.buildable {
            return Err(RegistryError::Unsupported(data.registry));
        }
        Ok(Self { data: data.clone() })
    }

    pub fn data(&self) -> &EntryData {
        &self.data
    }

    pub fn set(&mut self, name: &str, value: Value) -> Result<&mut Self, RegistryError> {
        let field = self.field(name)?;
        if !accepts(field.rule, &value) {
            return Err(RegistryError::InvalidField(name.into()));
        }
        self.data.fields.insert(name.into(), value);
        Ok(self)
    }

    pub fn clear(&mut self, name: &str) -> Result<&mut Self, RegistryError> {
        self.field(name)?;
        if !matches!(
            (self.data.registry, name),
            (RegistryId::ENCHANTMENT, "primary_items")
                | (RegistryId::PAINTING_VARIANT, "title" | "author")
                | (RegistryId::SOUND_EVENT, "fixed_range")
                | (
                    RegistryId::SULFUR_CUBE_ARCHETYPE,
                    "explosion" | "contact_damage"
                )
                | (RegistryId::TIMELINE, "period_ticks")
        ) {
            return Err(RegistryError::InvalidField(name.into()));
        }
        self.data.fields.remove(name);
        Ok(self)
    }

    pub fn add_time_marker(
        &mut self,
        key: Key,
        ticks: i32,
        show_in_commands: bool,
    ) -> Result<&mut Self, RegistryError> {
        self.field("time_markers")?;
        if ticks < 0 {
            return Err(RegistryError::InvalidField("ticks".into()));
        }
        let Value::Record(markers) = self
            .data
            .fields
            .entry("time_markers".into())
            .or_insert_with(|| Value::Record(BTreeMap::new()))
        else {
            return Err(RegistryError::InvalidField("time_markers".into()));
        };
        markers.insert(
            key.to_string(),
            Value::Record(BTreeMap::from([
                ("ticks".into(), Value::Integer(ticks)),
                ("show_in_commands".into(), Value::Bool(show_in_commands)),
            ])),
        );
        Ok(self)
    }

    fn field(&self, name: &str) -> Result<&'static Field, RegistryError> {
        schema(self.data.registry)
            .iter()
            .find(|field| field.name == name)
            .ok_or_else(|| RegistryError::UnknownField(name.into()))
    }

    pub fn build(self) -> Result<EntryData, RegistryError> {
        for field in schema(self.data.registry) {
            match self.data.field(field.name) {
                Some(value) if !accepts(field.rule, value) => {
                    return Err(RegistryError::InvalidField(field.name.into()));
                }
                None if field.required => return Err(RegistryError::MissingField(field.name)),
                _ => {}
            }
        }
        Ok(self.data)
    }
}

/// A factory can select an empty or copied builder exactly once.
pub struct PaperRegistryBuilderFactory<'a> {
    registry: RegistryId,
    access: &'a PaperRegistryAccess,
    builder: Option<PaperRegistryBuilder>,
}

impl<'a> PaperRegistryBuilderFactory<'a> {
    pub(crate) fn new(registry: RegistryId, access: &'a PaperRegistryAccess) -> Self {
        Self {
            registry,
            access,
            builder: None,
        }
    }

    pub fn empty(&mut self) -> Result<&mut PaperRegistryBuilder, RegistryError> {
        self.select(|id, _| PaperRegistryBuilder::empty(id))
    }

    pub fn copy_from(
        &mut self,
        key: &TypedKey,
    ) -> Result<&mut PaperRegistryBuilder, RegistryError> {
        self.select(|id, access| {
            check_registry(id, key.registry)?;
            PaperRegistryBuilder::copy(access.value_for_copy(key)?)
        })
    }

    fn select(
        &mut self,
        build: impl FnOnce(
            RegistryId,
            &PaperRegistryAccess,
        ) -> Result<PaperRegistryBuilder, RegistryError>,
    ) -> Result<&mut PaperRegistryBuilder, RegistryError> {
        if self.builder.is_some() {
            return Err(RegistryError::BuilderAlreadyCreated);
        }
        let builder = build(self.registry, self.access)?;
        Ok(self.builder.insert(builder))
    }

    pub(crate) fn take(self) -> Result<PaperRegistryBuilder, RegistryError> {
        self.builder.ok_or(RegistryError::BuilderNotCreated)
    }
}
