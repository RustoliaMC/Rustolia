//! Preserve imported Paper overrides. Native overrides follow the same
//! per-dimension ownership as the native spawn file.
use super::*;
use crate::canvas_runtime::world::PerWorldDistanceConfig;
use crate::nbt::{Compound, Tag};
use tempfile::NamedTempFile;

const NAMES: [&str; 2] = ["ViewDistance", "SimulationDistance"];

pub(in crate::play::world) struct Overrides {
    path: PathBuf,
    prior: Option<Compound>,
    pub(in crate::play::world) config: PerWorldDistanceConfig,
}

fn read(path: &Path) -> io::Result<Option<Compound>> {
    match level::read_gzip(path) {
        Ok(root) => Ok(Some(root)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

impl Overrides {
    pub(in crate::play::world) fn open(save: &Save) -> io::Result<Self> {
        let level = save.dimension().id().strip_prefix("minecraft:").unwrap();
        let path = save
            .marker
            .with_file_name(format!("rustolia.{level}.distance.dat"));
        let prior = read(&path)?;
        let config = if let Some(root) = &prior {
            let Some(Tag::Compound(data)) = root.get("Canvas.Distance") else {
                return Err(invalid("missing Canvas.Distance record"));
            };
            if NAMES
                .iter()
                .any(|name| !matches!(data.get(name), Some(Tag::Int(_))))
            {
                return Err(invalid("missing distance override"));
            }
            (PerWorldDistanceConfig::CODEC.decode)(data.clone())
        } else {
            PerWorldDistanceConfig::new(save.view_distance, save.simulation_distance)
        };
        Ok(Self {
            path,
            prior,
            config,
        })
    }

    pub(in crate::play::world) fn set(
        &mut self,
        save: &Save,
        simulation: bool,
        value: i32,
    ) -> io::Result<()> {
        let view = self.config.snapshot_view_distance();
        let tick = self.config.snapshot_simulation_distance();
        if (if simulation { tick } else { view }) == value {
            return Ok(());
        }
        save.check_writer()?;
        let dir = self.path.parent().unwrap();
        level::check_directory(dir)?;
        if read(&self.path)? != self.prior {
            return Err(invalid("distance overrides changed outside the server"));
        }
        let config = PerWorldDistanceConfig::new(Some(view), Some(tick));
        if simulation {
            config.set_simulation_distance(value);
        } else {
            config.set_view_distance(value);
        }
        let encoded = (PerWorldDistanceConfig::CODEC.encode)(&config);
        let mut root = self.prior.clone().unwrap_or_default();
        let mut data = match root.remove("Canvas.Distance") {
            Some(Tag::Compound(fields)) => fields,
            _ => Compound::new(),
        };
        // Native sidecars written by older servers require both integer fields.
        for field in NAMES {
            data.insert(field, encoded.get(field).cloned().unwrap_or(Tag::Int(-1)));
        }
        root.insert("DataVersion", Tag::Int(DATA_VERSION));
        root.insert("Canvas.Distance", Tag::Compound(data));
        let mut stage = NamedTempFile::new_in(dir)?;
        stage.write_all(&nbt::encode_gzip_save(&root)?)?;
        stage.as_file().sync_all()?;
        if self.prior.is_none() {
            stage.persist_noclobber(&self.path)?;
        } else {
            stage.persist(&self.path)?;
        }
        self.config = config;
        self.prior = Some(root);
        File::open(dir)?.sync_all()?;
        Ok(())
    }
}
