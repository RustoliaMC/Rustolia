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
    read_tree(fields, allocate, uuids, mobs, 0)
}

pub(super) fn read_tree(
    fields: &Compound,
    allocate: &mut impl FnMut() -> io::Result<i32>,
    uuids: &mut HashSet<[u8; 16]>,
    mobs: &mut Vec<Mob>,
    depth: usize,
) -> io::Result<()> {
    if depth >= 30 {
        return Err(invalid("mob passenger tree exceeds checkpoint depth"));
    }
    let mut base = fields.clone();
    let seats = match base.remove("Passengers") {
        None => Vec::new(),
        Some(Tag::List(seats)) if !seats.is_empty() || java_nbt::Carried::present(&base) => seats,
        _ => return Err(invalid("invalid mob passengers")),
    };
    let index = mobs.len();
    // The save verifier uses the sentinel ID 1 for its dry run.
    let allocated = allocate()?;
    let id = if allocated == 1 {
        i32::try_from(index + 1).map_err(io::Error::other)?
    } else {
        allocated
    };
    let mount = Mob::load_resident(id, &base)?;
    let max_seats = if mount.kind.camel() { 2 } else { 1 };
    if seats.len() > max_seats || !uuids.insert(mount.uuid) {
        return Err(invalid("invalid mob mount or duplicate UUID"));
    }
    mobs.push(mount);
    for (slot, seat) in seats.iter().enumerate() {
        let Tag::Compound(fields) = seat else {
            return Err(invalid("invalid mob passenger"));
        };
        let rider = mobs.len();
        read_tree(fields, allocate, uuids, mobs, depth + 1)?;
        let (parents, children) = mobs.split_at_mut(rider);
        let mount = &mut parents[index];
        let child = &mut children[0];
        if child.kind == crate::mobs::Kind::Wither
            || mount.health <= 0.
            || child.health <= 0.
            || mount.pose.chunk() != child.pose.chunk()
        {
            return Err(invalid("invalid mob rider"));
        }
        // Keep vanilla jockey initialization for the existing flat pairs.
        // Nested trees retain their saved positions and rebuild their links.
        if depth != 0
            || child.mob_passenger().is_some()
            || child.camel.rear_mob.is_some()
            || !(mount.mount_jockey(child) || slot == 0 && mount.mount_command(child))
        {
            mount.link_java_rider(child, slot);
        }
    }
    Ok(())
}

fn save_passengers(
    mount: &Mob,
    riders: &HashMap<i32, &Mob>,
    nested: &mut HashSet<i32>,
    depth: usize,
) -> io::Result<Vec<Tag>> {
    if depth >= 30 {
        return Err(invalid("mob passenger tree exceeds checkpoint depth"));
    }
    let mut seats = Vec::new();
    for id in [mount.mob_passenger(), mount.camel.rear_mob].into_iter().flatten() {
        let Some(&rider) = riders.get(&id).filter(|rider| {
            rider.brain.mob_mount == Some(mount.id) && rider.pose.chunk() == mount.pose.chunk()
        }) else {
            continue;
        };
        let mut fields = rider.save_resident();
        let children = save_passengers(rider, riders, nested, depth + 1)?;
        if !children.is_empty() {
            fields.insert("Passengers", Tag::List(children));
        }
        seats.push(Tag::Compound(fields));
        nested.insert(id);
    }
    Ok(seats)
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
        let seats = save_passengers(mount, &riders, &mut nested, 0)?;
        if !seats.is_empty() {
            fields.insert("Passengers", Tag::List(seats));
        }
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
