//! PatrollingMonster persistence and the Pillager's ordinary crossbow.
//! Charged projectiles are an item component. Goal clocks restart on load.
use super::Mob;
use crate::nbt::{Compound, Tag};
use crate::player_data::Item;
use crate::protocol::invalid;
use std::io;

#[derive(Clone, Debug, Default)]
pub(crate) struct Pillager {
    pub leader: bool,
    pub patrolling: bool,
    pub target: Option<[i32; 3]>,
    pub damage: u16,
    pub loaded: bool,
    pub charging: u8,
    pub see_time: i32,
    pub delay: u8,
    pub redirect: u8,
    pub waypoint: Option<[f64; 3]>,
    pub cooldown: u8,
    pub pace: f64,
}

impl Pillager {
    pub(super) fn speed(&self) -> f64 {
        if self.pace > 0. { self.pace } else { 0.6 }
    }

    pub(super) fn crossbow(&self) -> Option<Item> {
        if self.damage >= 465 {
            return None;
        }
        let mut bow = Item::new("minecraft:crossbow", 1).ok()?;
        if self.damage != 0 {
            bow.set_damage(self.damage.into()).ok()?;
        }
        if self.loaded {
            bow.add_patrol_component(Item::CHARGED_ARROW).ok()?;
        }
        Some(bow)
    }

    pub(super) fn save(&self, tag: &mut Compound) {
        tag.insert("Patrolling", Tag::Byte(self.patrolling.into()));
        if let Some(target) = self.target {
            tag.insert("patrol_target", Tag::IntArray(target.to_vec()));
        }
        tag.insert("Inventory", Tag::List(Vec::new()));
    }
}

impl Mob {
    pub(crate) fn captain(&self) -> bool {
        self.brain.raid.map_or_else(
            || {
                self.pillager
                    .as_deref()
                    .map_or(self.brain.patrol_leader, |p| p.leader)
            },
            |r| r.leader,
        )
    }

    pub(super) fn captain_chances(&self) -> Option<Tag> {
        self.captain()
            .then(|| Tag::Compound([("head", Tag::Float(2f32.to_bits()))].into_iter().collect()))
    }

    pub(crate) fn crossbow_state(&self) -> Option<(u16, bool)> {
        self.pillager.as_deref().map(|p| (p.damage, p.loaded))
    }

    pub(crate) fn charging_crossbow(&self) -> bool {
        self.health > 0. && self.pillager.as_deref().is_some_and(|p| p.charging > 0)
    }

    pub(super) fn load_pillager(&mut self, tag: &Compound) -> io::Result<()> {
        let p = self
            .pillager
            .as_deref_mut()
            .ok_or_else(|| invalid("missing pillager"))?;
        p.leader = match tag.get("PatrolLeader") {
            Some(Tag::Byte(v @ (0 | 1))) => *v == 1,
            None => false,
            _ => return Err(invalid("invalid patrol leader")),
        };
        p.patrolling = match tag.get("Patrolling") {
            Some(Tag::Byte(v @ (0 | 1))) => *v == 1,
            None => false,
            _ => return Err(invalid("invalid patrol flag")),
        };
        p.target = match tag.get("patrol_target") {
            Some(Tag::IntArray(pos)) => Some(
                pos.as_slice()
                    .try_into()
                    .map_err(|_| invalid("invalid patrol target"))?,
            ),
            None => None,
            _ => return Err(invalid("invalid patrol target")),
        };
        if let Some(inventory) = tag.get("Inventory")
            && !matches!(inventory,Tag::List(items) if items.is_empty())
        {
            return Err(invalid("unsupported pillager inventory"));
        }
        p.damage = 465;
        if let Some(Tag::Compound(slots)) = tag.get("equipment")
            && let Some(Tag::Compound(bow)) = slots.get("mainhand")
        {
            let bow = Item::parse(bow)?;
            p.damage = u16::try_from(bow.damage()).map_err(|_| invalid("invalid crossbow wear"))?;
            p.loaded = bow.components().get(Item::CHARGED_ARROW).is_some();
        }
        if tag.get("equipment") != self.equipment().as_ref()
            || tag.get("drop_chances") != self.captain_chances().as_ref()
        {
            return Err(invalid("unsupported pillager equipment"));
        }
        Ok(())
    }
}
