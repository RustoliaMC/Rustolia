//! Rustolia bridge. The host can include this file as a sibling of
//! `dataconverter_v2000` and call [install] on its schema registry.

#![forbid(unsafe_code)]

use crate::{
    dataconverter_core::{
        DataKind, Error, MCDataConverter, MCTypeRegistry, Result,
        adapter::FileFixDataFixer,
        engine::Conversion,
        hooks::{enforce_namespaced_id, enforce_namespaced_value, unchanged},
        types::{MapType, Types, Value},
        versions::{encode_version, major_version, version_step},
    },
    dataconverter_v2000::{
        ConversionError, DataTypeId, Tag, Version, VersionRegistry,
        registry::Rule,
        walkers::{pack_objective, unpack_objective, walk_existing},
    },
    nbt::NbtString,
};

/// Register the rules at their Canvas versions and leave schema selection to
/// the shared engine. In a full registry, earlier schemas supply their own
/// inherited walkers.
pub fn install(core: &mut MCTypeRegistry) -> Result<()> {
    let registry = VersionRegistry::new();
    for rule in registry.converters {
        core.add_converter(kind(rule.kind), encoded(rule.version), move |value, ctx| {
            let mut tag = from_core(value, 0)?;
            if rule.applies_to(&tag) {
                (rule.apply)(&mut tag).map_err(core_error)?;
                *value = to_core(tag, ctx.format)?;
            }
            Ok(())
        })?;
    }
    for Rule {
        kind: ty,
        version,
        id,
        apply,
    } in registry.walkers
    {
        let kind = kind(ty);
        let walk = move |value: &mut Value, ctx: &Conversion<'_>| run_walk(value, ctx, apply);
        if let Some(id) = id {
            core.add_walker_for_id(kind, encoded(version), id, walk);
        } else {
            core.add_walker(kind, encoded(version), walk);
        }
    }
    Ok(())
}

/// Construct an engine for this era with the inherited paths needed to reach
/// mid-era data from file-fix entry points.
pub fn engine() -> Result<MCDataConverter> {
    use DataTypeId::*;
    let mut core = MCTypeRegistry::new();
    for ty in [Entity, TileEntity, ItemStack] {
        core.add_hook(
            kind(ty),
            encode_version(99, 0),
            enforce_namespaced_id("id"),
            unchanged,
        );
    }
    for ty in [BlockName, ItemName, EntityName, Biome] {
        core.add_hook(
            kind(ty),
            encode_version(99, 0),
            enforce_namespaced_value,
            unchanged,
        );
    }
    core.add_hook(
        DataKind::Objective,
        encode_version(1451, 6),
        |value, ctx| objective_hook(value, ctx, unpack_objective),
        |value, ctx| objective_hook(value, ctx, pack_objective),
    );
    for ty in [
        Stats,
        Objective,
        Advancements,
        Level,
        Player,
        Chunk,
        EntityChunk,
        Entity,
        TileEntity,
        ItemStack,
        UntaggedSpawner,
        Structure,
        StructureFeature,
        SavedDataStructureFeatureIndices,
        SavedDataScoreboard,
        Hotbar,
        VillagerTrade,
    ] {
        core.add_walker(kind(ty), encode_version(99, 0), move |value, ctx| {
            run_walk(value, ctx, |tag, walk| {
                walk_existing(ty, decoded(ctx.from), decoded(ctx.to), tag, walk)
            })
        });
    }
    install(&mut core)?;
    Ok(MCDataConverter::new(core))
}

/// File-fix adapter backed by the same engine used for direct NBT conversions.
/// The caller retains ownership of the engine.
pub fn file_fixer(converter: &MCDataConverter) -> FileFixDataFixer<'_> {
    FileFixDataFixer::new(converter)
}

