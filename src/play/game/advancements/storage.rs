use super::*;
use crate::crypto::sha256;
use crate::play::admission::{expiry, format_date};
use crate::player_data::PlayerStore;
use serde_json::{Value, json};

impl Progress {
    pub(in crate::play::game) fn load(
        store: &PlayerStore,
        profile: &Profile,
        data: &crate::player_data::PlayerData,
        settings: &PlaySettings,
    ) -> Option<Self> {
        let tree = settings.advancements.as_ref()?.clone();
        let mut result = Self {
            tree,
            source: Cell::new(None),
            original: json!({}),
            writable: !settings.statistics.disable_advancement_saving,
            dirty: Cell::new(false),
            obtained: HashMap::new(),
            completed: HashSet::new(),
            visible: HashSet::new(),
            pending: HashSet::new(),
            first: true,
            layout_changed: true,
            selected: None,
            entered_nether: data.entered_nether(),
            structure: None,
        };
        if let Err(error) = result.read(store, profile.id) {
            eprintln!(
                "Preserving unreadable advancements for {}: {error}",
                profile.name
            );
            result.writable = false;
        }
        Some(result)
    }

    fn read(&mut self, store: &PlayerStore, uuid: [u8; 16]) -> io::Result<()> {
        let Some(bytes) = store.load_advancements(uuid)? else {
            self.dirty.set(true);
            return Ok(());
        };
        let root: Value = serde_json::from_slice(&bytes)?;
        let entries = root
            .as_object()
            .ok_or_else(|| invalid("invalid advancement data"))?;
        if root
            .get("DataVersion")
            .is_some_and(|v| v.as_i64() != Some(i64::from(crate::chunk::DATA_VERSION)))
        {
            return Err(invalid("advancements require a data version conversion"));
        }
        let mut obtained = HashMap::new();
        let mut completed = HashSet::new();
        for (id, row) in entries {
            let Some(&index) = self.tree.index.get(id) else {
                continue;
            };
            if !row.is_object() || row.get("done").is_some_and(|flag| !flag.is_boolean()) {
                return Err(invalid("invalid advancement progress"));
            }
            let Some(criteria) = row.get("criteria") else {
                continue;
            };
            let criteria = criteria
                .as_object()
                .ok_or_else(|| invalid("invalid advancement criteria"))?;
            let node = &self.tree.nodes[index];
            let mut times = vec![None; node.criteria.len()];
            for (i, key) in node.criteria.iter().enumerate() {
                let Some(value) = criteria.get(key) else {
                    continue;
                };
                let time = value
                    .as_str()
                    .and_then(expiry)
                    .ok_or_else(|| invalid("invalid advancement timestamp"))?;
                times[i] = Some(
                    time.duration_since(UNIX_EPOCH)
                        .map_err(io::Error::other)?
                        .as_millis() as i64,
                );
            }
            // The saved 'done' flag is informational. Re-evaluate the current requirements.
            if node.complete(&times) {
                completed.insert(index);
            }
            obtained.insert(index, times);
        }
        self.obtained = obtained;
        self.completed = completed;
        self.original = root;
        self.source.set(Some(sha256(&bytes)));
        Ok(())
    }

    pub(in crate::play::game) fn save(&self, store: &PlayerStore, uuid: [u8; 16]) {
        if !self.writable || !self.dirty.get() {
            return;
        }
        if let Err(error) = self.write(store, uuid) {
            eprintln!("Failed to save player advancements: {error}");
        }
    }

    fn write(&self, store: &PlayerStore, uuid: [u8; 16]) -> io::Result<()> {
        let mut root = self.original.clone();
        root["DataVersion"] = crate::chunk::DATA_VERSION.into();
        // Retain unknown advancements, extension fields and unrecognized criteria.
        for (&index, times) in &self.obtained {
            let node = &self.tree.nodes[index];
            let row = &mut root[&node.id];
            row["done"] = self.completed.contains(&index).into();
            for (key, time) in node.criteria.iter().zip(times) {
                if let Some(ms) = time {
                    row["criteria"][key] = format_date((*ms / 1000) as u64).into();
                } else if let Some(values) = row["criteria"].as_object_mut() {
                    values.remove(key);
                }
            }
            if row["criteria"]
                .as_object()
                .is_none_or(|values| values.is_empty())
            {
                let fields = row.as_object_mut().unwrap();
                fields.remove("criteria");
                fields.remove("done");
                if fields.is_empty() {
                    root.as_object_mut().unwrap().remove(&node.id);
                }
            }
        }
        let bytes = serde_json::to_vec(&root)?;
        store.save_advancements(uuid, self.source.get(), &bytes)?;
        self.source.set(Some(sha256(&bytes)));
        self.dirty.set(false);
        Ok(())
    }
}
