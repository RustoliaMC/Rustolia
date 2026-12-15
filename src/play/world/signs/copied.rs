use super::*;
use crate::level::{copy_world, dimension_path};
use crate::nbt::{self, Compound, Tag};
use crate::storage::{self, Compression, RegionChunk, RegionFile};
use std::path::Path;

const WEST: ChunkPos = ChunkPos::new(-1, 0);

fn read(dir: &Path) -> io::Result<ChunkData> {
    Ok(RegionFile::open(dir, WEST.into())?
        .read_chunk(WEST)?
        .unwrap())
}

fn write(dir: &Path, data: &Compound) -> io::Result<()> {
    storage::replace_inline(
        dir,
        RegionChunk {
            chunk: WEST,
            bytes: &nbt::write_file(data).unwrap(),
            compression: Compression::None,
            timestamp: 1,
        },
    )
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn copied_sign_edits_preserve_other_text_and_recheck_disk() -> io::Result<()> {
    let source = tempfile::tempdir()?;
    let target = tempfile::tempdir()?;
    let original = super::super::tests::java_world(source.path());
    let mut data = read(&original)?;
    let pos = [-7, 64, 8];
    let mut sign = Sign::default();
    sign.front.lines[0] = "Before".into();
    sign.front.color = "cyan".into();
    sign.front.glowing = true;
    sign.back.lines[1] = "Keep".into();
    let state = BlockState::new("minecraft:oak_sign")
        .with_property("rotation", "8")
        .with_property("waterlogged", "false");
    for x in -7..=-3 {
        data.set_block(x, 64, 8, state.clone()).unwrap();
        data.set_sign(x, 64, 8, &sign)?;
    }
    let mut expected = data.into_nbt();
    let Some(Tag::List(entries)) = expected.get_mut("block_entities") else {
        panic!()
    };
    for (index, entry) in entries.iter_mut().enumerate() {
        let Tag::Compound(fields) = entry else {
            panic!()
        };
        match index {
            0 => fields.insert("allow_op_features", Tag::Byte(0)),
            1 => fields.insert("plugin", Tag::Int(17)),
            2 => fields.remove("back_text"),
            3 => fields.insert("is_waxed", Tag::Byte(1)),
            _ => None,
        };
    }
    // A foreign x can alias the last position after Java's chunk folding.
    entries.push(Tag::Compound(sign.to_nbt([13, 64, 8])?));
    write(&original, &expected)?;
    let before = std::fs::read(original.join("r.-1.0.mca"))?;
    let root = target.path().join("copy");
    let copied = copy_world(source.path(), &root)?;
    let dir = dimension_path(&copied, "minecraft:overworld")?.join("region");
    let (mut world, executor) = World::open(&root, TickRate::new(100.).unwrap())?;
    world.registry = Some(Arc::new(RegistrySnapshot::load(
        crate::registry::VANILLA_SNAPSHOT,
    )?));
    let roster = Roster::default();
    world.effects.attach(roster.entities())?;
    world.sign_change_events = Some(Arc::new(move |event| {
        assert!(event.owner.owns(WEST));
        assert_eq!(event.pos, pos);
        let mut lines = event.lines;
        if lines[0] == "veto" {
            return None;
        }
        lines[0] = "Approved".into();
        Some(lines)
    }));
    let (view, _) = world.watch(WEST)?;
    let (peer, _) = world.watch(WEST)?;
    let slot = roster
        .reserve(
            &world,
            &Profile {
                name: "Writer".into(),
                id: [1; 16],
                properties: Vec::new(),
            },
        )?
        .unwrap();
    slot.stage(
        world.spawn(),
        Default::default(),
        GameMode::Survival,
        Default::default(),
    );
    slot.set_mob_active(true);
    let open = |at, front| world.reserve_sign(&view, at, front, &slot);
    for x in -6..=-3 {
        assert!(open([x, 64, 8], true)?.is_none());
    }
    assert!(!world.apply_sign(&view, pos, true, &slot, SignAction::Wax)?);
    let edit = |editor, text| {
        world.edit_sign(
            &view,
            editor,
            &slot,
            [text, "A\u{7f}B", "", ""].map(String::from),
            false,
        )
    };
    assert!(edit(open(pos, true)?.unwrap(), "veto")?);
    assert_eq!(read(&dir)?.into_nbt(), expected);
    assert!(edit(open(pos, true)?.unwrap(), "draft")?);
    sign.front.lines = ["Approved", "A\u{7f}B", "", ""].map(String::from);
    sign.front.filtered = Some(["Approved", "AB", "", ""].map(String::from));
    assert_eq!(peer.chunk(WEST).unwrap().sign(-7, 64, 8)?, sign);
    let Some(Tag::List(entries)) = expected.get_mut("block_entities") else {
        panic!()
    };
    let Tag::Compound(first) = &mut entries[0] else {
        panic!()
    };
    first.insert(
        "front_text",
        sign.update_tag()?.remove("front_text").unwrap(),
    );
    assert_eq!(read(&dir)?.into_nbt(), expected);
    let stale = open(pos, false)?.unwrap();
    expected.insert("external", Tag::Int(3));
    write(&dir, &expected)?;
    assert!(!edit(stale, "late")?);
    assert_eq!(peer.chunk(WEST).unwrap().sign(-7, 64, 8)?, sign);
    drop((slot, peer, view));
    executor.shutdown().unwrap();
    drop(world);
    assert_eq!(read(&dir)?.into_nbt(), expected);
    assert_eq!(std::fs::read(original.join("r.-1.0.mca"))?, before);
    Ok(())
}