const fn kind(ty: DataTypeId) -> DataKind {
    match ty {
        DataTypeId::Level => DataKind::Level,
        DataTypeId::LightweightLevel => DataKind::LightweightLevel,
        DataTypeId::Player => DataKind::Player,
        DataTypeId::Chunk => DataKind::Chunk,
        DataTypeId::Hotbar => DataKind::Hotbar,
        DataTypeId::Options => DataKind::Options,
        DataTypeId::Structure => DataKind::Structure,
        DataTypeId::Stats => DataKind::Stats,
        DataTypeId::Advancements => DataKind::Advancements,
        DataTypeId::PoiChunk => DataKind::PoiChunk,
        DataTypeId::EntityChunk => DataKind::EntityChunk,
        DataTypeId::TileEntity => DataKind::TileEntity,
        DataTypeId::ItemStack => DataKind::ItemStack,
        DataTypeId::BlockState => DataKind::BlockState,
        DataTypeId::FlatBlockState => DataKind::FlatBlockState,
        DataTypeId::EntityName => DataKind::EntityName,
        DataTypeId::Entity => DataKind::Entity,
        DataTypeId::BlockName => DataKind::BlockName,
        DataTypeId::ItemName => DataKind::ItemName,
        DataTypeId::UntaggedSpawner => DataKind::UntaggedSpawner,
        DataTypeId::StructureFeature => DataKind::StructureFeature,
        DataTypeId::Objective => DataKind::Objective,
        DataTypeId::Recipe => DataKind::Recipe,
        DataTypeId::Biome => DataKind::Biome,
        DataTypeId::WorldGenSettings => DataKind::WorldGenSettings,
        DataTypeId::GameEventName => DataKind::GameEventName,
        DataTypeId::TextComponent => DataKind::TextComponent,
        DataTypeId::MultiNoiseBiomeSourceParameterList => {
            DataKind::MultiNoiseBiomeSourceParameterList
        }
        DataTypeId::SavedDataMapData => DataKind::SavedDataMapData,
        DataTypeId::SavedDataRaids => DataKind::SavedDataRaids,
        DataTypeId::VillagerTrade => DataKind::VillagerTrade,
        DataTypeId::SavedDataStructureFeatureIndices => DataKind::SavedDataStructureFeatureIndices,
        DataTypeId::SavedDataScoreboard => DataKind::SavedDataScoreboard,
    }
}

fn encoded(version: Version) -> i64 {
    encode_version(version.major, i32::from(version.step))
}

fn decoded(version: i64) -> Version {
    Version::new(major_version(version), version_step(version))
}

fn core_error(error: ConversionError) -> Error {
    match error {
        ConversionError::DepthLimit => Error::DepthLimit,
        ConversionError::OldCustomWorld => {
            Error::UnsupportedValue("unable to load old custom worlds")
        }
    }
}

fn objective_hook(value: &mut Value, ctx: &Conversion<'_>, apply: fn(&mut Tag)) -> Result<()> {
    let mut tag = from_core(value, 0)?;
    apply(&mut tag);
    *value = to_core(tag, ctx.format)?;
    Ok(())
}

fn run_walk(
    value: &mut Value,
    ctx: &Conversion<'_>,
    walker: impl FnOnce(
        &mut Tag,
        &mut dyn FnMut(DataTypeId, &mut Tag) -> std::result::Result<(), ConversionError>,
    ) -> std::result::Result<(), ConversionError>,
) -> Result<()> {
    let mut tag = from_core(value, 0)?;
    let mut core_result = Ok(());
    let result = walker(&mut tag, &mut |ty, tag| {
        core_result = (|| {
            let mut value = to_core(std::mem::replace(tag, Tag::End), ctx.format)?;
            ctx.walk(kind(ty), &mut value)?;
            *tag = from_core(&value, 0)?;
            Ok(())
        })();
        if core_result.is_ok() {
            Ok(())
        } else {
            Err(ConversionError::DepthLimit)
        }
    });
    core_result?;
    result.map_err(core_error)?;
    *value = to_core(tag, ctx.format)?;
    Ok(())
}

/// Encode isolated UTF-16 surrogates for the standalone string type. Escape
/// only occupied prefixes so valid strings and compound keys remain distinct.
fn from_java(text: &NbtString) -> String {
    match String::from_utf16(text.as_utf16()) {
        Ok(text) if text.starts_with('\u{10ffff}') => format!("\u{10ffff}s{text}"),
        Ok(text) => text,
        Err(_) => {
            use std::fmt::Write as _;
            let mut encoded = String::from("\u{10ffff}u");
            for unit in text.as_utf16() {
                let _ = write!(encoded, "{unit:04x}");
            }
            encoded
        }
    }
}

fn to_java(text: String) -> NbtString {
    if let Some(escaped) = text.strip_prefix("\u{10ffff}s") {
        escaped.into()
    } else if let Some(hex) = text.strip_prefix("\u{10ffff}u")
        && hex.is_ascii()
        && hex.len() % 4 == 0
        && let Some(units) = (0..hex.len())
            .step_by(4)
            .map(|i| u16::from_str_radix(&hex[i..i + 4], 16).ok())
            .collect::<Option<Vec<_>>>()
    {
        NbtString::from_utf16(&units)
    } else {
        text.into()
    }
}

fn from_core(value: &Value, depth: usize) -> Result<Tag> {
    if depth > 128 {
        return Err(Error::DepthLimit);
    }
    Ok(match value {
        Value::End => Tag::End,
        Value::Null => Tag::Null,
        Value::Boolean(value) => Tag::Boolean(*value),
        Value::Byte(value) => Tag::Byte(*value),
        Value::Short(value) => Tag::Short(*value),
        Value::Int(value) => Tag::Int(*value),
        Value::Long(value) => Tag::Long(*value),
        Value::Float(value) => Tag::Float(*value),
        Value::Double(value) => Tag::Double(*value),
        Value::JsonNumber(value) => Tag::JsonNumber(value.to_string()),
        Value::ByteArray(value) => Tag::ByteArray(value.clone()),
        Value::String(value) => Tag::String(from_java(value)),
        Value::List(list) => Tag::List(
            list.iter()
                .map(|value| from_core(value, depth + 1))
                .collect::<Result<_>>()?,
        ),
        Value::Map(map) => Tag::Compound(
            map.iter()
                .map(|(key, value)| Ok((from_java(key), from_core(value, depth + 1)?)))
                .collect::<Result<_>>()?,
        ),
        Value::IntArray(value) => Tag::IntArray(value.clone()),
        Value::LongArray(value) => Tag::LongArray(value.clone()),
    })
}

