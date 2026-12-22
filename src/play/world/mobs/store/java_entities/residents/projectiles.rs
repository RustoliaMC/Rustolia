//! Java omits defaults and does not require the native checkpoint's shooter
//! classification. Project only the projectile fields into the strict codec.
use super::*;
use crate::thrown::{Kind as Shot, Thrown};

pub(super) fn supports(name: &str) -> bool {
    Shot::command(name).is_some()
}

fn arrow(fields: &Compound, data: &mut Compound, name: &str, owner: Uuid) -> io::Result<()> {
    let trident = name == "minecraft:trident";
    let spectral = name == "minecraft:spectral_arrow";
    let pickup = match fields.get("pickup") {
        None => 0,
        Some(&Tag::Byte(n @ 0..=2)) => n,
        Some(&Tag::Int(n @ 0..=2)) => n as i8,
        _ => return Err(invalid("invalid Java pickup mode")),
    };
    data.insert("pickup", Tag::Byte(pickup));
    let pickup = match data.get("Rustolia.LaunchPickup") {
        Some(Tag::Byte(n)) => *n,
        _ => pickup,
    };
    data.insert("item", stack(fields, "item", name)?);
    for (key, fallback) in [
        ("life", Tag::Short(0)),
        ("shake", Tag::Byte(0)),
        ("inGround", Tag::Byte(0)),
        ("crit", Tag::Byte(0)),
        ("PierceLevel", Tag::Byte(0)),
        (
            "damage",
            Tag::Double(if trident { 8f64 } else { 2f64 }.to_bits()),
        ),
    ] {
        data.insert(key, fields.get(key).cloned().unwrap_or(fallback));
    }
    if let Some(&Tag::Short(fire @ 1..)) = fields.get("Fire") {
        data.insert("Fire", Tag::Short(fire));
    }
    copy(fields, data, &["inBlockState", "Rustolia.EmbeddedTicks"]);
    let mut sound = "minecraft:entity.arrow.hit";
    if spectral {
        data.insert(
            "Duration",
            fields.get("Duration").cloned().unwrap_or(Tag::Int(200)),
        );
    }
    if trident {
        sound = "minecraft:item.trident.hit_ground";
        data.insert(
            "DealtDamage",
            fields.get("DealtDamage").cloned().unwrap_or(Tag::Byte(0)),
        );
    } else if fields.get("weapon").is_some() && owner != [0; 16] && !(pickup == 0 && spectral) {
        let weapon = stack(fields, "weapon", "minecraft:bow")?;
        if pickup == 0
            && matches!(&weapon, Tag::Compound(w) if matches!(w.get("id"), Some(Tag::String(id)) if *id == "minecraft:crossbow"))
        {
            sound = "minecraft:item.crossbow.hit";
        }
        data.insert("weapon", weapon);
    } else {
        // An arrow can retain its owner after its weapon was discarded.
        // Decode the weaponless form and keep Owner separately on Flight.
        data.remove("Owner");
        data.insert("Rustolia.Ownerless", Tag::Byte(1));
    }
    data.insert("SoundEvent", Tag::String(sound.into()));
    Ok(())
}

pub(super) fn load(
    record: &EntityRecord,
    fields: &Compound,
    registry: &RegistrySnapshot,
    dimension: BuiltinDimension,
) -> io::Result<(Thrown, Uuid)> {
    let (shot, owner) = decode(record, fields, dimension)?;
    if !crate::menu::supported_with_registry(&shot.item, registry)
        || shot
            .bow
            .as_deref()
            .is_some_and(|bow| !crate::menu::supported_with_registry(bow, registry))
        || shot
            .last_state
            .as_deref()
            .is_some_and(|s| registry.block_id(s).is_none())
    {
        return Err(invalid("unsupported Java projectile"));
    }
    Ok((shot, owner))
}

