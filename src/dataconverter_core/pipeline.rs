//! The versioned NBT pipeline used by save upgrades.

#![forbid(unsafe_code)]

use super::{
    DataKind, Error, MCDataConverter, MCTypeRegistry, Result,
    adapter::FileFixDataFixer,
    types,
    versions::{CURRENT_VERSION, encode_version},
};
use crate::{
    dataconverter_v99, dataconverter_v2000, dataconverter_v3500 as modern, datafix_fixes_ae as ae,
    datafix_fixes_eo as eo, datafix_fixes_oz as oz, datafix_schemas_legacy as legacy_schema,
    datafix_schemas_modern as schema,
    nbt::{Compound, NbtString, Tag},
};
use eo::DataFix as _;
use oz::DataFix as _;

const MODERN_START: i32 = 3500;

pub struct SaveUpgradePipeline {
    legacy: MCDataConverter,
    modern: modern::VersionRegistry,
}

impl SaveUpgradePipeline {
    pub fn new() -> Result<Self> {
        let mut registry = MCTypeRegistry::new();
        dataconverter_v99::integration::install(&mut registry)?;

        // The POI schema transition is supplied by the standalone data fix.
        let poi_version = 1946;
        legacy_schema::Schema::exact(legacy_schema::SchemaVersion::new(poi_version, 0))
            .and_then(|schema| schema.type_registration("poi_chunk"))
            .ok_or(Error::UnsupportedType("legacy poi_chunk schema"))?;
        let poi_fix =
            oz::find_fix("ReorganizePoi").ok_or(Error::UnsupportedType("ReorganizePoi"))?;
        registry.rules.remove(&DataKind::PoiChunk);
        registry.add_converter(
            DataKind::PoiChunk,
            encode_version(i32::from(poi_version), 0),
            move |value, _| {
                let mut tag = to_oz(types::to_nbt(value)?)?;
                poi_fix
                    .apply_to(oz::Node::PoiChunk, &mut tag, &oz::FixOptions::default())
                    .map_err(|_| Error::UnsupportedValue("invalid legacy POI data"))?;
                *value = types::from_nbt(&from_oz(tag))?;
                Ok(())
            },
        )?;
        dataconverter_v2000::rustolia::install(&mut registry)?;
        Ok(Self {
            legacy: MCDataConverter::new(registry),
            modern: modern::VersionRegistry::new(),
        })
    }

