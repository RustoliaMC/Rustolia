use super::*;
use ChunkPos as Chunk;
use RegionChange::*;
use RegionState::*;

fn load(map: &mut Regionizer, x: i32) -> RegionId {
    let chunk = Chunk::new(x, 0);
    map.add_chunk(chunk).unwrap();
    map.owner(chunk).unwrap()
}

#[test]
fn packed_coordinates_and_section_shift_are_signed() {
    assert_eq!(Chunk::new(-1, 0).packed(), 0xffff_ffff);
    assert_eq!(Chunk::new(0, -1).packed(), -0x1_0000_0000);
    for c in [Chunk::new(i32::MAX, i32::MIN), Chunk::new(-17, -1)] {
        assert_eq!(Chunk::from_packed(c.packed()), c);
    }
    let map = Regionizer::default();
    assert_eq!(map.section_shift(), 4);
    assert_eq!(
        map.section_key(Chunk::new(-17, -1)),
        Chunk::new(-2, -1).packed()
    );
    assert_eq!(Regionizer::new(-1).section_shift(), 0);
    assert_eq!(Regionizer::new(32).section_shift(), 31);
}

#[test]
fn buffer_ownership_is_distinct_from_chunk_membership() {
    let mut map = Regionizer::default();
    let a = Chunk::new(-1, -1);
    let b = Chunk::new(-16, -16);
    let buffer = Chunk::new(15, 15);
    let created = map.add_chunk(a).unwrap();
    let id = map.owner(a).unwrap();
    assert_eq!(created, [Created(id)]);
    assert_eq!(map.owner(buffer), Some(id));
    assert!(!map.contains_chunk(buffer));
    assert_eq!(map.owner(Chunk::new(16, 16)), None);
    assert_eq!(
        map.remove_chunk(buffer),
        Err(RegionError::MissingChunk(buffer))
    );
    assert_eq!(map.add_chunk(a), Err(RegionError::DuplicateChunk(a)));
    assert!(map.add_chunk(b).unwrap().is_empty());
    map.remove_chunk(a).unwrap();
    assert_eq!(map.dead_section_fraction(id), Some(0.0));
    assert_eq!(map.chunks(id).collect::<Vec<_>>(), [b]);
    map.remove_chunk(b).unwrap();
    assert_eq!(map.dead_section_fraction(id), Some(1.0));
    assert_eq!(map.owner(buffer), Some(id));
    assert!(map.add_chunk(a).unwrap().is_empty());
    assert_eq!(map.dead_section_fraction(id), Some(0.0));
    map.remove_chunk(a).unwrap();
    assert_eq!(map.end_tick(id).unwrap(), [Destroyed(id)]);
    assert_eq!(map.owner(buffer), None);
    assert_eq!(map.end_tick(id), Err(RegionError::UnknownRegion(id)));
}

#[test]
fn bridge_merges_immediately_and_splits_on_release() {
    let mut map = Regionizer::default();
    let left = load(&mut map, 0);
    let right = load(&mut map, 96);
    let bridge = Chunk::new(48, 0);
    assert_ne!(left, right);
    assert_eq!(
        map.add_chunk(bridge).unwrap(),
        [Merged {
            from: right,
            into: left
        }]
    );
    assert_eq!(map.center_chunk(left), Some(bridge));
    map.remove_chunk(bridge).unwrap();
    assert_eq!(map.region_ids().collect::<Vec<_>>(), [left]);
    let changes = map.end_tick(left).unwrap();
    let children: Vec<_> = map.region_ids().collect();
    assert_eq!(children.len(), 2);
    assert!(!children.contains(&left) && !children.contains(&right));
    assert_eq!(map.owner(Chunk::new(0, 0)), Some(children[0]));
    assert_eq!(map.owner(Chunk::new(96, 0)), Some(children[1]));
    assert_eq!(map.owner(bridge), None);
    assert_eq!(
        changes,
        [Split {
            from: left,
            into: children
        }]
    );
}

#[test]
fn merge_transfers_unreclaimed_sections_before_partial_revival() {
    let mut map = Regionizer::default();
    let survivor = load(&mut map, 0);
    let retired = load(&mut map, 96);
    map.remove_chunk(Chunk::new(96, 0)).unwrap();
    assert_eq!(load(&mut map, 48), survivor);
    assert_eq!(map.section_keys(retired).count(), 0);
    assert_eq!(map.section_keys(survivor).count(), 27);
    assert_eq!(map.dead_section_fraction(survivor), Some(9.0 / 27.0));
    // The new center was an empty buffer. It now revives three dead sections.
    assert_eq!(load(&mut map, 64), survivor);
    assert_eq!(map.dead_section_fraction(survivor), Some(6.0 / 27.0));
    assert!(map.end_tick(survivor).unwrap().is_empty());
    assert_eq!(map.section_keys(survivor).count(), 21);
    assert_eq!(map.owner(Chunk::new(80, 0)), Some(survivor));
    assert_eq!(map.owner(Chunk::new(96, 0)), None);
}

