//! Adapter for the versioned NBT conversions invoked by file fixes.

use crate::{
    filefix::access::{DataFixer, DataType},
    nbt::Tag,
};
use std::{
    io,
    sync::atomic::{AtomicBool, Ordering},
};

use super::{DataKind, Error, MCDataConverter, versions::CURRENT_VERSION};

pub struct FileFixDataFixer<'a> {
    converter: &'a MCDataConverter,
    fallback: Option<&'a dyn DataFixer>,
    passed_through: AtomicBool,
}

impl<'a> FileFixDataFixer<'a> {
    pub fn new(converter: &'a MCDataConverter) -> Self {
        Self {
            converter,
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
        if from >= to {
            return Ok(tag);
        }
        let local = match filefix_kind(kind) {
            Ok(local) => local,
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
        convert_tag_with_fallback(self.converter, local, tag, from, to, |_, tag, from, to| {
            self.pass_through(kind, tag, from, to, Error::UnsupportedVersion(to))
        })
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
            "idcounts" | "map_index" => DataKind::SavedDataMapIndex,
            "tickets" => DataKind::SavedDataTickets,
            "world_border" => DataKind::SavedDataWorldBorder,
            _ => return Err(Error::UnsupportedType(name)),
        },
    })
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