    pub fn file_fixer(&self) -> FileFixDataFixer<'_> {
        FileFixDataFixer::from_pipeline(self)
    }

    pub fn convert_tag(&self, kind: DataKind, mut tag: Tag, from: i32, to: i32) -> Result<Tag> {
        if from > CURRENT_VERSION || to > CURRENT_VERSION {
            return Err(Error::UnsupportedVersion(from.max(to)));
        }
        if from >= to {
            return Ok(tag);
        }
        if kind == DataKind::Level
            && let Tag::Compound(level) = &mut tag
            && let Some(Tag::Compound(mut player)) = level.remove("Player")
        {
            let player_from = match player.get("DataVersion") {
                Some(Tag::Int(version)) => *version,
                _ => from,
            };
            if player_from > to {
                level.insert("Player", Tag::Compound(player));
            } else {
                player = self.convert_compound(DataKind::Player, player, player_from, to)?;
                player.insert("DataVersion", Tag::Int(to));
                level.insert("Player", Tag::Compound(player));
            }
        }
        if from < MODERN_START {
            tag = self
                .legacy
                .convert_tag(kind, &tag, from, to.min(MODERN_START))?;
        }
        if kind == DataKind::SavedDataMapIndex
            && from < 1925
            && to >= 1925
            && let Tag::Compound(root) = &mut tag
            && root.get("data").is_none()
        {
            root.remove("DataVersion");
            tag = apply_eo("MapIdFix", eo::Target::MapIndex, tag)?;
        }
        if kind == DataKind::Level
            && let Tag::Compound(level) = &mut tag
            && let Some(settings) = level.remove("WorldGenSettings")
        {
            let settings =
                self.convert_tag(DataKind::WorldGenSettings, settings, from.max(2538), to)?;
            level.insert("WorldGenSettings", settings);
        }
        if to <= MODERN_START {
            return Ok(tag);
        }

        let mut start = from.max(MODERN_START);
        if kind == DataKind::Level {
            for entry in schema::upgrade_pipeline(start, to) {
                let version = entry.version.major;
                if !matches!(version, 4657 | 4766 | 4771) {
                    continue;
                }
                tag = self.convert_modern(kind, tag, start, version)?;
                for &fix in entry.data_fixes {
                    tag = match fix {
                        "WorldBorderWarningTimeFix" => self.update_inline_border(tag, version)?,
                        "DayTimeToClockFix" => {
                            let mut value = to_ae(tag)?;
                            ae::Registry::apply(
                                fix,
                                ae::Node::Level,
                                &mut value,
                                &ae::FixOptions::default(),
                            )
                            .map_err(|_| Error::UnsupportedValue("invalid level clock data"))?;
                            from_ae(value)
                        }
                        "LevelDatDifficultyFix" => {
                            apply_eo(fix, eo::Target::LightweightLevel, tag)?
                        }
                        "LevelDatToSavedDataPreparationFix" => {
                            apply_eo(fix, eo::Target::Level, tag)?
                        }
                        _ => continue,
                    };
                }
                start = version;
            }
        }
        let mut tag = self.convert_modern(kind, tag, start, to)?;
        if kind == DataKind::Chunk
            && let Tag::Compound(chunk) = &mut tag
            && let Some(&Tag::Byte(y)) = chunk.get("yPos")
        {
            chunk.insert("yPos", Tag::Int(i32::from(y)));
        }
        Ok(tag)
    }

    pub fn convert_compound(
        &self,
        kind: DataKind,
        data: Compound,
        from: i32,
        to: i32,
    ) -> Result<Compound> {
        match self.convert_tag(kind, Tag::Compound(data), from, to)? {
            Tag::Compound(data) => Ok(data),
            _ => Err(Error::UnsupportedValue("expected NBT compound")),
        }
    }

    fn update_inline_border(&self, mut tag: Tag, version: i32) -> Result<Tag> {
        if let Tag::Compound(level) = &mut tag
            && let Some(border) = level.remove("world_border")
        {
            let wrapped = [("data", border)].into_iter().collect();
            let mut fixed = self.convert_compound(
                DataKind::SavedDataWorldBorder,
                wrapped,
                version - 1,
                version,
            )?;
            if let Some(border) = fixed.remove("data") {
                level.insert("world_border", border);
            }
        }
        Ok(tag)
    }

    fn convert_modern(&self, kind: DataKind, tag: Tag, from: i32, to: i32) -> Result<Tag> {
        if from >= to {
            return Ok(tag);
        }
        let Some(kind) = modern_kind(kind) else {
            return Ok(tag);
        };
        types::check_nbt_depth(&tag)?;
        let mut value = to_modern(tag)?;
        self.modern.update(kind, &mut value, from, to);
        let tag = from_modern(value);
        types::check_nbt_depth(&tag)?;
        Ok(tag)
    }
}

fn apply_eo(fix: &'static str, target: eo::Target, tag: Tag) -> Result<Tag> {
    let fix = eo::find(fix).ok_or(Error::UnsupportedType(fix))?;
    let mut value = to_eo(tag)?;
    fix.apply(target, &mut value);
    Ok(from_eo(value))
}

fn modern_kind(kind: DataKind) -> Option<modern::DataTypeId> {
    macro_rules! kinds {
        ($($kind:ident),+ $(,)?) => {
            match kind {
                $(DataKind::$kind => Some(modern::DataTypeId::$kind),)+
                DataKind::DataconverterCustomTypeCommand => Some(modern::DataTypeId::Command),
                _ => None,
            }
        }
    }
    kinds!(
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
        Options,
        Particle,
        Player,
        PoiChunk,
        Objective,
        Recipe,
        SavedDataMapData,
        SavedDataRaids,
        SavedDataRandomSequences,
        SavedDataScoreboard,
        SavedDataTickets,
        SavedDataWorldBorder,
        Structure,
        StructureFeature,
        Team,
        UntaggedSpawner,
        TextComponent,
        TileEntity,
        VillagerTrade,
        WorldGenSettings,
    )
}

