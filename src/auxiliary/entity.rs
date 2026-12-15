use super::{boolean, id, identifier, integer, invalid, list};
use crate::nbt::{Compound, Tag};
use crate::region::ChunkPos;
use std::io;

pub(super) fn uuid(fields: &Compound, key: &str) -> io::Result<[u8; 16]> {
    let Some(Tag::IntArray(parts)) = fields.get(key) else {
        return Err(invalid(format!("missing or invalid {key}")));
    };
    let parts: &[i32; 4] = parts
        .as_slice()
        .try_into()
        .map_err(|_| invalid("UUID must contain four integers"))?;
    let mut bytes = [0; 16];
    for (target, part) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(parts) {
        *target = part.to_be_bytes();
    }
    Ok(bytes)
}

fn vector(fields: &Compound, key: &str) -> io::Result<[f64; 3]> {
    let &[Tag::Double(x), Tag::Double(y), Tag::Double(z)] = list(fields, key)? else {
        return Err(invalid(format!("expected three doubles in {key}")));
    };
    let values = [x, y, z].map(f64::from_bits);
    if !values.iter().all(|value| value.is_finite()) {
        return Err(invalid(format!("non-finite {key}")));
    }
    Ok(values)
}

fn doubles(values: [f64; 3]) -> Tag {
    Tag::List(values.map(|value| Tag::Double(value.to_bits())).into())
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EntityPose {
    pub pos: [f64; 3],
    /// The stored components, before Entity.load's speed check.
    pub motion: [f64; 3],
    /// Yaw and pitch in degrees.
    pub rotation: [f32; 2],
    pub grounded: bool,
}

impl EntityPose {
    pub fn chunk(&self) -> ChunkPos {
        ChunkPos::new(
            (self.pos[0].floor() as i32) >> 4,
            (self.pos[2].floor() as i32) >> 4,
        )
    }

    pub fn loaded_motion(&self) -> [f64; 3] {
        self.motion
            .map(|value| if value.abs() > 10. { 0. } else { value })
    }

    pub(crate) fn validate(&self) -> io::Result<()> {
        if !self.pos.into_iter().chain(self.motion).all(f64::is_finite)
            || !self.rotation.into_iter().all(f32::is_finite)
        {
            return Err(invalid("non-finite entity pose"));
        }
        if self.pos[0].abs() > 30_000_512.
            || self.pos[1].abs() > 20_000_000.
            || self.pos[2].abs() > 30_000_512.
        {
            return Err(invalid("entity position beyond Java load bounds"));
        }
        Ok(())
    }

    fn read(fields: &Compound) -> io::Result<Self> {
        let &[Tag::Float(yaw), Tag::Float(pitch)] = list(fields, "Rotation")? else {
            return Err(invalid("expected two floats in Rotation"));
        };
        let pose = Self {
            pos: vector(fields, "Pos")?,
            motion: vector(fields, "Motion")?,
            rotation: [yaw, pitch].map(f32::from_bits),
            grounded: boolean(fields, "OnGround", false)?,
        };
        pose.validate()?;
        Ok(pose)
    }

    pub(super) fn write(&self, fields: &mut Compound) {
        self.write_position(fields);
        fields.insert("Motion", doubles(self.motion));
        fields.insert(
            "Rotation",
            Tag::List(self.rotation.map(|v| Tag::Float(v.to_bits())).into()),
        );
        fields.insert("OnGround", Tag::Byte(self.grounded.into()));
    }

    pub(super) fn write_position(&self, fields: &mut Compound) {
        fields.insert("Pos", doubles(self.pos));
    }
}

/// Values shared by Entity.saveWithoutId and Entity.load. Air capacity
/// defaults depend on the concrete entity type, so absence is explicit.
#[derive(Clone, Debug, PartialEq)]
pub struct EntityState {
    pub fall_distance: f64,
    pub fire_ticks: i32,
    pub air: Option<i32>,
    pub max_air: Option<i32>,
    pub invulnerable: bool,
    pub invulnerable_time: i32,
    pub portal_cooldown: i32,
    pub silent: bool,
    pub no_gravity: bool,
    pub glowing: bool,
    pub ticks_frozen: i32,
    pub custom_name_visible: bool,
    pub persistent_invisibility: bool,
    pub bukkit_update_level: i32,
    pub tags: Vec<String>,
}

impl EntityState {
    fn read(fields: &Compound) -> io::Result<Self> {
        let fall_distance = match fields.get("fall_distance") {
            Some(&Tag::Double(value)) if f64::from_bits(value).is_finite() => f64::from_bits(value),
            None => 0.,
            _ => return Err(invalid("invalid fall_distance")),
        };
        let mut tags = Vec::new();
        if fields.get("Tags").is_some() {
            let raw = list(fields, "Tags")?;
            if raw.len() > 1024 {
                return Err(invalid("too many entity tags"));
            }
            for value in raw {
                let Tag::String(tag) = value else {
                    return Err(invalid("non-string entity tag"));
                };
                tags.push(tag.to_string_lossy());
            }
        }
        let optional = |key: &str| fields.get(key).map(|_| integer(fields, key, 0)).transpose();
        Ok(Self {
            fall_distance,
            fire_ticks: integer(fields, "Fire", 0)?,
            air: optional("Air")?,
            max_air: optional("Bukkit.MaxAirSupply")?,
            invulnerable: boolean(fields, "Invulnerable", false)?,
            invulnerable_time: integer(fields, "invulnerable_time", 0)?,
            portal_cooldown: integer(fields, "PortalCooldown", 0)?,
            silent: boolean(fields, "Silent", false)?,
            no_gravity: boolean(fields, "NoGravity", false)?,
            glowing: boolean(fields, "Glowing", false)?,
            ticks_frozen: integer(fields, "TicksFrozen", 0)?,
            custom_name_visible: boolean(fields, "CustomNameVisible", false)?,
            persistent_invisibility: boolean(fields, "Bukkit.invisible", false)?,
            bukkit_update_level: integer(fields, "Bukkit.updateLevel", 2)?,
            tags,
        })
    }
}

/// Fields common to vanilla and CraftBukkit entities. The owning chunk
/// exposes the rest of each record through EntityChunk::record_nbt.
#[derive(Clone, Debug, PartialEq)]
pub struct EntityRecord {
    pub id: String,
    pub uuid: [u8; 16],
    pub pose: EntityPose,
    pub state: EntityState,
    pub passengers: Vec<EntityRecord>,
    pub world_uuid: Option<[u8; 16]>,
    pub ticks_lived: i32,
    pub persist: bool,
    pub visible_by_default: bool,
    pub origin_world: Option<[u8; 16]>,
    pub origin: Option<[f64; 3]>,
    pub spawn_reason: Option<String>,
    pub from_mob_spawner: bool,
    pub from_nether_portal: bool,
    pub freeze_locked: bool,
}

impl EntityRecord {
    /// Build the common NBT fields. A caller may add type-specific fields
    /// before inserting the compound into an EntityChunk.
    pub fn create(id: &str, uuid: [u8; 16], pose: EntityPose) -> io::Result<Compound> {
        pose.validate()?;
        let mut result = Compound::new();
        result.insert("id", Tag::String(identifier(id)?.into()));
        let ints = uuid
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(i32::from_be_bytes)
            .collect();
        result.insert("UUID", Tag::IntArray(ints));
        pose.write(&mut result);
        Ok(result)
    }

    pub(crate) fn read(fields: &Compound) -> io::Result<Self> {
        let world_uuid = match (fields.get("WorldUUIDMost"), fields.get("WorldUUIDLeast")) {
            (Some(Tag::Long(most)), Some(Tag::Long(least))) => {
                let mut result = [0; 16];
                result[..8].copy_from_slice(&most.to_be_bytes());
                result[8..].copy_from_slice(&least.to_be_bytes());
                Some(result)
            }
            (None, None) => None,
            _ => return Err(invalid("invalid Bukkit world UUID")),
        };
        let spawn_reason = match fields.get("Paper.SpawnReason") {
            Some(Tag::String(value)) => Some(value.to_string_lossy()),
            None => None,
            _ => return Err(invalid("invalid spawn reason")),
        };
        Ok(Self {
            id: id(fields, "id")?,
            pose: EntityPose::read(fields)?,
            state: EntityState::read(fields)?,
            uuid: uuid(fields, "UUID")?,
            passengers: Vec::new(),
            world_uuid,
            ticks_lived: integer(fields, "Spigot.ticksLived", 0)?,
            persist: boolean(fields, "Bukkit.persist", true)?,
            visible_by_default: boolean(fields, "Bukkit.visibleByDefault", true)?,
            origin_world: fields
                .get("Paper.OriginWorld")
                .map(|_| uuid(fields, "Paper.OriginWorld"))
                .transpose()?,
            origin: fields
                .get("Paper.Origin")
                .map(|_| vector(fields, "Paper.Origin"))
                .transpose()?,
            spawn_reason,
            from_mob_spawner: boolean(fields, "Paper.FromMobSpawner", false)?,
            from_nether_portal: boolean(fields, "Paper.FromNetherPortal", false)?,
            freeze_locked: boolean(fields, "Paper.FreezeLock", false)?,
        })
    }
}
