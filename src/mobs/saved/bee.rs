//! Bee.addAdditionalSaveData(saveAll=true). Pollen progress, the sting
//! death countdown and flight controls are transient in the Java entity.
use super::*;

pub(super) const KEYS: &[&str] = &[
    "hive_pos",
    "flower_pos",
    "HasNectar",
    "HasStung",
    "TicksSincePollination",
    "CannotEnterHiveTicks",
    "CropsGrownSincePollination",
];

fn point(tag: &Compound, key: &str) -> io::Result<Option<[i32; 3]>> {
    match tag.get(key) {
        None => Ok(None),
        Some(Tag::IntArray(v))
            if v.len() == 3 && v.iter().all(|n| n.unsigned_abs() <= 30_000_000) =>
        {
            Ok(Some([v[0], v[1], v[2]]))
        }
        _ => Err(invalid("invalid bee block position")),
    }
}

impl Mob {
    pub(super) fn save_bee(&self, tag: &mut Compound) {
        let bee = &self.bee;
        for (key, value) in [("hive_pos", bee.hive), ("flower_pos", bee.flower)] {
            if let Some(pos) = value {
                tag.insert(key, Tag::IntArray(pos.to_vec()));
            }
        }
        tag.insert("HasNectar", Tag::Byte(bee.nectar.into()));
        tag.insert("HasStung", Tag::Byte(bee.stung.into()));
        tag.insert("TicksSincePollination", Tag::Int(bee.ticks_without_nectar));
        tag.insert("CannotEnterHiveTicks", Tag::Int(bee.cannot_enter));
        tag.insert("CropsGrownSincePollination", Tag::Int(bee.crops));
        tag.insert("anger_end_time", Tag::Long(bee.anger_end));
        if let Some(target) = bee.angry_at {
            tag.insert("angry_at", player_tag(target));
        }
    }

    pub(super) fn load_bee(&mut self, tag: &Compound) -> io::Result<()> {
        let flag = |key| match tag.get(key) {
            Some(&Tag::Byte(v @ (0 | 1))) => Ok(v != 0),
            _ => Err(invalid("invalid bee flag")),
        };
        let ticks = |key| match tag.get(key) {
            Some(&Tag::Int(v)) => Ok(v),
            _ => Err(invalid("invalid bee counter")),
        };
        let bee = &mut self.bee;
        bee.hive = point(tag, "hive_pos")?;
        bee.flower = point(tag, "flower_pos")?;
        bee.nectar = flag("HasNectar")?;
        bee.stung = flag("HasStung")?;
        bee.ticks_without_nectar = ticks("TicksSincePollination")?;
        bee.cannot_enter = ticks("CannotEnterHiveTicks")?;
        bee.crops = ticks("CropsGrownSincePollination")?;
        Ok(())
    }
}
