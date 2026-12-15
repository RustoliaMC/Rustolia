use super::super::{
    FloatProvider, IntProvider,
    codec::{Fields, decode, holder, id, invalid, list, string, tag},
    entries::LootPoolEntryContainer,
    manipulators::ContainerComponentManipulator,
    params::LootContextArg,
    table::{LootStack, Session},
    validation::{Validatable, ValidationContext},
};
use super::{ListOperation, LootItemFunction, StandAlone, items::choose};
use crate::{
    chat::{Component, ComponentSerialization},
    components::{ComponentValueCodec, DataComponentPatch, PatchEntry},
    nbt::{Compound, Tag},
    random::RandomSource,
    triggers::loot::EntityTarget,
};
use serde_json::{Value, json};
use std::io;

const WRITTEN_BOOK: &str = "minecraft:written_book_content";

#[derive(Clone, Debug)]
pub(super) enum ComponentFunction {
    SetComponentsFunction(DataComponentPatch),
    SetCustomDataFunction(Compound),
    SetAttributesFunction {
        modifiers: Vec<Attribute>,
        replace: bool,
    },
    SetBannerPatternFunction(Vec<Tag>, bool),
    SetBookCoverFunction(Compound),
    SetCustomModelDataFunction(Box<ModelData>),
    SetFireworkExplosionFunction(Compound),
    SetFireworksFunction {
        explosions: Option<StandAlone<Tag>>,
        flight: Option<u8>,
    },
    SetLoreFunction {
        lore: Vec<Component>,
        operation: ListOperation,
        target: Option<EntityTarget>,
    },
    SetName {
        name: Option<Box<Component>>,
        target: Option<EntityTarget>,
        key: &'static str,
    },
    SetWritableBookPagesFunction(Vec<Tag>, ListOperation),
    SetWrittenBookPagesFunction(Vec<Tag>, ListOperation),
    ToggleTooltips(Vec<(String, bool)>),
    SetContainerLootTable {
        id: String,
        seed: i64,
    },
    SetContainerContents(ContainerComponentManipulator, Vec<LootPoolEntryContainer>),
    ModifyContainerContents(ContainerComponentManipulator, Box<LootItemFunction>),
}

#[derive(Clone, Debug)]
pub(super) struct Attribute {
    id: String,
    attribute: String,
    operation: String,
    amount: FloatProvider,
    slots: Vec<String>,
}

#[derive(Clone, Debug)]
pub(super) struct ModelData {
    floats: Option<StandAlone<FloatProvider>>,
    flags: Option<StandAlone<Tag>>,
    strings: Option<StandAlone<Tag>>,
    colors: Option<StandAlone<IntProvider>>,
}

