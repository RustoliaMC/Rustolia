use super::*;
use crate::mobs::Nether;
use crate::player_data::Item;

fn flag(tag: &Compound, name: &str) -> io::Result<bool> {
    match tag.get(name) {
        None | Some(Tag::Byte(0)) => Ok(false),
        Some(Tag::Byte(1)) => Ok(true),
        _ => Err(invalid("invalid nether mob flag")),
    }
}

fn timer(memories: &Compound, key: &str) -> io::Result<i32> {
    match memories.get(key) {
        None => Ok(0),
        Some(Tag::Compound(entry)) => match entry.get("ttl") {
            Some(&Tag::Long(value @ 1..)) => {
                i32::try_from(value).map_err(|_| invalid("excessive memory time"))
            }
            _ => Err(invalid("invalid piglin memory time")),
        },
        _ => Err(invalid("invalid piglin memory")),
    }
}

fn item(value: &Tag) -> io::Result<Item> {
    let Tag::Compound(fields) = value else {
        return Err(invalid("invalid piglin item"));
    };
    let item = Item::parse(fields)?;
    if !crate::menu::supported(&item) {
        return Err(invalid("unsupported piglin item"));
    }
    Ok(item)
}

impl Nether {
    fn brain(&self) -> Tag {
        let mut memories = Compound::new();
        if let Some(pos) = self.home {
            let home = Tag::Compound(
                [
                    ("dimension", Tag::String("minecraft:the_nether".into())),
                    ("pos", Tag::IntArray(pos.to_vec())),
                ]
                .into_iter()
                .collect(),
            );
            memories.insert(
                "minecraft:home",
                Tag::Compound([("value", home)].into_iter().collect()),
            );
        }
        for (key, ticks, value) in [
            ("minecraft:hunted_recently", self.hunted, Tag::Byte(1)),
            ("minecraft:admiring_item", self.admiring, Tag::Byte(1)),
            ("minecraft:admiring_disabled", self.disabled, Tag::Byte(1)),
            (
                "minecraft:angry_at",
                self.anger,
                self.angry_at.map_or(Tag::Byte(0), player_tag),
            ),
        ] {
            if ticks > 0 {
                memories.insert(
                    key,
                    Tag::Compound(
                        [("value", value), ("ttl", Tag::Long(i64::from(ticks)))]
                            .into_iter()
                            .collect(),
                    ),
                );
            }
        }
        Tag::Compound(
            [("memories", Tag::Compound(memories))]
                .into_iter()
                .collect(),
        )
    }

    pub(super) fn save(&self, tag: &mut Compound, kind: Kind) {
        if !kind.nether() {
            return;
        }
        tag.insert("Brain", self.brain());
        if kind != Kind::Zoglin {
            tag.insert("IsImmuneToZombification", Tag::Byte(self.immune.into()));
            tag.insert("TimeInOverworld", Tag::Int(self.time));
        }
        if matches!(kind, Kind::Piglin | Kind::Zoglin) {
            tag.insert("IsBaby", Tag::Byte(self.baby.into()));
        }
        if kind == Kind::Piglin {
            tag.insert("CannotHunt", Tag::Byte(self.cannot_hunt.into()));
            tag.insert(
                "Inventory",
                Tag::List(
                    self.inventory
                        .iter()
                        .map(|item| item.compound(None))
                        .collect(),
                ),
            );
            for key in ["Bukkit.BarterList", "Bukkit.InterestList"] {
                tag.insert(key, Tag::List(vec![]));
            }
        } else if kind == Kind::Hoglin {
            tag.insert("CannotBeHunted", Tag::Byte(self.cannot_hunt.into()));
        }
    }
}

