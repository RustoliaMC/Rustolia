use super::*;

#[test]
fn canvas_status_thresholds_and_square_falloff() {
    let center = ChunkPos::new(-64, 63);
    let mut manager = TicketManager::default();
    assert!(!manager.add(center, 42, UNLOADED, 0));
    assert!(manager.add(center, 42, ENTITY_TICKING_LEVEL, 0));
    assert_eq!(manager.level(center), UNLOADED);
    let changes = manager.apply();
    assert_eq!(changes.len(), 27 * 27);
    assert!(changes.iter().all(|c| c.old_level == UNLOADED));
    let at = |distance| manager.level(ChunkPos::new(center.x + distance, center.z - distance));
    assert_eq!(full_status(at(0)), FullChunkStatus::EntityTicking);
    assert_eq!(full_status(at(1)), FullChunkStatus::BlockTicking);
    assert_eq!(full_status(at(2)), FullChunkStatus::Full);
    assert_eq!(full_status(at(3)), FullChunkStatus::Inaccessible);
    assert_eq!(generation_status(at(2)), Some(GenerationStatus::Full));
    assert_eq!(
        generation_status(at(3)),
        Some(GenerationStatus::InitializeLight)
    );
    assert_eq!(generation_status(at(4)), Some(GenerationStatus::Terrain));
    assert_eq!(generation_status(at(5)), Some(GenerationStatus::Biomes));
    assert_eq!(
        generation_status(at(6)),
        Some(GenerationStatus::StructureStarts)
    );
    assert_eq!(
        generation_status(at(13)),
        Some(GenerationStatus::StructureStarts)
    );
    assert_eq!(generation_status(at(14)), None);
    assert!(manager.apply().is_empty());
}

#[test]
fn owner_tick_refreshes_and_expires_only_timed_sources() {
    let a = ChunkPos::new(0, -1);
    let b = ChunkPos::new(1024, 65);
    let permanent = ChunkPos::new(-1024, 65);
    let mut manager = TicketManager::default();
    assert!(manager.add(a, 1, 43, 2));
    assert!(manager.add(a, 1, 44, 0));
    assert!(manager.add(b, 2, 42, 1));
    assert!(manager.add(permanent, 2, 31, 0));
    manager.apply();
    let mut visits = Vec::new();
    assert_eq!(
        manager.tick_where(|p| {
            visits.push(p);
            p == a
        }),
        0
    );
    assert_eq!(visits, [a, b]);
    assert!(!manager.add(a, 1, 43, 2));
    assert_eq!(manager.tick_where(|p| p == a), 0);
    assert!(manager.apply().is_empty());
    assert_eq!(manager.tick_where(|p| p == a), 1);
    assert_eq!(manager.source_level(a), 44);
    assert_eq!(manager.level(a), 43);
    assert_eq!(manager.apply().len(), 9);
    assert_eq!(manager.level(b), 42);
    assert_eq!(manager.tick_where(|_| true), 1);
    manager.apply();
    assert_eq!(manager.level(b), UNLOADED);
    // Changing the delay on an existing key updates the timed index both ways.
    assert!(!manager.add(a, 1, 44, 1));
    assert!(!manager.add(a, 1, 44, 0));
    assert_eq!(
        manager.tick_where(|_| panic!("permanent source visited")),
        0
    );
}

#[test]
fn explicit_removal_preserves_the_last_strongest_ticket_for_one_tick() {
    let chunk = ChunkPos::new(-1, 0);
    let mut manager = TicketManager::default();
    assert!(manager.add(chunk, 1, 43, 0));
    assert!(manager.add(chunk, 2, 43, 10));
    assert!(manager.add(chunk, 3, 44, 0));
    manager.apply();
    assert!(manager.remove(chunk, 1, 43));
    assert!(!manager.remove(chunk, 1, 43));
    assert_eq!(manager.tick_where(|_| true), 0);
    assert!(manager.remove(chunk, 2, 43));
    assert_eq!(manager.source_level(chunk), 43);
    assert!(manager.apply().is_empty());
    assert_eq!(manager.tick_where(|_| false), 0);
    assert_eq!(manager.tick_where(|_| true), 1);
    assert_eq!(manager.apply().len(), 9);
    assert_eq!(manager.level(chunk), 44);
    assert!(manager.remove_immediate(chunk, 3, 44));
    assert_eq!(
        manager.apply(),
        [LevelChange {
            chunk,
            old_level: 44,
            new_level: UNLOADED
        }]
    );
    assert_eq!(manager.levels().count(), 0);
}

#[test]
fn overlap_refills_from_a_hidden_source_and_reports_only_net_changes() {
    let a = ChunkPos::new(-1, -1);
    let b = ChunkPos::new(0, 0);
    let mut manager = TicketManager::default();
    manager.add(a, 1, 40, 0);
    manager.add(b, 1, 43, 0);
    assert_eq!(manager.apply().len(), 81);
    assert_eq!(manager.level(b), 41);
    manager.remove_immediate(a, 1, 40);
    manager.add(a, 1, 40, 0);
    assert!(manager.apply().is_empty());
    manager.remove_immediate(a, 1, 40);
    manager.apply();
    assert_eq!(manager.level(b), 43);
    assert_eq!(manager.levels().count(), 9);
    assert_eq!(manager.level(a), 44);
}

// Independent reference for a fixed collection of direct sources. A chunk's
// effective level is the least source level plus Chebyshev distance to it.
fn distance_map(sources: &[(ChunkPos, u8)]) -> HashMap<ChunkPos, u8> {
    let mut map = HashMap::new();
    for &(pos, level) in sources {
        let radius = i32::from(MAX_TICKET_LEVEL - level);
        for dx in -radius..=radius {
            for dz in -radius..=radius {
                let p = ChunkPos::new(pos.x + dx, pos.z + dz);
                let candidate = level + dx.abs().max(dz.abs()) as u8;
                let value = map.entry(p).or_insert(UNLOADED);
                *value = (*value).min(candidate);
            }
        }
    }
    map
}

#[test]
fn mixed_source_batches_match_distance_map_and_replayable_deltas() {
    let mut manager = TicketManager::default();
    let mut replay = HashMap::new();
    let mut sources = Vec::new();
    let mut seed = 27_u32;
    let mut next = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed >> 16
    };
    for _ in 0..64 {
        for _ in 0..6 {
            if !sources.is_empty() && next() % 2 == 0 {
                let (pos, level) = sources.swap_remove(next() as usize % sources.len());
                assert!(manager.remove_immediate(pos, 1, level));
            } else {
                let pos = ChunkPos::new((next() % 19) as i32 - 72, (next() % 19) as i32 - 9);
                let level = 31 + (next() % 14) as u8;
                if manager.add(pos, 1, level, 0) {
                    sources.push((pos, level));
                }
            }
        }
        let changes = manager.apply();
        assert!(changes.windows(2).all(|p| p[0].chunk < p[1].chunk));
        for change in changes {
            assert_ne!(change.old_level, change.new_level);
            assert_eq!(
                replay.remove(&change.chunk).unwrap_or(UNLOADED),
                change.old_level
            );
            if change.new_level != UNLOADED {
                replay.insert(change.chunk, change.new_level);
            }
        }
        let expected = distance_map(&sources);
        assert_eq!(manager.levels().collect::<HashMap<_, _>>(), expected);
        assert_eq!(replay, expected);
    }
}
