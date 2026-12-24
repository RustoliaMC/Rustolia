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
            || !(1..=99).contains(&self.item.count)
        {
            return Err(invalid("invalid ominous item spawner"));
        }
        let mut tag = EntityRecord::create(TYPE, self.uuid, self.pose)?;
        tag.insert("item", self.item.compound(None));
        tag.insert("spawn_item_after_ticks", Tag::Long(self.delay));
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
            let Some(Tag::Compound(item)) = fields.get("item") else {
                return Err(invalid("missing ominous item"));
            };
            let delay = match fields.get("spawn_item_after_ticks") {
                None => 0,
                Some(&Tag::Long(delay)) => delay,
                _ => return Err(invalid("invalid ominous item delay")),
            };
            let spawner = Self {
                id: allocate()?,
                uuid: common.uuid,
                pose: common.pose,
                item: Item::parse(item)?,
                age: common.ticks_lived,
                ticks: 0,
                delay,
            };
            let mut canonical = spawner.record()?;
            if fields.get("spawn_item_after_ticks").is_none() {
                canonical.remove("spawn_item_after_ticks");
            }
            if !uuids.insert(spawner.uuid) || &canonical != fields {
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
            if self.registry.id("minecraft:entity_type", TYPE).is_none()
                || !self
                    .dimension
                    .build_range()
                    .contains(&(spawner.pose.pos[1].floor() as i32))
            {
                return Err(invalid("unsupported saved ominous item spawner"));
            }
            spawner.validate_java(self)?;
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
        crate::drops::stack_limit(&self.item, &sim.registry)?;
        Ok(())
    }
}

#[test]
fn ominous_spawner_delay_roundtrips_signed_longs() -> io::Result<()> {
    let mut uuid = [0; 16];
    uuid[6] = 0x40;
    uuid[8] = 0x80;
    for delay in [i64::MIN, 0, 30, 200, i64::MAX] {
        let spawner = Spawner {
            id: 1,
            uuid,
            pose: Default::default(),
            item: Item::new("arrow", 1)?,
            age: 0,
            ticks: 0,
            delay,
        };
        let mut record = spawner.record()?;
        if delay == 0 {
            record.remove("spawn_item_after_ticks");
        }
        let row = Tag::List(vec![Tag::Compound(record)]);
        let restored = Spawner::read_all(Some(&row), &mut HashSet::new(), &mut || Ok(2))?;
        assert_eq!(restored[0].delay, delay);
    }
    Ok(())
}
