use super::*;
use crate::mobs::Panda;

impl Mob {
    pub(super) fn load_wild(&mut self, tag: &Compound) -> io::Result<()> {
        if let Some(fox) = &mut self.fox {
            fox.snow = match tag.get("Type") {
                Some(Tag::String(n)) if *n == "snow" => true,
                Some(Tag::String(n)) if *n == "red" => false,
                None => false,
                _ => return Err(invalid("invalid fox coat")),
            };
            if let Some(value) = tag.get("Trusted") {
                let Tag::List(list) = value else {
                    return Err(invalid("invalid fox trusted list"));
                };
                if list.len() > 2 {
                    return Err(invalid("too many fox trustees"));
                }
                for (slot, tag) in fox.trusted.iter_mut().zip(list) {
                    let Tag::IntArray(parts) = tag else {
                        return Err(invalid("invalid fox trustee"));
                    };
                    *slot = Some(player_uuid(parts, self.uuid)?);
                }
            }
            for (key, bit) in [("Sleeping", 32), ("Sitting", 1), ("Crouching", 4)] {
                match tag.get(key) {
                    Some(Tag::Byte(1)) => fox.flags |= bit,
                    None | Some(Tag::Byte(0)) => {}
                    _ => return Err(invalid("invalid fox pose")),
                }
            }
        }
        if let Some(panda) = &mut self.panda {
            for (gene, key) in panda.genes.iter_mut().zip(["MainGene", "HiddenGene"]) {
                if let Some(tag) = tag.get(key) {
                    let Tag::String(s) = tag else {
                        return Err(invalid("invalid panda allele"));
                    };
                    *gene = Panda::GENES
                        .iter()
                        .position(|g| *s == *g)
                        .ok_or_else(|| invalid("unknown panda allele"))?
                        as u8;
                }
            }
        }
        if let Some(equipment) = tag.get("equipment") {
            let Tag::Compound(slots) = equipment else {
                return Err(invalid("invalid mouth equipment"));
            };
            let Some(Tag::Compound(raw)) = slots.get("mainhand") else {
                return Err(invalid("unsupported animal equipment"));
            };
            let item = crate::player_data::Item::parse(raw)?;
            if item.count == 0
                || self.kind == Kind::Fox && item.count != 1
                || hand_equipment(&item) != *equipment
            {
                return Err(invalid("invalid animal mouth stack"));
            }
            self.mouth = Some(Box::new(item));
        }
        if let Some(chances) = tag.get("drop_chances") {
            if (self.kind != Kind::Dolphin && self.mouth.is_none()) || *chances != mouth_drop() {
                return Err(invalid("unsupported mouth equipment drop chance"));
            }
            self.mouth_drop = true;
        }
        Ok(())
    }
    pub(super) fn save_wild(&self, tag: &mut Compound) {
        if let Some(fox) = &self.fox {
            tag.insert(
                "Type",
                Tag::String((if fox.snow { "snow" } else { "red" }).into()),
            );
            tag.insert(
                "Trusted",
                Tag::List(fox.trusted.into_iter().flatten().map(player_tag).collect()),
            );
            for (key, bit) in [("Sleeping", 32), ("Sitting", 1), ("Crouching", 4)] {
                tag.insert(key, Tag::Byte((fox.flags & bit != 0).into()));
            }
        }
        if let Some(panda) = &self.panda {
            for (gene, key) in panda.genes.into_iter().zip(["MainGene", "HiddenGene"]) {
                tag.insert(key, Tag::String(Panda::GENES[gene as usize].into()));
            }
        }
        if let Some(item) = &self.mouth {
            tag.insert("equipment", hand_equipment(item));
        }
        if self.mouth_drop && (self.mouth.is_some() || self.kind == Kind::Dolphin) {
            tag.insert("drop_chances", mouth_drop());
        }
    }
}
fn mouth_drop() -> Tag {
    Tag::Compound(
        [("mainhand", Tag::Float(2f32.to_bits()))]
            .into_iter()
            .collect(),
    )
}
