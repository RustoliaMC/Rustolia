//! Paper saves totalEntityAge separately. Entity.tickCount starts over on
//! load, so a reloaded spawner waits for the entire saved delay.
use super::*;
use crate::auxiliary::EntityRecord;
use crate::nbt::{Compound, Tag};

impl Spawner {
    pub(in crate::play::world::mobs) fn record(&self) -> io::Result<Compound> {
        if self.uuid[6] >> 4 != 4
            || self.uuid[8] >> 6 != 2
            || self.pose.grounded
            || self.pose.motion != [0.; 3]
            || self.age < 0
            || !(60..=120).contains(&self.delay)
            || self.item.count != 1
            || !matches!(
                self.item.id.as_str(),
                "minecraft:arrow"
                    | "minecraft:fire_charge"
                    | "minecraft:wind_charge"
                    | "minecraft:lingering_potion"
            )
        {
            return Err(invalid("invalid ominous item spawner"));
        }
        let mut tag = EntityRecord::create(TYPE, self.uuid, self.pose)?;
        tag.insert("item", self.item.compound(None));
        tag.insert("spawn_item_after_ticks", Tag::Long(i64::from(self.delay)));
        tag.insert("Spigot.ticksLived", Tag::Int(self.age));
        Ok(tag)
    }

    pub(in crate::play::world::mobs) fn write_all(
        root: &mut Compound,
        mut spawners: Vec<Self>,
    ) -> io::Result<()> {
        if !spawners.is_empty() {
            spawners.sort_unstable_by_key(|s| s.uuid);
            let rows = spawners
                .iter()
                .map(|s| s.record().map(Tag::Compound))
                .collect::<io::Result<_>>()?;
            root.insert("OminousItemSpawners", Tag::List(rows));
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
            return Err(invalid("invalid ominous item spawners"));
        };
        let mut spawners = Vec::new();
        for row in rows {
            let Tag::Compound(fields) = row else {
                return Err(invalid("invalid ominous item spawner record"));
            };
            let common = EntityRecord::read(fields)?;
            let (Some(Tag::Compound(item)), Some(&Tag::Long(delay))) =
                (fields.get("item"), fields.get("spawn_item_after_ticks"))
            else {
                return Err(invalid("missing ominous item or delay"));
            };
            let spawner = Self {
                id: allocate()?,
                uuid: common.uuid,
                pose: common.pose,
                item: Item::parse(item)?,
                age: common.ticks_lived,
                ticks: 0,
                delay: i32::try_from(delay).map_err(|_| invalid("invalid ominous item delay"))?,
            };
            if !uuids.insert(spawner.uuid) || &spawner.record()? != fields {
                return Err(invalid("duplicate or noncanonical ominous item spawner"));
            }
            spawners.push(spawner);
        }
        Ok(spawners)
    }
}

impl Simulation {
    pub(in crate::play::world::mobs) fn restore_ominous(
        &mut self,
        spawners: Vec<Spawner>,
    ) -> io::Result<()> {
        for spawner in &spawners {
            let item = &spawner.item;
            if !self.supports_ominous(item)
                || self.registry.id("minecraft:entity_type", TYPE).is_none()
                || !self
                    .dimension
                    .build_range()
                    .contains(&(spawner.pose.pos[1].floor() as i32))
            {
                return Err(invalid("unsupported saved ominous item spawner"));
            }
            crate::menu::metadata(&self.registry, item)?;
        }
        let index = self.ominous.get_mut().unwrap();
        for entity in spawners {
            index.insert(entity.id, entity.pose.chunk(), entity);
        }
        Ok(())
    }
}

impl Spawner {
    pub(in crate::play::world::mobs) fn validate_java(&self, sim: &Simulation) -> io::Result<()> {
        if !sim.supports_ominous(&self.item) {
            return Err(invalid("unsupported Java ominous item"));
        }
        Ok(())
    }
}