#[test]
fn center_is_the_upper_median_by_signed_z_then_x() {
    let mut map = Regionizer::default();
    let chunks = [
        Chunk::new(5, -2),
        Chunk::new(-2, 0),
        Chunk::new(1, 0),
        Chunk::new(-3, 1),
    ];
    for chunk in chunks {
        map.add_chunk(chunk).unwrap();
    }
    let id = map.owner(chunks[0]).unwrap();
    assert_eq!(map.center_chunk(id), Some(chunks[2]));
    for chunk in chunks {
        map.remove_chunk(chunk).unwrap();
    }
    assert_eq!(map.center_chunk(id), None);
}

#[test]
fn dead_sections_survive_below_one_sixth_but_are_reclaimed_at_equality() {
    let mut map = Regionizer::default();
    for x in [0, 16, 32, 48, 64] {
        load(&mut map, x);
    }
    let first = Chunk::new(0, 0);
    let id = map.owner(first).unwrap();
    let edge = Chunk::new(-16, 0);
    map.remove_chunk(first).unwrap();
    map.end_tick(id).unwrap();
    assert_eq!(map.dead_section_fraction(id), Some(1.0 / 7.0));
    assert_eq!(map.owner(edge), Some(id));

    map.remove_chunk(Chunk::new(64, 0)).unwrap();
    map.end_tick(id).unwrap();
    assert_eq!(map.owner(edge), None);
    load(&mut map, 0);
    map.remove_chunk(first).unwrap();
    assert_eq!(map.dead_section_fraction(id), Some(1.0 / 6.0));
    assert!(map.end_tick(id).unwrap().is_empty());
    assert_eq!(map.owner(edge), None);
    assert_eq!(map.dead_section_fraction(id), Some(0.0));
}

#[test]
fn minimum_section_count_delays_split_but_never_retirement() {
    let mut map = Regionizer::new(3);
    let id = load(&mut map, 0);
    load(&mut map, 24);
    load(&mut map, 48);
    map.remove_chunk(Chunk::new(24, 0)).unwrap();
    // 9/27 dead, but 32 sections required at shift 3.
    assert!(map.end_tick(id).unwrap().is_empty());
    assert_eq!(map.dead_section_fraction(id), Some(1.0 / 3.0));
    assert_eq!(load(&mut map, 72), id);
    assert!(matches!(
        map.end_tick(id).unwrap().as_slice(),
        [Split { .. }]
    ));
    let left = map.owner(Chunk::new(0, 0)).unwrap();
    map.remove_chunk(Chunk::new(0, 0)).unwrap();
    assert_eq!(map.end_tick(left).unwrap(), [Destroyed(left)]);
}

#[test]
fn diagonal_bridge_can_join_and_then_separate_four_regions() {
    let mut map = Regionizer::new(2); // sections 4 chunks wide, buffer radius 2
    for x in [-20, 20] {
        for z in [-20, 20] {
            map.add_chunk(Chunk::new(x, z)).unwrap();
        }
    }
    let center = Chunk::new(0, 0);
    assert_eq!(map.region_ids().len(), 4);
    assert_eq!(map.add_chunk(center).unwrap().len(), 3);
    assert_eq!(map.region_ids().len(), 1);
    let id = map.owner(center).unwrap();
    map.remove_chunk(center).unwrap();
    // At shift 2, 125 sections fall just below the 128-section threshold.
    assert!(map.end_tick(id).unwrap().is_empty());
    map.add_chunk(Chunk::new(24, 20)).unwrap();
    map.end_tick(id).unwrap();
    assert_eq!(map.region_ids().len(), 4);
}

