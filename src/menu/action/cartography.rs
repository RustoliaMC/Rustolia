use super::*;
use crate::maps::MapStore;
use crate::nbt::{Limits, Tag, read_network};
use crate::player_data::MapPostProcessing;
use crate::protocol::varint;
use crate::registry::VANILLA_SNAPSHOT;
use std::{io, sync::Arc};

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn cartography_open_and_input_transfers() -> io::Result<()> {
    use ContainerInput::{Pickup, QuickMove};
    let dir = tempfile::tempdir()?;
    std::fs::write(
        dir.path().join("rustolia.terrain"),
        crate::generation::MARKER,
    )?;
    let maps = Arc::new(MapStore::open(dir.path())?);
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT)?;
    let mut menu = Menu::cartography(11, maps.clone())?;
    let packet = menu.open_cartography_packet(&registry)?;
    let mut bytes = packet.as_slice();
    assert_eq!(varint(&mut bytes, 5)?, 11);
    let kind = varint(&mut bytes, 5)?;
    assert_eq!(
        registry.name("minecraft:menu", kind),
        Some("minecraft:cartography_table")
    );
    let Tag::Compound(title) = read_network(bytes, Limits::default()).unwrap() else {
        panic!("missing translated title");
    };
    assert_eq!(
        title.get("translate"),
        Some(&Tag::String("container.cartography_table".into()))
    );
    assert_eq!(menu.slot_count(), 39);

    let mut map = Item::new("filled_map", 2)?;
    map.set_map_id(maps.create(10, 10)?)?;
    let mut unknown = map.clone();
    unknown.set_map_id(99)?;
    let mut inv: Inventory = std::array::from_fn(|_| None);
    inv[0] = Some(map.clone());
    inv[1] = Some(Item::new("paper", 3)?);
    inv[2] = Some(Item::new("glass_pane", 1)?);
    inv[3] = Some(Item::new("filled_map", 1)?);
    inv[4] = Some(unknown.clone());
    let click = |menu: &mut Menu, inv: &mut Inventory, input, slot| {
        let action = Click::new(menu.id(), menu.state_id().into(), slot, 0, input);
        menu.click(inv, &action, false, &registry)
    };
    click(&mut menu, &mut inv, Pickup, 33)?;
    for slot in 0..=2 {
        let changes = click(&mut menu, &mut inv, Pickup, slot)?;
        assert!(changes.slots.is_empty() && !changes.cursor_changed);
    }
    click(&mut menu, &mut inv, Pickup, 33)?;
    click(&mut menu, &mut inv, QuickMove, 33)?;
    assert_eq!(inv[9], Some(Item::new("filled_map", 1)?));

    click(&mut menu, &mut inv, QuickMove, 34)?;
    click(&mut menu, &mut inv, QuickMove, 31)?;
    assert_eq!(menu.top[0], Some(unknown.clone()));
    assert!(menu.top[2].is_none());
    for slot in [30, 32] {
        assert!(
            click(&mut menu, &mut inv, QuickMove, slot)?
                .slots
                .is_empty()
        );
    }
    click(&mut menu, &mut inv, QuickMove, 0)?;
    assert_eq!(inv[10], Some(unknown));
    let changed = click(&mut menu, &mut inv, QuickMove, 30)?;
    assert!(changed.corrections.contains(&2));
    assert_eq!(menu.top[0], Some(map));
    assert_eq!(
        menu.top[2].as_ref().unwrap().map_post_processing(),
        Some(MapPostProcessing::Scale)
    );
    click(&mut menu, &mut inv, QuickMove, 1)?;
    assert_eq!(inv[11], Some(Item::new("paper", 3)?));
    click(&mut menu, &mut inv, QuickMove, 32)?;
    assert_eq!(
        menu.top[2].as_ref().unwrap().map_post_processing(),
        Some(MapPostProcessing::Lock)
    );
    assert!(menu.close(&mut inv, &registry)?.is_empty());
    assert!(
        inv.iter()
            .flatten()
            .all(|i| i.map_post_processing().is_none())
    );
    assert!(maps.loaded(1).is_none());
    Ok(())
}
