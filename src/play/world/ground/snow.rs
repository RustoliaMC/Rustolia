use super::*;
use crate::registry::CollisionBox;

impl Ground {
    pub(in crate::play::world) fn push_entities_up(
        &self,
        cells: impl Iterator<Item = ChunkPos>,
        height_at: impl Fn(CollisionBox) -> Option<f64>,
    ) {
        let mut state = self.state.lock().unwrap();
        let State {
            items,
            orbs,
            slices,
            ..
        } = &mut *state;
        for cell in cells {
            // As with ordinary movement, crossing a vertical section boundary
            // re-enters the chunk list, even with unchanged X and Z.
            if let Some(list) = items.get_mut(&cell) {
                for i in 0..list.len() {
                    if !list[i].is_removed()
                        && let Some(height) = height_at(list[i].bounds())
                    {
                        let item = &mut Arc::make_mut(list)[i];
                        let before = item.pos();
                        item.raise_to(height);
                        if slices::moved(before, item.pos()) {
                            item.pickup_order = slices.enter(item.id(), cell);
                        }
                    }
                }
            }
            if let Some(list) = orbs.get_mut(&cell) {
                for i in 0..list.len() {
                    if !list[i].is_removed()
                        && let Some(height) = height_at(list[i].bounds())
                    {
                        let orb = &mut Arc::make_mut(list)[i];
                        let before = orb.pos();
                        orb.raise_to(height);
                        if slices::moved(before, orb.pos()) {
                            slices.enter(orb.id(), cell);
                        }
                    }
                }
            }
        }
    }
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn snow_lifts_ground_entities_across_a_section_at_a_chunk_seam() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let ground = Ground::new(dir.path(), registry, Default::default(), Default::default());
    let east = ChunkPos::new(3, 2);
    let motion = [0., 0.03, 0.];
    let item = ground.id()?;
    let outside = ground.id()?;
    let orb = ground.id()?;
    {
        let mut state = ground.state.lock().unwrap();
        // The second item touches only the east face of the snow slab.
        for (id, x) in [(item, 48.0625), (outside, 48.125)] {
            state.add_item(GroundItem::new(
                id,
                i128::from(id).to_be_bytes(),
                Item::new("stone", 1)?,
                [x, 63.875, 40.5],
                motion,
                &ground.registry,
            )?);
        }
        state.add_orb(Orb::new(orb, [7; 16], 3, [48.125, 64., 40.5], motion)?);
    }
    ground.push_entities_up([CENTER, east].into_iter(), |body| {
        crate::play::roster::snow_top([47, 64, 40], 2, body)
    });
    let after = ground.snapshot(east, 0);
    assert_eq!(after.items[&item].pos(), [48.0625, 64.125, 40.5]);
    assert_eq!(after.items[&item].motion(), motion);
    assert_eq!(after.items[&outside].pos()[1], 63.875);
    assert!(after.items[&item].pickup_order > after.items[&outside].pickup_order);
    assert_eq!(after.orbs[&orb].pos(), [48.125, 64.125, 40.5]);
    assert_eq!(after.orbs[&orb].motion(), motion);
    Ok(())
}