fn to_core(tag: Tag, format: Types) -> Result<Value> {
    Ok(match tag {
        Tag::End => Value::End,
        Tag::Null => Value::Null,
        Tag::Boolean(value) => Value::Boolean(value),
        Tag::Byte(value) => Value::Byte(value),
        Tag::Short(value) => Value::Short(value),
        Tag::Int(value) => Value::Int(value),
        Tag::Long(value) => Value::Long(value),
        Tag::Float(value) => Value::Float(value),
        Tag::Double(value) => Value::Double(value),
        Tag::JsonNumber(value) => Value::JsonNumber(
            value
                .parse()
                .map_err(|_| Error::UnsupportedValue("invalid JSON number"))?,
        ),
        Tag::ByteArray(value) => Value::ByteArray(value),
        Tag::String(value) => Value::String(to_java(value)),
        Tag::List(list) => Value::List(
            list.into_iter()
                .map(|tag| to_core(tag, format))
                .collect::<Result<_>>()?,
        ),
        Tag::Compound(input) => {
            let mut map = MapType::with_format(format);
            for (key, tag) in input {
                map.insert(to_java(key), to_core(tag, format)?);
            }
            Value::Map(map)
        }
        Tag::IntArray(value) if format != Types::Nbt => {
            Value::List(value.into_iter().map(Value::Int).collect())
        }
        Tag::LongArray(value) if format != Types::Nbt => {
            Value::List(value.into_iter().map(Value::Long).collect())
        }
        Tag::IntArray(value) => Value::IntArray(value),
        Tag::LongArray(value) => Value::LongArray(value),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        dataconverter_core::adapter::{DataFixer, DataType},
        nbt::{self, Compound, Tag as NbtTag},
    };

    #[test]
    fn filefix_reaches_mid_era_sign_rules_and_preserves_java_strings() {
        let converter = engine().unwrap();
        let fixer = file_fixer(&converter);
        let mut chunk = nbt::snbt::compound(
            r#"{block_entities:[{id:"minecraft:hanging_sign",Text1:'{"text":"front"}'}]}"#,
        )
        .unwrap();
        let key = NbtString::from_utf16(&[0xd800, b'X'.into()]);
        let text = NbtString::from_utf16(&[0xdc00]);
        chunk.insert(key.clone(), NbtTag::String(text.clone()));
        let Some(NbtTag::List(entities)) = chunk.get_mut("block_entities") else {
            panic!("missing entities")
        };
        let [NbtTag::Compound(sign)] = entities.as_mut_slice() else {
            panic!("missing sign")
        };
        sign.insert("Text2", NbtTag::String(text.clone()));

        let NbtTag::Compound(result) = fixer
            .update(DataType::Chunk, NbtTag::Compound(chunk), 3438, 3459)
            .unwrap()
        else {
            panic!("expected compound")
        };

        assert_eq!(
            result.get_utf16(key.as_utf16()),
            Some(&NbtTag::String(text.clone()))
        );
        let mut expected = nbt::snbt::compound(
            r#"{
                id:"minecraft:hanging_sign",Text1:'{"text":"front"}',
                front_text:{color:"black",has_glowing_text:0b,_filtered_correct:1b,messages:['{"text":"front"}','','{"text":""}','{"text":""}']},
                back_text:{color:"black",has_glowing_text:0b,messages:['{"text":""}','{"text":""}','{"text":""}','{"text":""}']},
                is_waxed:0b
            }"#,
        ).unwrap();
        expected.insert("Text2", NbtTag::String(text.clone()));
        let Some(NbtTag::Compound(front)) = expected.get_mut("front_text") else {
            panic!("missing front text")
        };
        let Some(NbtTag::List(messages)) = front.get_mut("messages") else {
            panic!("missing messages")
        };
        messages[1] = NbtTag::String(text);
        assert_eq!(
            result.get("block_entities"),
            Some(&NbtTag::List(vec![NbtTag::Compound(expected)]))
        );
        let bytes = nbt::write_file(&result).unwrap();
        assert_eq!(
            nbt::read_file(&bytes, nbt::Limits::default()).unwrap(),
            result
        );

        assert_eq!(
            fixer
                .update(
                    DataType::Chunk,
                    NbtTag::Compound(Compound::new()),
                    3459,
                    3459
                )
                .unwrap(),
            NbtTag::Compound(Compound::new())
        );
    }
}