impl ComponentFunction {
    pub fn decode(
        name: &str,
        value: &Value,
        fields: &Fields<'_>,
        codecs: &impl ComponentValueCodec,
    ) -> io::Result<Self> {
        let target = || fields.optional("entity", |v| LootContextArg::entity(string(v)?));
        let component =
            || ContainerComponentManipulator::from_json(fields.required("component")?, codecs);
        Ok(match name {
            "set_components" => Self::SetComponentsFunction(DataComponentPatch::from_json(
                fields.required("components")?,
                codecs,
            )?),
            "set_custom_data" => {
                let Tag::Compound(data) =
                    codecs.decode_json("minecraft:custom_data", fields.required("tag")?)?
                else {
                    return Err(invalid("expected custom data compound"));
                };
                Self::SetCustomDataFunction(data)
            }
            "set_attributes" => Self::SetAttributesFunction {
                modifiers: list(fields.required("modifiers")?, |v| {
                    Attribute::decode(v, codecs)
                })?,
                replace: fields.default("replace", true)?,
            },
            "set_banner_pattern" => {
                let patterns = list(fields.required("patterns")?, |v| {
                    let fields = Fields::new(v)?;
                    let pattern = holder(
                        fields.required("pattern")?,
                        "minecraft:banner_pattern",
                        codecs,
                    )?;
                    let color = string(fields.required("color")?)?;
                    require_enum(
                        color,
                        &[
                            "white",
                            "orange",
                            "magenta",
                            "light_blue",
                            "yellow",
                            "lime",
                            "pink",
                            "gray",
                            "light_gray",
                            "cyan",
                            "purple",
                            "blue",
                            "brown",
                            "green",
                            "red",
                            "black",
                        ],
                    )?;
                    tag(&json!({"pattern": pattern, "color": color}))
                })?;
                Self::SetBannerPatternFunction(patterns, decode(fields.required("append")?)?)
            }
            "set_book_cover" => {
                let mut updates = Compound::new();
                if let Some(title) =
                    fields.optional("title", |v| filterable(v, &|v| bounded_text(v, 32)))?
                {
                    updates.insert("title", title);
                }
                if let Some(author) = fields.optional("author", |v| bounded_text(v, usize::MAX))? {
                    updates.insert("author", author);
                }
                if let Some(generation) = fields.optional("generation", decode::<i32>)? {
                    if !(0..=3).contains(&generation) {
                        return Err(invalid("generation must be in 0..=3"));
                    }
                    updates.insert("generation", Tag::Int(generation));
                }
                Self::SetBookCoverFunction(updates)
            }
            "set_custom_model_data" => Self::SetCustomModelDataFunction(Box::new(ModelData {
                floats: fields.optional("floats", |v| {
                    StandAlone::from_json(v, ListOperation::UNLIMITED, |v| {
                        FloatProvider::from_json(v, codecs)
                    })
                })?,
                flags: fields.optional("flags", |v| {
                    StandAlone::from_json(v, ListOperation::UNLIMITED, bool_tag)
                })?,
                strings: fields.optional("strings", |v| {
                    StandAlone::from_json(v, ListOperation::UNLIMITED, |v| {
                        bounded_text(v, usize::MAX)
                    })
                })?,
                colors: fields.optional("colors", |v| {
                    StandAlone::from_json(v, ListOperation::UNLIMITED, |v| {
                        IntProvider::from_json(v, codecs)
                            .or_else(|_| rgb(v).map(IntProvider::constant))
                    })
                })?,
            })),
            "set_firework_explosion" => {
                Self::SetFireworkExplosionFunction(explosion(fields, false)?)
            }
            "set_fireworks" => Self::SetFireworksFunction {
                explosions: fields.optional("explosions", |v| {
                    StandAlone::from_json(v, 256, |v| {
                        explosion(&Fields::new(v)?, true).map(Tag::Compound)
                    })
                })?,
                flight: fields.optional("flight_duration", decode)?,
            },
            "set_lore" => {
                let lore = list(fields.required("lore")?, |v| {
                    ComponentSerialization::from_json(v).map_err(invalid)
                })?;
                if lore.len() > 256 {
                    return Err(invalid("too many lore lines"));
                }
                Self::SetLoreFunction {
                    lore,
                    operation: ListOperation::from_json(value, 256)?,
                    target: target()?,
                }
            }
            "set_name" => {
                let key = match fields
                    .0
                    .get("target")
                    .map(string)
                    .transpose()?
                    .unwrap_or("custom_name")
                {
                    "custom_name" => "minecraft:custom_name",
                    "item_name" => "minecraft:item_name",
                    _ => return Err(invalid("unknown name target")),
                };
                Self::SetName {
                    name: fields.optional("name", |v| {
                        ComponentSerialization::from_json(v)
                            .map(Box::new)
                            .map_err(invalid)
                    })?,
                    target: target()?,
                    key,
                }
            }
            "set_writable_book_pages" => {
                let pages = list(fields.required("pages")?, |v| {
                    filterable(v, &|v| bounded_text(v, 1024))
                })?;
                if pages.len() > 100 {
                    return Err(invalid("too many writable book pages"));
                }
                Self::SetWritableBookPagesFunction(pages, ListOperation::from_json(value, 100)?)
            }
            "set_written_book_pages" => {
                let pages = list(fields.required("pages")?, |v| {
                    filterable(v, &|v| {
                        let component = ComponentSerialization::from_json_restricted(v, 32767)
                            .map_err(invalid)?;
                        ComponentSerialization::to_nbt(&component).map_err(invalid)
                    })
                })?;
                Self::SetWrittenBookPagesFunction(
                    pages,
                    ListOperation::from_json(value, ListOperation::UNLIMITED)?,
                )
            }
            "toggle_tooltips" => Self::ToggleTooltips(
                Fields::new(fields.required("toggles")?)?
                    .0
                    .iter()
                    .map(|(key, value)| {
                        let key = id(key)?;
                        if codecs.component_type(&key).is_none() {
                            return Err(invalid(format!("unknown component {key}")));
                        }
                        Ok((key, decode(value)?))
                    })
                    .collect::<io::Result<_>>()?,
            ),
            "set_loot_table" => Self::SetContainerLootTable {
                id: holder(
                    fields.required("loot_table_id")?,
                    "minecraft:loot_table",
                    codecs,
                )?,
                seed: fields.default("seed", 0)?,
            },
            "set_contents" => Self::SetContainerContents(
                component()?,
                list(fields.required("entries")?, |v| {
                    LootPoolEntryContainer::from_json(v, codecs)
                })?,
            ),
            "modify_contents" => Self::ModifyContainerContents(
                component()?,
                Box::new(LootItemFunction::from_json(
                    fields.required("modifier")?,
                    codecs,
                )?),
            ),
            _ => return Err(invalid(format!("unknown component function {name}"))),
        })
    }