#[test]
fn ticking_owner_cannot_grow_or_be_claimed_twice() {
    let mut map = Regionizer::default();
    let west = load(&mut map, 0);
    let east = load(&mut map, 96);
    assert!(map.begin_tick(west).unwrap());
    assert!(!map.begin_tick(west).unwrap());
    let original = map.section_keys(west).collect::<Vec<_>>();
    assert_eq!(map.add_chunk(Chunk::new(48, 0)).unwrap(), [Inactive(east)]);
    assert_eq!(map.section_keys(west).collect::<Vec<_>>(), original);
    assert_eq!(map.state(west), Ticking);
    assert_eq!(map.state(east), Transient);
    assert!(!map.begin_tick(east).unwrap());
    assert_eq!(map.end_tick(east), Err(RegionError::TransientRegion(east)));
    assert_eq!(
        map.end_tick(west).unwrap(),
        [Merged {
            from: east,
            into: west
        }]
    );
    assert_eq!(map.state(west), Ready);
    assert_eq!(map.state(east), Dead);
    assert_eq!(map.begin_tick(east), Err(RegionError::UnknownRegion(east)));
}

#[test]
fn extending_an_owned_buffer_tracks_deaths_per_owner() {
    let mut map = Regionizer::default();
    let region = load(&mut map, 0);
    map.begin_tick(region).unwrap();
    let next = Chunk::new(16, 0);
    let created = map.add_chunk(next).unwrap();
    let buffer = map.owner(Chunk::new(32, 0)).unwrap();
    assert_eq!(created, [Created(buffer)]);
    assert_eq!(map.state(buffer), Transient);
    assert_eq!(map.owner(next), Some(region));
    assert_eq!(map.chunks(buffer).count(), 0);
    map.remove_chunk(next).unwrap();
    assert_eq!(map.dead_section_fraction(buffer), Some(1.0));
    assert_eq!(map.dead_section_fraction(region), Some(0.0));
    // The whole buffer now exists. Reloading only updates occupancy.
    assert!(map.add_chunk(next).unwrap().is_empty());
    assert_eq!(map.dead_section_fraction(buffer), Some(0.0));
    map.remove_chunk(next).unwrap();
    map.remove_chunk(Chunk::new(0, 0)).unwrap();
    assert_eq!(
        map.end_tick(region).unwrap(),
        [
            Merged {
                from: buffer,
                into: region
            },
            Destroyed(region)
        ]
    );
    assert_eq!(map.region_ids().len(), 0);
}

#[test]
fn final_release_forces_a_split_below_the_minimum_section_count() {
    let mut map = Regionizer::new(3);
    let west = load(&mut map, 0);
    let east = load(&mut map, 48);
    map.begin_tick(west).unwrap();
    map.begin_tick(east).unwrap();
    let bridge = load(&mut map, 24);
    assert_eq!(map.state(bridge), Transient);
    map.remove_chunk(Chunk::new(24, 0)).unwrap();
    assert_eq!(
        map.end_tick(west).unwrap(),
        [
            Merged {
                from: bridge,
                into: west
            },
            Inactive(west)
        ]
    );
    assert_eq!(map.state(west), Transient);
    assert_eq!(map.state(east), Ticking);
    // 27 sections are below the normal minimum of 32. The last pending
    // merge forces a recalculation anyway.
    let changes = map.end_tick(east).unwrap();
    let children: Vec<_> = map.region_ids().collect();
    assert_eq!(children.len(), 2);
    assert!(children.iter().all(|&id| map.state(id) == Ready));
    assert_eq!(
        changes,
        [
            Merged {
                from: west,
                into: east
            },
            Split {
                from: east,
                into: children
            }
        ]
    );
}

#[test]
fn multiple_merges_forward_to_the_last_ticking_owner() {
    let mut map = Regionizer::default();
    let [west, middle, east] = [0, 96, 192].map(|x| load(&mut map, x));
    for id in [west, middle, east] {
        assert!(map.begin_tick(id).unwrap());
    }
    let first = load(&mut map, 48);
    let second = load(&mut map, 144);
    assert_eq!(
        map.end_tick(middle).unwrap(),
        [
            Merged {
                from: first,
                into: middle
            },
            Merged {
                from: second,
                into: middle
            },
            Inactive(middle)
        ]
    );
    assert_eq!(
        map.end_tick(west).unwrap(),
        [
            Merged {
                from: middle,
                into: west
            },
            Inactive(west)
        ]
    );
    assert_eq!(
        map.end_tick(east).unwrap(),
        [Merged {
            from: west,
            into: east
        }]
    );
    assert_eq!(map.state(east), Ready);
    assert_eq!(map.region_ids().collect::<Vec<_>>(), [east]);
    assert_eq!(map.chunks(east).count(), 5);
}

