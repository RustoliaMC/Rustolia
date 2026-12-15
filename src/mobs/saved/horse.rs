//! AbstractHorse fields, actual body/saddle equipment and the optional
//! AbstractChestedHorse 15-slot list. The rider never enters this checkpoint.
use super::*;
use crate::mobs::Horse;
use crate::player_data::Item;

pub(super) const KEYS: &[&str] = &[
    "Tame",
    "Bred",
    "EatingHaystack",
    "LastPoseTick",
    "SkeletonTrap",
    "SkeletonTrapTime",
    "Temper",
    "Bukkit.MaxDomestication",
    "Owner",
    "Variant",
    "Strength",
    "DespawnDelay",
    "ChestedHorse",
    "Items",
];

fn attribute(id: &str, base: f64) -> Tag {
    Tag::Compound(
        [
            ("id", Tag::String(id.into())),
            ("base", Tag::Double(base.to_bits())),
        ]
        .into_iter()
        .collect(),
    )
}

fn bool_value(tag: &Compound, key: &str) -> io::Result<bool> {
    match tag.get(key) {
        Some(Tag::Byte(0)) => Ok(false),
        Some(Tag::Byte(1)) => Ok(true),
        _ => Err(invalid("invalid horse flag")),
    }
}

fn integer(tag: &Compound, key: &str) -> io::Result<i32> {
    match tag.get(key) {
        Some(&Tag::Int(value)) => Ok(value),
        _ => Err(invalid("invalid horse integer")),
    }
}

impl Mob {
    pub(super) fn save_horse(&self, tag: &mut Compound) {
        let h = &self.horse;
        for (name, value) in [
            ("EatingHaystack", h.eating),
            ("Tame", h.tamed),
            ("Bred", h.bred),
        ] {
            tag.insert(name, Tag::Byte(value.into()));
        }
        tag.insert("Temper", Tag::Int(h.temper));
        tag.insert("Bukkit.MaxDomestication", Tag::Int(h.max_domestication));
        if let Some(id) = h.owner {
            tag.insert("Owner", player_tag(id));
        }
        tag.insert(
            "attributes",
            Tag::List(vec![
                attribute("minecraft:max_health", f64::from(h.max_health)),
                attribute("minecraft:movement_speed", h.speed),
                attribute("minecraft:jump_strength", h.jump),
            ]),
        );
        self.attributes.save(tag);
        if self.kind == Kind::SkeletonHorse {
            tag.insert("SkeletonTrap", Tag::Byte(h.trap.into()));
            tag.insert("SkeletonTrapTime", Tag::Int(h.trap_time));
        } else if self.kind.camel() {
            tag.insert("LastPoseTick", Tag::Long(self.camel.last_pose_tick));
        } else if self.kind == Kind::Horse {
            tag.insert("Variant", Tag::Int(h.variant));
        } else if self.kind != Kind::ZombieHorse {
            tag.insert("ChestedHorse", Tag::Byte(h.chested.into()));
            if self.kind.llama() {
                tag.insert("Strength", Tag::Int(i32::from(h.strength)));
                tag.insert("Variant", Tag::Int(h.variant));
                if self.kind == Kind::TraderLlama {
                    tag.insert("DespawnDelay", Tag::Int(self.trader.delay));
                }
            }
            if h.chested {
                let slots = h
                    .slots
                    .iter()
                    .enumerate()
                    .filter_map(|(i, item)| item.as_ref().map(|item| item.compound(Some(i))))
                    .collect();
                tag.insert("Items", Tag::List(slots));
            }
        }
        self.save_mount_equipment(tag);
    }

    pub(super) fn save_mount_equipment(&self, tag: &mut Compound) {
        let h = &self.horse;
        let mut equipment = Compound::new();
        let mut chances = Compound::new();
        for (slot, item, drop) in [
            ("saddle", &self.saddle, self.saddle_drop),
            ("body", &h.armor, h.armor_drop),
        ] {
            if let Some(item) = item {
                equipment.insert(slot, item.compound(None));
            }
            if drop {
                chances.insert(slot, Tag::Float(2f32.to_bits()));
            }
        }
        if !equipment.is_empty() {
            tag.insert("equipment", Tag::Compound(equipment));
        }
        if !chances.is_empty() {
            tag.insert("drop_chances", Tag::Compound(chances));
        }
    }

