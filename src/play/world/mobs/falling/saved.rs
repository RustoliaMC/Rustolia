//! Falling-block records in the native entity checkpoint.
use super::*;
use crate::auxiliary::EntityRecord;
use crate::nbt::{Compound, Tag};

impl Falling {
    pub(in crate::play::world::mobs) fn save(&self) -> io::Result<Compound> {
        let [dx, dy, dz] = self.pose.motion;
        if self.id <= 0
            || self.uuid[6] >> 4 != 4
            || self.uuid[8] >> 6 != 2
            || self.pose.rotation[1] != 0.
            || self.pose.rotation[0] % 90. != 0.
            // Slime piston impulses set one axis to exactly +/-1. A
            // downwards push may ground the entity before its next tick.
            || dx.abs() > 1.
            || dz.abs() > 1.
            // Surface bubbles cap the upward impulse at 1.8. A submerged
            // column or a potent sulfur plume has a lower vertical limit.
            || !(-2.0..=1.8).contains(&dy)
            || !(0..=600).contains(&self.ticks)
            || !(0.0..=1220.).contains(&self.distance)
            || !self.supported_state()
        {
            return Err(invalid("unsupported falling block"));
        }
        self.java_record()
    }

    // Java also saves command-spawned block states and arbitrary rotations.
    pub(in crate::play::world::mobs) fn java_record(&self) -> io::Result<Compound> {
        let mut fields = EntityRecord::create("minecraft:falling_block", self.uuid, self.pose)?;
        fields.insert("fall_distance", Tag::Double(self.distance.to_bits()));
        fields.insert("Spigot.ticksLived", Tag::Int(self.ticks));
        if self.portal_cooldown != 0 {
            fields.insert("PortalCooldown", Tag::Int(self.portal_cooldown));
        }
        fields.insert("BlockState", self.state.clone().into_tag());
        fields.insert("Time", Tag::Int(self.ticks));
        fields.insert("DropItem", Tag::Byte(1));
        fields.insert("HurtEntities", Tag::Byte((self.hurt > 0.).into()));
        fields.insert("FallHurtAmount", Tag::Float(self.hurt.to_bits()));
        fields.insert("FallHurtMax", Tag::Int(40));
        fields.insert(
            "CancelDrop",
            Tag::Byte(i8::from(crate::chunk::brush::is_brushable(&self.state))),
        );
        Ok(fields)
    }

    fn supported_state(&self) -> bool {
        if crate::chunk::brush::is_brushable(&self.state) {
            let block = BlockState::new(self.state.name().clone());
            return self.hurt.to_bits() == 0
                && (self.state == block
                    || ["0", "1", "2", "3"]
                        .iter()
                        .any(|v| self.state == block.clone().with_property("dusted", *v)));
        }
        if crate::anvil::is_anvil(&self.state.name().to_string_lossy()) {
            let Some(facing) = self.state.property("facing") else {
                return false;
            };
            let facing_str = facing.to_string_lossy();
            let valid_facing = matches!(facing_str.as_ref(), "north" | "south" | "east" | "west");
            let expected =
                BlockState::new(self.state.name().clone()).with_property("facing", facing.clone());
            return valid_facing
                && self.state == expected
                && (self.hurt == 2.0 || self.hurt.to_bits() == 0);
        }
        if farming::gravity::grain(&self.state) {
            return self.hurt.to_bits() == 0
                && matches!(self.state.clone().into_tag(), Tag::String(_));
        }
        let Some(thickness) = self.state.property("thickness") else {
            return false;
        };
        let tip = match thickness.to_string_lossy().as_str() {
            "tip" | "tip_merge" => true,
            "frustum" | "middle" | "base" => false,
            _ => return false,
        };
        let expected = BlockState::new(farming::pointed::ID)
            .with_property("vertical_direction", "down")
            .with_property("thickness", thickness.clone())
            .with_property("waterlogged", "false");
        self.state == expected
            && if tip {
                (6.0..=384.0).contains(&self.hurt) && self.hurt.fract() == 0.
            } else {
                self.hurt.to_bits() == 0
            }
    }

    pub(in crate::play::world::mobs) fn load(id: i32, fields: &Compound) -> io::Result<Self> {
        let record = EntityRecord::read(fields)?;
        let (Some(block), Some(&Tag::Float(amount))) =
            (fields.get("BlockState"), fields.get("FallHurtAmount"))
        else {
            return Err(invalid("invalid falling block fields"));
        };
        let falling = Self {
            id,
            precise: false,
            landing: Default::default(),
            uuid: record.uuid,
            pose: record.pose,
            state: match block {
                Tag::String(id) => BlockState::new(id.clone()),
                Tag::Compound(fields) => {
                    BlockState::from_nbt(fields.clone()).map_err(io::Error::other)?
                }
                _ => return Err(invalid("invalid falling block state")),
            },
            // DATA_START_POS isn't a persisted field.
            start: [0; 3],
            ticks: record.ticks_lived,
            portal_cooldown: record.state.portal_cooldown,
            distance: record.state.fall_distance,
            hurt: f32::from_bits(amount),
        };
        if &falling.save()? != fields {
            return Err(invalid("noncanonical falling block record"));
        }
        Ok(falling)
    }
}
