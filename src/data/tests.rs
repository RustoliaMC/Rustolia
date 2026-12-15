use super::*;
use crate::region::RegionChange;
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};

fn counters() -> DataKey<Cell<u64>> {
    DataKey::new(
        Cell::new,
        |from, to, _| to.set(to.get() + from.get()),
        |from, children| {
            for (owner, child) in children.iter_mut() {
                assert_eq!(child.get(), owner);
                child.set(from.get());
            }
        },
    )
}

#[test]
fn visitor_mutations_survive_the_borrow() {
    let key = counters();
    let mut region = RegionData::new(3);
    {
        let mut view = region.view();
        assert_eq!(view.owner(), 3);
        assert!(view.get(&key).is_none());
        view.get_or_create(&key).set(41);
        assert_eq!(view.get(&key).unwrap().get(), 41);
    }
    assert_eq!(region.get(&key).unwrap().get(), 41);
}

#[test]
fn definitions_have_identity_and_initialize_once_per_owner() {
    let created = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&created);
    let key = DataKey::new(
        move |owner| {
            observed.fetch_add(1, Ordering::Relaxed);
            Cell::new(owner)
        },
        |_, _, _| unreachable!(),
        |_, _| unreachable!(),
    );
    let other = counters();
    let mut region = RegionData::new(3);
    assert!(region.get(&key).is_none());
    assert_eq!(created.load(Ordering::Relaxed), 0);
    region.get_or_create(&key).set(41);
    assert_eq!(region.get_or_create(&key.clone()).get(), 41);
    assert_eq!(region.get_or_create(&other).get(), 3);
    assert_eq!(created.load(Ordering::Relaxed), 1);
    drop(key);
    assert_eq!(Arc::strong_count(&created), 2);
    drop(region);
    assert_eq!(Arc::strong_count(&created), 1);
}

#[test]
fn merge_initializes_missing_values_and_keeps_existing_target_values() {
    let counters = counters();
    let deadlines = DataKey::new(
        |_| Vec::<i64>::new(),
        |from, to, offset| to.extend(from.into_iter().map(|due| due.wrapping_add(offset))),
        |_, _| unreachable!(),
    );
    let mut source = RegionData::new(1);
    let mut target = RegionData::new(2);
    source.get_or_create(&counters).set(10);
    source.get_or_create(&deadlines).push(i64::MAX);
    target.get_or_create(&deadlines).push(18);
    target.merge(source, 1);
    assert_eq!(target.get(&counters).unwrap().get(), 12);
    assert_eq!(target.get(&deadlines).unwrap(), &[18, i64::MIN]);

    let mut next = RegionData::new(3);
    next.get_or_create(&deadlines).push(8);
    target.merge(next, -12);
    assert_eq!(target.get(&counters).unwrap().get(), 12);
    assert_eq!(target.get(&deadlines).unwrap(), &[18, i64::MIN, -4]);
}

#[test]
fn split_initializes_every_child_and_routes_only_owned_sections() {
    let west = ChunkPos::new(-1, -1);
    let buffer = ChunkPos::new(-32, -1);
    let east = ChunkPos::new(95, -1);
    let bridge = ChunkPos::new(47, -1);
    let unrelated = ChunkPos::new(300, -1);
    let mut map = Regionizer::default();
    for pos in [west, east, bridge, unrelated] {
        map.add_chunk(pos).unwrap();
    }
    let mut parent = RegionData::new(map.owner(west).unwrap());
    let counters = counters();
    let positions = DataKey::new(
        |_| Vec::<ChunkPos>::new(),
        |_, _, _| unreachable!(),
        move |from, targets| {
            assert_eq!(targets.section_shift(), 4);
            assert_eq!(targets.sections().count(), 18);
            let buffer_key = ChunkPos::new(-2, -1).packed();
            assert!(targets.sections().any(|(key, _)| key == buffer_key));
            assert!(targets.at_section(buffer_key).is_some());
            let alias = ChunkPos::new((1 << 28) - 2, -1).packed();
            assert!(targets.at_section(alias).is_none());
            assert!(targets.at(bridge).is_none());
            assert!(targets.at(unrelated).is_none());
            for pos in from {
                targets.at(pos).unwrap().push(pos);
            }
        },
    );
    parent.get_or_create(&counters).set(54);
    parent.get_or_create(&positions).extend([west, buffer]);
    map.remove_chunk(bridge).unwrap();
    let changes = map.end_tick(parent.owner()).unwrap();
    let [RegionChange::Split { into, .. }] = changes.as_slice() else {
        panic!("expected split, got {changes:?}");
    };
    let children = parent.split(&map, into);
    assert_eq!(children.len(), 2);
    for (&id, child) in &children {
        assert_eq!(child.owner(), id);
        assert_eq!(child.get(&counters).unwrap().get(), 54);
    }
    let left = &children[&map.owner(west).unwrap()];
    let right = &children[&map.owner(east).unwrap()];
    assert_eq!(left.get(&positions).unwrap(), &[west, buffer]);
    assert!(right.get(&positions).unwrap().is_empty());
}
