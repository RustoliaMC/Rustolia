//! Goat-specific persistent memories and transient movement targets.
use crate::nbt::{Compound, Tag};
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::random::{LegacyRandomSource, RandomSource};
use std::io;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Ram {
    pub target: i32,
    pub cell: [i32; 3],
    pub start: [i32; 3],
    pub age: u16,
    pub lowered: u8,
}

#[derive(Clone, Debug)]
pub(crate) struct Goat {
    pub screaming: bool,
    pub horns: [bool; 2],
    pub jump_cooldown: i32,
    pub ram_cooldown: i32,
    pub airborne: bool,
    pub launch: Option<([f64; 3], [f64; 3], u8)>,
    pub ram: Option<Ram>,
    pub impulse: f64,
}

impl Default for Goat {
    fn default() -> Self {
        Self {
            screaming: false,
            horns: [true; 2],
            jump_cooldown: 0,
            ram_cooldown: 0,
            airborne: false,
            launch: None,
            ram: None,
            impulse: 0.,
        }
    }
}

impl Goat {
    pub(crate) fn initialize(&mut self, random: &mut impl RandomSource) {
        // GoatAi.initMemories runs before screaming is assigned.
        self.jump_cooldown = random.next_int_inclusive(600, 1200);
        self.ram_cooldown = random.next_int_inclusive(600, 6000);
    }

    pub(crate) fn charging(&self) -> bool {
        self.ram.is_some_and(|r| r.lowered >= 20)
    }

    pub(crate) fn lower_head(&self) -> bool {
        self.ram.is_some_and(|r| r.lowered > 0)
    }

    pub(crate) fn drop_horn(
        &mut self,
        uuid: [u8; 16],
        random: &mut impl RandomSource,
    ) -> io::Result<Option<Item>> {
        let side = match self.horns {
            [false, false] => return Ok(None),
            [false, true] => 1,
            [true, false] => 0,
            [true, true] => usize::from(!random.next_boolean()),
        };
        // createHorn uses UUID.hashCode(), giving the same instrument on both sides.
        let seed = uuid
            .as_chunks::<4>()
            .0
            .iter()
            .fold(0i32, |h, bytes| h ^ i32::from_be_bytes(*bytes));
        let offset = if self.screaming { 4 } else { 0 };
        let roll = LegacyRandomSource::new(i64::from(seed)).next_bounded(4) as usize;
        let mut item = Item::new(Item::HORN, 1)?;
        item.set_instrument(Item::HORNS[offset + roll])?;
        self.horns[side] = false;
        Ok(Some(item))
    }

    fn memories(&self) -> Tag {
        let mut data = Compound::new();
        for (key, ticks) in [
            ("minecraft:long_jump_cooling_down", self.jump_cooldown),
            ("minecraft:ram_cooldown_ticks", self.ram_cooldown),
        ] {
            if ticks > 0 {
                data.insert(
                    key,
                    Tag::Compound([("value", Tag::Int(ticks))].into_iter().collect()),
                );
            }
        }
        Tag::Compound([("memories", Tag::Compound(data))].into_iter().collect())
    }

    pub(super) fn save(&self, fields: &mut Compound) {
        fields.insert("IsScreamingGoat", Tag::Byte(self.screaming.into()));
        fields.insert("HasLeftHorn", Tag::Byte(self.horns[0].into()));
        fields.insert("HasRightHorn", Tag::Byte(self.horns[1].into()));
        fields.insert("Brain", self.memories());
    }

    pub(super) fn load(&mut self, fields: &Compound) -> io::Result<()> {
        let flag = |key: &str, default| match fields.get(key) {
            Some(Tag::Byte(0)) => Ok(false),
            Some(Tag::Byte(1)) => Ok(true),
            None => Ok(default),
            _ => Err(invalid("invalid goat flag")),
        };
        self.screaming = flag("IsScreamingGoat", false)?;
        self.horns = [flag("HasLeftHorn", true)?, flag("HasRightHorn", true)?];
        if let Some(brain) = fields.get("Brain") {
            let Tag::Compound(data) = brain else {
                return Err(invalid("invalid goat brain"));
            };
            let Some(Tag::Compound(map)) = data.get("memories") else {
                return Err(invalid("invalid goat memories"));
            };
            for (key, ticks) in [
                ("minecraft:long_jump_cooling_down", &mut self.jump_cooldown),
                ("minecraft:ram_cooldown_ticks", &mut self.ram_cooldown),
            ] {
                if let Some(Tag::Compound(memory)) = map.get(key) {
                    let Some(&Tag::Int(value @ 1..)) = memory.get("value") else {
                        return Err(invalid("invalid goat cooldown"));
                    };
                    *ticks = value;
                }
            }
            if !super::saved::matches_brain(
                brain,
                &self.memories(),
                &[
                    "minecraft:long_jump_cooling_down",
                    "minecraft:ram_cooldown_ticks",
                ],
            ) {
                return Err(invalid("unsupported goat memories"));
            }
        }
        Ok(())
    }
}
