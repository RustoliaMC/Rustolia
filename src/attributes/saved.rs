//! Preserve foreign player entries verbatim. Mob readers reject entries
//! outside their supported set rather than dropping them on the next save.
use super::*;
use crate::nbt::{Compound, Tag};
use std::collections::HashSet;

fn text(fields: &Compound, key: &str) -> Option<String> {
    match fields.get(key)? {
        Tag::String(name) => String::from_utf16(name.as_utf16()).ok(),
        _ => None,
    }
}

fn number(tag: &Tag) -> Option<f64> {
    let n = match tag {
        Tag::Double(bits) => f64::from_bits(*bits),
        Tag::Float(bits) => f64::from(f32::from_bits(*bits)),
        Tag::Int(n) => f64::from(*n),
        Tag::Short(n) => f64::from(*n),
        Tag::Long(n) => *n as f64,
        Tag::Byte(n) => f64::from(*n),
        _ => return None,
    };
    n.is_finite().then_some(n)
}

fn key(tag: &Tag) -> Option<Key> {
    let Tag::Compound(fields) = tag else {
        return None;
    };
    Key::parse(&text(fields, "id")?)
}

impl Entry {
    fn decode(key: Key, raw: &Tag) -> Option<Self> {
        let Tag::Compound(fields) = raw else {
            return None;
        };
        if fields.iter().any(|(field, _)| {
            !matches!(
                field.to_string_lossy().as_str(),
                "id" | "base" | "modifiers"
            )
        }) {
            return None;
        }
        let base = fields.get("base").map_or(Some(0.), number)?;
        let mut modifiers = Vec::new();
        if let Some(list) = fields.get("modifiers") {
            let Tag::List(values) = list else { return None };
            let mut ids = HashSet::new();
            for tag in values {
                let Tag::Compound(modifier) = tag else {
                    return None;
                };
                if modifier.len() != 3 {
                    return None;
                }
                let id = super::identifier(&text(modifier, "id")?)?;
                if !ids.insert(id.clone()) {
                    return None;
                }
                let amount = number(modifier.get("amount")?)?;
                let operation = text(modifier, "operation")?;
                let op = OPERATIONS.iter().position(|name| *name == operation)? as u8;
                modifiers.push(Modifier { id, amount, op });
            }
        }
        Some(Self {
            key,
            base,
            modifiers,
        })
    }

    fn encode(&self) -> Tag {
        let mut data = Compound::new();
        data.insert("id", Tag::String(self.key.id().into()));
        data.insert("base", Tag::Double(self.base.to_bits()));
        if !self.modifiers.is_empty() {
            let list = self
                .modifiers
                .iter()
                .map(|m| {
                    let mut tag = Compound::new();
                    tag.insert("id", Tag::String(m.id.as_str().into()));
                    tag.insert("amount", Tag::Double(m.amount.to_bits()));
                    tag.insert("operation", Tag::String(OPERATIONS[m.op as usize].into()));
                    Tag::Compound(tag)
                })
                .collect();
            data.insert("modifiers", Tag::List(list));
        }
        Tag::Compound(data)
    }
}

impl Attributes {
    /// A horse's randomized base lives in its breed record. Keep a separate
    /// instance only for overrides and permanent modifiers.
    pub(crate) fn inherit(&mut self, key: Key, base: f64) {
        if let Some(entries) = &mut self.0 {
            Arc::make_mut(entries)
                .retain(|e| e.key != key || e.base != base || !e.modifiers.is_empty());
            if entries.is_empty() {
                self.0 = None
            }
        }
    }

