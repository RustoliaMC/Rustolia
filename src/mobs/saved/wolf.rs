//! TamableAnimal, Wolf and NeutralMob fields in the private entity snapshot.
use super::*;
use crate::mobs::{Cat, Wolf};
use crate::player_data::Item;

pub(super) const KEYS: &[&str] = &["Owner", "Sitting", "CollarColor", "sound_variant"];

fn choice(tag: &Compound, key: &str, variants: &[&'static str]) -> io::Result<&'static str> {
    if let Some(Tag::String(name)) = tag.get(key)
        && let Some(value) = variants.iter().copied().find(|s| *name == *s)
    {
        return Ok(value);
    }
    Err(invalid("unsupported pet variant"))
}

impl Mob {
    pub(super) fn save_pet(&self, tag: &mut Compound) {
        let wolf = &self.wolf;
        if let Some(id) = wolf.owner {
            tag.insert("Owner", player_tag(id));
        }
        tag.insert("Sitting", Tag::Byte(wolf.sitting.into()));
        tag.insert("CollarColor", Tag::Byte(wolf.collar as i8));
        if self.kind == Kind::Cat {
            tag.insert("variant", Tag::String(self.cat.variant.into()));
            tag.insert("sound_variant", Tag::String(self.cat.sound.into()));
            return;
        }
        tag.insert("variant", Tag::String(wolf.variant.into()));
        tag.insert("sound_variant", Tag::String(wolf.sound.into()));
        tag.insert("anger_end_time", Tag::Long(wolf.anger_end));
        if let Some(id) = wolf.angry_at {
            tag.insert("angry_at", player_tag(id));
        }
        if let Some(armor) = &wolf.armor {
            tag.insert(
                "equipment",
                Tag::Compound([("body", armor.compound(None))].into_iter().collect()),
            );
        }
        if wolf.armor_drop {
            tag.insert(
                "drop_chances",
                Tag::Compound([("body", Tag::Float(2f32.to_bits()))].into_iter().collect()),
            );
        }
    }

    pub(super) fn load_pet(&mut self, tag: &Compound) -> io::Result<()> {
        // Pre-pet snapshots had only unowned, default cats.
        if self.kind == Kind::Cat
            && !KEYS
                .iter()
                .chain(["variant", "equipment", "drop_chances"].iter())
                .any(|k| tag.get(k).is_some())
        {
            return Ok(());
        }
        let wolf = &mut self.wolf;
        if let Some(Tag::IntArray(parts)) = tag.get("Owner") {
            wolf.owner = Some(player_uuid(parts, self.uuid)?);
        }
        wolf.sitting = matches!(tag.get("Sitting"), Some(Tag::Byte(1)));
        wolf.seated = wolf.sitting;
        let Some(&Tag::Byte(collar @ 0..=15)) = tag.get("CollarColor") else {
            return Err(invalid("invalid pet collar"));
        };
        wolf.collar = collar as u8;
        if self.kind == Kind::Cat {
            self.cat.variant = choice(tag, "variant", &Cat::COATS)?;
            self.cat.sound = choice(tag, "sound_variant", &Cat::SOUNDS)?;
        } else {
            wolf.variant = choice(tag, "variant", &Wolf::COATS)?;
            wolf.sound = choice(tag, "sound_variant", &Wolf::SOUNDS)?;
            wolf.armor_drop = tag.get("drop_chances").is_some();
            if let Some(Tag::Compound(gear)) = tag.get("equipment")
                && let Some(Tag::Compound(fields)) = gear.get("body")
            {
                let item = Item::parse(fields)?;
                if item.count != 1
                    || item.id != "minecraft:wolf_armor"
                    || item.damage() >= item.durability(64)
                {
                    return Err(invalid("invalid wolf armor"));
                }
                wolf.armor = Some(item);
            }
        }
        // Refuse to discard additional equipment, nonstandard drop rates or
        // an unreadable Owner. NeutralMob references were decoded separately.
        let mut canonical = Compound::new();
        self.save_pet(&mut canonical);
        for &key in KEYS.iter().chain(["equipment", "drop_chances"].iter()) {
            if canonical.get(key) != tag.get(key) {
                return Err(invalid("noncanonical pet snapshot"));
            }
        }
        Ok(())
    }
}
