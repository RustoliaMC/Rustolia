//! Canvas stores suspended pearls by owner in server SavedData. Rust also
//! checkpoints each dimension's motion state beside other projectiles.
use super::*;
use crate::level::{self, saved};
use crate::nbt::{Compound, Tag};
use crate::play::operators::{format_uuid, parse_uuid};
use std::collections::{BTreeMap, HashMap};

const FILE: &str = "pearls.dat";
type Uuid = [u8; 16];

pub(super) struct Pearls {
    prior: Option<Compound>,
    // Keep custom dimensions and plugin fields intact when a player has
    // pearls in more than one world.
    unmounted: BTreeMap<Uuid, Vec<Tag>>,
    originals: HashMap<Uuid, Compound>,
    fields: Compound,
}

fn key(fields: &Compound, name: &str) -> io::Result<String> {
    match fields.get(name) {
        Some(Tag::String(value)) => Ok(value.to_string_lossy()),
        _ => Err(invalid("missing Canvas pearl string")),
    }
}

fn wrap(mut root: Compound) -> Compound {
    if matches!(root.get("data"), Some(Tag::Compound(_))) {
        return root;
    }
    let mut wrapped = Compound::new();
    if let Some(version) = root.remove("DataVersion") {
        wrapped.insert("DataVersion", version);
    }
    wrapped.insert("data", Tag::Compound(root));
    wrapped
}

impl Pearls {
    pub(super) fn open(levels: &[Mounted]) -> io::Result<Option<Self>> {
        let primary = &levels[0];
        if primary.world.copied() {
            return Ok(None);
        }
        let root = &primary.directory;
        let mut prior = saved::read_saved_in(root, "canvas", FILE)?;
        // The pre-26.1 path is relative to the server working directory.
        // Use the explicit server root only. Never remove the original
        // outside the disposable world.
        let mut source = prior.clone();
        if source.is_none()
            && let Some(server) = &primary.settings.config_root
        {
            source = match level::read_gzip(&server.join(FILE)) {
                Ok(tag) => Some(tag),
                Err(e) if e.kind() == io::ErrorKind::NotFound => None,
                Err(e) => return Err(e),
            };
        }
        let document = source.map(wrap);
        let mut fields = match document.as_ref().and_then(|doc| doc.get("data")) {
            Some(Tag::Compound(fields)) => fields.clone(),
            _ => Compound::new(),
        };
        let mut unmounted = BTreeMap::<Uuid, Vec<Tag>>::new();
        let mut originals = HashMap::new();
        if let Some(map) = fields.remove("Data") {
            let Tag::Compound(groups) = map else {
                return Err(invalid("invalid Canvas pearl map"));
            };
            for (name, group) in groups.iter() {
                let owner = parse_uuid(&name.to_string_lossy())?;
                let Tag::List(list) = group else {
                    return Err(invalid("invalid suspended pearl list"));
                };
                for entry in list {
                    let Tag::Compound(tag) = entry else {
                        return Err(invalid("invalid suspended pearl"));
                    };
                    let level = key(tag, "level")?;
                    let Some(mounted) = levels.iter().find(|l| l.world.dimension().id() == level)
                    else {
                        unmounted.entry(owner).or_default().push(entry.clone());
                        continue;
                    };
                    let uuid = parse_uuid(&key(tag, "uuid")?)?;
                    let Some(Tag::Compound(entity)) = tag.get("data") else {
                        return Err(invalid("missing suspended pearl entity"));
                    };
                    if originals.insert(uuid, tag.clone()).is_some() {
                        return Err(invalid("duplicate suspended pearl"));
                    }
                    mounted.world.import_pearl(owner, uuid, entity)?;
                }
            }
        }
        if let Some(doc) = document
            && prior.as_ref() != Some(&doc)
        {
            Self::replace(root, prior.as_ref(), &doc)?;
            prior = Some(doc);
        }
        Ok(Some(Self {
            prior,
            unmounted,
            originals,
            fields,
        }))
    }

    fn replace(root: &Path, prior: Option<&Compound>, doc: &Compound) -> io::Result<()> {
        saved::replace_saved_in(root, "canvas", FILE, doc, |old| {
            if old != prior {
                return Err(invalid("Canvas pearl data changed outside the server"));
            }
            Ok(())
        })
    }

    pub(super) fn save(&mut self, levels: &[Mounted]) -> io::Result<()> {
        let mut groups = self.unmounted.clone();
        let mut seen = HashSet::new();
        for level in levels {
            for (shot, owner) in level.world.saved_pearls()? {
                if !seen.insert(shot.uuid) {
                    return Err(invalid("duplicate cross-world pearl UUID"));
                }
                let mut tag = self.originals.get(&shot.uuid).cloned().unwrap_or_default();
                let mut entity = match tag.remove("data") {
                    Some(Tag::Compound(data)) => data,
                    _ => Compound::new(),
                };
                for name in ["LeftOwner", "PortalCooldown", "level", "Rustolia.InWater"] {
                    entity.remove(name);
                }
                for (name, value) in shot.save(owner)?.iter() {
                    if !matches!(
                        name.to_string_lossy().as_str(),
                        "level" | "Rustolia.InWater"
                    ) {
                        entity.insert(name.clone(), value.clone());
                    }
                }
                tag.insert("uuid", Tag::String(format_uuid(shot.uuid).into()));
                tag.insert("level", Tag::String(level.world.dimension().id().into()));
                tag.insert("data", Tag::Compound(entity));
                groups.entry(owner).or_default().push(Tag::Compound(tag));
            }
        }
        if groups.is_empty() && self.prior.is_none() {
            return Ok(());
        }
        let mut fields = self.fields.clone();
        if !groups.is_empty() {
            let mut map = Compound::new();
            for (owner, list) in groups {
                map.insert(format_uuid(owner), Tag::List(list));
            }
            fields.insert("Data", Tag::Compound(map));
        }
        let mut next = self.prior.clone().unwrap_or_default();
        next.insert("DataVersion", Tag::Int(crate::chunk::DATA_VERSION));
        next.insert("data", Tag::Compound(fields));
        if self.prior.as_ref() != Some(&next) {
            Self::replace(&levels[0].directory, self.prior.as_ref(), &next)?;
            self.prior = Some(next);
        }
        self.originals.retain(|uuid, _| seen.contains(uuid));
        Ok(())
    }
}
