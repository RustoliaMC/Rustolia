//! The vanilla entity saves Item and motion. On reload there is no target,
//! life starts at zero and surviveAfterDeath defaults to false.
use super::*;
use crate::auxiliary::EntityRecord;
use crate::nbt::{Compound, Tag};

const TYPE: &str = "minecraft:eye_of_ender";

impl Eye {
    fn record(&self) -> io::Result<Compound> {
        if self.item.id != "minecraft:ender_eye"
            || self.item.count != 1
            || self.uuid[6] >> 4 != 4
            || self.uuid[8] >> 6 != 2
            || self.pose.grounded
            || self.ticks < 0
        {
            return Err(invalid("invalid eye of ender"));
        }
        let mut fields = EntityRecord::create(TYPE, self.uuid, self.pose)?;
        fields.insert("Item", self.item.compound(None));
        fields.insert("Spigot.ticksLived", Tag::Int(self.ticks));
        Ok(fields)
    }

    pub(in crate::play::world::mobs) fn write_all(
        root: &mut Compound,
        groups: Vec<Arc<Vec<Self>>>,
    ) -> io::Result<()> {
        let mut eyes = groups
            .iter()
            .flat_map(|group| group.iter())
            .collect::<Vec<_>>();
        if eyes.is_empty() {
            return Ok(());
        }
        eyes.sort_unstable_by_key(|eye| eye.uuid);
        let list = eyes
            .into_iter()
            .map(|eye| eye.record().map(Tag::Compound))
            .collect::<io::Result<_>>()?;
        root.insert("EyesOfEnder", Tag::List(list));
        Ok(())
    }

    pub(in crate::play::world::mobs) fn read_all(
        tag: Option<&Tag>,
        uuids: &mut HashSet<[u8; 16]>,
        allocate: &mut impl FnMut() -> io::Result<i32>,
    ) -> io::Result<Vec<Arc<Vec<Self>>>> {
        let Some(tag) = tag else {
            return Ok(Vec::new());
        };
        let Tag::List(entries) = tag else {
            return Err(invalid("invalid eye of ender list"));
        };
        let mut groups: HashMap<ChunkPos, Arc<Vec<Self>>> = HashMap::new();
        for entry in entries {
            let Tag::Compound(fields) = entry else {
                return Err(invalid("invalid eye of ender record"));
            };
            let Some(Tag::Compound(item)) = fields.get("Item") else {
                return Err(invalid("missing eye of ender stack"));
            };
            let common = EntityRecord::read(fields)?;
            let mut eye = Self {
                id: allocate()?,
                uuid: common.uuid,
                pose: common.pose,
                item: Item::parse(item)?,
                ticks: common.ticks_lived,
                target: None,
                life: 0,
                survives: false,
            };
            if !uuids.insert(eye.uuid) || &eye.record()? != fields {
                return Err(invalid("duplicate or noncanonical eye of ender"));
            }
            eye.pose.motion = eye.pose.loaded_motion();
            Arc::make_mut(groups.entry(eye.pose.chunk()).or_default()).push(eye);
        }
        Ok(groups.into_values().collect())
    }
}

impl Simulation {
    pub(in crate::play::world::mobs) fn restore_eyes(
        &mut self,
        groups: Vec<Arc<Vec<Eye>>>,
    ) -> io::Result<()> {
        if groups.is_empty() {
            return Ok(());
        }
        if self.dimension != crate::level::BuiltinDimension::Overworld
            || self.registry.id("minecraft:entity_type", TYPE).is_none()
        {
            return Err(invalid("unsupported saved eye of ender"));
        }
        let eyes = self.eyes.get_mut().unwrap();
        for group in groups {
            for eye in group.iter() {
                crate::drops::stack_limit(&eye.item, &self.registry)?;
            }
            eyes.insert(group[0].pose.chunk(), group);
        }
        Ok(())
    }
}
