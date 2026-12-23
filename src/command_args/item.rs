//! Function references and the item component predicate grammar.

use super::{
    Argument, Reader, Result, SyntaxError, basic::NbtTagArgument, resources::IdentifierArgument,
};
use crate::{
    components::{
        BUILTIN_TYPES, ComponentValueCodec, DataComponentExactPredicate, DataComponentGetter,
        DataComponentMap, NbtValues, SavedComponents,
        predicates::{
            Bounds, CONCRETE_TYPES, CustomDataPredicate, DataComponentPredicate, PredicateContext,
            RegistryContext,
        },
    },
    nbt::Tag,
    registry::RegistrySnapshot,
};
use serde_json::{Map, Value};
use std::{io, sync::OnceLock};

const ITEMS: &str = "minecraft:item";
const COUNT: &str = "minecraft:count";

pub struct FunctionArgument;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FunctionReference {
    Function(String),
    Tag(String),
}

impl Argument for FunctionArgument {
    type Output = FunctionReference;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<FunctionReference> {
        let tag = reader.eat('#');
        let id = IdentifierArgument.parse(reader)?;
        Ok(if tag {
            FunctionReference::Tag(id)
        } else {
            FunctionReference::Function(id)
        })
    }
}

impl FunctionReference {
    pub fn resolve<T>(
        self,
        lookup: impl FnOnce(&str) -> Option<T>,
        lookup_tag: impl FnOnce(&str) -> Option<Vec<T>>,
    ) -> Result<Vec<T>> {
        match self {
            Self::Function(id) => lookup(&id)
                .map(|value| vec![value])
                .ok_or_else(|| SyntaxError::plain("arguments.function.unknown", vec![id])),
            Self::Tag(id) => lookup_tag(&id)
                .ok_or_else(|| SyntaxError::plain("arguments.function.tag.unknown", vec![id])),
        }
    }
}

pub struct ComponentPredicateParser<'a, C> {
    pub registry: &'a RegistrySnapshot,
    pub codecs: &'a C,
}

pub struct ItemPredicateArgument<'a> {
    pub registry: &'a RegistrySnapshot,
}

impl Argument for ItemPredicateArgument<'_> {
    type Output = ItemPredicate;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<ItemPredicate> {
        ComponentPredicateParser {
            registry: self.registry,
            codecs: self.registry,
        }
        .parse(reader)
    }
}

#[derive(Clone, Debug)]
enum ItemType {
    Any,
    Item(String),
    Tag(Vec<String>),
}

#[derive(Clone, Debug)]
enum Test {
    Count(Bounds<i32>),
    Present(String),
    Exact(DataComponentExactPredicate),
    Partial(DataComponentPredicate),
}

#[derive(Clone, Debug)]
struct Term {
    negated: bool,
    test: Test,
}

#[derive(Clone, Debug)]
pub struct ItemPredicate {
    item: ItemType,
    // Commas require all groups, pipes require any test within a group.
    groups: Vec<Vec<Term>>,
}

pub(crate) fn prototype(item: &str) -> Option<&'static DataComponentMap> {
    use crate::item_behaviors_inventory::Items;

    static DEFAULTS: OnceLock<Vec<OnceLock<DataComponentMap>>> = OnceLock::new();
    let item = Items::by_name(item)?;
    let defaults = DEFAULTS.get_or_init(|| Items::all().iter().map(|_| OnceLock::new()).collect());
    Some(defaults[usize::from(item.id.protocol_id())].get_or_init(|| {
        let mut builder = DataComponentMap::builder();
        for ty in BUILTIN_TYPES {
            if let Some(value) = item
                .component(ty.id)
                .and_then(|json| serde_json::from_str::<Value>(json).ok())
                .and_then(|value| NbtValues.decode_json(ty.id, &value).ok())
            {
                builder.set(ty.id, Some(value));
            }
        }
        builder.build().expect("item defaults have no validators")
    }))
}

impl ItemPredicate {
    pub(crate) fn matches_stack(
        &self,
        stack: &crate::player_data::Item,
        registry: &RegistrySnapshot,
        brewing: Option<&crate::brewing::Brewing>,
    ) -> bool {
        let empty = DataComponentMap::default();
        let components = SavedComponents::new(
            stack.components(),
            prototype(&stack.id).unwrap_or(&empty),
        );
        let context = RegistryContext {
            registry,
            brewing,
            prototypes: &|id| prototype(id).map(|value| value as &dyn DataComponentGetter),
        };
        self.matches(&stack.id, i32::from(stack.count), &components, &context)
    }

    pub fn matches(
        &self,
        item: &str,
        count: i32,
        components: &dyn DataComponentGetter,
        context: &dyn PredicateContext,
    ) -> bool {
        let matches_item = match &self.item {
            ItemType::Any => true,
            ItemType::Item(expected) => expected == item,
            ItemType::Tag(members) => members.iter().any(|name| name == item),
        };
        matches_item
            && self.groups.iter().all(|group| {
                group.iter().any(|term| {
                    let matches = match &term.test {
                        Test::Count(bounds) => bounds.matches(count),
                        Test::Present(id) => id == COUNT || components.has(id),
                        Test::Exact(predicate) => predicate.matches(components),
                        Test::Partial(predicate) => predicate.matches(components, context),
                    };
                    matches != term.negated
                })
            })
    }
}

impl<C: ComponentValueCodec> Argument for ComponentPredicateParser<'_, C> {
    type Output = ItemPredicate;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<ItemPredicate> {
        let start = reader.offset();
        self.read(reader).inspect_err(|_| reader.reset(start))
    }
}

