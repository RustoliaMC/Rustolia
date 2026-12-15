//! Rustolia host adapter. Include this file as a sibling module of
//! `dataconverter_v99`. Use [install] with a core registry that has no legacy version rules.
//! Use [engine] and [file_fixer] to run this era through file-fix entry points.

#![forbid(unsafe_code)]

use crate::{
    dataconverter_core::{
        DataKind, Error, MCDataConverter, MCTypeRegistry, Result,
        adapter::FileFixDataFixer,
        engine::Conversion,
        hooks::{enforce_namespaced_id, enforce_namespaced_value, unchanged},
        types::{MAX_DEPTH, MapType, Types, Value},
        versions::{encode_version, major_version, version_step},
    },
    dataconverter_v99::{
        DataTypeId, MapTag, NbtValue, Version, registry::Context, schema, stats, walk,
        walker_schema::WALKERS,
    },
    filefix::access::{DataFixer, DataType},
    nbt::{NbtString, Tag},
};
use std::{cell::RefCell, io};

/// Installs the Canvas converters, walkers, and hooks through 1963.
pub fn install(core: &mut MCTypeRegistry) -> Result<()> {
    for (rule, action) in schema::converter_actions() {
        let data_kind = kind(rule.data_type);
        let version = encode_version(rule.version.data_version, rule.version.step);
        core.add_converter(data_kind, version, move |value, ctx| {
            if let Some(id) = rule.id
                && value.as_map().and_then(|map| map.string("id")).as_deref() != Some(id)
            {
                return Ok(());
            }
            let mut data = from_core(value, 0)?;
            schema::convert(rule, action, &mut data, context(ctx, None));
            *value = to_core(data, ctx.format)?;
            Ok(())
        })?;
    }
    for &(major, step, data_type, id, operation) in WALKERS {
        let version = Version::new(major, step);
        let walker = move |value: &mut Value, ctx: &Conversion<'_>| {
            let mut data = from_core(value, 0)?;
            let error = RefCell::new(Ok(()));
            let child = |ty, value: &mut NbtValue| {
                if error.borrow().is_ok() {
                    let converted = (|| {
                        let mut nested = to_core(std::mem::take(value), ctx.format)?;
                        ctx.walk(kind(ty), &mut nested)?;
                        *value = from_core(&nested, 0)?;
                        Ok(())
                    })();
                    *error.borrow_mut() = converted;
                }
            };
            walk::apply_value(operation, version, &mut data, context(ctx, Some(&child)));
            error.into_inner()?;
            *value = to_core(data, ctx.format)?;
            Ok(())
        };
        let encoded = encode_version(major, step);
        if let Some(id) = id {
            core.add_walker_for_id(kind(data_type), encoded, id, walker);
        } else {
            core.add_walker(kind(data_type), encoded, walker);
        }
    }
    for rule in schema::hooks() {
        let version = encode_version(rule.version.data_version, rule.version.step);
        let kind = kind(rule.data_type);
        match kind {
            DataKind::ItemStack | DataKind::TileEntity | DataKind::Entity => {
                core.add_hook(kind, version, enforce_namespaced_id("id"), unchanged);
            }
            DataKind::Objective => core.add_hook(
                kind,
                version,
                |value, ctx| objective(value, ctx, stats::unpack_objective),
                |value, ctx| objective(value, ctx, stats::pack_objective),
            ),
            _ => core.add_hook(kind, version, enforce_namespaced_value, unchanged),
        }
    }
    Ok(())
}

pub fn engine() -> Result<MCDataConverter> {
    let mut core = MCTypeRegistry::new();
    install(&mut core)?;
    Ok(MCDataConverter::new(core))
}

/// The file-fix adapter for an engine built by [engine]. Its upper limit is
/// DataVersion 1963. A shared registry with later schemas uses the core adapter.
pub fn file_fixer(converter: &MCDataConverter) -> LegacyFileFixer<'_> {
    LegacyFileFixer(FileFixDataFixer::new(converter))
}

pub struct LegacyFileFixer<'a>(FileFixDataFixer<'a>);