#[test]
fn merging_two_transients_with_a_shared_target_deduplicates_requests() {
    let mut map = Regionizer::default();
    let target = load(&mut map, 0);
    map.begin_tick(target).unwrap();
    let left = load(&mut map, -48);
    let right = load(&mut map, 48);
    assert_eq!(
        map.add_chunk(Chunk::new(0, 48)).unwrap(),
        [Merged {
            from: right,
            into: left
        }]
    );
    assert_eq!(map.state(left), Transient);
    assert_eq!(
        map.end_tick(target).unwrap(),
        [Merged {
            from: left,
            into: target
        }]
    );
    assert_eq!(map.chunks(target).count(), 4);
}

#[test]
fn ready_survivor_inherits_a_transients_pending_merge_before_inactivation() {
    let mut map = Regionizer::default();
    let west = load(&mut map, 0);
    let east = load(&mut map, 144);
    map.begin_tick(east).unwrap();
    let pending = load(&mut map, 96);
    assert_eq!(map.state(pending), Transient);
    // West cannot see east directly. Merging the temporary neighbour
    // forwards its request to east and makes west ineligible for ticks.
    assert_eq!(
        map.add_chunk(Chunk::new(48, 0)).unwrap(),
        [
            Merged {
                from: pending,
                into: west
            },
            Inactive(west)
        ]
    );
    assert!(!map.begin_tick(west).unwrap());
    assert_eq!(
        map.end_tick(east).unwrap(),
        [Merged {
            from: west,
            into: east
        }]
    );
    assert_eq!(map.chunks(east).count(), 4);
}

#[test]
fn lineage_observes_section_transfer_before_split_for_both_release_orders() {
    let [west, bridge, east] = [0, 48, 96].map(|x| Chunk::new(x, -1));
    for order in [[west, east], [east, west]] {
        let mut map = Regionizer::default();
        for chunk in order {
            map.add_chunk(chunk).unwrap();
        }
        let first = map.owner(order[0]).unwrap();
        let last = map.owner(order[1]).unwrap();
        // Keep both ticking while the bridge comes and goes.
        assert!(!map.try_begin_tick(first, || true).unwrap());
        assert_eq!(map.release_tick(first), Err(RegionError::NotTicking(first)));
        assert!(map.begin_tick(first).unwrap());
        assert!(map.begin_tick(last).unwrap());
        let north_buffer = Chunk::new(48, -16);
        map.add_chunk(bridge).unwrap();
        let bridge_owner = map.owner(bridge).unwrap();
        assert_eq!(map.state(bridge_owner), RegionState::Transient);
        map.remove_chunk(bridge).unwrap();
        assert_eq!(
            map.release_tick(first).unwrap(),
            [
                Merged {
                    from: bridge_owner,
                    into: first
                },
                Inactive(first)
            ]
        );
        assert_eq!(map.owner(north_buffer), Some(first));

        let mut phases = Vec::new();
        let changes = map
            .release_tick_with_lineage(last, |map, phase| match phase {
                RegionLineage::BeforeMerge { from, into } => {
                    assert_eq!((from, into), (first, last));
                    assert_eq!(map.owner(north_buffer), Some(first));
                    phases.push("before merge");
                }
                RegionLineage::Merged { from, into } => {
                    assert_eq!((from, into), (first, last));
                    assert_eq!(map.owner(north_buffer), Some(last));
                    assert_eq!(map.state(first), Dead);
                    phases.push("after merge");
                }
                RegionLineage::BeforeSplit { from, into } => {
                    assert_eq!(from, last);
                    assert_eq!(into.len(), 2);
                    assert_eq!(map.owner(north_buffer), None);
                    assert_eq!(map.owner(west), Some(last));
                    assert_eq!(map.owner(east), Some(last));
                    phases.push("before split");
                }
                RegionLineage::Split { from, into } => {
                    assert_eq!(from, last);
                    for (chunk, &child) in [west, east].into_iter().zip(into) {
                        let region = map.region(child).unwrap();
                        assert_eq!(region.id(), child);
                        assert_eq!(region.state(), Ready);
                        assert_eq!(region.center_chunk(), Some(chunk));
                        assert_eq!(region.center_section(), Some(map.section_key(chunk)));
                        assert!(region.owns(Chunk::new(chunk.x, 0)));
                        assert_eq!(
                            region.chunk_bounds(),
                            Some(ChunkBounds {
                                min: chunk,
                                max: chunk
                            })
                        );
                        assert_eq!(region.section_keys().count(), 9);
                    }
                    assert!(map.region(from).is_none());
                    phases.push("after split");
                }
            })
            .unwrap();
        assert_eq!(
            phases,
            ["before merge", "after merge", "before split", "after split"]
        );
        assert!(matches!(changes.as_slice(), [Merged { .. }, Split { .. }]));
    }
}
