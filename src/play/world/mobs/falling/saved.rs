//! Falling-block records in the native entity checkpoint.
use super::*;
use crate::auxiliary::EntityRecord;
use crate::nbt::{Compound, Tag};

impl Falling {
    pub(in crate::play::world::mobs) fn save(&self) -> io::Result<Compound> {
        if self.id <= 0
            || self.uuid[6] >> 4 != 4
            || self.uuid[8] >> 6 != 2
            || !(0..=600).contains(&self.ticks)
            || !self.distance.is_finite()
            || self.distance < 0.
            || !self.hurt.is_finite()
            || self.hurt < 0.
            || self.hurt_max < 0
        {
            return Err(invalid("unsupported falling block"));
        }
        self.java_record()
    }

    // Java also saves command-spawned block states and arbitrary rotations.
    pub(in crate::play::world::mobs) fn java_record(&self) -> io::Result<Compound> {
        let mut fields = EntityRecord::create("minecraft:falling_block", self.uuid, self.pose)?;
        if self.no_gravity {
            fields.insert("NoGravity", Tag::Byte(1));
        }
        fields.insert("fall_distance", Tag::Double(self.distance.to_bits()));
        fields.insert("Spigot.ticksLived", Tag::Int(self.ticks));
        if self.portal_cooldown != 0 {
            fields.insert("PortalCooldown", Tag::Int(self.portal_cooldown));
        }
        fields.insert("BlockState", self.state.clone().into_tag());
        fields.insert("Time", Tag::Int(self.ticks));
        fields.insert("DropItem", Tag::Byte(self.drop_item.into()));
        fields.insert("HurtEntities", Tag::Byte(self.hurt_entities.into()));
        fields.insert("FallHurtAmount", Tag::Float(self.hurt.to_bits()));
        fields.insert("FallHurtMax", Tag::Int(self.hurt_max));
        if let Some(data) = &self.tile {
            fields.insert("TileEntityData", Tag::Compound((**data).clone()));
        }
        fields.insert("CancelDrop", Tag::Byte(self.cancel_drop.into()));
        Ok(fields)
    }

    pub(super) fn tile_record(&self, registry: &RegistrySnapshot) -> Option<Compound> {
        let name = self.state.name().to_string_lossy();
        let kind = match name.as_str() {
            "minecraft:chain_command_block" | "minecraft:repeating_command_block" => {
                "minecraft:command_block"
            }
            "minecraft:bee_nest" => "minecraft:beehive",
            "minecraft:soul_campfire" => "minecraft:campfire",
            "minecraft:suspicious_sand" | "minecraft:suspicious_gravel" => {
                "minecraft:brushable_block"
            }
            name if name.ends_with("_hanging_sign") => "minecraft:hanging_sign",
            name if name.ends_with("_sign") => "minecraft:sign",
            name if name.ends_with("_shulker_box") => "minecraft:shulker_box",
            name if name.ends_with("_banner") => "minecraft:banner",
            name if name.ends_with("_bed") => "minecraft:bed",
            name if name.ends_with("_head") || name.ends_with("_skull") => "minecraft:skull",
            name => name,
        };
        registry.id("minecraft:block_entity_type", kind)?;
        // Never trust a tile to pick its type or coordinates. The chunk
        // installs x/y/z from the actual landing cell.
        let mut tile = self.tile.as_deref().cloned().unwrap_or_default();
        tile.insert("id", Tag::String(kind.into()));
        Some(tile)
    }

    pub(in crate::play::world::mobs) fn configure(&mut self, fields: &Compound) -> io::Result<()> {
        let flag = |key, default| match fields.get(key) {
            None => Ok(default),
            Some(&Tag::Byte(n @ 0..=1)) => Ok(n != 0),
            _ => Err(invalid("invalid falling block flag")),
        };
        self.hurt_entities = flag(
            "HurtEntities",
            crate::anvil::is_anvil(&self.state.name().to_string_lossy()),
        )?;
        self.hurt = fields
            .get("FallHurtAmount")
            .map(summon::number)
            .transpose()?
            .unwrap_or(0.) as f32;
        self.hurt_max = displays::integer(fields, "FallHurtMax", 40)?;
        self.cancel_drop = flag("CancelDrop", false)?;
        self.drop_item = flag("DropItem", true)?;
        self.tile = match fields.get("TileEntityData") {
            None => None,
            Some(Tag::Compound(data)) => Some(Arc::new(data.clone())),
            _ => return Err(invalid("invalid falling block entity data")),
        };
        if !self.hurt.is_finite() || self.hurt < 0. || self.hurt_max < 0 {
            return Err(invalid("invalid falling block damage"));
        }
        Ok(())
    }

    pub(in crate::play::world::mobs) fn load(id: i32, fields: &Compound) -> io::Result<Self> {
        let record = EntityRecord::read(fields)?;
        let Some(block) = fields.get("BlockState") else {
            return Err(invalid("invalid falling block fields"));
        };
        let mut falling = Self {
            id,
            precise: false,
            no_gravity: record.state.no_gravity,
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
            hurt: 0.,
            hurt_entities: false,
            hurt_max: 40,
            drop_item: true,
            cancel_drop: false,
            tile: None,
        };
        falling.configure(fields)?;
        if &falling.save()? != fields {
            return Err(invalid("noncanonical falling block record"));
        }
        Ok(falling)
    }
}
