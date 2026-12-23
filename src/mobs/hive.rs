//! BeehiveBlockEntity.Occupant stores the entity without its identity,
//! location, navigation data or equipment. Generated bees have just an ID.
use super::*;
use crate::chunk::Occupant;
use crate::nbt::Tag;

const IGNORED: &[&str] = &[
    "Air",
    "drop_chances",
    "equipment",
    "Brain",
    "CanPickUpLoot",
    "DeathTime",
    "fall_distance",
    "FallFlying",
    "Fire",
    "HurtTime",
    "LeftHanded",
    "Motion",
    "NoGravity",
    "OnGround",
    "PortalCooldown",
    "Pos",
    "Rotation",
    "sleeping_pos",
    "CannotEnterHiveTicks",
    "TicksSincePollination",
    "CropsGrownSincePollination",
    "hive_pos",
    "Passengers",
    "leash",
    "UUID",
];

impl Occupant {
    pub(crate) fn capture(bee: &Mob) -> Self {
        let mut entity = bee.save();
        for key in IGNORED {
            entity.remove(key);
        }
        Self {
            entity,
            ticks: 0,
            minimum: if bee.bee.nectar { 2400 } else { 600 },
        }
    }

    fn restore(&self, seed: &Mob) -> io::Result<Mob> {
        let mut full = seed.save();
        for (key, value) in self.entity.iter() {
            if IGNORED.iter().any(|k| *key == *k) {
                return Err(invalid("transient field in hive occupant"));
            }
            full.insert(key.clone(), value.clone());
        }
        Mob::load(seed.id, &full)
    }

    pub(crate) fn supported(&self) -> bool {
        if self.ticks < 0
            || !matches!(self.entity.get("id"),Some(Tag::String(id)) if *id=="minecraft:bee")
        {
            return false;
        }
        let nectar = matches!(self.entity.get("HasNectar"), Some(Tag::Byte(1)));
        if self.minimum != if nectar { 2400 } else { 600 } {
            return false;
        }
        if self.entity.len() == 1 {
            return true;
        }
        // Use the resident loader as the boundary for item/creative data.
        // No client UUID, world access or entity allocation is required.
        let mut uuid = [0; 16];
        uuid[6] = 64;
        uuid[8] = 128;
        let seed = Mob::with_uuid(1, uuid, Kind::Bee, Default::default(), false);
        self.restore(&seed).is_ok_and(|mob| {
            let entity = Self::capture(&mob).entity;
            self.entity
                .iter()
                .all(|(key, value)| entity.get(&key.to_string_lossy()) == Some(value))
        })
    }

    pub(crate) fn release(&self, seed: Mob, hive: [i32; 3]) -> io::Result<Mob> {
        let mut mob = if self.entity.len() == 1 {
            seed
        } else {
            self.restore(&seed)?
        };
        mob.bee.hive = Some(hive);
        if !mob.age_locked {
            if mob.age < 0 {
                mob.age = mob.age.saturating_add(self.ticks).min(0);
            } else {
                mob.age = (mob.age - self.ticks).max(0);
            }
        }
        mob.in_love = mob.in_love.wrapping_sub(self.ticks).max(0);
        Ok(mob)
    }
}

// The registered BEE_ATTRACTIVE block tag and BEE_FOOD item tag contain
// the same identifiers in this version. Neither is the whole FLOWERS tag.
pub(crate) fn bee_flower(id: &str) -> bool {
    matches!(
        id.strip_prefix("minecraft:").unwrap_or(id),
        "dandelion"
            | "open_eyeblossom"
            | "poppy"
            | "blue_orchid"
            | "allium"
            | "azure_bluet"
            | "red_tulip"
            | "orange_tulip"
            | "white_tulip"
            | "pink_tulip"
            | "oxeye_daisy"
            | "cornflower"
            | "lily_of_the_valley"
            | "wither_rose"
            | "torchflower"
            | "sunflower"
            | "lilac"
            | "peony"
            | "rose_bush"
            | "pitcher_plant"
            | "flowering_azalea_leaves"
            | "flowering_azalea"
            | "mangrove_propagule"
            | "cherry_leaves"
            | "pink_petals"
            | "wildflowers"
            | "chorus_flower"
            | "spore_blossom"
            | "cactus_flower"
    )
}