    /// Shulker.setRawPeekAmount owns the covered modifier. Extract that
    /// one modifier so peeking cannot leave a stale +20 in the command data.
    pub(crate) fn take_covered(&mut self) -> io::Result<bool> {
        let Some(entry) = self.entry(Key::Armor) else {
            return Ok(false);
        };
        let Some(m) = entry.modifiers.iter().find(|m| m.id == "minecraft:covered") else {
            return Ok(false);
        };
        if m.op != 0 || m.amount != 20. {
            return Err(invalid("Invalid shulker armor modifier"));
        }
        self.remove(Key::Armor, "minecraft:covered");
        self.inherit(Key::Armor, 0.);
        Ok(true)
    }

    pub(crate) fn save_covered(&self, root: &mut Compound) {
        let mut data = self.clone();
        data.edit(Key::Armor, 0.).modifiers.push(Modifier {
            id: "minecraft:covered".into(),
            amount: 20.,
            op: 0,
        });
        data.save(root);
    }

    pub(crate) fn load(root: &Compound, player: bool) -> io::Result<Self> {
        let Some(value) = root.get("attributes") else {
            return Ok(Self::default());
        };
        let Tag::List(list) = value else {
            return Err(invalid("Invalid attributes"));
        };
        let mut entries = Vec::new();
        for tag in list {
            let Some(key) = key(tag) else {
                if player {
                    continue;
                }
                return Err(invalid("Unsupported mob attribute"));
            };
            if player && !key.player() {
                continue;
            }
            if (!player && !key.mob()) || entries.iter().any(|e: &Entry| e.key == key) {
                return Err(invalid("Duplicate or unsupported attribute"));
            }
            let entry =
                Entry::decode(key, tag).ok_or_else(|| invalid("Invalid attribute entry"))?;
            entries.push(entry);
        }
        Ok(Self((!entries.is_empty()).then(|| Arc::new(entries)), None))
    }

    pub(crate) fn save(&self, root: &mut Compound) {
        let Some(entries) = &self.0 else { return };
        let mut list = match root.remove("attributes") {
            Some(Tag::List(list)) => list,
            _ => Vec::new(),
        };
        for entry in entries.iter() {
            if let Some(tag) = list.iter_mut().find(|v| key(v) == Some(entry.key)) {
                *tag = entry.encode();
            } else {
                list.push(entry.encode());
            }
        }
        root.insert("attributes", Tag::List(list));
    }
}

#[test]
fn player_profile_preserves_more_than_sixty_four_permanent_modifiers() -> io::Result<()> {
    use crate::player_data::{PlayerData, PlayerPose};

    let key = Key::AttackDamage;
    let native = Native::new(1.);
    let mut attributes = Attributes::default();
    for i in 0..80 {
        assert!(attributes.plugin_edit(key, &native, &format!("add modifier_{i} 0.25 0")));
    }
    assert!(!attributes.plugin_edit(key, &native, "add minecraft:modifier_0 1 0"));

    let id = [4; 16];
    let mut data = PlayerData::new_creative("Alex", id, PlayerPose::default())?;
    data.set_attributes(&attributes);
    let file = tempfile::NamedTempFile::new()?;
    std::fs::write(file.path(), crate::nbt::encode_gzip_save(data.as_nbt())?)?;
    let restored = PlayerData::read(file.path(), id)?.attributes()?;
    assert_eq!(restored.names(key, &native), attributes.names(key, &native));
    assert_eq!(restored.value(key, &native), 21.);

    let mut root = data.into_nbt();
    let Some(Tag::List(entries)) = root.get_mut("attributes") else {
        panic!("missing saved attributes");
    };
    let Tag::Compound(entry) = &mut entries[0] else {
        panic!("missing saved attribute entry");
    };
    let Some(Tag::List(modifiers)) = entry.get_mut("modifiers") else {
        panic!("missing saved modifiers");
    };
    let Tag::Compound(mut duplicate) = modifiers[0].clone() else {
        panic!("missing saved modifier");
    };
    duplicate.insert("id", Tag::String("modifier_0".into()));
    modifiers.push(Tag::Compound(duplicate));
    assert!(PlayerData::from_nbt(root, id)?.attributes().is_err());
    Ok(())
}
