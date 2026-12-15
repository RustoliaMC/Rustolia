//! Item defaults are Bees.EMPTY and BlockItemStateProperties(honey_level=0).
//! The flower position belongs only to the placed hive's block entity.
use super::*;
use crate::chunk::{Hive, Occupant};

impl Item {
    pub(crate) const BEES: &str = "minecraft:bees";
    pub(crate) const BLOCK_STATE: &str = "minecraft:block_state";

    pub(crate) fn statue_pose(&self) -> io::Result<&'static str> {
        use crate::chunk::statue::{POSE, POSES, named};
        if named(&self.id) {
            match self.components.get(Self::BLOCK_STATE) {
                None => return Ok(POSES[0]),
                Some(Tag::Compound(data)) if data.len() == 1 => {
                    if let Some(Tag::String(value)) = data.get(POSE)
                        && let Some(pose) = POSES.into_iter().find(|&p| *value == p)
                    {
                        return Ok(pose);
                    }
                }
                _ => {}
            }
        }
        Err(invalid("unsupported copper golem pose"))
    }

    pub(crate) fn set_statue_pose(&mut self, pose: &str) -> io::Result<()> {
        use crate::chunk::statue::{POSE, POSES, named};
        if !named(&self.id) || !POSES.contains(&pose) {
            return Err(invalid("invalid copper golem pose"));
        }
        let mut state = Compound::new();
        state.insert(POSE, Tag::String(pose.into()));
        self.components
            .insert(Self::BLOCK_STATE, Tag::Compound(state));
        Ok(())
    }

    pub(crate) fn is_hive(&self) -> bool {
        Hive::is_hive(&self.id)
    }

    pub(crate) fn hive(&self) -> io::Result<Hive> {
        if !self.is_hive() {
            return Err(invalid("not a hive item"));
        }
        let bees = match self.components.get(Self::BEES) {
            None => Vec::new(),
            Some(Tag::List(entries)) if entries.len() <= 3 => {
                let mut bees = Vec::with_capacity(entries.len());
                for tag in entries {
                    let bee = Occupant::from_nbt(tag)?;
                    if !bee.supported() {
                        return Err(invalid("unsupported bee occupant"));
                    }
                    bees.push(bee);
                }
                bees
            }
            _ => return Err(invalid("invalid hive occupants")),
        };
        Ok(Hive { bees, flower: None })
    }

    pub(crate) fn honey_level(&self) -> io::Result<u8> {
        if !self.is_hive() {
            return Err(invalid("not a hive item"));
        }
        match self.components.get(Self::BLOCK_STATE) {
            None => Ok(0),
            Some(Tag::Compound(fields)) if fields.len() == 1 => {
                if let Some(Tag::String(honey)) = fields.get("honey_level")
                    && let [n @ 48..=53] = honey.as_utf16()
                {
                    return Ok((*n - 48) as u8);
                }
                Err(invalid("invalid honey level"))
            }
            _ => Err(invalid("unsupported hive block properties")),
        }
    }

    pub(crate) fn set_hive(&mut self, hive: &Hive, honey: u8) -> io::Result<()> {
        if !self.is_hive()
            || honey > 5
            || hive.bees.len() > 3
            || hive.bees.iter().any(|bee| !bee.supported())
        {
            return Err(invalid("unsupported hive item"));
        }
        if hive.bees.is_empty() {
            self.components.remove(Self::BEES);
        } else {
            self.components.insert(
                Self::BEES,
                Tag::List(hive.bees.iter().map(Occupant::to_nbt).collect()),
            );
        }
        if honey == 0 {
            self.components.remove(Self::BLOCK_STATE);
        } else {
            let mut state = Compound::new();
            state.insert("honey_level", Tag::String(honey.to_string().into()));
            self.components
                .insert(Self::BLOCK_STATE, Tag::Compound(state));
        }
        Ok(())
    }

    pub(super) fn normalize_hive(&mut self) {
        if self.is_hive() {
            if matches!(self.components.get(Self::BEES), Some(Tag::List(entries)) if entries.is_empty())
            {
                self.components.remove(Self::BEES);
            }
            if self.components.get(Self::BLOCK_STATE).is_some()
                && matches!(self.honey_level(), Ok(0))
            {
                self.components.remove(Self::BLOCK_STATE);
            }
        }
    }
}
