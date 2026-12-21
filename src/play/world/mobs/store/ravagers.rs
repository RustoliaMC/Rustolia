//! A jockey appears once, under its vehicle. Only mutually linked
//! residents in this checkpoint can become a vehicle/passenger pair.
use super::*;
use std::collections::HashMap;

pub(super) fn read(
    fields: &Compound,
    allocate: &mut impl FnMut() -> io::Result<i32>,
    uuids: &mut HashSet<[u8; 16]>,
    mobs: &mut Vec<Mob>,
) -> io::Result<()> {
    let mut base = fields.clone();
    let Some(Tag::List(seats)) = base.remove("Passengers") else {
        return Err(invalid("invalid mob passengers"));
    };
    if seats.is_empty() && java_nbt::Carried::present(&base) {
        let carrier = Mob::load_resident(allocate()?, &base)?;
        if !uuids.insert(carrier.uuid) {
            return Err(invalid("duplicate carrier UUID"));
        }
        mobs.push(carrier);
        return Ok(());
    }
    let [Tag::Compound(rider), rest @ ..] = seats.as_slice() else {
        return Err(invalid("rider required"));
    };
    let mut mount = Mob::load_resident(allocate()?, &base)?;
    let mut rider = Mob::load_resident(allocate()?, rider)?;
    // Checkpoint validation uses 1 for every ID. Seat links need distinct
    // temporary IDs even during this dry run. Live IDs start at FIRST_ID.
    if mount.id == 1 && rider.id == 1 {
        rider.id = 2;
    }
    if !uuids.insert(mount.uuid)
        || !uuids.insert(rider.uuid)
        || mount.pose.chunk() != rider.pose.chunk()
        || !(mount.mount_jockey(&mut rider) || mount.mount_command(&mut rider))
    {
        return Err(invalid("invalid mob mount or rider"));
    }
    if !rest.is_empty() {
        let [Tag::Compound(second)] = rest else {
            return Err(invalid("too many mob passengers"));
        };
        let mut rear = Mob::load_resident(allocate()?, second)?;
        if mount.id == 1 && rear.id == 1 {
            rear.id = 3;
        }
        if mount.kind != crate::mobs::Kind::CamelHusk
            || !uuids.insert(rear.uuid)
            || mount.pose.chunk() != rear.pose.chunk()
            || !mount.mount_jockey(&mut rear)
        {
            return Err(invalid("invalid camel husk rear passenger"));
        }
        mobs.extend([mount, rider, rear]);
    } else {
        mobs.extend([mount, rider]);
    }
    Ok(())
}

pub(super) fn write(root: &mut Compound, mobs: &[Mob]) -> io::Result<HashSet<i32>> {
    let mut nested = HashSet::new();
    let riders = mobs
        .iter()
        .filter(|m| m.brain.mob_mount.is_some() && m.brain.cart.is_none())
        .map(|m| (m.id, m))
        .collect::<HashMap<_, _>>();
    if riders.is_empty()
        && !mobs.iter().any(|m| {
            m.pillager_inventory.is_some()
                || m.kind == crate::mobs::Kind::ZombifiedPiglin && m.nether.is_some()
        })
    {
        return Ok(nested);
    }
    let Some(Tag::List(entities)) = root.get_mut("Entities") else {
        return Err(invalid("missing ravager residents"));
    };
    if entities.len() != mobs.len() {
        return Err(invalid("ravager resident count changed"));
    }
    for (mount, entry) in mobs.iter().zip(entities.iter_mut()) {
        let Tag::Compound(fields) = entry else {
            return Err(invalid("invalid ravager resident"));
        };
        mount.save_inventory(fields);
        // The private checkpoint dispatches records with Passengers to
        // this reader. Keep carriers on that path even after dismounting.
        // Java entity saves use the same item list without this marker.
        if mount.brain.cart.is_none() && java_nbt::Carried::present(fields) {
            fields.insert("Passengers", Tag::List(Vec::new()));
        }
        let Some(rider) = mount.mob_passenger().and_then(|id| riders.get(&id)) else {
            continue;
        };
        if mount.brain.cart.is_some()
            || rider.brain.mob_mount != Some(mount.id)
            || rider.pose.chunk() != mount.pose.chunk()
        {
            continue;
        }
        let mut seats = vec![Tag::Compound(rider.save_resident())];
        if let Some(rear) = mount.camel.rear_mob.and_then(|id| riders.get(&id))
            && rear.brain.mob_mount == Some(mount.id)
            && rear.pose.chunk() == mount.pose.chunk()
            && rear.id != rider.id
        {
            seats.push(Tag::Compound(rear.save_resident()));
            nested.insert(rear.id);
        }
        fields.insert("Passengers", Tag::List(seats));
        nested.insert(rider.id);
    }
    if !nested.is_empty() {
        for (mob, tag) in mobs.iter().zip(std::mem::take(entities)) {
            if !nested.contains(&mob.id) {
                entities.push(tag)
            }
        }
    }
    Ok(nested)
}