    pub fn apply<R: RandomSource>(
        &self,
        stack: &mut LootStack,
        state: &mut Session<'_, '_, R>,
    ) -> io::Result<()> {
        let params = state.params();
        let world = params.world;
        let prototype = world.item_components(&stack.id);
        match self {
            Self::SetComponentsFunction(patch) => {
                for (key, value) in patch.iter() {
                    match value {
                        PatchEntry::Set(value) => {
                            stack.components.set(key, value.clone());
                        }
                        PatchEntry::Remove(_) => {
                            stack.components.remove(key);
                        }
                    }
                }
            }
            Self::SetCustomDataFunction(data) => {
                let key = "minecraft:custom_data";
                let mut existing = compound(stack.component(&prototype, key));
                merge(&mut existing, data);
                if existing.is_empty() {
                    stack.components.remove(key);
                } else {
                    stack.components.set(key, Tag::Compound(existing));
                }
            }
            Self::SetAttributesFunction { modifiers, replace } => {
                let key = "minecraft:attribute_modifiers";
                let mut entries = if *replace {
                    Vec::new()
                } else {
                    tag_list(stack.component(&prototype, key)).to_vec()
                };
                for attribute in modifiers {
                    let Some(slot) = choose(&attribute.slots, state.evaluation.random) else {
                        continue;
                    };
                    let amount = f64::from(state.float(&attribute.amount)?);
                    let entry = tag(
                        &json!({"type": attribute.attribute, "id": attribute.id, "operation": attribute.operation, "slot": slot}),
                    )?;
                    let Tag::Compound(mut entry) = entry else {
                        return Err(invalid("expected attribute component"));
                    };
                    entry.insert("amount", Tag::Double(amount.to_bits()));
                    let matching = entries.iter().position(|other| match other {
                        Tag::Compound(other) => {
                            other.get("id") == entry.get("id")
                                && other.get("type") == entry.get("type")
                        }
                        _ => false,
                    });
                    if let Some(index) = matching {
                        entries[index] = Tag::Compound(entry);
                    } else {
                        entries.push(Tag::Compound(entry));
                    }
                }
                stack.components.set(key, Tag::List(entries));
            }
            Self::SetBannerPatternFunction(patterns, append) => {
                let key = "minecraft:banner_patterns";
                let mut entries = if *append {
                    tag_list(stack.component(&prototype, key)).to_vec()
                } else {
                    Vec::new()
                };
                entries.extend_from_slice(patterns);
                stack.components.set(key, Tag::List(entries));
            }
            Self::SetBookCoverFunction(updates) => {
                let mut book = written_book(stack.component(&prototype, WRITTEN_BOOK));
                for (key, value) in updates.iter() {
                    book.insert(key.clone(), value.clone());
                }
                stack.components.set(WRITTEN_BOOK, Tag::Compound(book));
            }
            Self::SetCustomModelDataFunction(data) => {
                let key = "minecraft:custom_model_data";
                let mut value = compound(stack.component(&prototype, key));
                data.apply(&mut value, state)?;
                stack.components.set(key, Tag::Compound(value));
            }
            Self::SetFireworkExplosionFunction(updates) => {
                let key = "minecraft:firework_explosion";
                let mut value = compound(stack.component(&prototype, key));
                if value.get("shape").is_none() {
                    value.insert("shape", Tag::String("small_ball".into()));
                }
                for (key, update) in updates.iter() {
                    value.insert(key.clone(), update.clone());
                }
                stack.components.set(key, Tag::Compound(value));
            }
            Self::SetFireworksFunction { explosions, flight } => {
                let key = "minecraft:fireworks";
                let mut value = compound(stack.component(&prototype, key));
                if let Some(flight) = flight {
                    value.insert("flight_duration", Tag::Byte(*flight as i8));
                }
                if let Some(explosions) = explosions {
                    update_list(
                        &mut value,
                        "explosions",
                        explosions.operation,
                        &explosions.values,
                        ListOperation::UNLIMITED,
                    );
                }
                stack.components.set(key, Tag::Compound(value));
            }
            Self::SetLoreFunction {
                lore,
                operation,
                target,
            } => {
                let key = "minecraft:lore";
                let lore = lore
                    .iter()
                    .map(|line| {
                        let line = resolve_text(line, *target, params);
                        ComponentSerialization::to_nbt(&line).map_err(invalid)
                    })
                    .collect::<io::Result<Vec<_>>>()?;
                let lines = operation.apply(tag_list(stack.component(&prototype, key)), &lore, 256);
                stack.components.set(key, Tag::List(lines));
            }
            Self::SetName { name, target, key } => {
                if let Some(name) = name {
                    let name = resolve_text(name, *target, params);
                    stack
                        .components
                        .set(key, ComponentSerialization::to_nbt(&name).map_err(invalid)?);
                }
            }
            Self::SetWritableBookPagesFunction(pages, operation) => {
                let key = "minecraft:writable_book_content";
                let mut book = compound(stack.component(&prototype, key));
                update_list(&mut book, "pages", *operation, pages, 100);
                stack.components.set(key, Tag::Compound(book));
            }
            Self::SetWrittenBookPagesFunction(pages, operation) => {
                let mut book = written_book(stack.component(&prototype, WRITTEN_BOOK));
                update_list(
                    &mut book,
                    "pages",
                    *operation,
                    pages,
                    ListOperation::UNLIMITED,
                );
                stack.components.set(WRITTEN_BOOK, Tag::Compound(book));
            }
            Self::ToggleTooltips(toggles) => {
                let key = "minecraft:tooltip_display";
                let mut display = compound(stack.component(&prototype, key));
                let mut hidden = tag_list(display.get("hidden_components")).to_vec();
                for (id, shown) in toggles {
                    let id = Tag::String(id.as_str().into());
                    if *shown {
                        hidden.retain(|other| *other != id);
                    } else if !hidden.contains(&id) {
                        hidden.push(id);
                    }
                }
                display.insert("hidden_components", Tag::List(hidden));
                stack.components.set(key, Tag::Compound(display));
            }
            Self::SetContainerLootTable { id, seed } => {
                if !stack.is_empty() {
                    let mut value = Compound::new();
                    value.insert("loot_table", Tag::String(id.as_str().into()));
                    if *seed != 0 {
                        value.insert("seed", Tag::Long(*seed));
                    }
                    stack
                        .components
                        .set("minecraft:container_loot", Tag::Compound(value));
                }
            }
            Self::SetContainerContents(component, entries) => {
                if !stack.is_empty() {
                    let mut expanded = Vec::new();
                    let mut contents = Vec::new();
                    for entry in entries {
                        entry.expand(state, &mut expanded);
                        for entry in expanded.drain(..) {
                            entry.emit(state, &mut |stack, state| {
                                state.split(stack, &mut contents);
                                Ok(())
                            })?;
                        }
                    }
                    component.set_contents(stack, contents, world)?;
                }
            }
            Self::ModifyContainerContents(component, modifier) => {
                if !stack.is_empty() {
                    component
                        .modify_items(stack, world, |stack| modifier.apply_in(stack, state))?;
                }
            }
        }
        Ok(())
    }
}

