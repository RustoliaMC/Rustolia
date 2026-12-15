use super::{PlayerData, Tag, child, child_mut, integer, invalid};
use crate::experience::Experience;
use std::io;

impl PlayerData {
    pub fn experience(&self) -> io::Result<Experience> {
        let value = Experience {
            level: integer(&self.root, "XpLevel", 0)?,
            total: integer(&self.root, "XpTotal", 0)?,
            seed: integer(&self.root, "XpSeed", 0)?,
            score: integer(&self.root, "Score", 0)?,
            progress: match self.root.get("XpP") {
                Some(&Tag::Float(bits)) => f32::from_bits(bits),
                None => 0.,
                _ => return Err(invalid("invalid experience progress")),
            },
        };
        value.validate()?;
        Ok(value)
    }

    pub fn set_experience(&mut self, value: Experience) -> io::Result<()> {
        value.validate()?;
        for (name, n) in [
            ("XpLevel", value.level),
            ("XpTotal", value.total),
            ("XpSeed", value.seed),
            ("Score", value.score),
        ] {
            self.root.insert(name, Tag::Int(n));
        }
        self.root
            .insert("XpP", Tag::Float(value.progress.to_bits()));
        Ok(())
    }
}

/// CraftPlayer's pending ServerPlayer.reset inputs, separate from the
/// current level and progress. Bukkit plugin edits can be signed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RespawnExperience {
    pub keep_level: bool,
    pub new_level: i32,
    pub new_total_exp: i32,
    pub new_exp: i32,
}

impl PlayerData {
    pub fn respawn_experience(&self) -> io::Result<RespawnExperience> {
        let Some(fields) = child(&self.root, "bukkit")? else {
            return Ok(RespawnExperience::default());
        };
        // CraftPlayer.readExtraData uses NumericTag.intValue/byteValue.
        // This version's Mth.floor casts Math.floor to int.
        let read = |name: &str| match fields.get(name) {
            Some(&Tag::Long(n)) => Ok(n as i32),
            Some(&Tag::Float(bits)) => Ok(f32::from_bits(bits).floor() as i32),
            Some(&Tag::Double(bits)) => Ok(f64::from_bits(bits).floor() as i32),
            _ => integer(fields, name, 0),
        };
        Ok(RespawnExperience {
            keep_level: read("keepLevel")? as i8 != 0,
            new_level: read("newLevel")?,
            new_total_exp: read("newTotalExp")?,
            new_exp: read("newExp")?,
        })
    }

    /// Leave absent keys and the entire Bukkit compound alone on a no-op.
    /// Validate all four fields before replacing any of them.
    pub fn set_respawn_experience(&mut self, value: RespawnExperience) -> io::Result<()> {
        if self.respawn_experience()? == value {
            return Ok(());
        }
        let fields = child_mut(&mut self.root, "bukkit");
        fields.insert("newExp", Tag::Int(value.new_exp));
        fields.insert("newTotalExp", Tag::Int(value.new_total_exp));
        fields.insert("newLevel", Tag::Int(value.new_level));
        fields.insert("keepLevel", Tag::Byte(i8::from(value.keep_level)));
        Ok(())
    }
}
