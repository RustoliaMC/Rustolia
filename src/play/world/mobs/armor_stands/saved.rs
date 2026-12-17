use super::*;
use crate::auxiliary::EntityRecord;
use crate::nbt::{Compound, Tag};

pub(in crate::play::world::mobs) const SLOTS: [&str; 6] =
    ["mainhand", "offhand", "feet", "legs", "chest", "head"];

impl ArmorStand {
    pub(in crate::play::world::mobs) fn save(&self) -> io::Result<Compound> {
        if self.id <= 0 || self.ticks < 0 || self.uuid[6] >> 4 != 4 || self.uuid[8] >> 6 != 2 {
            return Err(invalid("invalid armor stand identity"));
        }
        let mut fields = EntityRecord::create(ID, self.uuid, self.pose)?;
        self.scoreboard_tags.write(&mut fields);
        self.persistent_data.write(&mut fields, "BukkitValues");
        self.waypoint.save(&mut fields);
        fields.insert("Spigot.ticksLived", Tag::Int(self.ticks));
        if self.portal_cooldown != 0 {
            fields.insert("PortalCooldown", Tag::Int(self.portal_cooldown));
        }
        if !(self.health > 0.5 && self.health <= 20.) {
            return Err(invalid("invalid armor stand health"));
        }
        if self.health != 20. {
            fields.insert("Health", Tag::Float(self.health.to_bits()));
        }
        if self.fire_ticks != 0 {
            fields.insert("Fire", Tag::Short(self.fire_ticks));
        }
        for (key, flag) in [
            ("Silent", self.silent),
            ("Invulnerable", self.invulnerable),
            ("Glowing", self.glowing),
        ] {
            if flag {
                fields.insert(key, Tag::Byte(1));
            }
        }
        if let Some(name) = self.name.as_deref() {
            fields.insert("CustomName", Tag::String(name.into()));
        }
        self.appearance.save(&mut fields)?;
        let mut equipment = Compound::new();
        for (key, item) in SLOTS.into_iter().zip(self.equipment.iter()) {
            if let Some(item) = item {
                equipment.insert(key, item.compound(None));
            }
        }
        if !equipment.is_empty() {
            fields.insert("equipment", Tag::Compound(equipment));
        }
        self.java_nbt.apply(&mut fields);
        Ok(fields)
    }
    pub(in crate::play::world::mobs) fn write_all(
        root: &mut Compound,
        mut stands: Vec<Self>,
    ) -> io::Result<()> {
        if !stands.is_empty() {
            stands.sort_unstable_by_key(|s| s.uuid);
            let tags = stands
                .iter()
                .map(|s| s.save().map(Tag::Compound))
                .collect::<io::Result<_>>()?;
            root.insert("ArmorStands", Tag::List(tags));
        }
        Ok(())
    }
    pub(in crate::play::world::mobs) fn read_all(
        value: Option<&Tag>,
        seen: &mut HashSet<[u8; 16]>,
        allocate: &mut impl FnMut() -> io::Result<i32>,
    ) -> io::Result<Vec<Self>> {
        let Some(value) = value else {
            return Ok(Vec::new());
        };
        let Tag::List(values) = value else {
            return Err(invalid("invalid armor stand list"));
        };
        let mut result = Vec::with_capacity(values.len());
        for tag in values {
            let Tag::Compound(fields) = tag else {
                return Err(invalid("invalid armor stand record"));
            };
            let mut stand = Self::from_record(allocate()?, fields)?;
            if !seen.insert(stand.uuid) || &stand.save()? != fields {
                return Err(invalid("unsupported or duplicate saved armor stand"));
            }
            stand.pose.motion = stand.pose.loaded_motion();
            result.push(stand);
        }
        Ok(result)
    }

    pub(in crate::play::world::mobs) fn load_java(
        id: i32,
        fields: &Compound,
        registry: &RegistrySnapshot,
    ) -> io::Result<Self> {
        let mut projection = fields.clone();
        if let Some(Tag::Compound(pose)) = projection.get_mut("Pose") {
            *pose = ["Head", "Body", "LeftArm", "RightArm", "LeftLeg", "RightLeg"]
                .into_iter()
                .filter_map(|key| Some((key, pose.get(key)?.clone())))
                .collect();
        }
        let mut stand = Self::from_record(id, &projection)?;
        stand.validate(registry)?;
        stand.java_nbt = store::JavaNbt::retain(fields, stand.save()?, false);
        Ok(stand)
    }
    pub(in crate::play::world::mobs) fn from_record(
        id: i32,
        fields: &Compound,
    ) -> io::Result<Self> {
        let record = EntityRecord::read(fields)?;
        if record.id != ID {
            return Err(invalid("invalid armor stand type"));
        }
        let name = match fields.get("CustomName") {
            Some(Tag::String(name)) => Some(
                String::from_utf16(name.as_utf16())
                    .map_err(|_| invalid("invalid armor stand name"))?,
            ),
            None => None,
            _ => return Err(invalid("unsupported armor stand name")),
        };
        let mut equipment: [Option<Item>; 6] = Default::default();
        if let Some(Tag::Compound(gear)) = fields.get("equipment") {
            for (key, slot) in SLOTS.into_iter().zip(&mut equipment) {
                if let Some(Tag::Compound(item)) = gear.get(key) {
                    *slot = Some(Item::parse(item)?);
                }
            }
        }
        let stand = Self {
            scoreboard_tags: crate::auxiliary::EntityTags::read(fields),
            persistent_data: crate::auxiliary::PersistentData::read(fields, "BukkitValues"),
            waypoint: crate::protocol::waypoint::Icon::load(fields)?,
            id,
            uuid: record.uuid,
            pose: record.pose,
            ticks: record.ticks_lived,
            portal_cooldown: record.state.portal_cooldown,
            health: match fields.get("Health") {
                Some(&Tag::Float(bits)) => f32::from_bits(bits),
                None => 20.,
                _ => return Err(invalid("invalid armor stand health")),
            },
            fire_ticks: i16::try_from(record.state.fire_ticks)
                .map_err(|_| invalid("invalid armor stand fire ticks"))?,
            glowing: record.state.glowing,
            silent: matches!(fields.get("Silent"), Some(Tag::Byte(1))),
            invulnerable: matches!(fields.get("Invulnerable"), Some(Tag::Byte(1))),
            name,
            appearance: StandAppearance::parse(fields, false)?,
            equipment: Arc::new(equipment),
            wobble: 0,
            command_swing: Default::default(),
            last_hit: 0,
            java_nbt: Default::default(),
        };
        Ok(stand)
    }
}
