use super::*;
use crate::auxiliary::PersistentData;
use crate::nbt::{Compound, Tag};
use level::saved::SavedLevel;

const KEY: &str = PersistentData::ENTITY_KEY;
const PAPER_FILE: &str = "persistent_data_container.dat";

pub(in crate::play::world) struct WorldPersistentData {
    live: Mutex<PersistentData>,
    durable: Mutex<Compound>,
    overlay: Option<SavedLevel>,
}

impl WorldPersistentData {
    pub(in crate::play::world) fn open(save: &Save) -> io::Result<Self> {
        let overlay = save
            .is_copy()
            .then(|| SavedLevel::open(save.root(), save.dimension()))
            .transpose()?;
        let data = if let Some(overlay) = &overlay {
            if let Some(root) = overlay.read(PAPER_FILE)? {
                level::saved::data(&root)?.clone()
            } else if let Some(mount) = &save.java {
                let dimension = mount.layout(save.dimension())?;
                match level::saved::read_saved_in(&dimension.path, "paper", PAPER_FILE)? {
                    Some(root) => level::saved::data(&root)?.clone(),
                    None if save.dimension() == level::BuiltinDimension::Overworld => {
                        level_pdc(mount.metadata()?.as_nbt())
                    }
                    None => Compound::new(),
                }
            } else {
                let world = save.root().join("world");
                let dimension = level::dimension_path(&world, save.dimension().id())?;
                let path = dimension.join("data/paper").join(PAPER_FILE);
                match level::saved::read_namespaced(&dimension, &path, nbt::Limits::uncompressed())?
                {
                    Some(root) => level::saved::data(&root)?.clone(),
                    None if save.dimension() == level::BuiltinDimension::Overworld => {
                        level_pdc(&read_level(&world)?)
                    }
                    None => Compound::new(),
                }
            }
        } else {
            level_pdc(&read_level(save.root())?)
        };
        let mut live = PersistentData::default();
        live.replace(data.clone());
        Ok(Self {
            live: Mutex::new(live),
            durable: Mutex::new(data),
            overlay,
        })
    }

    pub(in crate::play::world) fn snapshot(&self) -> Compound {
        self.live.lock().unwrap().snapshot()
    }

    pub(in crate::play::world) fn replace(&self, replacement: Compound) {
        self.live.lock().unwrap().replace(replacement);
    }

    fn save(&self, save: &Save) -> io::Result<()> {
        let mut durable = self.durable.lock().unwrap();
        let data = self.snapshot();
        if *durable == data {
            return Ok(());
        }
        save.check_writer()?;
        if let Some(overlay) = &self.overlay {
            let root = [
                ("DataVersion", Tag::Int(crate::chunk::DATA_VERSION)),
                ("data", Tag::Compound(data.clone())),
            ]
            .into_iter()
            .collect();
            overlay.write(PAPER_FILE, &root)?;
        } else {
            let root = save.root();
            let mut document = read_level(root)?;
            let fields = match document.get_mut("Data") {
                Some(Tag::Compound(fields)) => fields,
                _ => return Err(invalid("missing or invalid level.dat Data compound")),
            };
            if data.is_empty() {
                fields.remove(KEY);
            } else {
                fields.insert(KEY, Tag::Compound(data.clone()));
            }
            let bytes = nbt::checked_gzip(&document, nbt::Limits::uncompressed())?;
            let mut temp = tempfile::NamedTempFile::new_in(root)?;
            temp.write_all(&bytes)?;
            temp.as_file().sync_all()?;
            temp.persist(root.join("level.dat"))?;
            #[cfg(unix)]
            File::open(root)?.sync_all()?;
        }
        *durable = data;
        Ok(())
    }
}

fn read_level(root: &Path) -> io::Result<Compound> {
    match level::read_gzip(&root.join("level.dat")) {
        Ok(document) => Ok(document),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let fields = [("DataVersion", Tag::Int(crate::chunk::DATA_VERSION))]
                .into_iter()
                .collect();
            Ok([("Data", Tag::Compound(fields))].into_iter().collect())
        }
        Err(e) => Err(e),
    }
}

fn level_pdc(document: &Compound) -> Compound {
    match document.get("Data") {
        Some(Tag::Compound(fields)) => PersistentData::read(fields, KEY).snapshot(),
        _ => Compound::new(),
    }
}

impl World {
    pub(in crate::play) fn save_persistent_data(&self) -> io::Result<()> {
        self.persistent_data.save(&self.save)
    }
}