impl<C: ComponentValueCodec> ComponentPredicateParser<'_, C> {
    fn read(&self, reader: &mut Reader<'_>) -> Result<ItemPredicate> {
        reader.skip_whitespace();
        let item = if reader.eat('*') {
            ItemType::Any
        } else if reader.eat('#') {
            let id = IdentifierArgument::read_nonempty(reader)?;
            let ids = self
                .registry
                .tag_ids(ITEMS, &id)
                .ok()
                .flatten()
                .ok_or_else(|| reader.error("arguments.item.tag.unknown", vec![id]))?;
            ItemType::Tag(
                ids.into_iter()
                    .filter_map(|id| self.registry.name(ITEMS, id).map(str::to_owned))
                    .collect(),
            )
        } else {
            let id = IdentifierArgument::read_nonempty(reader)?;
            if !self.registry.id(ITEMS, &id).is_some_and(|id| {
                self.registry.item_metadata(id).is_none_or(|item| item.enabled)
            }) {
                return Err(reader.error("argument.item.id.invalid", vec![id]));
            }
            ItemType::Item(id)
        };

        let mut groups = Vec::new();
        if !spaced(reader, '[') {
            return Ok(ItemPredicate { item, groups });
        }
        if spaced(reader, ']') {
            return Ok(ItemPredicate { item, groups });
        }
        loop {
            let mut alternatives = vec![self.term(reader)?];
            while spaced(reader, '|') {
                alternatives.push(self.term(reader)?);
            }
            groups.push(alternatives);
            if !spaced(reader, ',') {
                break;
            }
        }
        reader.skip_whitespace();
        if !reader.eat(']') {
            return Err(reader.error("reader.literal_incorrect", vec!["|".into()]));
        }
        Ok(ItemPredicate { item, groups })
    }

    fn term(&self, reader: &mut Reader<'_>) -> Result<Term> {
        let negated = spaced(reader, '!');
        let id = IdentifierArgument::read_nonempty(reader)?;
        let component = self.codecs.component_type(&id);
        let id_end = *reader;
        let test = if spaced(reader, '=') {
            if id != COUNT && !component.is_some_and(|component| component.persistent) {
                return Err(id_end.error("arguments.item.component.unknown", vec![id]));
            }
            let value = NbtTagArgument.parse(reader)?;
            let result = if id == COUNT {
                bounds(&value).map(Test::Count)
            } else {
                self.codecs
                    .decode_persistent(&id, &value)
                    .map(|value| Test::Exact(DataComponentExactPredicate::expect(&id, value)))
            };
            result.map_err(|error| {
                reader.error(
                    "arguments.item.component.malformed",
                    vec![id, error.to_string()],
                )
            })?
        } else if spaced(reader, '~') {
            if id != COUNT && !CONCRETE_TYPES.contains(&id.as_str()) && component.is_none() {
                return Err(id_end.error("arguments.item.component.unknown", vec![id]));
            }
            let value = NbtTagArgument.parse(reader)?;
            let result = match (id.as_str(), value) {
                (COUNT, value) => bounds(&value).map(Test::Count),
                ("minecraft:custom_data", Tag::Compound(value)) => Ok(Test::Partial(
                    DataComponentPredicate::CustomData(CustomDataPredicate(value)),
                )),
                (_, value) => {
                    DataComponentPredicate::from_json(&id, &codec_json(&value, false), self.codecs)
                        .map(Test::Partial)
                }
            };
            result.map_err(|error| {
                reader.error(
                    "arguments.item.predicate.malformed",
                    vec![id, error.to_string()],
                )
            })?
        } else {
            if id != COUNT && !component.is_some_and(|component| component.persistent) {
                return Err(reader.error("arguments.item.component.unknown", vec![id]));
            }
            Test::Present(id)
        };
        Ok(Term { negated, test })
    }
}

fn spaced(reader: &mut Reader<'_>, token: char) -> bool {
    let mut trial = *reader;
    trial.skip_whitespace();
    if trial.eat(token) {
        *reader = trial;
        true
    } else {
        false
    }
}

fn bounds(tag: &Tag) -> io::Result<Bounds<i32>> {
    Bounds::from_json(&codec_json(tag, false))
}

// Concrete component predicates currently take JSON. Keep exact components and
// custom data in NBT, where numeric tag widths and typed arrays are significant.
pub(crate) fn codec_json(tag: &Tag, boolean: bool) -> Value {
    match tag {
        Tag::End => Value::Null,
        Tag::Byte(value) if boolean => Value::Bool(*value != 0),
        Tag::Byte(value) => Value::from(*value),
        Tag::Short(value) => Value::from(*value),
        Tag::Int(value) => Value::from(*value),
        Tag::Long(value) => Value::from(*value),
        Tag::Float(bits) => Value::from(f32::from_bits(*bits)),
        Tag::Double(bits) => Value::from(f64::from_bits(*bits)),
        Tag::ByteArray(values) => values
            .iter()
            .map(|&value| Value::from(value as i8))
            .collect(),
        Tag::IntArray(values) => values.iter().copied().map(Value::from).collect(),
        Tag::LongArray(values) => values.iter().copied().map(Value::from).collect(),
        Tag::String(value) => Value::from(value.to_string_lossy()),
        Tag::List(values) => values
            .iter()
            .map(|value| codec_json(value, false))
            .collect(),
        Tag::Compound(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, value)| {
                    let key = key.to_string_lossy();
                    let boolean = matches!(
                        key.as_str(),
                        "resolved" | "ambient" | "visible" | "has_twinkle" | "has_trail"
                    );
                    (key, codec_json(value, boolean))
                })
                .collect::<Map<String, Value>>(),
        ),
    }
}