impl DataFixer for LegacyFileFixer<'_> {
    fn update(&self, kind: DataType, tag: Tag, from: i32, to: i32) -> io::Result<Tag> {
        if from < to && to > 1963 {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                Error::UnsupportedVersion(to),
            ));
        }
        self.0.update(kind, tag, from, to)
    }
}

fn objective(value: &mut Value, ctx: &Conversion<'_>, f: fn(&mut MapTag)) -> Result<()> {
    if let NbtValue::Compound(mut map) = from_core(value, 0)? {
        f(&mut map);
        *value = to_core(map.into(), ctx.format)?;
    }
    Ok(())
}

type Visitor<'a> = &'a dyn Fn(DataTypeId, &mut NbtValue);

fn context<'a>(ctx: &Conversion<'_>, visitor: Option<Visitor<'a>>) -> Context<'a> {
    let decode = |version| Version::new(major_version(version), i32::from(version_step(version)));
    let mut context = Context::new(decode(ctx.from), decode(ctx.to), visitor);
    context.json = ctx.format != Types::Nbt;
    context
}

fn kind(data_type: DataTypeId) -> DataKind {
    macro_rules! map_kinds {
        ($($name:ident),+ $(,)?) => {
            match data_type {
                $(DataTypeId::$name => DataKind::$name,)+
                DataTypeId::Command => DataKind::DataconverterCustomTypeCommand,
            }
        };
    }
    map_kinds!(
        Advancements,
        Biome,
        BlockName,
        BlockState,
        Chunk,
        DataComponents,
        Entity,
        EntityChunk,
        EntityEquipment,
        EntityName,
        FlatBlockState,
        Hotbar,
        ItemName,
        ItemStack,
        Level,
        LightweightLevel,
        Objective,
        Options,
        Particle,
        Player,
        PoiChunk,
        Recipe,
        SavedDataMapData,
        SavedDataScoreboard,
        SavedDataStructureFeatureIndices,
        Stats,
        Structure,
        StructureFeature,
        Team,
        TextComponent,
        TileEntity,
        UntaggedSpawner,
        VillagerTrade,
        WorldGenSettings,
    )
}

pub fn from_core(value: &Value, depth: usize) -> Result<NbtValue> {
    if depth > MAX_DEPTH {
        return Err(Error::DepthLimit);
    }
    Ok(match value {
        Value::End => NbtValue::End,
        Value::Null => NbtValue::Null,
        Value::Boolean(n) => NbtValue::Boolean(*n),
        Value::Byte(n) => NbtValue::Byte(*n),
        Value::Short(n) => NbtValue::Short(*n),
        Value::Int(n) => NbtValue::Int(*n),
        Value::Long(n) => NbtValue::Long(*n),
        Value::Float(n) => NbtValue::Float(*n),
        Value::Double(n) => NbtValue::Double(*n),
        Value::JsonNumber(n) => NbtValue::JsonNumber(n.to_string()),
        Value::ByteArray(n) => NbtValue::ByteArray(n.clone()),
        Value::IntArray(n) => NbtValue::IntArray(n.clone()),
        Value::LongArray(n) => NbtValue::LongArray(n.clone()),
        Value::String(n) => NbtValue::from_utf16(n.as_utf16()),
        Value::List(list) => NbtValue::List(
            list.iter()
                .map(|value| from_core(value, depth + 1))
                .collect::<Result<_>>()?,
        ),
        Value::Map(map) => {
            let mut out = MapTag::new();
            for (key, value) in map.iter() {
                out.insert_utf16(key.as_utf16(), from_core(value, depth + 1)?);
            }
            NbtValue::Compound(out)
        }
    })
}

pub fn to_core(value: NbtValue, format: Types) -> Result<Value> {
    to_core_at(value, format, 0)
}

