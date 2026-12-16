//! The caller holds the disposable world's lock. Keep the dimension's
//! original document as a template and only publish into the outer wrapper.
use super::WeatherClock;
use crate::chunk::DATA_VERSION;
use crate::level::saved::SavedLevel;
#[cfg(test)]
use crate::level::saved::{read_saved, write_saved};
use crate::level::{BuiltinDimension, Dimension, WeatherData};
use crate::nbt::{Compound, Tag};
use std::io;
use std::path::Path;
use std::sync::Arc;

const FILE: &str = "weather.dat";

#[derive(Clone, Default)]
pub(crate) struct SavedWeather {
    pub clock: WeatherClock,
    source: Arc<Compound>,
    target: Option<SavedLevel>,
    pub dry_dimension: bool,
}

impl SavedWeather {
    fn from_nbt(root: Compound) -> io::Result<Self> {
        Ok(Self {
            clock: WeatherClock::new(WeatherData::from_nbt(&root)?),
            source: Arc::new(root),
            target: None,
            dry_dimension: false,
        })
    }

    pub fn from_dimension(dimension: &Dimension) -> io::Result<Self> {
        Self::from_dimension_or(dimension, || Ok(WeatherData::default()))
    }

    pub(crate) fn from_dimension_or(
        dimension: &Dimension,
        initial: impl FnOnce() -> io::Result<WeatherData>,
    ) -> io::Result<Self> {
        match dimension.weather_document()? {
            Some(root) => Self::from_nbt(root),
            None => Ok(Self {
                clock: WeatherClock::new(initial()?),
                ..Self::default()
            }),
        }
    }

    pub fn open_disposable(root: &Path, initial: &Self) -> io::Result<Self> {
        Self::open_level(root, initial, BuiltinDimension::Overworld)
    }

    pub fn open_level(root: &Path, initial: &Self, id: BuiltinDimension) -> io::Result<Self> {
        let path = SavedLevel::open(root, id)?;
        let mut weather = match path.read(FILE)? {
            Some(root) => Self::from_nbt(root)?,
            None => initial.clone(),
        };
        weather.target = Some(path);
        weather.dry_dimension = id != BuiltinDimension::Overworld;
        if weather.dry_dimension {
            weather.clock.levels = Default::default();
        }
        Ok(weather)
    }

    pub fn save(&self) -> io::Result<()> {
        let target = self.target.as_ref().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Weather has no disposable target",
            )
        })?;
        let mut root = match target.read(FILE)? {
            Some(document) => {
                WeatherData::from_nbt(&document)?;
                document
            }
            None => (*self.source).clone(),
        };
        root.insert("DataVersion", Tag::Int(DATA_VERSION));
        if root.get("data").is_none() {
            root.insert("data", Tag::Compound(Compound::new()));
        }
        let Some(Tag::Compound(fields)) = root.get_mut("data") else {
            unreachable!("validated weather document")
        };
        let data = self.clock.data;
        fields.insert("clear_weather_time", Tag::Int(data.clear_weather_time));
        fields.insert("rain_time", Tag::Int(data.rain_time));
        fields.insert("thunder_time", Tag::Int(data.thunder_time));
        fields.insert("raining", Tag::Byte(i8::from(data.raining)));
        fields.insert("thundering", Tag::Byte(i8::from(data.thundering)));
        target.write(FILE, &root)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level::{COPY_MARKER, dimension_path};
    use crate::random::LegacyRandomSource;
    use std::fs;

    #[test]
    fn copied_weather_seeds_once_and_preserves_extensions_without_writing_the_dimension() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let id = "minecraft:overworld".to_owned();
        let dim = Dimension {
            path: dimension_path(root.join("world"), &id).unwrap(),
            id,
        };
        let fields: Compound = [
            ("clear_weather_time", Tag::Int(0)),
            ("rain_time", Tag::Int(1)),
            ("thunder_time", Tag::Int(12)),
            ("raining", Tag::Byte(0)),
            ("thundering", Tag::Byte(1)),
            ("test:unknown", Tag::Long(37)),
        ]
        .into_iter()
        .collect();
        let data: Compound = [
            ("DataVersion", Tag::Int(DATA_VERSION)),
            ("data", Tag::Compound(fields)),
            ("test:root", Tag::Long(43)),
        ]
        .into_iter()
        .collect();
        let original = crate::nbt::write_file(&data).unwrap();
        fs::create_dir_all(dim.weather_path().parent().unwrap()).unwrap();
        fs::write(dim.weather_path(), &original).unwrap();
        let initial = SavedWeather::from_dimension(&dim).unwrap();
        assert!(initial.save().is_err());
        assert!(SavedWeather::open_disposable(root, &initial).is_err());
        fs::write(root.join("rustolia.copy"), COPY_MARKER).unwrap();
        let mut current = SavedWeather::open_disposable(root, &initial).unwrap();
        assert_eq!(current.clock.levels, Default::default());
        current.clock.tick(true, &mut LegacyRandomSource::new(2));
        assert_eq!(current.clock.levels.rain, 0.01);
        for _ in 0..2 {
            current.save().unwrap();
            let outer = read_saved(root, FILE).unwrap().unwrap();
            assert_eq!(outer.get("test:root"), Some(&Tag::Long(43)));
            let fields = crate::level::saved::data(&outer).unwrap();
            assert_eq!(fields.get("test:unknown"), Some(&Tag::Long(37)));
            let loaded = SavedWeather::open_disposable(root, &initial).unwrap();
            assert_eq!(loaded.clock.data, current.clock.data);
            assert_eq!(
                (loaded.clock.levels.rain, loaded.clock.levels.thunder),
                (1., 1.)
            );
            assert_eq!(fs::read(dim.weather_path()).unwrap(), original);
            assert_eq!(
                fs::read_dir(root.join("data/minecraft")).unwrap().count(),
                1
            );
        }
    }

    #[test]
    fn fresh_weather_rechecks_marker_and_rejects_corrupt_replacements() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let marker = root.join("rustolia.flat");
        let path = root.join("data/minecraft").join(FILE);
        let bytes = b"Rustolia disposable flat world v1\n";
        fs::write(&marker, bytes).unwrap();
        let initial = SavedWeather::default();
        let mut current = SavedWeather::open_disposable(root, &initial).unwrap();
        let mut random = LegacyRandomSource::new(420);
        current.clock.tick(true, &mut random);
        assert!((12_000..=180_000).contains(&current.clock.data.thunder_time));
        assert!((12_000..=180_000).contains(&current.clock.data.rain_time));
        current.save().unwrap();
        let original = fs::read(&path).unwrap();
        fs::write(&marker, b"bad marker").unwrap();
        assert!(current.save().is_err());
        assert_eq!(fs::read(&path).unwrap(), original);
        fs::write(&marker, bytes).unwrap();
        let mut invalid = read_saved(root, FILE).unwrap().unwrap();
        let Some(Tag::Compound(fields)) = invalid.get_mut("data") else {
            unreachable!()
        };
        fields.remove("raining");
        write_saved(root, FILE, &invalid).unwrap();
        let broken = fs::read(&path).unwrap();
        assert!(SavedWeather::open_disposable(root, &initial).is_err());
        assert!(current.save().is_err());
        assert_eq!(fs::read(path).unwrap(), broken);
    }
}