fn resolve_text(
    value: &Component,
    target: Option<EntityTarget>,
    params: &super::super::LootParams<'_>,
) -> Component {
    match target.and_then(|target| params.entity(target)) {
        Some(entity) => params.world.resolve_text(value, Some(entity)),
        None => value.clone(),
    }
}

impl Attribute {
    fn decode(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let fields = Fields::new(value)?;
        let operation = string(fields.required("operation")?)?;
        require_enum(
            operation,
            &["add_value", "add_multiplied_base", "add_multiplied_total"],
        )?;
        let slot = |v: &Value| {
            let slot = string(v)?;
            require_enum(
                slot,
                &[
                    "any", "mainhand", "offhand", "hand", "feet", "legs", "chest", "head", "armor",
                    "body", "saddle",
                ],
            )?;
            Ok(slot.to_owned())
        };
        let slots = fields.required("slot")?;
        let slots = if slots.is_array() {
            list(slots, slot)?
        } else {
            vec![slot(slots)?]
        };
        if slots.is_empty() {
            return Err(invalid("attribute requires at least one slot"));
        }
        Ok(Self {
            id: id(string(fields.required("id")?)?)?,
            attribute: holder(fields.required("attribute")?, "minecraft:attribute", codecs)?,
            operation: operation.to_owned(),
            amount: FloatProvider::from_json(fields.required("amount")?, codecs)?,
            slots,
        })
    }
}

