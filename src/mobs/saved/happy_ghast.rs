use super::*;
use crate::mobs::Horse;
use crate::player_data::Item;

fn body(value: Tag) -> Tag {
    Tag::Compound([("body", value)].into_iter().collect())
}

impl Mob {
    pub(super) fn load_happy_ghast(&mut self, tag: &Compound) -> io::Result<()> {
        let flight = &mut self.brain.ghast;
        flight.still = match tag.get("still_timeout") {
            None => 0,
            Some(Tag::Int(value @ 0..)) => *value,
            _ => return Err(invalid("invalid happy ghast timeout")),
        };
        flight.home = match (tag.get("home_pos"), tag.get("home_radius")) {
            (None, None) => None,
            (Some(Tag::IntArray(pos)), Some(Tag::Int(radius @ (32 | 64)))) if pos.len() == 3 => {
                Some(([pos[0], pos[1], pos[2]], *radius))
            }
            _ => return Err(invalid("invalid happy ghast home")),
        };
        self.horse.armor_drop = match tag.get("drop_chances") {
            None => false,
            Some(value) if *value == body(Tag::Float(2f32.to_bits())) => true,
            _ => return Err(invalid("unsupported harness drop chance")),
        };
        if let Some(gear) = tag.get("equipment") {
            let Tag::Compound(fields) = gear else {
                return Err(invalid("invalid harness equipment"));
            };
            let Some(Tag::Compound(stack)) = fields.get("body") else {
                return Err(invalid("missing harness"));
            };
            let item = Item::parse(stack)?;
            if self.baby()
                || !Horse::harness(&item)
                || item.count != 1
                || body(item.compound(None)) != *gear
            {
                return Err(invalid("unsupported happy ghast equipment"));
            }
            self.horse.armor = Some(item);
        }
        Ok(())
    }

    pub(super) fn save_happy_ghast(&self, tag: &mut Compound) {
        tag.insert("still_timeout", Tag::Int(self.brain.ghast.still));
        if let Some((pos, radius)) = self.brain.ghast.home {
            tag.insert("home_pos", Tag::IntArray(pos.to_vec()));
            tag.insert("home_radius", Tag::Int(radius));
        }
        if self.horse.armor_drop {
            tag.insert("drop_chances", body(Tag::Float(2f32.to_bits())));
        }
        if let Some(item) = &self.horse.armor {
            tag.insert("equipment", body(item.compound(None)));
        }
    }
}