// The standalone trees use Rust strings. Escape isolated Java UTF-16
// surrogates in both field names and values without conflating valid strings.
fn encode_string(text: NbtString) -> String {
    use std::fmt::Write as _;
    match String::from_utf16(text.as_utf16()) {
        Ok(text) if text.starts_with('\u{10ffff}') => format!("\u{10ffff}s{text}"),
        Ok(text) => text,
        Err(_) => text
            .as_utf16()
            .iter()
            .fold(String::from("\u{10ffff}u"), |mut s, unit| {
                let _ = write!(s, "{unit:04x}");
                s
            }),
    }
}

fn decode_string(text: String) -> NbtString {
    if let Some(text) = text.strip_prefix("\u{10ffff}s") {
        return text.into();
    }
    if let Some(hex) = text.strip_prefix("\u{10ffff}u")
        && hex.is_ascii()
        && hex.len().is_multiple_of(4)
        && let Some(units) = hex
            .as_bytes()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|word| u16::from_str_radix(std::str::from_utf8(word).ok()?, 16).ok())
            .collect::<Option<Vec<_>>>()
    {
        return NbtString::from_utf16(&units);
    }
    text.into()
}

macro_rules! bridge {
    ($to:ident, $from:ident, $ty:path, $end:expr, [$($end_pattern:ident),*],
     $float_in:path, $double_in:path, $float_out:path, $double_out:path, $byte:ty) => {
        fn $to(tag: Tag) -> Result<$ty> {
            use $ty as D;
            Ok(match tag {
                Tag::End => $end,
                Tag::Byte(n) => D::Byte(n),
                Tag::Short(n) => D::Short(n),
                Tag::Int(n) => D::Int(n),
                Tag::Long(n) => D::Long(n),
                Tag::Float(n) => D::Float($float_in(n)),
                Tag::Double(n) => D::Double($double_in(n)),
                Tag::String(s) => D::String(encode_string(s)),
                Tag::ByteArray(a) => D::ByteArray(a.into_iter().map(|n| n as $byte).collect()),
                Tag::IntArray(a) => D::IntArray(a),
                Tag::LongArray(a) => D::LongArray(a),
                Tag::List(list) => D::List(list.into_iter().map($to).collect::<Result<_>>()?),
                Tag::Compound(fields) => D::Compound(fields.iter().map(|(k, v)| {
                    Ok((encode_string(k.clone()), $to(v.clone())?))
                }).collect::<Result<_>>()?),
            })
        }

        fn $from(tag: $ty) -> Tag {
            use $ty as D;
            match tag {
                $(D::$end_pattern => Tag::End,)*
                D::Byte(n) => Tag::Byte(n),
                D::Short(n) => Tag::Short(n),
                D::Int(n) => Tag::Int(n),
                D::Long(n) => Tag::Long(n),
                D::Float(n) => Tag::Float($float_out(n)),
                D::Double(n) => Tag::Double($double_out(n)),
                D::String(s) => Tag::String(decode_string(s)),
                D::ByteArray(a) => Tag::ByteArray(a.into_iter().map(|n| n as u8).collect()),
                D::IntArray(a) => Tag::IntArray(a),
                D::LongArray(a) => Tag::LongArray(a),
                D::List(list) => Tag::List(list.into_iter().map($from).collect()),
                D::Compound(fields) => Tag::Compound(fields.into_iter().map(|(k, v)| {
                    (decode_string(k), $from(v))
                }).collect()),
            }
        }
    };
}

bridge!(
    to_modern,
    from_modern,
    modern::NbtValue,
    modern::NbtValue::End,
    [End],
    std::convert::identity,
    std::convert::identity,
    std::convert::identity,
    std::convert::identity,
    u8
);
bridge!(
    to_eo,
    from_eo,
    eo::Dynamic,
    eo::Dynamic::End,
    [End],
    std::convert::identity,
    std::convert::identity,
    std::convert::identity,
    std::convert::identity,
    i8
);
bridge!(
    to_ae,
    from_ae,
    ae::Dynamic,
    return Err(Error::UnsupportedValue("unexpected end tag")),
    [],
    f32::from_bits,
    f64::from_bits,
    f32::to_bits,
    f64::to_bits,
    i8
);
bridge!(
    to_oz,
    from_oz,
    oz::Dynamic,
    return Err(Error::UnsupportedValue("unexpected end tag")),
    [],
    f32::from_bits,
    f64::from_bits,
    f32::to_bits,
    f64::to_bits,
    i8
);