fn decode(
    record: &EntityRecord,
    fields: &Compound,
    dimension: BuiltinDimension,
) -> io::Result<(Thrown, Uuid)> {
    let name = record.id.as_str();
    let owner = reference(fields, "Owner")?.unwrap_or_default();
    if owner == record.uuid {
        return Err(invalid("invalid Java projectile owner"));
    }
    let mut data = base(record)?;
    let mut ticks = flight_ticks(record, fields)?;
    if owner == [0; 16] {
        data.insert("Rustolia.Ownerless", Tag::Byte(1));
    } else {
        data.insert("Owner", uuid_tag(owner));
    }
    crate::auxiliary::EntityTags::read(fields).write(&mut data);
    copy(
        fields,
        &mut data,
        &[
            "BukkitValues",
            "Rustolia.LaunchPickup",
            "Rustolia.Yield",
            "Rustolia.Fire",
            "Rustolia.InWater",
            "rustolia:witch",
            "rustolia:snow_golem",
            "rustolia:villager",
        ],
    );
    match name {
        "minecraft:arrow" | "minecraft:spectral_arrow" | "minecraft:trident" => {
            arrow(fields, &mut data, name, owner)?;
        }
        "minecraft:firework_rocket" => {
            if let Some(life) = fields.get("Life") {
                let Tag::Int(age) = life else {
                    return Err(invalid("invalid rocket life"));
                };
                ticks = *age;
            }
            data.insert("Life", Tag::Int(ticks));
            data.insert(
                "LifeTime",
                fields.get("LifeTime").cloned().unwrap_or(Tag::Int(0)),
            );
            data.insert("FireworksItem", stack(fields, "FireworksItem", name)?);
            data.insert(
                "ShotAtAngle",
                fields.get("ShotAtAngle").cloned().unwrap_or(Tag::Byte(0)),
            );
            copy(
                fields,
                &mut data,
                &["AttachedToEntity", "Rustolia.HorizontalCollision"],
            );
            if owner != [0; 16] {
                data.insert("SpawningEntity", uuid_tag(owner));
            }
        }
        "minecraft:llama_spit" => {}
        _ if Shot::command(name).is_some_and(Shot::hurting) => {
            let kind = Shot::command(name).unwrap();
            data.insert(
                "acceleration_power",
                fields
                    .get("acceleration_power")
                    .cloned()
                    .unwrap_or(Tag::Double(kind.power().to_bits())),
            );
            match kind {
                Shot::WitherSkull { .. } => {
                    data.insert(
                        "dangerous",
                        fields.get("dangerous").cloned().unwrap_or(Tag::Byte(0)),
                    );
                }
                Shot::SmallFireball { .. } | Shot::LargeFireball { .. } => {
                    data.insert("Item", stack(fields, "Item", "minecraft:fire_charge")?);
                    copy(
                        fields,
                        &mut data,
                        &["Rustolia.Incendiary", "Rustolia.Reflected"],
                    );
                    if matches!(kind, Shot::LargeFireball { .. }) {
                        data.insert(
                            "ExplosionPower",
                            fields
                                .get("ExplosionPower")
                                .cloned()
                                .unwrap_or(Tag::Byte(1)),
                        );
                    }
                }
                _ => {}
            }
        }
        _ => {
            data.insert("Item", stack(fields, "Item", name)?);
            if name == "minecraft:ender_pearl" {
                // Java's containing region supplies the dimension.
                data.insert("level", Tag::String(dimension.id().into()));
            }
        }
    }
    flight_flags(fields, &mut data, ticks)?;
    let (mut shot, _) = Thrown::load(1, &data)?;
    shot.uuid = record.uuid;
    shot.pose.motion = shot.pose.loaded_motion();
    if shot.kind.id() != name {
        return Err(invalid("mismatched Java projectile type"));
    }
    Ok((shot, owner))
}

pub(super) fn save(shot: &Thrown, shooter: Uuid) -> io::Result<Compound> {
    let mut native = shot.clone();
    native.uuid = native_uuid(shot.uuid);
    let weaponless = matches!(shot.kind, Shot::Arrow(a) if !a.trident && (a.source_pickup() != 0 || a.spectral || a.critical && !a.launch_edited()))
        && shot.bow.is_none();
    let mut fields = if weaponless {
        native.owner = 0;
        let mut data = native.save([0; 16])?;
        if shooter != [0; 16] {
            data.insert("Owner", uuid_tag(shooter));
        }
        data
    } else {
        native.save(shooter)?
    };
    fields.insert("UUID", uuid_tag(shot.uuid));
    fields.remove("Rustolia.Ownerless");
    fields.remove("Rustolia.OminousItemSpawner");
    if shot.kind == Shot::Pearl {
        fields.remove("level");
        fields.remove("rustolia:entity_owner");
    }
    Ok(fields)
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn java_residents_flights_preserve_extras_across_motion_without_snapshot() -> io::Result<()> {
    let records = super::super::adoption_tests::records()?;
    let mut count = 0;
    for fields in records {
        let record = EntityRecord::read(&fields)?;
        if !supports(&record.id) {
            continue;
        }
        count += 1;
        let (mut shot, owner) = decode(&record, &fields, BuiltinDimension::Overworld)?;
        let overlay = store::JavaNbt::retain(&fields, save(&shot, owner)?, false);
        shot.pose.pos[0] += 32.;
        shot.ticks += 1;
        let mut moved = save(&shot, owner)?;
        overlay.apply_resident(&mut moved);
        let encoded = crate::nbt::write_file(&moved).map_err(io::Error::other)?;
        let reopened = crate::nbt::read_file(&encoded, crate::nbt::Limits::uncompressed())
            .map_err(io::Error::other)?;
        for key in [
            "Foreign",
            "Item",
            "item",
            "weapon",
            "Owner",
            "Fire",
            "Air",
            "FireworksItem",
        ] {
            assert_eq!(reopened.get(key), fields.get(key), "{} {key}", record.id);
        }
        let (loaded, shooter) = decode(
            &EntityRecord::read(&reopened)?,
            &reopened,
            BuiltinDimension::Overworld,
        )?;
        assert_eq!((loaded.uuid, shooter), (shot.uuid, owner));
        assert_eq!(
            (loaded.pose, loaded.kind, loaded.ticks),
            (shot.pose, shot.kind, shot.ticks)
        );
    }
    assert_eq!(count, 17);
    Ok(())
}
