//! Java regions contain the crystals themselves, including the base, beam
//! and invulnerability. Only the position and identity go through the
//! batch loader that owns the placed-crystal spatial index.
use super::*;

pub(in crate::play::world::mobs::store::java_entities) fn install(
    sim: &Simulation,
    trees: &mut [JavaTree],
) -> io::Result<()> {
    let mut crystals = Vec::new();
    for tree in trees {
        if let Entity::Resident(actor) = &mut tree.entity
            && let Some(Resident::Crystal(crystal)) = actor.pending.as_deref()
        {
            crystals.push((*crystal, &mut actor.id));
        }
    }
    if crystals.is_empty() {
        return Ok(());
    }
    if !sim.in_place_java
        || sim
            .placed_crystals
            .lock()
            .unwrap()
            .entities()
            .next()
            .is_some()
    {
        return Err(invalid("Java crystal index already initialized"));
    }

    // The placed index only offers a file-backed batch restore. Stage its
    // input once at startup in an isolated directory, never in the Java
    // world. Checkpoints always use the original Anvil entity regions.
    let mut rows = Vec::with_capacity(crystals.len());
    for (crystal, _) in &crystals {
        let [x, y, z] = crystal.pose.pos.map(f64::floor);
        let pose = EntityPose {
            pos: [x + 0.5, y, z + 0.5],
            ..Default::default()
        };
        let mut row =
            EntityRecord::create("minecraft:end_crystal", native_uuid(crystal.uuid), pose)?;
        row.insert("ShowBottom", Tag::Byte(0));
        row.insert("Paper.GeneratedByDragonFight", Tag::Byte(0));
        rows.push(Tag::Compound(row));
    }
    let mut data = Compound::new();
    data.insert("entities", Tag::List(rows));
    let mut file = Compound::new();
    file.insert("DataVersion", Tag::Int(crate::chunk::DATA_VERSION));
    file.insert("data", Tag::Compound(data));
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("data/rustolia");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(
        dir.join("placed_crystals.dat"),
        crate::nbt::encode_gzip_save(&file)?,
    )?;
    sim.load_placed_crystals(tmp.path())?;

    // The loader allocates in input order and indexes by runtime ID. The
    // precise Java pose stays in the same column as its placement cell.
    let mut placed = sim.placed_crystals.lock().unwrap();
    for (slot, (crystal, id)) in placed.entities_mut().zip(crystals) {
        *id = slot.id;
        *slot = Crystal {
            id: slot.id,
            ..crystal
        };
    }
    Ok(())
}
