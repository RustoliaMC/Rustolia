//! Adapter for the versioned NBT conversions invoked by file fixes.

use crate::nbt::Tag;
use std::{
    io,
    sync::atomic::{AtomicBool, Ordering},
};

use super::{DataKind, Error, MCDataConverter, SaveUpgradePipeline, versions::CURRENT_VERSION};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataType {
    Level,
    Player,
    SavedData(&'static str),
    WorldGenSettings,
    Chunk,
    EntityChunk,
    PoiChunk,
}

/// The versioned tag converters called by file fixes. Chunk kinds use the
/// Canvas/Paper converter, with its context supplied in the `__context` tag.
pub trait DataFixer {
    fn update(&self, kind: DataType, tag: Tag, from: i32, to: i32) -> io::Result<Tag>;
}

enum Converter<'a> {
    Registry(&'a MCDataConverter),
    Pipeline(&'a SaveUpgradePipeline),
}

pub struct FileFixDataFixer<'a> {
    converter: Converter<'a>,
    fallback: Option<&'a dyn DataFixer>,
    passed_through: AtomicBool,
}

impl<'a> FileFixDataFixer<'a> {
    pub fn new(converter: &'a MCDataConverter) -> Self {
        Self {
            converter: Converter::Registry(converter),
            fallback: None,
            passed_through: AtomicBool::new(false),
        }
    }

    pub(crate) fn from_pipeline(pipeline: &'a SaveUpgradePipeline) -> Self {
        Self {
            converter: Converter::Pipeline(pipeline),
            fallback: None,
            passed_through: AtomicBool::new(false),
        }
    }

    pub fn with_fallback(mut self, fallback: &'a dyn DataFixer) -> Self {
        self.fallback = Some(fallback);
        self
    }

    pub fn used_fallback(&self) -> bool {
        self.passed_through.load(Ordering::Relaxed)
    }
}

impl DataFixer for FileFixDataFixer<'_> {
    fn update(&self, kind: DataType, tag: Tag, from: i32, to: i32) -> io::Result<Tag> {
        if matches!(self.converter, Converter::Pipeline(_)) && from > CURRENT_VERSION {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                Error::UnsupportedVersion(from),
            ));
        }
        if from >= to {
            return Ok(tag);
        }
        let local = match filefix_kind(kind) {
            Ok(local) => local,
            Err(_)
                if matches!(self.converter, Converter::Pipeline(_))
                    && let DataType::SavedData(name) = kind
                    && unversioned_saved_payload(name)
                    && to <= CURRENT_VERSION =>
            {
                return Ok(tag);
            }
            Err(error) => return self.pass_through(kind, tag, from, to, error),
        };
        if !matches!(tag, Tag::Compound(_)) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "expected NBT compound",
            ));
        }
        if to > CURRENT_VERSION && self.fallback.is_none() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                Error::UnsupportedVersion(to),
            ));
        }
        match self.converter {
            Converter::Registry(converter) => {
                convert_tag_with_fallback(converter, local, tag, from, to, |_, tag, from, to| {
                    self.pass_through(kind, tag, from, to, Error::UnsupportedVersion(to))
                })
            }
            Converter::Pipeline(pipeline) => {
                let mut result = pipeline
                    .convert_tag(local, tag, from, to.min(CURRENT_VERSION))
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
                if local == DataKind::Level
                    && let Tag::Compound(level) = &mut result
                {
                    level.insert("DataVersion", Tag::Int(to.min(CURRENT_VERSION)));
                }
                if to > CURRENT_VERSION {
                    self.pass_through(
                        kind,
                        result,
                        CURRENT_VERSION,
                        to,
                        Error::UnsupportedVersion(to),
                    )
                } else {
                    Ok(result)
                }
            }
        }
    }
}

impl FileFixDataFixer<'_> {
    fn pass_through(
        &self,
        kind: DataType,
        tag: Tag,
        from: i32,
        to: i32,
        error: Error,
    ) -> io::Result<Tag> {
        let fallback = self
            .fallback
            .ok_or_else(|| io::Error::new(io::ErrorKind::Unsupported, error))?;
        self.passed_through.store(true, Ordering::Relaxed);
        fallback.update(kind, tag, from, to)
    }
}

pub fn filefix_kind(kind: DataType) -> Result<DataKind, Error> {
    Ok(match kind {
        DataType::Level => DataKind::Level,
        DataType::Player => DataKind::Player,
        DataType::Chunk => DataKind::Chunk,
        DataType::EntityChunk => DataKind::EntityChunk,
        DataType::PoiChunk => DataKind::PoiChunk,
        DataType::WorldGenSettings => DataKind::WorldGenSettings,
        DataType::SavedData(name) => match name.strip_prefix("saved_data/").unwrap_or(name) {
            "random_sequences" => DataKind::SavedDataRandomSequences,
            "scoreboard" => DataKind::SavedDataScoreboard,
            "structure_feature_indices" => DataKind::SavedDataStructureFeatureIndices,
            "map_data" | "map" => DataKind::SavedDataMapData,
            "raids" => DataKind::SavedDataRaids,
            "command_storage" => DataKind::SavedDataCommandStorage,
            "idcounts" | "map_index" | "last_id" => DataKind::SavedDataMapIndex,
            "tickets" | "chunk_tickets" => DataKind::SavedDataTickets,
            "world_border" => DataKind::SavedDataWorldBorder,
            _ => return Err(Error::UnsupportedType(name)),
        },
    })
}

// These file-layout payloads have no standalone versioned node converters.
pub fn unversioned_saved_payload(name: &str) -> bool {
    matches!(
        name.strip_prefix("saved_data/").unwrap_or(name),
        "game_rules"
            | "world_gen_settings"
            | "world_clocks"
            | "weather"
            | "scheduled_events"
            | "wandering_trader"
            | "custom_boss_events"
            | "ender_dragon_fight"
            | "stopwatches"
    )
}

/// Canvas's conversion utility routes the data types it owns through the
/// local converter. The caller can supply upstream handling for later versions.
pub fn convert_tag_with_fallback(
    converter: &MCDataConverter,
    kind: DataKind,
    mut tag: Tag,
    from: i32,
    to: i32,
    fallback: impl FnOnce(DataKind, Tag, i32, i32) -> io::Result<Tag>,
) -> io::Result<Tag> {
    if from >= to {
        return Ok(tag);
    }
    if from < CURRENT_VERSION {
        tag = converter
            .convert_tag(kind, &tag, from, to.min(CURRENT_VERSION))
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    }
    if to > CURRENT_VERSION {
        fallback(kind, tag, from.max(CURRENT_VERSION), to)
    } else {
        Ok(tag)
    }
}
