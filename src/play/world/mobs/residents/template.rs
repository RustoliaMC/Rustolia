//! StructureTemplate.placeEntities transforms the fractional position
//! before loading. The saved rotation and motion retain the template values.
use super::*;

pub(super) fn read<'a>(
    chunk: &ChunkData,
    request: &'a Compound,
) -> io::Result<(&'a Compound, EntityPose)> {
    let (Some(Tag::Compound(fields)), Some(Tag::IntArray(block))) =
        (request.get("entity"), request.get("block"))
    else {
        return Err(invalid("invalid template request"));
    };
    let [x, y, z] = block.as_slice() else {
        return Err(invalid("invalid template anchor"));
    };
    let source = source(chunk, request)?;
    let valid = |name: &str| match &source {
        Some(structure) => structure == name,
        None => !chunk.structure_references(name).is_empty(),
    };
    let (recognized, heights) = match string(fields, "id")?.as_str() {
        armor_stands::ID => (
            crate::terrain::structure::VillageCatalog::structure_types().any(valid),
            -64..320,
        ),
        "minecraft:villager" | "minecraft:zombie_villager" => (valid("minecraft:igloo"), -64..320),
        "minecraft:piglin" | "minecraft:piglin_brute" | "minecraft:hoglin" => {
            (valid("minecraft:bastion_remnant"), 1..256)
        }
        _ => return Err(invalid("unsupported structure resident")),
    };
    if request.len() != (if source.is_some() { 6 } else { 4 })
        || request.get("id") != fields.get("id")
        || fields.get("UUID").is_some()
        || !recognized
        || ChunkPos::new(*x >> 4, *z >> 4) != chunk.pos()
        || !heights.contains(y)
    {
        return Err(invalid("invalid structure resident"));
    }
    let mut pose = position(fields)?;
    let point = pose.pos.map(|c| c.floor() as i32);
    if point[1] != *y || point[0].abs_diff(*x) > 1 || point[2].abs_diff(*z) > 1 {
        return Err(invalid("template resident outside anchor"));
    }
    let rotation = match string(request, "rotation")?.as_str() {
        "NONE" => 0.,
        "CLOCKWISE_90" => 90.,
        "CLOCKWISE_180" => 180.,
        "COUNTERCLOCKWISE_90" => 270.,
        _ => return Err(invalid("invalid template rotation")),
    };
    // StructureTemplate.placeEntities calls Entity.rotate then adds
    // Entity.mirror(NONE) - getYRot() before snapping to the new pose.
    let yaw = pose.rotation[0];
    let mut wrapped = yaw % 360.;
    if wrapped >= 180. {
        wrapped -= 360.;
    } else if wrapped < -180. {
        wrapped += 360.;
    }
    pose.rotation[0] = (wrapped + rotation) + (wrapped - yaw);
    if let Some(motion) = fields.get("Motion") {
        let Tag::List(motion) = motion else {
            return Err(invalid("invalid template motion"));
        };
        let [Tag::Double(x), Tag::Double(y), Tag::Double(z)] = motion.as_slice() else {
            return Err(invalid("invalid template motion"));
        };
        pose.motion = [*x, *y, *z].map(f64::from_bits);
        pose.validate()?;
        pose.motion = pose.loaded_motion();
    }
    pose.grounded = flag(fields, "OnGround")?;
    Ok((fields, pose))
}

/// A template anchor may be one cell across the seam. In this case the
/// structure reference belongs to the source chunk.
pub(super) fn source(chunk: &ChunkData, request: &Compound) -> io::Result<Option<String>> {
    let Some(anchor) = request.get("anchor") else {
        if request.get("structure").is_some() {
            return Err(invalid("missing template origin"));
        }
        return Ok(None);
    };
    let (Tag::IntArray(anchor), Some(Tag::IntArray(pos))) = (anchor, request.get("block")) else {
        return Err(invalid("invalid template origin"));
    };
    let fields = match request.get("entity") {
        Some(Tag::Compound(fields)) => fields,
        _ => request,
    };
    let pose = position(fields)?;
    let point = pose.pos.map(|v| v.floor() as i32);
    if pose.chunk() != chunk.pos()
        || pos.as_slice() != point
        || anchor.len() != 3
        || ChunkPos::new(anchor[0] >> 4, anchor[2] >> 4) == chunk.pos()
        || anchor[1] != point[1]
        || anchor[0].abs_diff(point[0]) > 1
        || anchor[2].abs_diff(point[2]) > 1
    {
        return Err(invalid("template origin outside neighbor"));
    }
    Ok(Some(string(request, "structure")?))
}

pub(super) fn flag(data: &Compound, key: &str) -> io::Result<bool> {
    match data.get(key) {
        None | Some(Tag::Byte(0)) => Ok(false),
        Some(Tag::Byte(1)) => Ok(true),
        _ => Err(invalid("invalid template resident flag")),
    }
}

pub(super) fn load(mob: &mut Mob, fields: &Compound) -> io::Result<()> {
    mob.no_ai = flag(fields, "NoAI")?;
    mob.no_gravity = flag(fields, "NoGravity")?;
    mob.silent = flag(fields, "Silent")?;
    mob.invulnerable = flag(fields, "Invulnerable")?;
    mob.glowing_tag = flag(fields, "Glowing")?;

    if let Some(health) = fields.get("Health") {
        let Tag::Float(health) = health else {
            return Err(invalid("invalid template health"));
        };
        let health = f32::from_bits(*health);
        if !health.is_finite() || health <= 0. {
            return Err(invalid("invalid template health"));
        }
        mob.health = health.min(mob.max_health());
    }
    Ok(())
}