impl ModelData {
    fn apply<R: RandomSource>(
        &self,
        value: &mut Compound,
        state: &mut Session<'_, '_, R>,
    ) -> io::Result<()> {
        if let Some(operation) = &self.floats {
            let values = operation
                .values
                .iter()
                .map(|v| state.float(v).map(|v| Tag::Float(v.to_bits())))
                .collect::<io::Result<Vec<_>>>()?;
            update_list(
                value,
                "floats",
                operation.operation,
                &values,
                ListOperation::UNLIMITED,
            );
        }
        for (key, operation) in [("flags", &self.flags), ("strings", &self.strings)] {
            if let Some(operation) = operation {
                update_list(
                    value,
                    key,
                    operation.operation,
                    &operation.values,
                    ListOperation::UNLIMITED,
                );
            }
        }
        if let Some(operation) = &self.colors {
            let values = operation
                .values
                .iter()
                .map(|v| state.int(v).map(Tag::Int))
                .collect::<io::Result<Vec<_>>>()?;
            update_list(
                value,
                "colors",
                operation.operation,
                &values,
                ListOperation::UNLIMITED,
            );
        }
        Ok(())
    }
}

fn require_enum(value: &str, choices: &[&str]) -> io::Result<()> {
    if choices.contains(&value) {
        Ok(())
    } else {
        Err(invalid(format!("unknown value {value}")))
    }
}

fn written_book(value: Option<&Tag>) -> Compound {
    if let Some(Tag::Compound(book)) = value {
        return book.clone();
    }
    [
        ("title", Tag::String("".into())),
        ("author", Tag::String("".into())),
        ("resolved", Tag::Byte(1)),
    ]
    .into_iter()
    .collect()
}

fn update_list(
    value: &mut Compound,
    key: &str,
    operation: ListOperation,
    replacement: &[Tag],
    limit: usize,
) {
    value.insert(
        key,
        Tag::List(operation.apply(tag_list(value.get(key)), replacement, limit)),
    );
}

fn rgb(value: &Value) -> io::Result<i32> {
    if value.is_number() {
        return decode(value);
    }
    let [r, g, b]: [f32; 3] = decode(value)?;
    let channel = |value: f32| ((value * 255.0).floor() as i32) & 255;
    Ok(0xff000000u32 as i32 | channel(r) << 16 | channel(g) << 8 | channel(b))
}

fn bool_tag(value: &Value) -> io::Result<Tag> {
    decode::<bool>(value).map(|v| Tag::Byte(v.into()))
}

