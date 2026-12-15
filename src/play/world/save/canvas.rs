//! Preserve imported Paper overrides. Native overrides follow the same
//! per-dimension ownership as the native spawn file.
use super::*;
use crate::nbt::{Compound, Tag};
use tempfile::NamedTempFile;

const NAMES: [&str; 2] = ["ViewDistance", "SimulationDistance"];

pub(in crate::play::world) struct Overrides {
    path: PathBuf,
    prior: Option<Compound>,
    pub(in crate::play::world) values: [i32; 2],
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
        let mut values = [
            save.view_distance.unwrap_or(-1),
            save.simulation_distance.unwrap_or(-1),
        ];
        if let Some(root) = &prior {
            let Some(Tag::Compound(data)) = root.get("Canvas.Distance") else {
                return Err(invalid("missing Canvas.Distance record"));
            };
            for (i, field) in NAMES.into_iter().enumerate() {
                let Some(Tag::Int(value)) = data.get(field) else {
                    return Err(invalid("missing distance override"));
                };
                values[i] = *value;
            }
        }
        Ok(Self {
            path,
            prior,
            values,
        })
    }

    pub(in crate::play::world) fn set(
        &mut self,
        save: &Save,
        index: usize,
        value: i32,
    ) -> io::Result<()> {
        if self.values[index] == value {
            return Ok(());
        }
        save.check_writer()?;
        let dir = self.path.parent().unwrap();
        level::check_directory(dir)?;
        if read(&self.path)? != self.prior {
            return Err(invalid("distance overrides changed outside the server"));
        }
        let mut values = self.values;
        values[index] = value;
        let mut root = self.prior.clone().unwrap_or_default();
        let mut data = match root.remove("Canvas.Distance") {
            Some(Tag::Compound(fields)) => fields,
            _ => Compound::new(),
        };
        for (field, value) in NAMES.into_iter().zip(values) {
            data.insert(field, Tag::Int(value));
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
        self.values = values;
        self.prior = Some(root);
        File::open(dir)?.sync_all()?;
        Ok(())
    }
}