    pub(super) fn load_horse(&mut self, tag: &Compound) -> io::Result<()> {
        let h = &mut self.horse;
        h.tamed = bool_value(tag, "Tame")?;
        h.bred = bool_value(tag, "Bred")?;
        h.eating = bool_value(tag, "EatingHaystack")?;
        h.temper = integer(tag, "Temper")?;
        h.max_domestication = integer(tag, "Bukkit.MaxDomestication")?;
        if h.max_domestication < 1 || !(0..=h.max_domestication).contains(&h.temper) {
            return Err(invalid("invalid horse temperament"));
        }
        if let Some(Tag::IntArray(parts)) = tag.get("Owner") {
            h.owner = Some(player_uuid(parts, self.uuid)?);
        }
        use crate::attributes::Key;
        self.attributes = crate::attributes::Attributes::load(tag, false)?;
        if !self.kind.camel() {
            // Only the rolled range is inherited by offspring. An explicit
            // command override outside it stays in the attribute instance.
            let health = self.attributes.base(Key::MaxHealth, 0.);
            let speed = self.attributes.base(Key::MovementSpeed, 0.);
            let jump = self.attributes.base(Key::Jump, 0.);
            if (15.0..=30.0).contains(&health) {
                h.max_health = health as f32;
            }
            if (0.11..=0.34).contains(&speed) {
                h.speed = speed;
            }
            if (0.39..=1.01).contains(&jump) {
                h.jump = jump;
            }
        }
        self.attributes
            .inherit(Key::MaxHealth, f64::from(h.max_health));
        self.attributes.inherit(Key::MovementSpeed, h.speed);
        self.attributes.inherit(Key::Jump, h.jump);
        if self.kind == Kind::SkeletonHorse {
            h.trap = bool_value(tag, "SkeletonTrap")?;
            h.trap_time = integer(tag, "SkeletonTrapTime")?;
            if !(0..=18000).contains(&h.trap_time) {
                return Err(invalid("invalid skeleton trap lifetime"));
            }
        } else if self.kind.camel() {
            let Some(&Tag::Long(tick)) = tag.get("LastPoseTick") else {
                return Err(invalid("missing camel pose time"));
            };
            if tick == i64::MIN || !h.tamed {
                return Err(invalid("invalid camel state"));
            }
            self.camel.last_pose_tick = tick;
            self.camel.synced_tame = true;
        } else if self.kind == Kind::Horse {
            h.variant = integer(tag, "Variant")?;
            if h.variant & 255 > 6 || !(0..5).contains(&(h.variant >> 8)) {
                return Err(invalid("invalid horse variant"));
            }
        } else if self.kind != Kind::ZombieHorse {
            h.chested = bool_value(tag, "ChestedHorse")?;
            if self.kind.llama() {
                let strength = integer(tag, "Strength")?;
                h.variant = integer(tag, "Variant")?;
                if self.kind == Kind::TraderLlama {
                    self.trader.delay = integer(tag, "DespawnDelay")?;
                }
                if !(1..=5).contains(&strength) || !(0..4).contains(&h.variant) {
                    return Err(invalid("invalid llama traits"));
                }
                h.strength = strength as u8;
            }
            if h.chested {
                let columns = if self.kind.llama() {
                    usize::from(h.strength)
                } else {
                    5
                };
                h.slots = vec![None; columns * 3];
                let Some(Tag::List(slots)) = tag.get("Items") else {
                    return Err(invalid("missing horse inventory"));
                };
                for entry in slots {
                    let Tag::Compound(fields) = entry else {
                        return Err(invalid("invalid horse stack"));
                    };
                    let Some(&Tag::Byte(slot @ 0..=14)) = fields.get("Slot") else {
                        return Err(invalid("invalid horse slot"));
                    };
                    let entry = h
                        .slots
                        .get_mut(slot as usize)
                        .ok_or_else(|| invalid("horse slot outside inventory"))?;
                    *entry = Some(Item::parse(fields)?);
                }
            }
        }
        self.load_mount_equipment(tag)?;
        // Only the private snapshot schema is writable. Refuse unknown
        // modifiers, duplicate slots, unsupported patch fields or lossy codecs.
        let mut canonical = Compound::new();
        self.save_horse(&mut canonical);
        for &key in KEYS
            .iter()
            .chain(["equipment", "attributes", "drop_chances"].iter())
        {
            if canonical.get(key) != tag.get(key) {
                return Err(invalid("noncanonical horse data"));
            }
        }
        Ok(())
    }

    pub(super) fn load_mount_equipment(&mut self, tag: &Compound) -> io::Result<()> {
        let h = &mut self.horse;
        if let Some(Tag::Compound(chances)) = tag.get("drop_chances") {
            self.saddle_drop = chances.get("saddle").is_some();
            h.armor_drop = (self.kind == Kind::Horse
                || self.kind.llama()
                || self.kind.nautilus()
                || self.kind.undead_horse())
                && chances.get("body").is_some();
        }
        if let Some(Tag::Compound(equipment)) = tag.get("equipment") {
            for (i, slot) in ["saddle", "body"].into_iter().enumerate() {
                if let Some(Tag::Compound(fields)) = equipment.get(slot) {
                    let item = Item::parse(fields)?;
                    if item.count != 1 || !Horse::equippable(self.kind, i, &item) {
                        return Err(invalid("invalid equine equipment"));
                    }
                    if i == 0 {
                        self.saddle = Some(item);
                    } else {
                        h.armor = Some(item);
                    }
                }
            }
        }
        Ok(())
    }
}
