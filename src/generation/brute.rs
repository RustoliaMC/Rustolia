//! Finalize the pinned bastion brute template, commit a destination chunk
//! and hand its saved brutes to their region owner. The standalone projection
//! accepts explicit identities. Promotion draws them from a separate stream.
mod active;
mod promote;
use crate::{
    auxiliary::EntityRecord,
    nbt::{Compound, Tag},
    random::RandomSource,
    region::ChunkPos,
};
pub use active::{ActiveBrute, ActiveBrutes};
pub use promote::{ChunkRandom, Promotion, promote};
use std::io;

pub const ID: &str = "minecraft:piglin_brute";

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "unsupported bastion brute request",
    )
}

fn string(value: &str) -> Tag {
    Tag::String(value.into())
}

fn fields<const N: usize>(pairs: [(&str, Tag); N]) -> Tag {
    let mut out = Compound::new();
    for (k, v) in pairs {
        out.insert(k, v);
    }
    Tag::Compound(out)
}

fn double(n: f64) -> Tag {
    Tag::Double(n.to_bits())
}

struct Request<'a> {
    data: &'a Compound,
    block: [i32; 3],
    pose: crate::auxiliary::EntityPose,
}

fn position(value: Option<&Tag>, destination: ChunkPos) -> io::Result<([f64; 3], [i32; 3])> {
    let Some(Tag::List(pos)) = value else {
        return Err(invalid());
    };
    let &[Tag::Double(x), Tag::Double(y), Tag::Double(z)] = pos.as_slice() else {
        return Err(invalid());
    };
    let coords = [x, y, z].map(f64::from_bits);
    let [x, y, z] = coords.map(|v| v.floor() as i32);
    if !coords.into_iter().all(f64::is_finite)
        || !(1..256).contains(&y)
        || ChunkPos::new(x >> 4, z >> 4) != destination
    {
        return Err(invalid());
    }
    Ok((coords, [x, y, z]))
}

fn parse(request: &Compound, destination: ChunkPos) -> io::Result<Request<'_>> {
    let Some(Tag::Compound(data)) = request.get("entity") else {
        return Err(invalid());
    };
    let Some(Tag::IntArray(block)) = request.get("block") else {
        return Err(invalid());
    };
    let Some(Tag::String(turn)) = request.get("rotation") else {
        return Err(invalid());
    };
    let yaw: f32 = match turn.to_string_lossy().as_str() {
        "NONE" => 0.0,
        "CLOCKWISE_90" => 90.0,
        "CLOCKWISE_180" => 180.0,
        "COUNTERCLOCKWISE_90" => 270.0,
        _ => return Err(invalid()),
    };
    let (coords, location) = position(data.get("Pos"), destination)?;
    if request.len() != 4
        || request.get("id") != Some(&string(ID))
        || data.get("id") != request.get("id")
        || block.as_slice() != location
        || data.get("Rotation") != Some(&Tag::List(vec![Tag::Float(0); 2]))
        || data.get("attributes") != Some(&Tag::List(vec![]))
        || data.get("Brain") != Some(&fields([("memories", Tag::Compound(Compound::new()))]))
        || data.get("Health") != Some(&Tag::Float(50f32.to_bits()))
        || data.get("PersistenceRequired") != Some(&Tag::Byte(1))
        || data.get("CanPickUpLoot") != Some(&Tag::Byte(1))
        || data.get("LeftHanded") != Some(&Tag::Byte(0))
        || data.get("OnGround") != Some(&Tag::Byte(1))
        || data.get("TimeInOverworld") != Some(&Tag::Int(0))
        || data.get("Motion")
            != Some(&Tag::List(
                [0., -0.0784000015258789, 0.].map(double).to_vec(),
            ))
        || data.get("Dimension") != Some(&Tag::Int(-1))
        || data.get("HandItems") != Some(&Tag::List(vec![Tag::Compound(Compound::new()); 2]))
        || data.get("ArmorItems") != Some(&Tag::List(vec![Tag::Compound(Compound::new()); 4]))
        || data.get("CannotHunt") != Some(&Tag::Byte(1))
        || data.get("HurtByTimestamp") != Some(&Tag::Int(0))
        || data.get("Air") != Some(&Tag::Short(300))
        || data.get("Fire") != Some(&Tag::Short(-1))
        || data.get("DeathTime") != Some(&Tag::Short(0))
        || data.get("HurtTime") != Some(&Tag::Short(0))
        || data.get("FallFlying") != Some(&Tag::Byte(0))
        || data.get("Invulnerable") != Some(&Tag::Byte(0))
        || data.get("PortalCooldown") != Some(&Tag::Int(0))
        || data.get("fall_distance") != Some(&double(0.))
        || data.get("AbsorptionAmount") != Some(&Tag::Float(0))
        || data.len() != 26
    {
        return Err(invalid());
    }
    let pose = crate::auxiliary::EntityPose {
        pos: coords,
        motion: [0., -0.0784000015258789, 0.],
        rotation: [yaw, 0.],
        grounded: true,
    };
    pose.validate()?;
    Ok(Request {
        data,
        block: location,
        pose,
    })
}

