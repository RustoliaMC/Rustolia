use super::extra_data_fix_utils::int_value;
use crate::nbt::{Compound, Tag};

pub const DATA_VERSION: i32 = 5023;
pub const TYPES_FOR_LEVEL_LIST: &[&str] = &["lightweight_level"];

macro_rules! data_fix_types {
    ($($variant:ident => $reference:literal,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum DataFixTypes {
            None,
            $($variant,)*
        }

        impl DataFixTypes {
            pub const ALL: &'static [Self] = &[Self::None, $(Self::$variant,)*];

            pub const fn type_reference(self) -> Option<&'static str> {
                match self {
                    Self::None => None,
                    $(Self::$variant => Some($reference),)*
                }
            }
        }
    };
}

data_fix_types! {
    Level => "level",
    LevelSummary => "lightweight_level",
    Player => "player",
    Chunk => "chunk",
    Hotbar => "hotbar",
    Options => "options",
    Structure => "structure",
    Stats => "stats",
    SavedDataCommandStorage => "saved_data/command_storage",
    SavedDataCustomBossEvents => "saved_data/custom_boss_events",
    SavedDataEnderDragonFight => "saved_data/ender_dragon_fight",
    SavedDataGameRules => "saved_data/game_rules",
    SavedDataForcedChunks => "saved_data/tickets",
    SavedDataMapData => "saved_data/map_data",
    SavedDataMapIndex => "saved_data/idcounts",
    SavedDataRaids => "saved_data/raids",
    SavedDataRandomSequences => "saved_data/random_sequences",
    SavedDataScheduledEvents => "saved_data/scheduled_events",
    SavedDataScoreboard => "saved_data/scoreboard",
    SavedDataStopwatches => "saved_data/stopwatches",
    SavedDataStructureFeatureIndices => "saved_data/structure_feature_indices",
    SavedDataWanderingTrader => "saved_data/wandering_trader",
    SavedDataWeather => "saved_data/weather",
    SavedDataWorldBorder => "saved_data/world_border",
    SavedDataWorldClocks => "saved_data/world_clocks",
    SavedDataWorldGenSettings => "saved_data/world_gen_settings",
    Advancements => "advancements",
    PoiChunk => "poi_chunk",
    WorldGenSettings => "world_gen_settings",
    EntityChunk => "entity_chunk",
    DebugProfile => "debug_profile",
}

pub trait DataFixer<T> {
    type Error;

    fn update(
        &self,
        reference: &'static str,
        input: T,
        from_version: i32,
        to_version: i32,
    ) -> Result<T, Self::Error>;
}

impl DataFixTypes {
    pub fn update<T, F: DataFixer<T> + ?Sized>(
        self,
        fixer: &F,
        input: T,
        from_version: i32,
        to_version: i32,
    ) -> Result<T, F::Error> {
        match self.type_reference() {
            Some(reference) => fixer.update(reference, input, from_version, to_version),
            None => Ok(input),
        }
    }

    pub fn update_to_current_version<T, F: DataFixer<T> + ?Sized>(
        self,
        fixer: &F,
        input: T,
        from_version: i32,
    ) -> Result<T, F::Error> {
        self.update(fixer, input, from_version, DATA_VERSION)
    }

    pub fn wrap_codec<F: DataFixer<Tag> + ?Sized>(
        self,
        fixer: &F,
        default_version: i32,
    ) -> VersionedCodec<'_, F> {
        VersionedCodec {
            kind: self,
            fixer,
            default_version,
        }
    }
}

/// The NBT wrapper for a compound codec. Decode removes the version marker
/// before updating the tag and passing it to the wrapped decoder.
pub struct VersionedCodec<'a, F: ?Sized> {
    kind: DataFixTypes,
    fixer: &'a F,
    default_version: i32,
}

impl<F: DataFixer<Tag> + ?Sized> VersionedCodec<'_, F> {
    pub fn encode<T, E>(
        &self,
        value: T,
        encode: impl FnOnce(T) -> Result<Compound, E>,
    ) -> Result<Compound, E> {
        let mut data = encode(value)?;
        data.insert("DataVersion", Tag::Int(DATA_VERSION));
        Ok(data)
    }

    pub fn decode<T, E>(
        &self,
        mut input: Tag,
        decode: impl FnOnce(Tag) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<F::Error>,
    {
        let from_version = match &mut input {
            Tag::Compound(fields) => fields.remove("DataVersion").as_ref().and_then(int_value),
            _ => None,
        }
        .unwrap_or(self.default_version);
        decode(
            self.kind
                .update_to_current_version(self.fixer, input, from_version)?,
        )
    }
}