fn bounded_text(value: &Value, limit: usize) -> io::Result<Tag> {
    let value = string(value)?;
    if value.encode_utf16().count() > limit {
        return Err(invalid("text exceeds length limit"));
    }
    Ok(Tag::String(value.into()))
}

fn filterable(value: &Value, parse: &impl Fn(&Value) -> io::Result<Tag>) -> io::Result<Tag> {
    if let Ok(fields) = Fields::new(value)
        && let Some(raw) = fields.0.get("raw")
    {
        let raw = parse(raw)?;
        if let Some(filtered) = fields.optional("filtered", parse)? {
            return Ok(Tag::Compound(
                [("raw", raw), ("filtered", filtered)].into_iter().collect(),
            ));
        }
        return Ok(raw);
    }
    parse(value)
}

fn explosion(fields: &Fields<'_>, full: bool) -> io::Result<Compound> {
    let mut updates = Compound::new();
    let shape = if full {
        Some(fields.required("shape")?)
    } else {
        fields.0.get("shape")
    };
    if let Some(shape) = shape {
        let shape = string(shape)?;
        require_enum(
            shape,
            &["small_ball", "large_ball", "star", "creeper", "burst"],
        )?;
        updates.insert("shape", Tag::String(shape.into()));
    }
    for key in ["colors", "fade_colors"] {
        if let Some(colors) = fields.optional(key, |v| list(v, |v| rgb(v).map(Tag::Int)))? {
            updates.insert(key, Tag::List(colors));
        }
    }
    for (codec_key, component_key) in [
        (if full { "has_trail" } else { "trail" }, "has_trail"),
        (if full { "has_twinkle" } else { "twinkle" }, "has_twinkle"),
    ] {
        if let Some(value) = fields.optional(codec_key, bool_tag)? {
            updates.insert(component_key, value);
        }
    }
    Ok(updates)
}

pub(super) fn tag_list(value: Option<&Tag>) -> &[Tag] {
    match value {
        Some(Tag::List(list)) => list,
        _ => &[],
    }
}

pub(super) fn compound(value: Option<&Tag>) -> Compound {
    match value {
        Some(Tag::Compound(compound)) => compound.clone(),
        _ => Compound::new(),
    }
}

pub(super) fn merge(target: &mut Compound, source: &Compound) {
    for (key, value) in source.iter() {
        if let (Some(Tag::Compound(target)), Tag::Compound(source)) =
            (target.get_mut_utf16(key.as_utf16()), value)
        {
            merge(target, source);
        } else {
            target.insert(key.clone(), value.clone());
        }
    }
}

impl Validatable for ComponentFunction {
    fn validate(&self, ctx: &mut ValidationContext<'_>) {
        match self {
            Self::SetAttributesFunction { modifiers, .. } => {
                for (index, attribute) in modifiers.iter().enumerate() {
                    ctx.field("modifiers", |ctx| {
                        ctx.field(index, |ctx| {
                            ctx.field("amount", |ctx| ctx.provider(&attribute.amount))
                        })
                    });
                }
            }
            Self::SetCustomModelDataFunction(data) => {
                if let Some(floats) = &data.floats {
                    ctx.field("floats", |ctx| {
                        for (i, value) in floats.values.iter().enumerate() {
                            ctx.field(i, |ctx| ctx.provider(value));
                        }
                    });
                }
                if let Some(colors) = &data.colors {
                    ctx.field("colors", |ctx| {
                        for (i, value) in colors.values.iter().enumerate() {
                            ctx.field(i, |ctx| ctx.provider(value));
                        }
                    });
                }
            }
            Self::SetLoreFunction {
                target: Some(target),
                ..
            }
            | Self::SetName {
                target: Some(target),
                ..
            } => {
                ctx.require(LootContextArg::Entity(*target).parameter());
            }
            Self::SetContainerContents(_, entries) => ctx.field("entries", |ctx| ctx.list(entries)),
            Self::ModifyContainerContents(_, modifier) => {
                ctx.field("modifier", |ctx| modifier.validate(ctx))
            }
            _ => {}
        }
    }
}