impl Mob {
    pub(super) fn load_nether(&mut self, tag: &Compound) -> io::Result<()> {
        let n = self.nether.get_or_insert_default();
        n.immune = flag(tag, "IsImmuneToZombification")?;
        n.cannot_hunt = flag(tag, "CannotHunt")? || flag(tag, "CannotBeHunted")?;
        n.time = match tag.get("TimeInOverworld") {
            None => 0,
            Some(&Tag::Int(v @ 0..=300)) => v,
            _ => return Err(invalid("invalid piglin overworld time")),
        };
        for key in ["Bukkit.BarterList", "Bukkit.InterestList"] {
            if tag
                .get(key)
                .is_some_and(|t| !matches!(t,Tag::List(v) if v.is_empty()))
            {
                return Err(invalid("unsupported custom piglin interests"));
            }
        }
        if let Some(inv) = tag.get("Inventory") {
            let Tag::List(inv) = inv else {
                return Err(invalid("invalid piglin inventory"));
            };
            if inv.len() > 8 {
                return Err(invalid("oversized piglin inventory"));
            }
            n.inventory = inv.iter().map(item).collect::<io::Result<_>>()?;
        }
        if let Some(Tag::Compound(brain)) = tag.get("Brain") {
            let Some(Tag::Compound(memories)) = brain.get("memories") else {
                return Err(invalid("invalid piglin brain"));
            };
            n.hunted = timer(memories, "minecraft:hunted_recently")?;
            n.admiring = timer(memories, "minecraft:admiring_item")?;
            n.disabled = timer(memories, "minecraft:admiring_disabled")?;
            n.anger = timer(memories, "minecraft:angry_at")?;
            if let Some(Tag::Compound(entry)) = memories.get("minecraft:angry_at") {
                let Some(Tag::IntArray(parts)) = entry.get("value") else {
                    return Err(invalid("invalid angry_at memory"));
                };
                n.angry_at = Some(player_uuid(parts, self.uuid)?);
            }
            if let Some(Tag::Compound(entry)) = memories.get("minecraft:home") {
                let Some(Tag::Compound(value)) = entry.get("value") else {
                    return Err(invalid("invalid brute home"));
                };
                let Some(Tag::IntArray(pos)) = value.get("pos") else {
                    return Err(invalid("invalid brute home position"));
                };
                n.home = Some(
                    pos.as_slice()
                        .try_into()
                        .map_err(|_| invalid("invalid brute home position"))?,
                );
            }
        }
        if tag.get("Brain").is_some_and(|brain| {
            !matches_brain(
                brain,
                &n.brain(),
                &[
                    "minecraft:home",
                    "minecraft:hunted_recently",
                    "minecraft:admiring_item",
                    "minecraft:admiring_disabled",
                    "minecraft:angry_at",
                ],
            )
        }) {
            return Err(invalid("unsupported piglin memories"));
        }
        if let Some(chances) = tag.get("drop_chances") {
            let (Tag::Compound(chances), Some(Tag::Compound(slots))) =
                (chances, tag.get("equipment"))
            else {
                return Err(invalid("invalid piglin drop chances"));
            };
            for (name, chance) in chances.iter() {
                let Some(slot) = SLOTS.iter().position(|&key| *name == key) else {
                    return Err(invalid("unknown piglin drop slot"));
                };
                if !matches!(self.kind, Kind::Piglin | Kind::ZombifiedPiglin)
                    || *chance != Tag::Float(2f32.to_bits())
                {
                    return Err(invalid("unsupported piglin drop chance"));
                }
                let stack = item(
                    slots
                        .get(SLOTS[slot])
                        .ok_or_else(|| invalid("missing preserved item"))?,
                )?;
                self.gear.preserve(slot);
                self.plugin_equipment.get_or_insert_with(Default::default)[slot] =
                    Some(Some(stack));
            }
        }
        if let Some(Tag::Compound(slots)) = tag.get("equipment") {
            n.weapon = slots.get("mainhand").map(item).transpose()?;
            n.offhand = slots.get("offhand").map(item).transpose()?;
            if n.weapon.as_ref().is_some_and(|it| {
                it.count != 1
                    || !self.gear.preserved(0)
                        && !(self.kind == Kind::ZombifiedPiglin
                            && matches!(
                                it.id.as_str(),
                                "minecraft:iron_spear" | "minecraft:warped_fungus_on_a_stick"
                            ))
                        && !matches!(
                            it.id.as_str(),
                            "minecraft:golden_sword"
                                | "minecraft:golden_axe"
                                | "minecraft:golden_spear"
                                | "minecraft:crossbow"
                        )
            }) {
                return Err(invalid("invalid piglin weapon"));
            }
            for (slot, key) in ["feet", "legs", "chest", "head"].into_iter().enumerate() {
                if slots.get(key).is_some() && !self.gear.preserved(slot + 2) {
                    self.gear.wear_gold(slot);
                }
            }
        }
        if tag.get("equipment") != self.equipment().as_ref() {
            return Err(invalid("unsupported piglin equipment"));
        }
        Ok(())
    }
}