/// Project one request without consuming it or publishing an entity.
pub fn finalize(
    request: &Compound,
    destination: ChunkPos,
    uuid: [u8; 16],
    world: [u8; 16],
    random: &mut impl RandomSource,
) -> io::Result<Compound> {
    finish(parse(request, destination)?, uuid, world, random)
}

fn finish(
    Request { data, block, pose }: Request<'_>,
    uuid: [u8; 16],
    world: [u8; 16],
    random: &mut impl RandomSource,
) -> io::Result<Compound> {
    let mut out = EntityRecord::create(ID, uuid, pose)?;
    for key in [
        "Air",
        "Fire",
        "DeathTime",
        "HurtTime",
        "FallFlying",
        "Health",
        "CanPickUpLoot",
        "TimeInOverworld",
        "PersistenceRequired",
        "Invulnerable",
        "PortalCooldown",
        "fall_distance",
        "AbsorptionAmount",
    ] {
        out.insert(key, data.get(key).ok_or_else(invalid)?.clone());
    }
    let (high, low) = world.split_at(8);
    out.insert(
        "WorldUUIDMost",
        Tag::Long(i64::from_be_bytes(high.try_into().unwrap())),
    );
    out.insert(
        "WorldUUIDLeast",
        Tag::Long(i64::from_be_bytes(low.try_into().unwrap())),
    );
    out.insert("Spigot.ticksLived", Tag::Int(0));
    out.insert("Bukkit.updateLevel", Tag::Int(2));
    out.insert("Bukkit.Aware", Tag::Byte(1));
    out.insert("Paper.SpawnReason", string("DEFAULT"));
    out.insert("IsImmuneToZombification", Tag::Byte(0));
    out.insert("current_impulse_context_reset_grace_time", Tag::Int(0));
    out.insert("from_spawner", Tag::Byte(0));
    // PiglinBruteAi.initMemories uses the floored transformed position.
    let home = fields([
        ("dimension", string("minecraft:the_nether")),
        ("pos", Tag::IntArray(block.to_vec())),
    ]);
    out.insert(
        "Brain",
        fields([(
            "memories",
            fields([("minecraft:home", fields([("value", home)]))]),
        )]),
    );
    let item = fields([
        ("id", string("minecraft:golden_axe")),
        ("count", Tag::Int(1)),
    ]);
    out.insert("equipment", fields([("mainhand", item)]));
    // Mob.finalizeSpawn first draws the permanent follow-range multiplier,
    // then draws handedness. The pinned brute has no pre-existing modifier.
    let amount = random.triangle(0.0, 0.11485000000000001);
    let bonus = fields([
        ("id", string("minecraft:random_spawn_bonus")),
        ("amount", double(amount)),
        ("operation", string("add_multiplied_base")),
    ]);
    out.insert(
        "attributes",
        Tag::List(vec![fields([
            ("id", string("minecraft:follow_range")),
            ("base", double(12.)),
            ("modifiers", Tag::List(vec![bonus])),
        ])]),
    );
    out.insert(
        "LeftHanded",
        Tag::Byte(i8::from(random.next_float() < 0.05)),
    );
    Ok(out)
}
