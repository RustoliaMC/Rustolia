//! PrimedTnt.addAdditionalSaveData in the native resident checkpoint.
//! Cross-restart references use a UUID. Runtime IDs are reallocated.
use super::*;
use crate::auxiliary::EntityRecord;
use crate::nbt::{Compound, Tag};

impl Primed {
    pub(in crate::play::world::mobs) fn save(&self) -> io::Result<Compound> {
        if self.id <= 0
            || self.uuid[6] >> 4 != 4
            || self.uuid[8] >> 6 != 2
            || !(1..=i32::from(i16::MAX)).contains(&self.fuse)
            || self.ticks < 0
            || !(0.0..=16.0).contains(&self.radius)
            || self.owner == Some(self.uuid)
        {
            return Err(invalid("invalid primed TNT record"));
        }
        let mut data = EntityRecord::create(ID, self.uuid, self.pose)?;
        data.insert("Spigot.ticksLived", Tag::Int(self.ticks));
        if self.portal_cooldown != 0 {
            data.insert("PortalCooldown", Tag::Int(self.portal_cooldown));
        }
        data.insert("fuse", Tag::Short(self.fuse as i16));
        data.insert("block_state", Tag::String(ID.into()));
        if self.radius != POWER {
            data.insert("explosion_power", Tag::Float(self.radius.to_bits()));
        }
        if let Some(owner) = self.owner {
            data.insert(
                "owner",
                Tag::IntArray(
                    owner
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .copied()
                        .map(i32::from_be_bytes)
                        .collect(),
                ),
            );
        }
        Ok(data)
    }

    pub(in crate::play::world::mobs) fn read_all(
        tag: Option<&Tag>,
        uuids: &mut HashSet<[u8; 16]>,
        allocate: &mut impl FnMut() -> io::Result<i32>,
    ) -> io::Result<Vec<Self>> {
        let Some(tag) = tag else {
            return Ok(Vec::new());
        };
        let Tag::List(rows) = tag else {
            return Err(invalid("invalid primed TNT list"));
        };
        let mut loaded = Vec::with_capacity(rows.len());
        for row in rows {
            let Tag::Compound(data) = row else {
                return Err(invalid("invalid primed TNT entry"));
            };
            let common = EntityRecord::read(data)?;
            let Some(&Tag::Short(fuse)) = data.get("fuse") else {
                return Err(invalid("missing TNT fuse"));
            };
            let owner = match data.get("owner") {
                None => None,
                Some(Tag::IntArray(parts)) if parts.len() == 4 => {
                    Some(std::array::from_fn(|i| parts[i / 4].to_be_bytes()[i % 4]))
                }
                _ => return Err(invalid("invalid TNT owner")),
            };
            let radius = match data.get("explosion_power") {
                None => POWER,
                Some(&Tag::Float(bits)) => f32::from_bits(bits),
                _ => return Err(invalid("invalid TNT power")),
            };
            // usedPortal is a transient postChangeDimension flag.
            let mut t = Self {
                id: allocate()?,
                uuid: common.uuid,
                pose: common.pose,
                owner,
                fuse: i32::from(fuse),
                radius,
                ticks: common.ticks_lived,
                portal_cooldown: common.state.portal_cooldown,
                used_portal: false,
                precise: false,
            };
            if !uuids.insert(t.uuid) || &t.save()? != data {
                return Err(invalid("duplicate or noncanonical primed TNT"));
            }
            t.pose.motion = t.pose.loaded_motion();
            loaded.push(t);
        }
        Ok(loaded)
    }

    pub(in crate::play::world::mobs) fn write_all(
        root: &mut Compound,
        mut entries: Vec<Self>,
    ) -> io::Result<()> {
        if entries.is_empty() {
            return Ok(());
        }
        entries.sort_unstable_by_key(|t| t.id);
        let rows = entries
            .iter()
            .map(|t| t.save().map(Tag::Compound))
            .collect::<io::Result<_>>()?;
        root.insert("PrimedTnt", Tag::List(rows));
        Ok(())
    }
}
