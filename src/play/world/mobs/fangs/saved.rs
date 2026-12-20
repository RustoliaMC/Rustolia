//! Only Warmup and Owner are specific to EvokerFangs. Reloading resets
//! the animation lifetime, while a completed hit stays past warmup -8.
use super::*;
use crate::auxiliary::EntityRecord;
use crate::nbt::{Compound, Tag};

impl Fang {
    fn record(&self) -> io::Result<Compound> {
        if self.uuid[6] >> 4 != 4
            || self.uuid[8] >> 6 != 2
            || self.owner == self.uuid
            || self.owner == [0; 16]
            || self.pose.grounded
            || self.pose.motion != [0.; 3]
            || self.pose.rotation[1] != 0.
            || self.age < 0
            || !matches!(self.warmup.checked_add(self.age), Some(0..=15))
        {
            return Err(invalid("invalid evoker fangs"));
        }
        let mut fields = EntityRecord::create(TYPE, self.uuid, self.pose)?;
        fields.insert("Warmup", Tag::Int(self.warmup));
        let owner = self
            .owner
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(i32::from_be_bytes)
            .collect();
        fields.insert("Owner", Tag::IntArray(owner));
        fields.insert("Spigot.ticksLived", Tag::Int(self.age));
        Ok(fields)
    }

    pub(in crate::play::world::mobs) fn write_all(
        root: &mut Compound,
        fangs: Vec<Self>,
    ) -> io::Result<()> {
        if !fangs.is_empty() {
            // Preserve cast order for simultaneous strikes.
            let rows = fangs
                .iter()
                .map(|f| f.record().map(Tag::Compound))
                .collect::<io::Result<_>>()?;
            root.insert("EvokerFangs", Tag::List(rows));
        }
        Ok(())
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
            return Err(invalid("invalid evoker fangs list"));
        };
        let mut fangs = Vec::new();
        for row in rows {
            let Tag::Compound(fields) = row else {
                return Err(invalid("invalid evoker fangs record"));
            };
            let common = EntityRecord::read(fields)?;
            let (Some(Tag::IntArray(parts)), Some(&Tag::Int(warmup))) =
                (fields.get("Owner"), fields.get("Warmup"))
            else {
                return Err(invalid("missing evoker fangs owner or warmup"));
            };
            if parts.len() != 4 {
                return Err(invalid("invalid evoker fangs owner"));
            }
            let fang = Self {
                id: allocate()?,
                uuid: common.uuid,
                pose: common.pose,
                owner: std::array::from_fn(|i| parts[i / 4].to_be_bytes()[i % 4]),
                warmup,
                age: common.ticks_lived,
                life: LIFE,
            };
            if !uuids.insert(fang.uuid) || &fang.record()? != fields {
                return Err(invalid("duplicate or noncanonical evoker fangs"));
            }
            fangs.push(fang);
        }
        Ok(fangs)
    }
}

impl Simulation {
    pub(in crate::play::world::mobs) fn restore_fangs(
        &mut self,
        fangs: Vec<Fang>,
    ) -> io::Result<()> {
        let bounds = self.dimension.build_range();
        if !fangs.is_empty()
            && (self.registry.id("minecraft:entity_type", TYPE).is_none()
                || fangs.iter().any(|f| {
                    !(bounds.start + 1..=bounds.end).contains(&(f.pose.pos[1].floor() as i32))
                }))
        {
            return Err(invalid("unsupported saved evoker fangs"));
        }
        let index = self.fangs.get_mut().unwrap();
        for entity in fangs {
            index.insert(entity.id, entity.pose.chunk(), entity);
        }
        Ok(())
    }
}