fn to_core_at(value: NbtValue, format: Types, depth: usize) -> Result<Value> {
    if depth > MAX_DEPTH {
        return Err(Error::DepthLimit);
    }
    Ok(match value {
        NbtValue::End => Value::End,
        NbtValue::Null => Value::Null,
        NbtValue::Boolean(n) => Value::Boolean(n),
        NbtValue::Byte(n) => Value::Byte(n),
        NbtValue::Short(n) => Value::Short(n),
        NbtValue::Int(n) => Value::Int(n),
        NbtValue::Long(n) => Value::Long(n),
        NbtValue::Float(n) => Value::Float(n),
        NbtValue::Double(n) => Value::Double(n),
        NbtValue::JsonNumber(n) => Value::JsonNumber(
            n.parse()
                .map_err(|_| Error::UnsupportedValue("invalid JSON number"))?,
        ),
        NbtValue::ByteArray(n) => Value::ByteArray(n),
        NbtValue::IntArray(n) => Value::IntArray(n),
        NbtValue::LongArray(n) => Value::LongArray(n),
        NbtValue::String(n) => Value::String(n.into()),
        NbtValue::Utf16(n) => Value::String(NbtString::from_utf16(&n)),
        NbtValue::List(list) => Value::List(
            list.into_iter()
                .map(|value| to_core_at(value, format, depth + 1))
                .collect::<Result<_>>()?,
        ),
        NbtValue::Compound(map) => {
            let mut out = MapType::with_format(format);
            for (key, value) in map.raw_keys() {
                out.insert(
                    NbtString::from_utf16(key),
                    to_core_at(value.clone(), format, depth + 1)?,
                );
            }
            for (key, value) in map.into_entries() {
                out.insert(key, to_core_at(value, format, depth + 1)?);
            }
            Value::Map(out)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nbt;

    #[test]
    fn filefix_upgrades_nested_inventory() {
        let converter = engine().unwrap();
        let fixer = file_fixer(&converter);
        let old = nbt::snbt::compound(r#"{Inventory:[{id:35s,Count:1b,Damage:14s}]}"#).unwrap();
        let expected =
            nbt::snbt::compound(r#"{Inventory:[{id:"minecraft:red_wool",Count:1b}]}"#).unwrap();
        assert_eq!(
            fixer
                .update(DataType::Player, Tag::Compound(old), 99, 1963)
                .unwrap(),
            Tag::Compound(expected)
        );
    }

    #[test]
    fn filefix_rejects_targets_past_its_schema() {
        let converter = engine().unwrap();
        let fixer = file_fixer(&converter);
        let tag = Tag::Compound(nbt::Compound::new());
        assert_eq!(
            fixer
                .update(DataType::Chunk, tag, 99, 1964)
                .unwrap_err()
                .kind(),
            io::ErrorKind::Unsupported,
        );
    }

    #[test]
    fn host_bridge_retains_utf16_keys_and_values() {
        let key = NbtString::from_utf16(&[0xd801]);
        let text = NbtString::from_utf16(&[0xdfff, 0x0000]);
        let mut map = MapType::new();
        map.insert("id", "Pig".into());
        map.insert(key.clone(), Value::String(text.clone()));
        let converter = engine().unwrap();
        let mut converted = Value::Map(map);
        converter
            .convert(DataKind::Entity, &mut converted, Types::Nbt, 99, 1963)
            .unwrap();
        let map = converted.as_map().unwrap();
        assert_eq!(map.string("id").as_deref(), Some("minecraft:pig"));
        assert_eq!(map.get_key(&key), Some(&Value::String(text)));
    }

    #[test]
    fn json_options_and_flattened_buffet_remain_json() {
        let converter = engine().unwrap();
        let options = serde_json::json!({"key_attack":"-100", "chatOpacity":"0.75"});
        let converted = converter
            .convert_json(DataKind::Options, &options, false, 99, 1963)
            .unwrap();
        assert_eq!(
            converted,
            serde_json::json!({
                "key_attack":"key.mouse.left", "chatOpacity":"0.75", "textBackgroundOpacity":"0.3875", "useVbo":"true",
            })
        );
        let level = serde_json::json!({"generatorName":"buffet","generatorOptions":r#"{"enabled":true,"weight":1.25}"#});
        let converted = converter
            .convert_json(DataKind::Level, &level, false, 1505, 1506)
            .unwrap();
        assert_eq!(
            converted,
            serde_json::json!({
                "generatorName":"buffet","generatorOptions":{"enabled":true,"weight":1.25},
            })
        );
    }
}
