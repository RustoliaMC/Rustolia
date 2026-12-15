//! The pinned shapeless recipes each give a single SuspiciousStewEffects
//! entry. Preserve the list in NBT, including the codec's omitted default.
use crate::brewing::Effect;
use crate::effects::Kind;
use crate::nbt::{Compound, Tag};
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use serde::Deserialize;
use std::io;

pub(crate) const ITEM: &str = "minecraft:suspicious_stew";
pub(crate) const COMPONENT: &str = "minecraft:suspicious_stew_effects";
pub(crate) const EFFECTS: &str = "minecraft:mob_effect";
const DEFAULT_DURATION: i32 = 160;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct StewEffect {
    pub kind: Kind,
    pub duration: i32,
}

impl StewEffect {
    pub(super) fn recipe(value: &serde_json::Value) -> io::Result<Self> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Entry<'a> {
            id: &'a str,
            #[serde(default = "default_duration")]
            duration: i32,
        }
        fn default_duration() -> i32 {
            DEFAULT_DURATION
        }
        let [entry]: [Entry<'_>; 1] = Deserialize::deserialize(value)?;
        let effect = Self::new(entry.id, entry.duration)
            .ok_or_else(|| invalid("invalid recipe stew effect"))?;
        // Keep the known recipe pack separate from player-authored
        // SuspiciousStewEffects entries, whose codec uses the whole registry.
        if !matches!(
            effect.kind,
            Kind::Blindness
                | Kind::FireResistance
                | Kind::JumpBoost
                | Kind::Nausea
                | Kind::NightVision
                | Kind::Poison
                | Kind::Regeneration
                | Kind::Saturation
                | Kind::Weakness
                | Kind::Wither
        ) || !(1..=72000).contains(&entry.duration)
        {
            return Err(invalid("invalid recipe stew effect"));
        }
        Ok(effect)
    }

    pub(crate) fn new(name: &str, duration: i32) -> Option<Self> {
        let kind = Kind::lookup(name)?;
        (duration == -1 || duration > 0).then_some(Self { kind, duration })
    }

    #[cfg(test)]
    fn parse(tag: &Tag, registry: Option<&RegistrySnapshot>) -> Option<Self> {
        let Tag::List(entries) = tag else { return None };
        let [Tag::Compound(fields)] = entries.as_slice() else {
            return None;
        };
        Self::entry(fields, registry)
    }

    fn entry(fields: &Compound, registry: Option<&RegistrySnapshot>) -> Option<Self> {
        let Tag::String(name) = fields.get("id")? else {
            return None;
        };
        let duration = match fields.get("duration") {
            None if fields.len() == 1 => DEFAULT_DURATION,
            Some(&Tag::Int(ticks)) if fields.len() == 2 && ticks != DEFAULT_DURATION => ticks,
            _ => return None,
        };
        let name = String::from_utf16(name.as_utf16()).ok()?;
        if let Some(registry) = registry {
            registry.id(EFFECTS, &name)?;
        }
        Self::new(&name, duration)
    }

    pub(crate) fn parse_all(tag: &Tag, registry: Option<&RegistrySnapshot>) -> Option<Vec<Self>> {
        let Tag::List(entries) = tag else { return None };
        if !(1..=crate::consumption::custom::EFFECTS).contains(&entries.len()) {
            return None;
        }
        entries
            .iter()
            .map(|entry| {
                let Tag::Compound(fields) = entry else {
                    return None;
                };
                Self::entry(fields, registry)
            })
            .collect()
    }

    pub(crate) fn to_nbt(self) -> Tag {
        Tag::List(vec![self.entry_tag()])
    }

    pub(crate) fn entry_tag(self) -> Tag {
        let mut fields = Compound::new();
        fields.insert("id", Tag::String(self.kind.name().into()));
        if self.duration != DEFAULT_DURATION {
            fields.insert("duration", Tag::Int(self.duration));
        }
        Tag::Compound(fields)
    }

    pub(crate) fn effect(self) -> Effect {
        // SuspiciousStewEffects calls addEffect directly. It never takes
        // PotionContents' instantaneous-effect path, even for Saturation.
        Effect {
            effect: self.kind.name().into(),
            duration: self.duration,
            amplifier: 0,
            ambient: false,
            visible: true,
            icon: true,
            instant: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn stew_default_duration_is_omitted_and_unknown_fields_are_never_discarded() {
        let effect = StewEffect::recipe(&json!([{"id":"minecraft:blindness"}])).unwrap();
        assert_eq!(effect.duration, 160);
        let saved = effect.to_nbt();
        assert_eq!(StewEffect::parse(&saved, None), Some(effect));
        let Tag::List(mut entries) = saved else {
            panic!()
        };
        let Tag::Compound(fields) = &mut entries[0] else {
            panic!()
        };
        assert!(fields.get("duration").is_none());
        fields.insert("custom", Tag::Byte(1));
        assert!(StewEffect::parse(&Tag::List(entries), None).is_none());
        for bad in [
            json!([]),
            json!([{"id":"minecraft:poison"}, {"id":"minecraft:wither"}]),
            json!([{"id":"minecraft:unknown"}]),
            json!([{"id":"minecraft:poison","duration":null}]),
            json!([{"id":"minecraft:poison","duration":-1}]),
            json!([{"id":"minecraft:poison","custom":true}]),
        ] {
            assert!(StewEffect::recipe(&bad).is_err(), "{bad}");
        }
    }
}
