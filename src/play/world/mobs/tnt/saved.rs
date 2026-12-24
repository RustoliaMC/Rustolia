//! PrimedTnt.addAdditionalSaveData in the native resident checkpoint.
//! Cross-restart references use a UUID. Runtime IDs are reallocated.
use super::*;
use crate::auxiliary::EntityRecord;
use crate::nbt::{Compound, Tag};

// Portal and tick snapshots copy Primed by value. Keep the uncommon
// override inline and store the portable palette tag, never a wire ID.
#[derive(Clone, Copy)]
pub(in crate::play::world::mobs) struct Block {
    bytes: [u8; 256],
    len: u16,
    pub(super) wire_id: Option<u32>,
}

impl Block {
    pub(in crate::play::world::mobs) fn encode(tag: Tag) -> io::Result<Option<Self>> {
        if tag == Tag::String(ID.into()) {
            return Ok(None);
        }
        match &tag {
            Tag::Compound(fields) => {
                BlockState::from_nbt(fields.clone()).map_err(io::Error::other)?;
            }
            Tag::String(_) => {}
            _ => return Err(invalid("invalid TNT block state")),
        }
        let data = crate::nbt::write_network(&tag).map_err(io::Error::other)?;
        let mut bytes = [0; 256];
        bytes
            .get_mut(..data.len())
            .ok_or_else(|| invalid("oversized TNT block state"))?
            .copy_from_slice(&data);
        Ok(Some(Self {
            bytes,
            len: data.len() as u16,
            wire_id: None,
        }))
    }

    fn tag(&self) -> io::Result<Tag> {
        crate::nbt::read_network(
            &self.bytes[..usize::from(self.len)],
            crate::nbt::Limits::default(),
        )
        .map_err(io::Error::other)
    }

    pub(super) fn resolve(&self, registry: &RegistrySnapshot) -> Option<u32> {
        displays::block_state(&self.tag().ok()?, registry)
            .ok()
            .map(|(_, id)| id)
    }
}

impl Primed {
    pub(in crate::play::world::mobs) fn save(&self) -> io::Result<Compound> {
        if self.id <= 0
            || self.uuid[6] >> 4 != 4
            || self.uuid[8] >> 6 != 2
            || !(1..=i32::from(i16::MAX)).contains(&self.fuse)
            || self.ticks < 0
            || !(0.0..=blast::MAX_TNT_POWER).contains(&self.radius)
            || self.owner == Some(self.uuid)
        {
            return Err(invalid("invalid primed TNT record"));
        }
        let mut data = EntityRecord::create(ID, self.uuid, self.pose)?;
        if self.no_gravity {
            data.insert("NoGravity", Tag::Byte(1));
        }
        data.insert("Spigot.ticksLived", Tag::Int(self.ticks));
        if self.portal_cooldown != 0 {
            data.insert("PortalCooldown", Tag::Int(self.portal_cooldown));
        }
        data.insert("fuse", Tag::Short(self.fuse as i16));
        data.insert(
            "block_state",
            self.block
                .as_ref()
                .map(Block::tag)
                .transpose()?
                .unwrap_or_else(|| Tag::String(ID.into())),
        );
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
                block: Block::encode(
                    data.get("block_state")
                        .cloned()
                        .ok_or_else(|| invalid("missing TNT block state"))?,
                )?,
                owner,
                fuse: i32::from(fuse),
                radius,
                ticks: common.ticks_lived,
                portal_cooldown: common.state.portal_cooldown,
                used_portal: false,
                precise: false,
                no_gravity: common.state.no_gravity,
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
