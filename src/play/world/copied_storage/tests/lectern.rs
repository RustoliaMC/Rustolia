use super::*;
use crate::books::{Text, Writable};
use crate::chunk::{LECTERN, Lectern};

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn copied_lectern_shares_only_page_edits_and_rechecks_the_disk() -> io::Result<()> {
    let registry = registry();
    let mut book = Item::new("writable_book", 1)?;
    book.set_writable_book(&Writable {
        pages: ["First", "Second", "Last"].map(Text::plain).into(),
    })?;
    let first = Lectern {
        book: Some(book.clone()),
        page: 0,
    };
    let pos = [-7, 64, 7];
    let opaque = [-5, 64, 7];
    let malformed = [-4, 64, 7];
    let empty = [-3, 64, 7];
    let fixture = Fixture::new(|dir| {
        let mut data = read(dir, WEST);
        for at @ [x, y, z] in [pos, opaque, malformed, empty] {
            let state = BlockState::new(LECTERN)
                .with_property("facing", "west")
                .with_property("powered", "false")
                .with_property("has_book", if at == empty { "false" } else { "true" });
            data.set_block(x, y, z, state).unwrap();
            let stand = if at == empty {
                Lectern::default()
            } else {
                first.clone()
            };
            data.set_lectern(x, y, z, &stand, &registry).unwrap();
        }
        let mut fields = with_fixture_fields(data);
        entity(&mut fields, opaque).insert("plugin", Tag::Byte(1));
        entity(&mut fields, malformed).insert("Page", Tag::Int(42));
        write(dir, WEST, &fields);
    });
    let original = region_bytes(&fixture.original);
    let mut expected = read(&fixture.directory, WEST).into_nbt();
    let (mut world, executor) = World::open(&fixture.root, TickRate::new(100.).unwrap())?;
    world.registry = Some(registry.clone());
    world.install_ground(
        &fixture.root,
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    let roster = Roster::default();
    world.effects.attach(roster.entities())?;
    world.lectern_events = Some(Arc::new(move |event| {
        assert!(event.owner.owns(WEST));
        assert_eq!(event.pos, pos);
        // Replace "next" with a jump to the last page, veto "previous".
        (event.button == 2).then_some(2)
    }));
    let (view, _) = world.watch(WEST)?;
    let (peer, _) = world.watch(WEST)?;
    let slot = roster
        .reserve(
            &world,
            &Profile {
                name: "Reader".into(),
                id: [22; 16],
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
    let turn =
        |at, stand: &Lectern, button| world.lectern_button(&view, at, &slot, stand, button, None);
    assert!(world.storage_snapshot(&view, pos)?.is_some());
    for at in [opaque, malformed, empty] {
        assert!(world.storage_snapshot(&view, at)?.is_none());
        assert!(turn(at, &first, 2)?.is_none());
    }
    assert!(!world.insert_lectern_book(&view, empty, &slot, &book)?);
    assert!(turn(pos, &first, 3)?.is_none());
    let last = turn(pos, &first, 2)?.unwrap();
    assert_eq!(last.page, 2);
    assert_eq!(
        peer.chunk(WEST).unwrap().copied_lectern(pos, &registry),
        Some(last.clone())
    );
    assert!(turn(pos, &first, 101)?.is_none());
    assert!(turn(pos, &last, 1)?.is_none());
    *entity(&mut expected, pos).get_mut("Page").unwrap() = Tag::Int(2);
    assert_eq!(read(&fixture.directory, WEST).into_nbt(), expected);
    let middle = turn(pos, &last, 101)?.unwrap();
    assert_eq!(middle.page, 1);
    *entity(&mut expected, pos).get_mut("Page").unwrap() = Tag::Int(1);
    assert_eq!(read(&fixture.directory, WEST).into_nbt(), expected);
    // Replacing the durable record must reject the next edit on both sides.
    expected.insert("external", Tag::Int(5));
    write(&fixture.directory, WEST, &expected);
    assert!(turn(pos, &middle, 100)?.is_none());
    assert_eq!(
        peer.chunk(WEST).unwrap().copied_lectern(pos, &registry),
        Some(middle)
    );
    drop((slot, peer, view));
    executor.shutdown().unwrap();
    drop(world);
    assert_eq!(read(&fixture.directory, WEST).into_nbt(), expected);
    assert_eq!(region_bytes(&fixture.original), original);
    Ok(())
}
